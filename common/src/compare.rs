//! Comparing the sources in a text (a file with CREATE PROCEDURE, PACKAGE, VIEW, …) with the ones in the database, line
//! by line. Oracle does not keep the CREATE line as it was written, and DBMS_METADATA writes its own: those lines are
//! compared by what they say, the others as they are, but for spaces at the end.

use crate::sql::{lex, norm, split_script, trigger_state, Tok, K};
use std::collections::HashMap;
use std::ops::Range;

/// The types compared, as in USER_OBJECTS.
pub const KINDS: [&str; 8] = ["PROCEDURE", "FUNCTION", "PACKAGE", "PACKAGE BODY", "TRIGGER", "TYPE", "TYPE BODY", "VIEW"];

/// An object a text creates: its type and name as in the dictionary, its owner if written, and its statement.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit { pub kind: &'static str, pub owner: Option<String>, pub name: String, pub at: Range<usize> }

/// What a CREATE statement creates, and the byte after its name.
fn head(sql: &str) -> Option<(Unit, usize)> {
    let toks = lex(sql);
    let code: Vec<&Tok> = toks.iter().filter(|t| t.k != K::Comment).collect();
    let word = |k: usize| code.get(k).filter(|t| t.k == K::Ident).map(|t| sql[t.s..t.e].to_uppercase()).unwrap_or_default();
    if word(0) != "CREATE" { return None; }
    let mut k = 1;
    while matches!(word(k).as_str(), "OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE" | "EDITIONING" | "FORCE" | "NOFORCE" | "NO") { k += 1; }
    let mut kind = word(k);
    k += 1;
    if matches!(kind.as_str(), "PACKAGE" | "TYPE") && word(k) == "BODY" { kind += " BODY"; k += 1; }
    let kind = KINDS.into_iter().find(|n| *n == kind)?;
    if word(k) == "IF" && word(k + 1) == "NOT" && word(k + 2) == "EXISTS" { k += 3; }
    let name = |k: usize| code.get(k).filter(|t| matches!(t.k, K::Ident | K::Quoted)).map(|t| (norm(sql, t), t.e));
    let dot = code.get(k + 1).is_some_and(|t| &sql[t.s..t.e] == ".");
    let (owner, (name, end)) = if dot { (Some(name(k)?.0), name(k + 2)?) } else { (None, name(k)?) };
    Some((Unit { kind, owner, name, at: 0..sql.len() }, end))
}

/// The text with its SQL*Plus commands (SET DEFINE OFF, PROMPT …) blanked, at the same places: they have no `;`, and
/// would be taken for the beginning of the statement after them.
fn without_commands(text: &str) -> String {
    let command = |l: &str| {
        let w = l.split_whitespace().next().unwrap_or_default().trim_end_matches(';').to_uppercase();
        // (not the SET of an UPDATE)
        (w == "SET" && !l.contains('=')) || w.starts_with('@')
            || ["PROMPT", "SPOOL", "WHENEVER", "SHOW", "SHO", "REM", "REMARK", "DEFINE", "UNDEFINE", "CONNECT", "CONN", "PAUSE"].contains(&w.as_str())
    };
    text.split_inclusive('\n').map(|l| if command(l) { l.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect() } else { l.to_string() }).collect()
}

/// The objects whose sources are in `text`.
pub fn units(text: &str) -> Vec<Unit> {
    let mut out = vec![];
    for r in split_script(&without_commands(text)) {
        let sql = &text[r.clone()];
        let Some((mut u, _)) = head(sql) else { continue };
        let mut end = trigger_state(sql).0.len();
        // DBMS_METADATA gives a package or type with its body, without a `/` between them
        let body = if matches!(u.kind, "PACKAGE" | "TYPE") { second(sql, &u) } else { None };
        if let Some((b, at)) = body {
            u.at = r.start..r.start + sql[..at].trim_end().len();
            out.extend([u, Unit { at: r.start + at..r.end, ..b }]);
            continue;
        }
        if u.kind == "VIEW" { end = sql.trim_end_matches(|c: char| c == ';' || c.is_whitespace()).len(); }
        u.at = r.start..r.start + end;
        out.push(u);
    }
    out
}

