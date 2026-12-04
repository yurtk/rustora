//! The outline of PL/SQL source: the procedures, functions and cursors of packages, package bodies, type bodies and
//! standalone units, with where they are, to list and jump to in the editor.
//!
//! It is a light scan, not a parser: comments, strings and quoted names are skipped, and blocks are followed by their
//! BEGIN / CASE … END pairs, so a procedure declared inside another one is told apart from a package member.

/// A part of the source started by CREATE [OR REPLACE] …: a package specification, a package body, a type body, a
/// standalone procedure or function.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// `PACKAGE`, `PACKAGE BODY`, `TYPE BODY`, …
    pub kind: String,
    pub name: String,
    /// Char index where the section starts.
    pub start: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    /// `PROCEDURE`, `FUNCTION` or `CURSOR`.
    pub kind: &'static str,
    /// The name as written (quotes removed).
    pub name: String,
    /// Char range of the name in the text, and its 1-based line.
    pub at: (usize, usize),
    pub line: usize,
    /// The index of its section in `Outline::sections`; None before any CREATE (a bare body pasted in an editor).
    pub section: Option<usize>,
    /// 0 for a member of the package (or the unit itself), 1 and more for procedures declared inside it.
    pub depth: usize,
    /// It has a body here (IS / AS …; a cursor's query), not only a declaration ending with `;`.
    pub body: bool,
    /// Char index after its last token: its END (or the `;` of a declaration); the text's end if it is not closed.
    pub end: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub sections: Vec<Section>,
    pub members: Vec<Member>,
}

/// A word or a symbol, with its char position. Comments and strings are dropped; quoted names keep their text.
#[derive(Debug)]
pub(crate) struct Tok { pub text: String, pub upper: String, pub start: usize, pub end: usize, pub quoted: bool }

