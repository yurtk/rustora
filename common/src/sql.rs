//! Small SQL / PL-SQL lexer shared by the editor (completion, formatting) and the database layer
//! (deciding whether a query result can be edited).

#[derive(Clone, Copy, PartialEq)]
pub enum K { Ident, Quoted, Str, Comment, Num, Punct }

/// A token: kind, byte span, and whether a string / comment / quoted name is left unterminated.
pub struct Tok { pub k: K, pub s: usize, pub e: usize, pub open: bool }

/// Identifier byte: ASCII letters/digits, `_ $ #`, and every non-ASCII byte (so UTF-8 letters stay whole).
pub fn ident_byte(c: u8) -> bool { c.is_ascii_alphanumeric() || b"_$#".contains(&c) || c >= 0x80 }

pub fn lex(text: &str) -> Vec<Tok> {
    let b = text.as_bytes();
    let (mut v, mut i) = (vec![], 0);
    while i < b.len() {
        let (s, c) = (i, b[i]);
        let mut open = false;
        let k = if c.is_ascii_whitespace() {
            i += 1;
            continue;
        } else if c == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' { i += 1; }
            open = true; // the cursor at the end of a line comment is still inside it
            K::Comment
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) { i += 1; }
            open = i >= b.len();
            i = (i + 2).min(b.len());
            K::Comment
        } else if c == b'\'' || c == b'"' {
            i += 1;
            open = true;
            while i < b.len() {
                if b[i] == c {
                    if c == b'\'' && b.get(i + 1) == Some(&b'\'') { i += 2; continue; }
                    i += 1;
                    open = false;
                    break;
                }
                i += 1;
            }
            if c == b'"' { K::Quoted } else { K::Str }
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') { i += 1; }
            K::Num
        } else if ident_byte(c) {
            while i < b.len() && ident_byte(b[i]) { i += 1; }
            K::Ident
        } else {
            i += 1;
            K::Punct
        };
        v.push(Tok { k, s, e: i, open });
    }
    v
}

/// Oracle name normalization: unquoted names are upper-cased, quoted ones are taken literally.
pub fn norm(text: &str, t: &Tok) -> String {
    let w = &text[t.s..t.e];
    if t.k == K::Quoted { w.trim_matches('"').to_string() } else { w.to_uppercase() }
}


/// A query restricted by a WHERE condition on its result (its columns, under the names it shows).
/// The line breaks keep a line comment at the end of the query from swallowing the rest.
pub fn with_filter(sql: &str, filter: &str) -> String { shaped(sql, filter, "") }

/// A query wrapped to filter its rows with a WHERE condition and / or sort them (`order`: an ORDER BY list, such as
/// `3 DESC`); either can be empty.
pub fn shaped(sql: &str, filter: &str, order: &str) -> String {
    let query = sql.trim().trim_end_matches(';').trim_end();
    let mut s = format!("SELECT * FROM (\n{query}\n)");
    let filter = filter.trim().trim_end_matches(';').trim_end();
    if !filter.is_empty() { s += &format!(" WHERE {filter}"); }
    if !order.trim().is_empty() { s += &format!(" ORDER BY {}", order.trim()); }
    s
}

/// A result column's name for a condition in the wrapping query: always quoted, as the inner query named it.
pub fn quote_column(name: &str) -> String { format!("\"{}\"", name.replace('"', "\"\"")) }

/// A value as a string literal. Compared with a number or date column, Oracle converts it the way the value was
/// shown (the session's NLS settings).
pub fn literal(v: &str) -> String { format!("'{}'", v.replace('\'', "''")) }

/// One select-list item of a single-table query.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// `*` or `alias.*`: all table columns, named as in the table.
    Star,
    /// A plain column reference (maybe qualified and aliased): the normalized table column.
    Col(String),
    /// The ROWID pseudo-column.
    Rowid,
    /// Anything else: not editable.
    Expr,
}

/// A `SELECT ... FROM <one table> [alias] [WHERE ...] [ORDER BY ...] [FOR UPDATE ...] [FETCH ...]` query.
#[derive(Debug, PartialEq)]
pub struct SingleTable {
    /// The table as written in the query, used verbatim in UPDATE statements.
    pub table_sql: String,
    /// Normalized owner (when given) and table name, for dictionary lookups.
    pub owner: Option<String>,
    pub table: String,
    pub items: Vec<Item>,
}

