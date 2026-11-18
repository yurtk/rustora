//! Column-name completion: finds the tables of the statement under the cursor (FROM / JOIN / UPDATE / INSERT INTO /
//! MERGE INTO / USING) together with their aliases, and works out what is being typed at the cursor.
//! Positions are byte offsets into the text.

use common::sql::{ident_byte, lex, norm, Tok, K};

/// Words that end a table reference, so they are never taken as a table name or an alias.
const STOP: &[&str] = &[
    "WHERE", "GROUP", "ORDER", "HAVING", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "CROSS", "NATURAL", "ON",
    "USING", "UNION", "INTERSECT", "MINUS", "EXCEPT", "CONNECT", "START", "SET", "VALUES", "PARTITION", "SAMPLE", "WITH",
    "FETCH", "OFFSET", "FOR", "MODEL", "PIVOT", "UNPIVOT", "WINDOW", "AS", "LATERAL", "APPLY", "RETURN", "RETURNING",
    "LOG", "SELECT", "WHEN", "OF", "NOWAIT", "SKIP", "WAIT", "TABLE", "ONLY", "INTO", "BULK", "LIMIT",
];

/// Keywords after which the cursor is in a table-name position (no bare column suggestions there).
const TABLE_POS: &[&str] = &["FROM", "JOIN", "INTO", "UPDATE", "USING", "TABLE"];

/// A table referenced by a statement: normalized name (`T` or `OWNER.T`) and normalized alias.
pub struct TableRef { pub table: String, pub alias: Option<String> }

/// Code tokens (no comments) of the statement containing `pos`. Statements end at `;` or a `/` alone on its line.
fn statement<'a>(text: &str, toks: &'a [Tok], pos: usize) -> Vec<&'a Tok> {
    let line_alone = |t: &Tok| {
        let a = text[..t.s].rfind('\n').map_or(0, |n| n + 1);
        let z = text[t.e..].find('\n').map_or(text.len(), |n| t.e + n);
        text[a..t.s].trim().is_empty() && text[t.e..z].trim().is_empty()
    };
    let mut cur = vec![];
    for t in toks.iter().filter(|t| t.k != K::Comment) {
        let w = &text[t.s..t.e];
        if t.k == K::Punct && (w == ";" || (w == "/" && line_alone(t))) {
            if t.s >= pos { break; }
            cur.clear();
        } else {
            cur.push(t);
        }
    }
    cur
}

/// Tables (with aliases) referenced anywhere in the statement containing `pos`, subqueries included.
pub fn tables(text: &str, pos: usize) -> Vec<TableRef> {
    let toks = lex(text);
    let st = statement(text, &toks, pos);
    let up = |i: usize| st.get(i).filter(|t| t.k == K::Ident).map(|t| text[t.s..t.e].to_uppercase());
    let is_p = |i: usize, c: &str| st.get(i).is_some_and(|t| t.k == K::Punct && &text[t.s..t.e] == c);
    let name_at = |i: usize| st.get(i).is_some_and(|t| t.k == K::Quoted
        || (t.k == K::Ident && !STOP.contains(&text[t.s..t.e].to_uppercase().as_str())));
    let mut refs = vec![];
    for i in 0..st.len() {
        let Some(kw) = up(i) else { continue };
        let list = match kw.as_str() {
            "FROM" => true,
            "JOIN" | "UPDATE" | "USING" => false,
            "INTO" if i > 0 && matches!(up(i - 1).as_deref(), Some("INSERT" | "MERGE")) => false,
            _ => continue,
        };
        let mut j = i + 1;
        loop {
            let mut table = None;
            if is_p(j, "(") {
                // inline view: skip it, its columns are not known
                let mut depth = 0;
                while j < st.len() {
                    if is_p(j, "(") { depth += 1; }
                    if is_p(j, ")") { depth -= 1; if depth == 0 { j += 1; break; } }
                    j += 1;
                }
            } else if name_at(j) {
                let mut n = norm(text, st[j]);
                j += 1;
                while is_p(j, ".") && name_at(j + 1) { n = format!("{n}.{}", norm(text, st[j + 1])); j += 2; }
                if is_p(j, "@") { // db link: columns are not looked up remotely
                    j += 1;
                    while name_at(j) || is_p(j, ".") { j += 1; }
                } else {
                    table = Some(n);
                }
            } else {
                break;
            }
            if up(j).as_deref() == Some("AS") { j += 1; }
            let alias = name_at(j).then(|| { j += 1; norm(text, st[j - 1]) });
            if let Some(table) = table { refs.push(TableRef { table, alias }); }
            if !(list && is_p(j, ",")) { break; }
            j += 1;
        }
    }
    refs
}