pub(crate) fn tokens(src: &[char]) -> Vec<Tok> {
    let mut v = vec![];
    let n = src.len();
    let mut i = 0;
    while i < n {
        let c = src[i];
        if c.is_whitespace() { i += 1; continue; }
        if c == '-' && src.get(i + 1) == Some(&'-') {
            while i < n && src[i] != '\n' { i += 1; }
            continue;
        }
        if c == '/' && src.get(i + 1) == Some(&'*') {
            i += 2;
            while i < n && !(src[i] == '*' && src.get(i + 1) == Some(&'/')) { i += 1; }
            i += 2;
            continue;
        }
        // q'[…]' strings, with any delimiter
        if (c == 'q' || c == 'Q') && src.get(i + 1) == Some(&'\'') && i + 2 < n {
            let close = match src[i + 2] { '[' => ']', '{' => '}', '(' => ')', '<' => '>', d => d };
            i += 3;
            while i < n && !(src[i] == close && src.get(i + 1) == Some(&'\'')) { i += 1; }
            i += 2;
            continue;
        }
        if c == '\'' {
            i += 1;
            while i < n {
                if src[i] == '\'' {
                    if src.get(i + 1) == Some(&'\'') { i += 2; continue; }
                    break;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            let start = i;
            i += 1;
            while i < n && src[i] != '"' { i += 1; }
            let text: String = src[start + 1..i.min(n)].iter().collect();
            i += 1;
            v.push(Tok { upper: text.clone(), text, start: start + 1, end: (i - 1).min(n), quoted: true });
            continue;
        }
        if c.is_alphanumeric() || c == '_' || c == '$' || c == '#' {
            let start = i;
            while i < n && (src[i].is_alphanumeric() || "_$#".contains(src[i])) { i += 1; }
            let text: String = src[start..i].iter().collect();
            v.push(Tok { upper: text.to_uppercase(), text, start, end: i, quoted: false });
            continue;
        }
        v.push(Tok { text: c.to_string(), upper: c.to_string(), start: i, end: i + 1, quoted: false });
        i += 1;
    }
    v
}

/// What an END closes.
enum Frame {
    /// A procedure or function with a body; `begun` once its BEGIN has been seen.
    Unit { begun: bool, member: usize },
    /// BEGIN … END of an inner block, CASE … END.
    Block,
}

pub fn outline(text: &str) -> Outline {
    let src: Vec<char> = text.chars().collect();
    let toks = tokens(&src);
    let mut line_starts = vec![0];
    line_starts.extend(src.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i + 1));
    let line_of = |c: usize| line_starts.partition_point(|&s| s <= c);
    let word = |k: usize| toks.get(k).filter(|t| !t.quoted).map_or("", |t| t.upper.as_str());

    let mut out = Outline::default();
    let mut stack: Vec<Frame> = vec![];
    let mut k = 0;
    while k < toks.len() {
        match word(k) {
            "CREATE" => {
                // CREATE [OR REPLACE] [EDITIONABLE | NONEDITIONABLE] PACKAGE [BODY] | TYPE [BODY] | PROCEDURE | FUNCTION …
                let mut j = k + 1;
                if word(j) == "OR" && word(j + 1) == "REPLACE" { j += 2; }
                if matches!(word(j), "EDITIONABLE" | "NONEDITIONABLE") { j += 1; }
                match word(j) {
                    kind @ ("PACKAGE" | "TYPE") => {
                        let (kind, mut n) = if word(j + 1) == "BODY" { (format!("{kind} BODY"), j + 2) } else { (kind.to_string(), j + 1) };
                        // OWNER.NAME
                        if toks.get(n + 1).is_some_and(|t| t.text == ".") { n += 2; }
                        if let Some(t) = toks.get(n) {
                            out.sections.push(Section { kind, name: t.text.clone(), start: toks[k].start });
                            stack.clear();
                        }
                        k = n + 1;
                        continue;
                    }
                    kind @ ("PROCEDURE" | "FUNCTION") => {
                        let mut n = j + 1;
                        if toks.get(n + 1).is_some_and(|t| t.text == ".") { n += 2; }
                        if let Some(t) = toks.get(n) {
                            out.sections.push(Section { kind: kind.to_string(), name: t.text.clone(), start: toks[k].start });
                            stack.clear();
                        }
                        k = j; // the unit itself is read as a member below
                        continue;
                    }
                    _ => {}
                }
            }
            kw @ ("PROCEDURE" | "FUNCTION") => {
                let Some(name) = toks.get(k + 1).filter(|t| t.quoted || t.text.chars().next().is_some_and(|c| c.is_alphabetic())) else {
                    k += 1;
                    continue;
                };
                // OWNER.NAME of a standalone unit: the name is the last part
                let (name, mut j) = match (toks.get(k + 2), toks.get(k + 3)) {
                    (Some(dot), Some(n)) if dot.text == "." => (n, k + 4),
                    _ => (name, k + 2),
                };
                // its header ends with `;` (a declaration) or IS / AS (a body, unless the body is external)
                let mut parens = 0i32;
                let mut body = false;
                while j < toks.len() {
                    let t = &toks[j];
                    if t.text == "(" { parens += 1; } else if t.text == ")" { parens -= 1; }
                    if parens == 0 && !t.quoted {
                        if t.text == ";" { break; }
                        if t.upper == "IS" || t.upper == "AS" {
                            body = !matches!(word(j + 1), "LANGUAGE" | "EXTERNAL");
                            break;
                        }
                    }
                    j += 1;
                }
                let depth = stack.iter().filter(|f| matches!(f, Frame::Unit { .. })).count();
                let kind = if kw == "PROCEDURE" { "PROCEDURE" } else { "FUNCTION" };
                out.members.push(Member { kind, name: name.text.clone(), at: (name.start, name.end), line: line_of(name.start),
                    section: out.sections.len().checked_sub(1), depth, body, end: toks.get(j).map_or(src.len(), |t| t.end) });
                if body {
                    out.members.last_mut().unwrap().end = src.len();
                    stack.push(Frame::Unit { begun: false, member: out.members.len() - 1 });
                }
                k = j + 1;
                continue;
            }
            // CURSOR name [(params)] [RETURN type] [IS query] ; (not the REF CURSOR of a type)
            "CURSOR" if k == 0 || word(k - 1) != "REF" => {
                let Some(name) = toks.get(k + 1).filter(|t| t.quoted || t.text.chars().next().is_some_and(|c| c.is_alphabetic())) else {
                    k += 1;
                    continue;
                };
                // through its `;`, over the query (its CASE … END are no blocks)
                let (mut j, mut parens, mut body) = (k + 2, 0i32, false);
                while j < toks.len() {
                    let t = &toks[j];
                    if t.text == "(" { parens += 1; } else if t.text == ")" { parens -= 1; }
                    if parens == 0 && !t.quoted {
                        if t.text == ";" { break; }
                        if t.upper == "IS" { body = true; }
                    }
                    j += 1;
                }
                let depth = stack.iter().filter(|f| matches!(f, Frame::Unit { .. })).count();
                out.members.push(Member { kind: "CURSOR", name: name.text.clone(), at: (name.start, name.end), line: line_of(name.start),
                    section: out.sections.len().checked_sub(1), depth, body, end: toks.get(j).map_or(src.len(), |t| t.end) });
                k = j + 1;
                continue;
            }
            "BEGIN" => match stack.last_mut() {
                Some(Frame::Unit { begun, .. }) if !*begun => *begun = true,
                _ => stack.push(Frame::Block),
            },
            "CASE" => stack.push(Frame::Block),
            "END" => {
                // END IF / END LOOP close nothing that was counted; END CASE, END name and END; do
                if !matches!(word(k + 1), "IF" | "LOOP") {
                    if let Some(Frame::Unit { member, .. }) = stack.pop() {
                        // through `END name;`
                        let mut e = k + 1;
                        while e < toks.len() && toks[e].text != ";" && e < k + 3 { e += 1; }
                        out.members[member].end = toks.get(e).map_or(src.len(), |t| t.end);
                    }
                }
            }
            _ => {}
        }
        k += 1;
    }
    out
}

/// Words after a name that show it is used in a statement, not declared (`a, x FROM`, `(x IS NULL`, …).
const NOT_A_TYPE: &[&str] = &["FROM", "INTO", "AS", "AND", "OR", "THEN", "ELSE", "ELSIF", "END", "LOOP", "WHERE", "BY", "ASC",
    "DESC", "NULLS", "IS", "NOT", "LIKE", "BETWEEN", "OVER", "ON", "USING", "JOIN", "LEFT", "RIGHT", "INNER", "FULL", "CROSS",
    "UNION", "MINUS", "INTERSECT", "WHEN", "GROUP", "ORDER", "HAVING", "SET", "VALUES", "RETURNING", "BULK", "MEMBER", "MULTISET"];

/// Where the name used at char `pos` is declared in the text itself: a cursor, variable, constant, exception,
/// parameter, loop record, type or local procedure / function. Returns the declared name's char range.
///
/// The declaration in scope is chosen: one in the procedure (or the procedures around it) the name is used in, the
/// nearest one before the use; then one of the package (body, then specification); names declared inside other
/// procedures are not seen. `name` is compared without regard to case.
pub fn local_declaration(text: &str, pos: usize, name: &str) -> Option<(usize, usize)> {
    let src: Vec<char> = text.chars().collect();
    let toks = tokens(&src);
    let name = name.trim_matches('"');
    let word = |k: usize| toks.get(k).filter(|t| !t.quoted).map_or("", |t| t.upper.as_str());
    let is_word = |k: usize| toks.get(k).is_some_and(|t| t.quoted || t.text.chars().next().is_some_and(|c| c.is_alphabetic()));
    let mut found = vec![];
    for (k, t) in toks.iter().enumerate() {
        if !t.text.eq_ignore_ascii_case(name) || (t.start <= pos && pos <= t.end) { continue; }
        let prev = if k == 0 { "" } else { word(k - 1) };
        let next = word(k + 1);
        let decl = match prev {
            "CURSOR" | "TYPE" | "SUBTYPE" | "PROCEDURE" | "FUNCTION" => true,
            "FOR" => next == "IN",
            ";" | "(" | "," | "IS" | "AS" | "DECLARE" => {
                is_word(k + 1) && !NOT_A_TYPE.contains(&next)
                    // a parameter `p IN type`, not a condition `x IN (…)` / `x IN (SELECT …)`
                    && (next != "IN" || (is_word(k + 2) && word(k + 2) != "SELECT"))
            }
            _ => false,
        };
        if decl { found.push((t.start, t.end)); }
    }
    if found.is_empty() { return None; }
    let o = outline(text);
    let around = |m: &Member, c: usize| m.at.0 <= c && c <= m.end;
    // not inside a procedure the use is not in (its own name, before its range, stays visible)
    found.retain(|&(c, _)| !o.members.iter().any(|m| m.at.0 < c && c <= m.end && !around(m, pos)));
    // the procedures around the use, innermost first: the nearest declaration before the use
    let mut chain: Vec<&Member> = o.members.iter().filter(|m| around(m, pos)).collect();
    chain.sort_by_key(|m| std::cmp::Reverse(m.depth));
    for m in chain {
        if let Some(&d) = found.iter().rfind(|&&(c, _)| around(m, c) && c <= pos) { return Some(d); }
    }
    // the package's own declarations: in this part, then in the specification of a body
    let section_of = |c: usize| o.sections.iter().rposition(|s| s.start <= c);
    let here = section_of(pos);
    if let Some(&d) = found.iter().find(|&&(c, _)| section_of(c) == here) { return Some(d); }
    let spec = here.and_then(|h| {
        let s = &o.sections[h];
        let kind = s.kind.strip_suffix(" BODY")?;
        o.sections.iter().position(|x| x.kind == kind && x.name.eq_ignore_ascii_case(&s.name))
    });
    if let Some(&d) = found.iter().find(|&&(c, _)| spec.is_some() && section_of(c) == spec) { return Some(d); }
    found.first().copied()
}

impl Outline {
    /// The member whose text holds char `pos` (from its name to its END), the innermost one when procedures are
    /// nested.
    pub fn at(&self, pos: usize) -> Option<usize> {
        self.members.iter().enumerate().filter(|(_, m)| m.at.0 <= pos && pos <= m.end).max_by_key(|(_, m)| m.depth).map(|(k, _)| k)
    }

    /// The same member in the other part of a package (its declaration in the specification, or its body): the one
    /// with the same name and the same place among that name's overloads.
    pub fn counterpart(&self, i: usize) -> Option<usize> {
        let m = self.members.get(i)?;
        if m.depth > 0 { return None; }
        let sec = self.sections.get(m.section?)?;
        let other_kind = match sec.kind.as_str() {
            "PACKAGE" => "PACKAGE BODY", "PACKAGE BODY" => "PACKAGE", "TYPE" => "TYPE BODY", "TYPE BODY" => "TYPE",
            _ => return None,
        };
        let same = |a: &Member| a.depth == 0 && a.kind == m.kind && a.name.eq_ignore_ascii_case(&m.name);
        let nth = self.members[..i].iter().filter(|a| a.section == m.section && same(a)).count();
        let other = self.sections.iter().position(|s| s.kind == other_kind && s.name.eq_ignore_ascii_case(&sec.name))?;
        self.members.iter().enumerate().filter(|(_, a)| a.section == Some(other) && same(a)).nth(nth).map(|(k, _)| k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors() {
        let src = "CREATE OR REPLACE PACKAGE pk IS
  CURSOR c_emp RETURN emp%ROWTYPE;
  TYPE rc IS REF CURSOR;
END pk;
/
CREATE OR REPLACE PACKAGE BODY pk IS
  CURSOR c_emp RETURN emp%ROWTYPE IS SELECT * FROM emp WHERE CASE WHEN sal > 0 THEN 1 END = 1;
  PROCEDURE run IS
    CURSOR c_dept(p NUMBER) IS SELECT * FROM dept WHERE deptno = p;
  BEGIN
    FOR r IN c_dept(10) LOOP NULL; END LOOP;
  END run;
END pk;";
        let o = outline(src);
        let list: Vec<(&str, &str, usize, bool)> = o.members.iter().map(|m| (m.kind, m.name.as_str(), m.depth, m.body)).collect();
        assert_eq!(list, vec![("CURSOR", "c_emp", 0, false), ("CURSOR", "c_emp", 0, true), ("PROCEDURE", "run", 0, true),
            ("CURSOR", "c_dept", 1, true)]);
        // the CASE … END in the cursor's query closes nothing: run still ends at its own END
        let run = &o.members[2];
        assert!(src[..src.char_indices().nth(run.end).map_or(src.len(), |(b, _)| b)].ends_with("END run;"));
        // a package cursor's specification and body are each other's counterparts
        assert_eq!((o.counterpart(0), o.counterpart(1)), (Some(1), Some(0)));
    }

    const PKG: &str = "CREATE OR REPLACE EDITIONABLE PACKAGE \"HR\".\"EMP_API\" AS
  -- procedure in_a_comment;
  FUNCTION salary(p_id NUMBER) RETURN NUMBER;
  PROCEDURE raise(p_id NUMBER, p_pct NUMBER DEFAULT 10);
  PROCEDURE raise(p_name VARCHAR2);
END emp_api;
/
CREATE OR REPLACE PACKAGE BODY hr.emp_api AS
  g_note VARCHAR2(100) := 'procedure not_me is';
  FUNCTION salary(p_id NUMBER) RETURN NUMBER IS
    v NUMBER;
  BEGIN
    SELECT CASE WHEN 1 = 1 THEN 1 END INTO v FROM dual;
    IF v > 0 THEN v := 1; END IF;
    RETURN v;
  END salary;
  PROCEDURE raise(p_id NUMBER, p_pct NUMBER DEFAULT 10) IS
    PROCEDURE log_it(p VARCHAR2) IS BEGIN NULL; END;
    FUNCTION ext RETURN NUMBER AS LANGUAGE C NAME \"x\";
  BEGIN
    FOR r IN (SELECT 1 FROM dual) LOOP log_it(q'[procedure fake is]'); END LOOP;
    BEGIN NULL; EXCEPTION WHEN OTHERS THEN NULL; END;
  END raise;
  PROCEDURE raise(p_name VARCHAR2) IS
  BEGIN
    raise(1);
  END;
BEGIN
  NULL;
END emp_api;
/";

    #[test]
    fn package_members() {
        let o = outline(PKG);
        assert_eq!(o.sections.iter().map(|s| (s.kind.as_str(), s.name.as_str())).collect::<Vec<_>>(),
            [("PACKAGE", "EMP_API"), ("PACKAGE BODY", "emp_api")]);
        let names: Vec<_> = o.members.iter().map(|m| (m.name.as_str(), m.section, m.depth, m.body)).collect();
        assert_eq!(names, [
            ("salary", Some(0), 0, false), ("raise", Some(0), 0, false), ("raise", Some(0), 0, false),
            ("salary", Some(1), 0, true), ("raise", Some(1), 0, true), ("log_it", Some(1), 1, true), ("ext", Some(1), 1, false),
            ("raise", Some(1), 0, true),
        ]);
        let m = &o.members[0];
        assert_eq!((m.kind, m.line), ("FUNCTION", 3));
        assert_eq!(PKG.chars().skip(m.at.0).take(m.at.1 - m.at.0).collect::<String>(), "salary");
    }

    #[test]
    fn spec_and_body() {
        let o = outline(PKG);
        // the second overload goes to the second one
        assert_eq!(o.counterpart(2), Some(7));
        assert_eq!(o.counterpart(7), Some(2));
        assert_eq!(o.counterpart(0), Some(3));
        assert_eq!(o.counterpart(5), None); // nested
        // the member the cursor is in
        let pos = PKG.find("FOR r IN").unwrap();
        let pos = PKG[..pos].chars().count();
        assert_eq!(o.at(pos), Some(4)); // raise, not the procedures declared in it
        let pos = PKG[..PKG.find("BEGIN NULL; END;\n    FUNCTION").unwrap()].chars().count();
        assert_eq!(o.at(pos), Some(5)); // log_it
        let pos = PKG[..PKG.find("raise(1)").unwrap()].chars().count();
        assert_eq!(o.at(pos), Some(7));
        assert_eq!(o.at(0), None);
        let pos = PKG[..PKG.find("NULL;\nEND emp_api").unwrap()].chars().count();
        assert_eq!(o.at(pos), None); // the package's own initialization
        assert!(o.members[3].end < o.members[4].at.0);
    }

    #[test]
    fn local_declarations() {
        let src = "CREATE OR REPLACE PACKAGE p AS
  g_rate NUMBER := 1;
  PROCEDURE run(p_dept IN NUMBER);
END p;
/
CREATE OR REPLACE PACKAGE BODY p AS
  CURSOR c_emp(p_dept NUMBER) IS SELECT empno, ename FROM emp WHERE deptno = p_dept;
  g_count PLS_INTEGER;
  e_none EXCEPTION;
  PROCEDURE helper IS
    v_tmp NUMBER;
  BEGIN
    v_tmp := g_rate;
  END;
  PROCEDURE run(p_dept IN NUMBER) IS
    v_tmp emp.sal%TYPE;
    r c_emp%ROWTYPE;
  BEGIN
    OPEN c_emp(p_dept);
    FETCH c_emp INTO r;
    FOR x IN (SELECT a, v_tmp FROM t WHERE (v_tmp IN (1, 2))) LOOP
      v_tmp := x.a + r.empno;
    END LOOP;
    helper;
    RAISE e_none;
  END;
END p;
/";
        let at = |needle: &str, nth: usize| {
            let b = src.match_indices(needle).nth(nth).unwrap().0;
            src[..b].chars().count()
        };
        let decl = |needle: &str, nth: usize, name: &str| local_declaration(src, at(needle, nth), name).map(|(a, _)| a);
        // the cursor used in OPEN / FETCH: its CURSOR declaration
        assert_eq!(decl("OPEN c_emp", 0, "c_emp").map(|a| a + 0), Some(at("c_emp(p_dept NUMBER)", 0)));
        assert_eq!(decl("c_emp INTO r", 0, "c_emp"), Some(at("c_emp(p_dept NUMBER)", 0)));
        // run's own v_tmp, not helper's; not the SELECT list or the IN condition
        assert_eq!(decl("v_tmp := x.a", 0, "v_tmp"), Some(at("v_tmp emp.sal", 0)));
        // helper's v_tmp in helper
        assert_eq!(decl("v_tmp := g_rate", 0, "v_tmp"), Some(at("v_tmp NUMBER", 0)));
        // run's parameter, not the cursor's
        assert_eq!(decl("OPEN c_emp(p_dept)", 0, "p_dept").map(|a| a + 0), Some(at("p_dept IN NUMBER) IS", 0)));
        // record, loop record, exception, local procedure
        assert_eq!(decl("r.empno", 0, "r"), Some(at("r c_emp%ROWTYPE", 0)));
        assert_eq!(decl("x.a", 0, "x"), Some(at("x IN (SELECT", 0)));
        assert_eq!(decl("RAISE e_none", 0, "e_none"), Some(at("e_none EXCEPTION", 0)));
        assert_eq!(decl("helper;", 0, "helper"), Some(at("helper IS", 0)));
        // a global of the specification, used in the body
        assert_eq!(decl("g_rate;", 0, "g_rate"), Some(at("g_rate NUMBER", 0)));
        // nothing local: a table
        assert_eq!(decl("FROM emp", 0, "emp"), None);
    }

    #[test]
    fn standalone_and_bare() {
        let o = outline("create or replace function hr.f(a number) return number is\nbegin\n  return a;\nend;");
        assert_eq!(o.sections[0].kind, "FUNCTION");
        assert_eq!((o.members[0].name.as_str(), o.members[0].section, o.members[0].body), ("f", Some(0), true));
        // a body without CREATE, as typed in an editor
        let o = outline("procedure a is begin null; end;\nprocedure b is begin null; end;");
        assert_eq!(o.members.iter().map(|m| (m.name.as_str(), m.depth)).collect::<Vec<_>>(), [("a", 0), ("b", 0)]);
        assert!(outline("select * from procedures").members.is_empty());
    }
}