/// The body that follows a specification in the same statement, and where.
fn second(sql: &str, spec: &Unit) -> Option<(Unit, usize)> {
    lex(sql).iter().skip(1).filter(|t| t.k == K::Ident && sql[t.s..t.e].eq_ignore_ascii_case("CREATE")).find_map(|t| {
        let (b, _) = head(&sql[t.s..])?;
        (b.name == spec.name && b.kind.strip_suffix(" BODY") == Some(spec.kind)).then_some((b, t.s))
    })
}

/// A line of one side: its number, and its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Line { pub n: usize, pub text: String }

/// Lines next to each other: the database's and the text's. Those not `changed` are the same (or there is only one: a
/// line of a CREATE written on several lines).
#[derive(Clone, Debug, PartialEq)]
pub struct Row { pub left: Option<Line>, pub right: Option<Line>, pub changed: bool }

/// A source's lines, with what each is compared by. The first `quiet` ones are not compared.
struct Source { lines: Vec<(Line, String)>, quiet: usize, columns: Option<String> }

fn source(text: &str, first: usize) -> Source {
    let text = text.trim_end();
    let mut out = Source { lines: vec![], quiet: 0, columns: None };
    if text.is_empty() { return out; }
    let squeeze = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    // (to the end of the CREATE line; a view's, to the AS before its query)
    let mut from = 0;
    let mut n = first;
    if let Some((u, name_end)) = head(text) {
        let view = if u.kind == "VIEW" { view_as(text, name_end) } else { None };
        let end = match &view { Some((_, e)) => *e, None => text[name_end..].find('\n').map_or(text.len(), |p| name_end + p) };
        let key = if view.is_some() { "\0".to_string() } else { format!("\0{}", squeeze(&text[name_end..end])) };
        for l in text[..end].split('\n') {
            out.lines.push((Line { n, text: l.trim_end_matches('\r').to_string() }, key.clone()));
            n += 1;
        }
        out.quiet = out.lines.len() - 1;
        from = end;
        match view {
            Some((columns, _)) => {
                out.columns = Some(columns);
                // the query may begin on the same line
                let gap = text[end..].len() - text[end..].trim_start().len();
                let skipped = text[end..end + gap].matches('\n').count();
                n = n - 1 + skipped;
                from = if skipped == 0 { end + gap } else { text[..end + gap].rfind('\n').unwrap() + 1 };
            }
            None => from = (from + 1).min(text.len()),
        }
        if from >= text.len() { return out; }
    }
    for (k, l) in text[from..].split('\n').enumerate() {
        // (a view's query is indented by DBMS_METADATA)
        let key = if k == 0 && out.columns.is_some() { l.trim() } else { l.trim_end() };
        out.lines.push((Line { n: n + k, text: l.trim_end_matches('\r').to_string() }, key.to_string()));
    }
    out
}

/// A view's column names as compared, and the byte after the AS before its query.
fn view_as(sql: &str, from: usize) -> Option<(String, usize)> {
    let (mut depth, mut columns) = (0, vec![]);
    for t in lex(sql).iter().filter(|t| t.s >= from && t.k != K::Comment) {
        match &sql[t.s..t.e] {
            "(" => depth += 1,
            ")" => depth -= 1,
            w if depth == 0 && t.k == K::Ident && w.eq_ignore_ascii_case("AS") => return Some((columns.join(" "), t.e)),
            _ if depth > 0 => columns.push(norm(sql, t)),
            _ => {}
        }
    }
    None
}

