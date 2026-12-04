//! SQL / PL-SQL formatter: upper-case keywords, normalized spacing, one clause per line with the clause keywords
//! right-aligned on a "river" (SELECT / FROM / WHERE ...), one list item / condition per line, and PL/SQL blocks
//! (DECLARE, BEGIN, EXCEPTION, IF, LOOP, CASE, subprogram bodies) indented by nesting. Comments and string literals
//! are kept as they are, and blank lines between statements are preserved.
//!
//! To keep deep queries from drifting far to the right: a subquery that would start right of SUBQUERY_COL starts on
//! the next line, just indented; and a long condition in parentheses has its AND / OR one per line, as does a long
//! CASE expression its WHEN / ELSE.

use crate::app::KW;
use common::sql::{lex, K};

pub(crate) const IND: usize = 2;
/// Width of the river: clause keywords end at query start + RIVER, their content starts one column later.
const RIVER: usize = 6;
const OPS: &[&str] = &[":=", "||", "<=", ">=", "<>", "!=", "=>", "..", "**", "^="];
/// A subquery whose SELECT would start right of this column starts on the next line instead.
const SUBQUERY_COL: usize = 30;
/// Conditions in parentheses and CASE expressions longer than this (written on one line) are broken up.
const LONG: usize = 60;
/// In a long CASE, a THEN whose WHEN line would end right of this column goes on a line of its own.
const WIDTH: usize = 80;
/// Clause keywords that start a new line inside a query.
const CLAUSES: &[&str] = &[
    "SELECT", "FROM", "WHERE", "GROUP", "ORDER", "HAVING", "UNION", "INTERSECT", "MINUS", "EXCEPT", "CONNECT", "START",
    "INTO", "VALUES", "SET", "JOIN", "LEFT", "RIGHT", "FULL", "INNER", "CROSS", "NATURAL", "ON", "USING", "WHEN",
    "RETURNING", "FETCH", "OFFSET", "FOR", "UPDATE", "INSERT", "DELETE",
];
/// Clauses whose comma-separated items go one per line.
const LISTS: &[&str] = &["SELECT", "FROM", "GROUP", "ORDER", "SET", "INTO", "RETURNING"];
/// Clauses whose AND / OR conditions go one per line.
const CONDS: &[&str] = &["WHERE", "ON", "HAVING", "CONNECT", "START", "WHEN"];
/// Keywords followed by a space before `(`; any other name is a function call / type, written `name(`.
const PAREN_SPACE: &[&str] = &[
    "IN", "VALUES", "AS", "IS", "AND", "OR", "NOT", "EXISTS", "FROM", "JOIN", "ON", "WHERE", "SELECT", "INTO", "THEN",
    "ELSE", "WHEN", "RETURN", "USING", "OVER", "ALL", "ANY", "SOME", "BY", "SET", "WITH", "UNION", "MINUS", "INTERSECT",
    "CASE", "LOOP", "TABLE", "VIEW", "INSERT", "RETURNING",
];
/// Words after which a JOIN continues the same line.
const JOIN_MODS: &[&str] = &["LEFT", "RIGHT", "FULL", "INNER", "CROSS", "OUTER", "NATURAL"];

/// PL/SQL nesting levels; each one indents its content by IND.
#[derive(PartialEq)]
enum B { Decl, Body, If, Loop, Case, Arm }

/// An open parenthesis: the start column of a query in it, the indent of a list one item a line (CREATE TABLE), and
/// the column of a long condition in it, where its AND / OR go.
struct Paren { q: Option<usize>, list: Option<usize>, cond: Option<usize> }

struct Tk<'a> { k: K, s: &'a str, start: usize, end: usize, gap: usize }

#[derive(Default)]
struct F {
    out: String,
    /// Newline wanted before the next token: Some(None) = at the PL/SQL block indent, Some(Some(n)) = at column n.
    pending: Option<Option<usize>>,
    blocks: Vec<B>,
    parens: Vec<Paren>,
    /// Start column of the top-level query of the current statement.
    q: Option<usize>,
    clause: String,
    /// Open CASE expressions: their paren depth, and for a long one its column (WHEN / ELSE go below it).
    cases: Vec<(usize, Option<usize>)>,
    stmt_start: bool,
    stmt_words: Vec<String>,
    /// Inside a PROCEDURE / FUNCTION / PACKAGE header: its IS / AS opens a declaration section.
    unit: bool,
    /// A WHEN at statement start (exception handler or CASE statement arm): its THEN opens an arm.
    arm_when: bool,
    between: bool,
    unary: bool,
    prev: String,
    prev_k: Option<K>,
    prev_end: usize,
}