/// What is being typed at the cursor.
pub struct Ctx {
    /// Byte offset where the word being typed starts (it ends at the cursor).
    pub start: usize,
    pub prefix: String,
    /// Normalized qualifier when typing `qual.<prefix>`.
    pub qual: Option<String>,
    /// The user writes this identifier in lower case, so suggestions are inserted in lower case too.
    pub lower: bool,
    /// The cursor is not in a table-name position (after FROM, JOIN, ...).
    pub column_pos: bool,
    /// The word is a table name: right after FROM, JOIN, INTO, UPDATE, USING, TABLE or a comma of a FROM list
    /// (not an alias after a table name, not qualified).
    pub table_name: bool,
}

/// Completion context at byte offset `pos`, or None inside a string, comment, quoted name or number.
pub fn context(text: &str, pos: usize) -> Option<Ctx> {
    let toks = lex(text);
    if toks.iter().any(|t| matches!(t.k, K::Str | K::Comment | K::Quoted) && t.s < pos && (pos < t.e || (t.open && pos == t.e))) {
        return None;
    }
    let b = text.as_bytes();
    let mut start = pos;
    while start > 0 && ident_byte(b[start - 1]) { start -= 1; }
    let prefix = &text[start..pos];
    if prefix.starts_with(|c: char| c.is_ascii_digit()) { return None; }
    let qtok = (start > 0 && b[start - 1] == b'.')
        .then(|| toks.iter().find(|t| t.e == start - 1 && matches!(t.k, K::Ident | K::Quoted)))
        .flatten();
    let raw = if prefix.is_empty() { qtok.map_or("", |t| &text[t.s..t.e]) } else { prefix };
    let lower = raw.chars().any(|c| c.is_lowercase()) && !raw.chars().any(|c| c.is_uppercase());
    let st = statement(text, &toks, pos);
    let last_kw = st.iter().rev()
        .filter(|t| t.e <= start && t.k == K::Ident)
        .map(|t| text[t.s..t.e].to_uppercase())
        .find(|w| TABLE_POS.contains(&w.as_str()) || [
            "SELECT", "WHERE", "ON", "BY", "HAVING", "SET", "AND", "OR", "NOT", "WHEN", "THEN", "ELSE", "VALUES",
            "RETURNING", "CASE", "IN", "DISTINCT",
        ].contains(&w.as_str()));
    let column_pos = !last_kw.is_some_and(|w| TABLE_POS.contains(&w.as_str()));
    let prev = st.iter().rev().find(|t| t.e <= start).map(|t| (t.k, text[t.s..t.e].to_uppercase()));
    let table_name = !column_pos && qtok.is_none() && match prev {
        Some((K::Ident, w)) => TABLE_POS.contains(&w.as_str()),
        Some((K::Punct, p)) => p == ",",
        _ => false,
    };
    Some(Ctx { start, prefix: prefix.to_string(), qual: qtok.map(|t| norm(text, t)), lower, column_pos, table_name })
}

/// The name at byte offset `pos`, as written, with its dotted parts (`EMP`, `hr.emp`, `pkg.proc`, `"Mixed".x`);
/// None outside names, e.g. in strings, comments, numbers or between words.
pub fn name_at(text: &str, pos: usize) -> Option<String> {
    let toks = lex(text);
    let is_name = |t: &Tok| matches!(t.k, K::Ident | K::Quoted);
    let dot = |t: &Tok| t.k == K::Punct && &text[t.s..t.e] == ".";
    let i = toks.iter().position(|t| is_name(t) && t.s <= pos && pos <= t.e)?;
    if toks[i].k == K::Ident && text[toks[i].s..toks[i].e].starts_with(|c: char| c.is_ascii_digit()) { return None; }
    // glued `name.name.name` around it
    let (mut a, mut b) = (i, i);
    while a >= 2 && dot(&toks[a - 1]) && is_name(&toks[a - 2]) && toks[a - 2].e == toks[a - 1].s && toks[a - 1].e == toks[a].s { a -= 2; }
    while b + 2 < toks.len() && dot(&toks[b + 1]) && is_name(&toks[b + 2]) && toks[b].e == toks[b + 1].s && toks[b + 1].e == toks[b + 2].s { b += 2; }
    Some(text[toks[a].s..toks[b].e].to_string())
}