/// Compares an object's source in the database (as DBMS_METADATA gives it; empty when there is none) with the one in a
/// text, where it begins on line `first`.
pub fn compare(db: &str, text: &str, first: usize) -> Vec<Row> {
    let (mut l, mut r) = (source(trigger_state(db.trim()).0, 1), source(text, first));
    // DBMS_METADATA always writes a view's columns: compared only when the text has them too
    if let (Some(a), Some(b)) = (&l.columns, &r.columns) {
        if !a.is_empty() && !b.is_empty() {
            (l.lines[l.quiet].1, r.lines[r.quiet].1) = (format!("\0{a}"), format!("\0{b}"));
        }
    }
    // (without a source to compare with, they are new as well)
    if l.lines.is_empty() || r.lines.is_empty() { (l.quiet, r.quiet) = (0, 0); }
    let mut rows: Vec<Row> = vec![];
    rows.extend(l.lines.drain(..l.quiet).map(|x| Row { left: Some(x.0), right: None, changed: false }));
    rows.extend(r.lines.drain(..r.quiet).map(|x| Row { left: None, right: Some(x.0), changed: false }));
    matched(&l.lines, &r.lines, &mut rows);
    rows
}

/// Compares two texts line by line, exactly (but for `\r`).
pub fn texts(left: &str, right: &str) -> Vec<Row> {
    let lines = |t: &str| t.lines().enumerate().map(|(k, l)| (Line { n: k + 1, text: l.to_string() }, l.to_string())).collect::<Vec<_>>();
    let mut rows = vec![];
    matched(&lines(left), &lines(right), &mut rows);
    rows
}

/// Adds the rows of two sides' lines, matched by what each is compared by.
fn matched(left: &[(Line, String)], right: &[(Line, String)], rows: &mut Vec<Row>) {
    let mut ids: HashMap<&str, u32> = HashMap::new();
    // (a number for each different line)
    let all: Vec<u32> = left.iter().chain(right).map(|x| { let n = ids.len() as u32; *ids.entry(x.1.as_str()).or_insert(n) }).collect();
    let (a, b) = all.split_at(left.len());
    let (mut i, mut j) = (0, 0);
    let mut pairs = vec![];
    align(a, b, 0, 0, &mut pairs);
    pairs.push((a.len(), b.len()));
    for (p, q) in pairs {
        rows.extend(left[i..p].iter().map(|x| Row { left: Some(x.0.clone()), right: None, changed: true }));
        rows.extend(right[j..q].iter().map(|x| Row { left: None, right: Some(x.0.clone()), changed: true }));
        if p < a.len() { rows.push(Row { left: Some(left[p].0.clone()), right: Some(right[q].0.clone()), changed: false }); }
        (i, j) = (p + 1, q + 1);
    }
}

/// The largest table filled to find the longest common part of two texts without a line that is in each just once.
const CELLS: usize = 4_000_000;

/// The places of the lines `a` and `b` have in common, in order ("patience diff": the lines that are in each text once
/// are matched first, as they say more than an END or an empty line; then what is between them).
fn align(a: &[u32], b: &[u32], i: usize, j: usize, out: &mut Vec<(usize, usize)>) {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    out.extend((0..start).map(|k| (i + k, j + k)));
    let (a, b, i, j) = (&a[start..], &b[start..], i + start, j + start);
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (m, n) = (a.len() - end, b.len() - end);
    let (x, y) = (&a[..m], &b[..n]);
    if m > 0 && n > 0 {
        let anchors = anchors(x, y);
        if !anchors.is_empty() {
            let (mut p, mut q) = (0, 0);
            for (s, t) in anchors {
                align(&x[p..s], &y[q..t], i + p, j + q, out);
                out.push((i + s, j + t));
                (p, q) = (s + 1, t + 1);
            }
            align(&x[p..], &y[q..], i + p, j + q, out);
        } else if m.saturating_mul(n) <= CELLS {
            longest(x, y, i, j, out);
        }
    }
    out.extend((0..end).map(|k| (i + m + k, j + n + k)));
}