impl F {
    fn col(&self) -> usize { self.out.rsplit('\n').next().unwrap_or("").chars().count() }
    fn line_indent(&self) -> usize { self.out.rsplit('\n').next().unwrap_or("").chars().take_while(|&c| c == ' ').count() }
    fn top(&self) -> Option<&B> { self.blocks.last() }
    fn pop_arm(&mut self) { if self.top() == Some(&B::Arm) { self.blocks.pop(); } }
    fn cur_q(&self) -> Option<usize> { self.parens.last().map_or(self.q, |p| p.q) }
    fn set_q(&mut self, b: usize) { if let Some(p) = self.parens.last_mut() { p.q = Some(b) } else { self.q = Some(b) } }
    fn nl(&mut self) { self.pending = Some(None); }
    fn nl_at(&mut self, n: usize) { self.pending = Some(Some(n)); }
    /// New line at the block indent, then a new statement starts.
    fn stmt(&mut self) { self.nl(); self.stmt_start = true; self.q = None; }
    /// Clause keyword right-aligned on the river of the query starting at column `b`.
    fn river(&mut self, b: usize, w: &str) { self.nl_at(b + RIVER.saturating_sub(w.chars().count())); }

    fn emit(&mut self, t: &Tk, w: &str, space: bool) {
        if let Some(ind) = self.pending.take() {
            if !self.out.is_empty() {
                self.out.truncate(self.out.trim_end_matches(' ').len());
                self.out.push('\n');
                if t.gap >= 2 && ind.is_none() { self.out.push('\n'); }
            }
            let n = ind.unwrap_or(self.blocks.len() * IND);
            self.out.push_str(&" ".repeat(n));
        } else if space && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
            self.out.push(' ');
        }
        self.out.push_str(w);
        self.unary = false;
        self.prev = if t.k == K::Ident { w.to_uppercase() } else { w.to_string() };
        self.prev_k = Some(t.k);
        self.prev_end = t.end;
    }

    /// Whether a space goes between the previous token and this one.
    fn space(&self, t: &Tk, w: &str) -> bool {
        let p = self.prev.as_str();
        if p.is_empty() || self.unary { return false; }
        if matches!(w, ")" | "," | ";" | "." | "%" | "@" | "..") || matches!(p, "(" | "." | "%" | "@" | ".." | ":") {
            return false;
        }
        if w == "(" {
            return match self.prev_k {
                // keywords get a space; for other names (functions, types, tables) the original spacing is kept
                Some(K::Ident) => PAREN_SPACE.contains(&p) || self.prev_end < t.start,
                Some(K::Quoted) => false,
                Some(K::Punct) => p != ")",
                _ => true,
            };
        }
        // N'...', Q'[...]' literals
        !(t.k == K::Str && self.prev_k == Some(K::Ident) && self.prev_end == t.start && ["N", "Q", "NQ", "U"].contains(&p))
    }
}

fn tokens(text: &str) -> Vec<Tk<'_>> {
    let mut v: Vec<Tk> = vec![];
    let mut last = 0;
    for t in lex(text) {
        let gap = text[last..t.s].matches('\n').count();
        last = t.e;
        if let Some(p) = v.last_mut() {
            if t.k == K::Punct && p.k == K::Punct && p.end == t.s && OPS.contains(&&text[p.start..t.e]) {
                p.s = &text[p.start..t.e];
                p.end = t.e;
                continue;
            }
        }
        v.push(Tk { k: t.k, s: &text[t.s..t.e], start: t.s, end: t.e, gap });
    }
    v
}

/// The length of the tokens from `from` up to the one that `end` says closes them (nesting counted by `open`), as
/// written on one line, and whether a SELECT is among them.
fn span(toks: &[Tk], from: usize, open: impl Fn(&Tk) -> bool, end: impl Fn(&Tk) -> bool) -> (usize, bool) {
    let (mut depth, mut len, mut select) = (0usize, 0usize, false);
    for t in &toks[from..] {
        if end(t) {
            if depth == 0 { break; }
            depth -= 1;
        } else if open(t) {
            depth += 1;
        }
        len += t.s.chars().count() + 1;
        select |= t.k == K::Ident && t.s.eq_ignore_ascii_case("SELECT");
    }
    (len, select)
}