/// The tables a qualifier refers to: the one with that alias, otherwise those with that name.
pub fn resolve<'a>(refs: &'a [TableRef], qual: &str) -> Vec<&'a TableRef> {
    let by_alias: Vec<_> = refs.iter().filter(|r| r.alias.as_deref() == Some(qual)).collect();
    if !by_alias.is_empty() { return by_alias; }
    refs.iter().filter(|r| r.table == qual || r.table.rsplit('.').next() == Some(qual)).collect()
}

/// How a column name is written into the editor.
pub fn insert_text(col: &str, lower: bool) -> String {
    let simple = col.starts_with(|c: char| c.is_ascii_uppercase())
        && col.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || b"_$#".contains(&c));
    if !simple { format!("\"{col}\"") } else if lower { col.to_lowercase() } else { col.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(sql: &str) -> Vec<(String, Option<String>)> {
        tables(sql, sql.find('|').unwrap_or(sql.len())).into_iter().map(|r| (r.table, r.alias)).collect()
    }
    fn s(x: &str) -> String { x.to_string() }

    #[test]
    fn from_list_joins_and_aliases() {
        assert_eq!(t("select | from emp e, hr.dept as d join \"Loc\" l on l.id = d.loc where 1=1"), vec![
            (s("EMP"), Some(s("E"))), (s("HR.DEPT"), Some(s("D"))), (s("Loc"), Some(s("L"))),
        ]);
        assert_eq!(t("select * from emp left outer join dept on 1=1 where x"), vec![(s("EMP"), None), (s("DEPT"), None)]);
        assert_eq!(t("select * from (select * from emp) v, dept@lnk d2, dual"), vec![(s("DUAL"), None), (s("EMP"), None)]);
        assert_eq!(t("update emp e set |"), vec![(s("EMP"), Some(s("E")))]);
        assert_eq!(t("select * from emp for update of sal"), vec![(s("EMP"), None)]);
    }

    #[test]
    fn only_the_statement_under_the_cursor() {
        assert_eq!(t("select * from a;\nselect | from b;\nselect * from c"), vec![(s("B"), None)]);
        assert_eq!(t("select * from a\n/\nselect | from b"), vec![(s("B"), None)]);
    }

    #[test]
    fn cursor_context() {
        let c = |sql: &str| context(&sql.replace('|', ""), sql.find('|').unwrap());
        let x = c("select e.na| from emp e").unwrap();
        assert_eq!((x.prefix.as_str(), x.qual.as_deref(), x.lower, x.column_pos), ("na", Some("E"), true, true));
        let x = c("select E.| from emp e").unwrap();
        assert_eq!((x.prefix.as_str(), x.qual.as_deref(), x.lower), ("", Some("E"), false));
        assert!(!c("select * from em|").unwrap().column_pos);
        assert!(!c("select * from emp, de|").unwrap().column_pos);
        assert!(c("select * from emp where sa|").unwrap().column_pos);
        assert!(c("select 'ab|c' from dual").is_none());
        assert!(c("select 1 from dual -- note|").is_none());
        assert!(c("select * from em|").unwrap().table_name);
        assert!(c("select * from emp, de|").unwrap().table_name);
        assert!(c("select * from emp e join de|").unwrap().table_name);
        assert!(c("insert into em|").unwrap().table_name);
        assert!(!c("select * from emp e|").unwrap().table_name); // an alias
        assert!(!c("select * from hr.em|").unwrap().table_name);
        assert!(!c("select em| from emp").unwrap().table_name);
    }

    #[test]
    fn names_under_the_pointer() {
        let at = |sql: &str| name_at(&sql.replace('|', ""), sql.find('|').unwrap());
        assert_eq!(at("select * from hr.e|mp e").as_deref(), Some("hr.emp"));
        assert_eq!(at("begin pk|g.proc(1); end;").as_deref(), Some("pkg.proc"));
        assert_eq!(at("begin pkg.pr|oc(1); end;").as_deref(), Some("pkg.proc"));
        assert_eq!(at("x := \"Mixed\".n|ame;").as_deref(), Some("\"Mixed\".name"));
        assert_eq!(at("select 'em|p' from dual"), None);
        assert_eq!(at("select 1|2 from dual"), None);
        assert_eq!(at("select a, | b from t"), None);
    }

    #[test]
    fn qualifier_resolution_and_insertion() {
        let r = tables("select * from emp e, dept", 0);
        assert_eq!(resolve(&r, "E")[0].table, "EMP");
        assert_eq!(resolve(&r, "DEPT")[0].table, "DEPT");
        assert!(resolve(&r, "X").is_empty());
        assert_eq!(insert_text("ENAME", true), "ename");
        assert_eq!(insert_text("Mixed", false), "\"Mixed\"");
    }
}