/// The lines that are once in `a` and once in `b`: the most of them that are in the same order in both.
fn anchors(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut seen: HashMap<u32, (usize, usize, usize, usize)> = HashMap::new(); // how often and where, in each
    for (k, x) in a.iter().enumerate() { let e = seen.entry(*x).or_default(); (e.0, e.1) = (e.0 + 1, k); }
    for (k, x) in b.iter().enumerate() { if let Some(e) = seen.get_mut(x) { (e.2, e.3) = (e.2 + 1, k); } }
    let mut once: Vec<(usize, usize)> = seen.values().filter(|e| e.0 == 1 && e.2 == 1).map(|e| (e.1, e.3)).collect();
    once.sort_unstable();
    // the longest increasing run of the places in `b`: the last of the best run of each length, and who comes before
    let (mut tails, mut before): (Vec<usize>, Vec<Option<usize>>) = (vec![], vec![]);
    for (k, o) in once.iter().enumerate() {
        let len = tails.partition_point(|&t| once[t].1 < o.1);
        before.push(len.checked_sub(1).map(|l| tails[l]));
        if len == tails.len() { tails.push(k) } else { tails[len] = k }
    }
    let mut out: Vec<_> = std::iter::successors(tails.last().copied(), |&k| before[k]).map(|k| once[k]).collect();
    out.reverse();
    out
}