/// Formats SQL / PL-SQL source.
pub fn format(text: &str) -> String {
    let toks = tokens(text);
    let mut f = F { stmt_start: true, ..Default::default() };
    let up = |i: usize| toks.get(i).filter(|t| t.k == K::Ident).map(|t| t.s.to_uppercase()).unwrap_or_default();
    let line_alone = |t: &Tk| {
        let a = text[..t.start].rfind('\n').map_or(0, |n| n + 1);
        let z = text[t.end..].find('\n').map_or(text.len(), |n| t.end + n);
        text[a..t.start].trim().is_empty() && text[t.end..z].trim().is_empty()
    };
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        i += 1;
        if t.k == K::Comment {
            let keep = if f.stmt_start { None } else { Some(f.line_indent()) };
            // A comment on the same line as the code before it stays there.
            let held = if t.gap == 0 { f.pending.take() } else { None };
            if t.gap >= 1 && f.pending.is_none() && !f.out.is_empty() { f.pending = Some(keep); }
            f.emit(t, t.s, true);
            f.pending = held;
            if f.pending.is_none() && (t.s.starts_with("--") || toks.get(i).is_none_or(|n| n.gap >= 1)) {
                f.pending = Some(keep);
            }
            continue;
        }
        if t.k == K::Punct && t.s == "/" && line_alone(t) {
            f.blocks.clear();
            f.parens.clear();
            f.cases.clear();
            f.nl_at(0);
            f.emit(t, "/", false);
            f.stmt();
            continue;
        }
        let u = if t.k == K::Ident { t.s.to_uppercase() } else { t.s.to_string() };
        let w = if t.k == K::Ident && KW.contains(&u.as_str()) { u.clone() } else { t.s.to_string() };
        let ss = std::mem::replace(&mut f.stmt_start, false);
        let in_case = f.cases.last().is_some_and(|c| c.0 == f.parens.len());
        let case_col = f.cases.last().and_then(|c| c.1).filter(|_| in_case);
        let cq = f.cur_q();
        let space = f.space(t, &w);
        if t.k == K::Ident && f.stmt_words.len() < 8 { f.stmt_words.push(u.clone()); }
        let prev = f.prev.clone();

        if t.k == K::Punct {
            match t.s {
                "," => {
                    f.emit(t, ",", false);
                    if let (Some(b), false) = (cq, in_case) {
                        if LISTS.contains(&f.clause.as_str()) { f.nl_at(b + RIVER + 1); }
                    } else if let Some(n) = f.parens.last().and_then(|p| p.list) {
                        f.nl_at(n + IND);
                    }
                }
                "(" => {
                    let list = f.parens.is_empty() && f.stmt_words.first().is_some_and(|w| w == "CREATE")
                        && f.stmt_words.iter().any(|w| w == "TABLE") && !f.stmt_words.iter().any(|w| w == "AS");
                    // a condition in parentheses: after WHERE, AND, OR, NOT, another one's "(" ...
                    let group = cq.is_some() && CONDS.contains(&f.clause.as_str())
                        && (matches!(prev.as_str(), "(" | "WHERE" | "AND" | "OR" | "NOT" | "ON" | "HAVING" | "WHEN") || prev.is_empty());
                    f.emit(t, "(", space);
                    let list = list.then(|| f.line_indent());
                    let cond = group.then(|| span(&toks, i, |t| t.s == "(", |t| t.s == ")"))
                        .filter(|&(len, select)| len > LONG || select).map(|_| f.col());
                    f.parens.push(Paren { q: None, list, cond });
                    if let Some(n) = list { f.nl_at(n + IND); }
                }
                ")" => {
                    if let Some(n) = f.parens.pop().and_then(|p| p.list) { f.nl_at(n); }
                    let depth = f.parens.len();
                    f.cases.retain(|c| c.0 <= depth);
                    f.emit(t, ")", false);
                }
                ";" => {
                    f.emit(t, ";", false);
                    if f.parens.is_empty() {
                        f.cases.clear();
                        f.stmt_words.clear();
                        f.clause.clear();
                        (f.unit, f.arm_when) = (false, false);
                        f.stmt();
                    }
                }
                "-" | "+" => {
                    let unary = matches!(f.prev_k, Some(K::Punct)) && prev != ")"
                        || f.prev_k == Some(K::Ident) && KW.contains(&prev.as_str()) || prev.is_empty();
                    f.emit(t, t.s, space);
                    f.unary = unary;
                }
                _ => f.emit(t, t.s, space),
            }
            continue;
        }
        if t.k != K::Ident { f.emit(t, &w, space); continue; }

        let top_is = |f: &F, b: B| f.top() == Some(&b);
        match u.as_str() {
            "DECLARE" if ss => {
                f.emit(t, &w, space);
                f.blocks.push(B::Decl);
                f.stmt();
            }
            "BEGIN" => {
                f.pop_arm();
                if top_is(&f, B::Decl) { f.blocks.pop(); }
                f.blocks.push(B::Body);
                f.nl_at((f.blocks.len() - 1) * IND);
                f.emit(t, &w, space);
                f.stmt();
            }
            "EXCEPTION" if ss && f.blocks.contains(&B::Body) => {
                f.pop_arm();
                f.nl_at(f.blocks.len().saturating_sub(1) * IND);
                f.emit(t, &w, space);
                f.stmt();
            }
            "END" if in_case => {
                if let Some(c) = case_col { f.nl_at(c); }
                f.cases.pop();
                f.emit(t, &w, space);
            }
            "THEN" if case_col.is_some() => {
                // the arm up to the next WHEN / ELSE / END of this CASE
                let mut depth = 0usize;
                let arm: usize = toks[i..].iter().take_while(|t| {
                    let k = if t.k == K::Ident { t.s.to_uppercase() } else { String::new() };
                    match k.as_str() {
                        "CASE" => { depth += 1; true }
                        "END" if depth > 0 => { depth -= 1; true }
                        "WHEN" | "ELSE" | "END" => depth > 0,
                        _ => true,
                    }
                }).map(|t| t.s.chars().count() + 1).sum();
                if f.col() + 5 + arm > WIDTH { f.nl_at(case_col.unwrap() + 2 * IND); }
                f.emit(t, &w, space);
            }
            "WHEN" | "ELSE" if case_col.is_some() => {
                f.nl_at(case_col.unwrap() + IND);
                f.emit(t, &w, space);
            }
            "END" => {
                let nu = up(i);
                f.pop_arm();
                f.blocks.pop();
                f.nl();
                f.emit(t, &w, space);
                if matches!(nu.as_str(), "IF" | "LOOP" | "CASE") { f.emit(&toks[i], &nu, true); i += 1; }
                f.q = None;
            }
            "IF" if ss => { f.emit(t, &w, space); f.blocks.push(B::If); }
            "ELSIF" | "ELSE" if !in_case && top_is(&f, B::If) => {
                f.nl_at((f.blocks.len() - 1) * IND);
                f.emit(t, &w, space);
                if u == "ELSE" { f.stmt(); }
            }
            "ELSE" if !in_case && ss && (top_is(&f, B::Arm) || top_is(&f, B::Case)) => {
                f.pop_arm();
                f.nl();
                f.emit(t, &w, space);
                f.blocks.push(B::Arm);
                f.stmt();
            }
            "WHEN" if !in_case && cq.is_none() && (top_is(&f, B::Case) || ss && matches!(f.top(), Some(B::Arm | B::Body))) => {
                f.pop_arm();
                f.nl();
                f.emit(t, &w, space);
                f.arm_when = true;
            }
            "THEN" if !in_case && cq.is_none() && (f.arm_when || top_is(&f, B::If)) => {
                f.emit(t, &w, space);
                if std::mem::take(&mut f.arm_when) { f.blocks.push(B::Arm); }
                f.stmt();
            }
            "CASE" if ss => { f.emit(t, &w, space); f.blocks.push(B::Case); }
            "CASE" => {
                f.emit(t, &w, space);
                let (len, _) = span(&toks, i, |t| t.k == K::Ident && t.s.eq_ignore_ascii_case("CASE"),
                    |t| t.k == K::Ident && t.s.eq_ignore_ascii_case("END"));
                let col = (len > LONG).then(|| f.col() - w.chars().count());
                f.cases.push((f.parens.len(), col));
            }
            "LOOP" if f.parens.is_empty() && !in_case => {
                f.emit(t, &w, space);
                f.blocks.push(B::Loop);
                f.stmt();
            }
            "IS" | "AS" if f.unit && f.parens.is_empty() => {
                f.unit = false;
                f.emit(t, &w, space);
                f.blocks.push(B::Decl);
                f.stmt();
            }
            "PROCEDURE" | "FUNCTION" | "PACKAGE" if f.parens.is_empty() && cq.is_none() => {
                f.unit = true;
                f.emit(t, &w, space);
            }
            // Start of a query / DML statement: its first column is the base of the river.
            "SELECT" | "WITH" if cq.is_none() => {
                if !ss && f.parens.is_empty() && matches!(prev.as_str(), "AS" | "IS") { f.nl(); }
                // a subquery far to the right starts on the next line, indented from the line it is in (or from the
                // content of the query around it)
                if prev == "(" && f.col() > SUBQUERY_COL {
                    let outer = f.parens.iter().rev().skip(1).find_map(|p| p.q).or(f.q).map_or(0, |q| q + RIVER + 1);
                    f.nl_at(f.line_indent().max(outer) + IND);
                }
                f.emit(t, &w, space);
                f.set_q(f.col() - w.chars().count());
                f.clause = u;
            }
            "INSERT" | "UPDATE" | "DELETE" | "MERGE" if ss && cq.is_none() => {
                f.emit(t, &w, space);
                f.set_q(f.col() - w.chars().count());
                f.clause = u;
            }
            _ if cq.is_some() && !in_case && CLAUSES.contains(&u.as_str()) && !(
                (u == "INTO" && matches!(prev.as_str(), "INSERT" | "MERGE"))
                || (u == "JOIN" && JOIN_MODS.contains(&prev.as_str()))
                || (u == "GROUP" && prev == "WITHIN")
                || (matches!(u.as_str(), "UPDATE" | "INSERT" | "DELETE") && prev != "THEN")
                || (u == "FOR" && up(i) != "UPDATE")
                || (u == "START" && up(i) != "WITH")
                || (u == "CONNECT" && up(i) != "BY")
                || (matches!(u.as_str(), "LEFT" | "RIGHT") && toks.get(i).is_some_and(|n| n.s == "("))
            ) => {
                f.river(cq.unwrap(), &w);
                f.emit(t, &w, space);
                f.clause = u;
                f.between = false;
            }
            "AND" | "OR" if !in_case && f.parens.last().is_some_and(|p| p.cond.is_some()) => {
                if u == "AND" && std::mem::take(&mut f.between) {
                    f.emit(t, &w, space);
                } else {
                    f.nl_at(f.parens.last().and_then(|p| p.cond).unwrap());
                    f.emit(t, &w, space);
                }
            }
            "AND" | "OR" if cq.is_some() && !in_case && CONDS.contains(&f.clause.as_str()) => {
                if u == "AND" && std::mem::take(&mut f.between) {
                    f.emit(t, &w, space);
                } else {
                    f.river(cq.unwrap(), &w);
                    f.emit(t, &w, space);
                }
            }
            "BETWEEN" => { f.between = true; f.emit(t, &w, space); }
            _ => f.emit(t, &w, space),
        }
    }
    let mut out: String = f.out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    if text.ends_with('\n') { out.push('\n'); }
    out
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn query_river() {
        assert_eq!(format("select e.ename, d.dname from emp e join dept d on d.deptno = e.deptno \
            where e.sal > 1000 and e.job = 'x' and e.sal between 1 and 2 order by 1;"), "\
SELECT e.ename,
       d.dname
  FROM emp e
  JOIN dept d
    ON d.deptno = e.deptno
 WHERE e.sal > 1000
   AND e.job = 'x'
   AND e.sal BETWEEN 1 AND 2
 ORDER BY 1;");
    }

    #[test]
    fn subquery_and_functions() {
        assert_eq!(format("select count(*), nvl(a,-1) from t left outer join u on u.id=t.id where x in (select y from z where k = :b)"), "\
SELECT count(*),
       nvl(a, -1)
  FROM t
  LEFT OUTER JOIN u
    ON u.id = t.id
 WHERE x IN (SELECT y
               FROM z
              WHERE k = :b)");
    }

    #[test]
    fn dml() {
        assert_eq!(format("insert into t (a, b) values (1, 'x');\n\n\nupdate t set a = 1, b = 2 where c = 3;"), "\
INSERT INTO t (a, b)
VALUES (1, 'x');

UPDATE t
   SET a = 1,
       b = 2
 WHERE c = 3;");
    }

    #[test]
    fn plsql_blocks() {
        assert_eq!(format("declare v number := 0; begin if v > 1 then v := -1; elsif v is null then null; \
            else loop exit when v > 3; v := v + 1; end loop; end if; \
            select count(*) into v from dual; exception when no_data_found then null; when others then raise; end;\n/"), "\
DECLARE
  v NUMBER := 0;
BEGIN
  IF v > 1 THEN
    v := -1;
  ELSIF v IS NULL THEN
    NULL;
  ELSE
    LOOP
      EXIT WHEN v > 3;
      v := v + 1;
    END LOOP;
  END IF;
  SELECT count(*)
    INTO v
    FROM DUAL;
EXCEPTION
  WHEN no_data_found THEN
    NULL;
  WHEN OTHERS THEN
    RAISE;
END;
/");
    }

    #[test]
    fn procedure_and_comments() {
        assert_eq!(format("create or replace procedure p(a in number) is\n  -- counter\n  c number;\nbegin\n  \
            c := case when a > 0 then 1 else 0 end; /* done */\nend p;"), "\
CREATE OR REPLACE PROCEDURE p(a IN NUMBER) IS
  -- counter
  c NUMBER;
BEGIN
  c := CASE WHEN a > 0 THEN 1 ELSE 0 END; /* done */
END p;");
    }

    #[test]
    fn package_and_idempotence() {
        let src = "create or replace package body pk is\n  procedure a is begin null; end a;\n\n  function b(x number) return number is\n  \
            begin case x when 1 then return 1; else return merge_it(x); end case; end b;\nend pk;\n/\nselect a from t \
            union all select b from u where c like 'x%' order by 1;\n";
        let once = format(src);
        assert_eq!(once, "\
CREATE OR REPLACE PACKAGE BODY pk IS
  PROCEDURE a IS
  BEGIN
    NULL;
  END a;

  FUNCTION b(x NUMBER) RETURN NUMBER IS
  BEGIN
    CASE x
      WHEN 1 THEN
        RETURN 1;
      ELSE
        RETURN merge_it(x);
    END CASE;
  END b;
END pk;
/
SELECT a
  FROM t
 UNION ALL
SELECT b
  FROM u
 WHERE c LIKE 'x%'
 ORDER BY 1;
");
        assert_eq!(format(&once), once);
    }

    #[test]
    fn compact_deep_queries() {
        let q = "select a, case when x != substr(code, 1, 4) then :p || ' => ' || substr(code, 1, 4) || ' (changed)' else null end note \
            from t where t.kind = 1 and substr(t.code, 1, 4) in (select m.id from m where (m.id = :p or m.code in (select code from m2 \
            where code = m.code and id = :p) or m.id in (select h.id from h where (h.tab = 'M' and h.col = 'CODE' and h.val = :e))) \
            and m.deleted = 0)";
        let once = format(q);
        assert_eq!(once, "\
SELECT a,
       CASE
         WHEN x != substr(code, 1, 4)
           THEN :p || ' => ' || substr(code, 1, 4) || ' (changed)'
         ELSE NULL
       END note
  FROM t
 WHERE t.kind = 1
   AND substr(t.code, 1, 4) IN (
         SELECT m.id
           FROM m
          WHERE (m.id = :p
                 OR m.code IN (
                   SELECT code
                     FROM m2
                    WHERE code = m.code
                      AND id = :p)
                 OR m.id IN (SELECT h.id
                               FROM h
                              WHERE (h.tab = 'M' AND h.col = 'CODE' AND h.val = :e)))
            AND m.deleted = 0)");
        assert_eq!(format(&once), once);
    }

    #[test]
    fn create_table_columns() {
        assert_eq!(format("create table t (id number(10) primary key, name varchar2(30))"), "\
CREATE TABLE t (
  id NUMBER(10) PRIMARY KEY,
  name VARCHAR2(30)
)");
    }
}