/// Recognizes a query whose rows map 1:1 to rows of a single table, so they can be edited. Joins, set operators,
/// DISTINCT, GROUP BY, CONNECT BY, inline views and db links are rejected.
pub fn single_table(sql: &str) -> Option<SingleTable> {
    let all = lex(sql);
    let mut t: Vec<&Tok> = all.iter().filter(|t| t.k != K::Comment).collect();
    while t.last().is_some_and(|x| x.k == K::Punct && matches!(&sql[x.s..x.e], ";" | "/")) { t.pop(); }
    let w = |x: &Tok| &sql[x.s..x.e];
    let up = |x: &Tok| if x.k == K::Ident { w(x).to_uppercase() } else { String::new() };
    let is_p = |x: &Tok, c: &str| x.k == K::Punct && w(x) == c;
    let name = |x: &Tok| matches!(x.k, K::Ident | K::Quoted);

    if up(t.first()?) != "SELECT" { return None; }
    let mut i = 1;
    match up(t.get(i)?).as_str() {
        "DISTINCT" | "UNIQUE" => return None,
        "ALL" => i += 1,
        _ => {}
    }
    // select list: items split by top-level commas, up to the top-level FROM
    let (mut items, mut cur, mut depth) = (vec![], vec![], 0i32);
    loop {
        let x = *t.get(i)?;
        i += 1;
        if is_p(x, "(") { depth += 1; }
        if is_p(x, ")") { depth -= 1; }
        if depth == 0 && (is_p(x, ",") || up(x) == "FROM") {
            items.push(std::mem::take(&mut cur));
            if up(x) == "FROM" { break; }
        } else {
            cur.push(x);
        }
    }
    let items: Vec<Item> = items.iter().map(|parts| {
        // `*` / `a.*`
        if matches!(parts.as_slice(), [s] if is_p(s, "*")) || matches!(parts.as_slice(), [a, d, s] if name(a) && is_p(d, ".") && is_p(s, "*")) {
            return Item::Star;
        }
        // dotted name, then optional [AS] alias
        let mut j = 0;
        if !parts.first().is_some_and(|x| name(x)) { return Item::Expr; }
        while parts.get(j + 1).is_some_and(|d| is_p(d, ".")) && parts.get(j + 2).is_some_and(|x| name(x)) { j += 2; }
        let col = parts[j];
        let rest = &parts[j + 1..];
        let alias_ok = match rest {
            [] => true,
            [a] => name(a),
            [k, a] => up(k) == "AS" && name(a),
            _ => false,
        };
        if !alias_ok { Item::Expr } else if col.k == K::Ident && up(col) == "ROWID" { Item::Rowid } else { Item::Col(norm(sql, col)) }
    }).collect();

    // FROM <name>[.<name>] [alias]
    let first = *t.get(i)?;
    if !name(first) { return None; }
    let mut parts = vec![norm(sql, first)];
    let (start, mut end) = (first.s, first.e);
    i += 1;
    if t.get(i).is_some_and(|d| is_p(d, ".")) && t.get(i + 1).is_some_and(|x| name(x)) {
        parts.push(norm(sql, t[i + 1]));
        end = t[i + 1].e;
        i += 2;
    }
    const AFTER: &[&str] = &["WHERE", "ORDER", "FOR", "FETCH", "OFFSET"];
    if let Some(a) = t.get(i) {
        if name(a) && !AFTER.contains(&up(a).as_str()) && up(a) != "AS" { i += 1; }
    }
    if let Some(x) = t.get(i) {
        if !AFTER.contains(&up(x).as_str()) { return None; }
    }
    // nothing at the top level of the rest may combine or aggregate rows
    let mut depth = 0i32;
    for x in &t[i..] {
        if is_p(x, "(") { depth += 1; }
        if is_p(x, ")") { depth -= 1; }
        if depth == 0 && matches!(up(x).as_str(), "UNION" | "INTERSECT" | "MINUS" | "EXCEPT" | "GROUP" | "HAVING" | "CONNECT" | "START" | "MODEL") {
            return None;
        }
    }
    let table = parts.pop()?;
    Some(SingleTable { table_sql: sql[start..end].to_string(), owner: parts.pop(), table, items })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_queries() {
        assert_eq!(with_filter(" select a from t order by 1; ", " a > 1; "), "SELECT * FROM (\nselect a from t order by 1\n) WHERE a > 1");
        assert_eq!(with_filter("select a from t -- note", "a = 1"), "SELECT * FROM (\nselect a from t -- note\n) WHERE a = 1");
        assert_eq!(shaped("select a, b from t;", "", "2 DESC"), "SELECT * FROM (\nselect a, b from t\n) ORDER BY 2 DESC");
        assert_eq!(shaped("select a from t", "a > 1", "1"), "SELECT * FROM (\nselect a from t\n) WHERE a > 1 ORDER BY 1");
        assert_eq!(quote_column("COUNT(\"X\")"), "\"COUNT(\"\"X\"\")\"");
        assert_eq!(literal("O'Neil"), "'O''Neil'");
    }

    #[test]
    fn single_table_queries() {
        let q = single_table("select e.rowid, e.ename, sal * 2 x, e.\"Mixed\" as m, t.* from hr.emp e where x = 1 order by 2;").unwrap();
        assert_eq!((q.table_sql.as_str(), q.owner.as_deref(), q.table.as_str()), ("hr.emp", Some("HR"), "EMP"));
        assert_eq!(q.items, vec![Item::Rowid, Item::Col("ENAME".into()), Item::Expr, Item::Col("Mixed".into()), Item::Star]);
        assert_eq!(single_table("SELECT * FROM dept").unwrap().items, vec![Item::Star]);
        // the query of a table's Data section: an aliased ROWID, still recognized as the ROWID
        let d = single_table("select t.rowid as rustora_rowid, t.* from \"Mixed\" t").unwrap();
        assert_eq!((d.table_sql.as_str(), d.table.as_str()), ("\"Mixed\"", "Mixed"));
        assert_eq!(d.items, vec![Item::Rowid, Item::Star]);
        assert_eq!(single_table("select a from t where b in (select c from u union select d from v)").unwrap().table, "T");
    }

    #[test]
    fn not_single_table() {
        for q in [
            "select * from a, b", "select * from a join b on 1=1", "select distinct a from t",
            "select a, count(*) from t group by a", "select a from t union select b from u",
            "select * from (select * from t)", "select * from t@lnk", "with x as (select 1 from dual) select * from x",
            "update t set a = 1",
        ] {
            assert!(single_table(q).is_none(), "{q}");
        }
    }
}