/// The longest common part, from a table of its length for every two ends.
fn longest(a: &[u32], b: &[u32], i: usize, j: usize, out: &mut Vec<(usize, usize)>) {
    let w = b.len() + 1;
    let mut t = vec![0u32; (a.len() + 1) * w];
    for p in (0..a.len()).rev() {
        for q in (0..b.len()).rev() {
            t[p * w + q] = if a[p] == b[q] { t[(p + 1) * w + q + 1] + 1 } else { t[(p + 1) * w + q].max(t[p * w + q + 1]) };
        }
    }
    let (mut p, mut q) = (0, 0);
    while p < a.len() && q < b.len() {
        if a[p] == b[q] { out.push((i + p, j + q)); p += 1; q += 1; }
        else if t[(p + 1) * w + q] >= t[p * w + q + 1] { p += 1 } else { q += 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(&'static str, Option<String>, String, &str)> {
        units(text).into_iter().map(|u| (u.kind, u.owner, u.name, &text[u.at])).collect()
    }

    /// The rows that differ or have one side: `-left`, `+right`, and `.` for the lines only there.
    fn diff(db: &str, text: &str) -> Vec<String> {
        compare(db, text, 1).iter().filter(|r| r.changed || r.left.is_none() || r.right.is_none()).map(|r| {
            let (sign, l) = match (&r.left, &r.right) { (Some(l), _) => ('-', l), (_, Some(l)) => ('+', l), _ => unreachable!() };
            format!("{}{}:{}", if r.changed { sign } else { '.' }, l.n, l.text)
        }).collect()
    }

    #[test]
    fn units_of_a_file() {
        let text = "set define off\nprompt it's ціна\n-- pay\ncreate or replace procedure hr.raise_pay(p number) is\nbegin null; end;\n/\ncreate or replace force view \"v\" as select 1 a from dual;\n\
grant execute on raise_pay to x;\ncreate table t (a number);\n";
        assert_eq!(found(text), [("PROCEDURE", Some("HR".into()), "RAISE_PAY".into(), "create or replace procedure hr.raise_pay(p number) is\nbegin null; end;"),
            ("VIEW", None, "v".into(), "create or replace force view \"v\" as select 1 a from dual")]);
        // as saved from the object browser
        let text = "CREATE OR REPLACE EDITIONABLE PACKAGE \"HR\".\"P\" is\nend;\nCREATE OR REPLACE EDITIONABLE PACKAGE BODY \"HR\".\"P\" is\nend;";
        let u = found(text);
        assert_eq!((u.len(), u[0].0, u[0].3.lines().count(), u[1].0, u[1].3.lines().count()), (2, "PACKAGE", 2, "PACKAGE BODY", 2));
        let u = found("CREATE TRIGGER \"HR\".\"T\" before insert on e begin null; end;\nALTER TRIGGER \"HR\".\"T\" ENABLE;");
        assert!(u[0].3.ends_with("end;") && u.len() == 1, "{u:?}");
        assert!(found("select 1 from dual").is_empty() && found("").is_empty());
    }

    #[test]
    fn the_create_line_is_compared_by_what_it_says() {
        let db = "\n  CREATE OR REPLACE EDITIONABLE PROCEDURE \"HR\".\"RAISE_PAY\" (p number) is\nbegin\n  null;\nend;\n";
        assert!(diff(db, "create or replace procedure raise_pay(p number) is\nbegin\n  null;  \r\nend;\n").is_empty());
        assert_eq!(diff(db, "create or replace\nprocedure hr.raise_pay (p number) is\nbegin\n  null;\nend;"), [".1:create or replace"]);
        let d = diff(db, "create procedure raise_pay(p date) is\nbegin\n  commit;\n  null;\nend;");
        assert_eq!(d, ["-1:CREATE OR REPLACE EDITIONABLE PROCEDURE \"HR\".\"RAISE_PAY\" (p number) is", "+1:create procedure raise_pay(p date) is", "+3:  commit;"]);
    }

    #[test]
    fn views() {
        let db = "CREATE OR REPLACE FORCE EDITIONABLE VIEW \"HR\".\"V\" (\"A\", \"B\") DEFAULT COLLATION \"USING_NLS_COMP\"  AS \n  select a,\n b from t";
        assert!(diff(db, "create or replace view v as\nselect a,\n b from t").is_empty());
        assert!(diff(db, "create or replace view v as select a,\n b from t").is_empty());
        assert!(diff(db, "create or replace view v (a, b) as\n\nselect a,\n b from t").is_empty());
        assert_eq!(diff(db, "create view v (a, c) as\nselect a,\n b from u").len(), 4);
        let r = compare(db, "create view v as\nselect a,\n b from t", 10);
        assert_eq!(r.iter().map(|r| (r.left.as_ref().unwrap().n, r.right.as_ref().unwrap().n)).collect::<Vec<_>>(), [(1, 10), (2, 11), (3, 12)]);
    }

    #[test]
    fn not_in_the_database() {
        assert_eq!(diff("", "create or replace\nprocedure p is\nbegin null; end;").len(), 3);
        assert_eq!(diff("", "create or replace\nprocedure p is\nbegin null; end;")[0], "+1:create or replace");
    }

    #[test]
    fn plain_texts() {
        let r = texts("create view v as\nb\n", "create or replace view v as\r\nb\r\nc");
        assert_eq!(r.iter().map(|r| (r.left.as_ref().map(|l| l.n), r.right.as_ref().map(|l| l.n), r.changed)).collect::<Vec<_>>(),
            [(Some(1), None, true), (None, Some(1), true), (Some(2), Some(2), false), (None, Some(3), true)]);
    }

    #[test]
    fn alignment() {
        let run = |a: &str, b: &str| {
            let n = |s: &str| s.bytes().map(u32::from).collect::<Vec<_>>();
            let mut out = vec![];
            align(&n(a), &n(b), 0, 0, &mut out);
            assert!(out.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1), "{a} {b} {out:?}");
            out.iter().map(|&(i, j)| { assert_eq!(a.as_bytes()[i], b.as_bytes()[j]); a.as_bytes()[i] as char }).collect::<String>()
        };
        assert_eq!(run("abc", "abc"), "abc");
        assert_eq!(run("", "abc"), "");
        assert_eq!(run("a;b;c;", "a;x;b;c;"), "a;b;c;");
        assert_eq!(run("xyxyzz", "yyxxzz"), "yyzz");
        assert_eq!(run("abcd", "dabc"), "abc"); // a line moved
        assert_eq!(run("aabb", "bbaa"), "bb");
    }
}
