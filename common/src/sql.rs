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


/// The parts of `CREATE [OR REPLACE] [[NO] FORCE] [EDITIONABLE | NONEDITIONABLE | EDITIONING] VIEW [schema.]name …`:
/// the schema as written (with its quotes), and the byte offset where the text after the view's name starts.
fn view_head(sql: &str) -> Option<(Option<&str>, usize)> {
    let toks: Vec<Tok> = lex(sql).into_iter().filter(|t| t.k != K::Comment).collect();
    let word = |t: &Tok| (t.k == K::Ident).then(|| sql[t.s..t.e].to_uppercase());
    if word(toks.first()?)? != "CREATE" { return None; }
    let mut i = 1;
    loop {
        match word(toks.get(i)?)?.as_str() {
            "VIEW" => break,
            "OR" | "REPLACE" | "NO" | "FORCE" | "NOFORCE" | "EDITIONABLE" | "NONEDITIONABLE" | "EDITIONING" => i += 1,
            _ => return None,
        }
    }
    let name = |t: &Tok| matches!(t.k, K::Ident | K::Quoted).then_some(());
    let first = toks.get(i + 1)?;
    name(first)?;
    match toks.get(i + 2) {
        Some(dot) if &sql[dot.s..dot.e] == "." => {
            let second = toks.get(i + 3)?;
            name(second)?;
            Some((Some(&sql[first.s..first.e]), second.e))
        }
        _ => Some((None, first.e)),
    }
}

/// The view `ddl` creates, to be created first under the name `tmp` (in the same schema) and without FORCE: Oracle
/// then refuses it if the query has an error, where CREATE OR REPLACE FORCE VIEW would replace a working view with
/// an invalid one. Returns that statement and the temporary view's name, to drop it afterwards; None when `ddl` is
/// not a CREATE VIEW statement.
pub fn view_check(ddl: &str, tmp: &str) -> Option<(String, String)> {
    let ddl = ddl.trim();
    let (schema, rest) = view_head(ddl)?;
    let name = match schema { Some(s) => format!("{s}.{}", quote_column(tmp)), None => quote_column(tmp) };
    Some((format!("CREATE NOFORCE VIEW {name}{}", &ddl[rest..]), name))
}

/// The view `ddl` creates: its schema, if one is written, and name, as in the dictionary.
pub fn view_name(ddl: &str) -> Option<(Option<String>, String)> {
    let ddl = ddl.trim();
    let (schema, end) = view_head(ddl)?;
    let toks = lex(&ddl[..end]);
    let last = toks.last()?;
    let dict = |t: &Tok| norm(ddl, t);
    let schema = schema.and_then(|_| toks.iter().rev().filter(|t| matches!(t.k, K::Ident | K::Quoted)).nth(1).map(dict));
    Some((schema, dict(last)))
}

/// A view's DDL with the COMMENT ON statements after it, as one script.
pub fn with_comments(ddl: &str, comments: &[String]) -> String {
    let ddl = ddl.trim_end();
    if comments.is_empty() { return ddl.to_string(); }
    // (a `;` at the end of a line comment would be a part of it)
    let end = match lex(ddl).last() {
        Some(t) if t.k == K::Comment && t.open => "\n;",
        Some(t) if &ddl[t.s..t.e] == ";" => "",
        _ => ";",
    };
    format!("{ddl}{end}\n\n{};", comments.join(";\n"))
}

/// A view's statement without its `;`, and the COMMENT ON statements that follow it, as `with_comments` joins them. A
/// text with no such statements at its end, or that does not create a view, is left as it is.
pub fn split_comments(text: &str) -> (&str, Vec<&str>) {
    if !creates_view(text) { return (text, vec![]); }
    let parts = split_script(text);
    let n = parts.iter().rev().take_while(|r| comment_target(&text[(*r).clone()]).is_some()).count();
    if n == 0 || n == parts.len() { return (text, vec![]); }
    let (view, comments) = parts.split_at(parts.len() - n);
    let bare = |s: &'_ str| s.strip_suffix(';').map_or(s.len(), |x| x.trim_end().len());
    let end = view[view.len() - 1].end;
    (&text[..bare(&text[..end])], comments.iter().map(|r| &text[r.start..r.start + bare(&text[r.clone()])]).collect())
}

/// What a `COMMENT ON TABLE | COLUMN … IS` statement comments on: TABLE or COLUMN, and the name's parts, as in the dictionary.
fn comment_target(sql: &str) -> Option<Vec<String>> {
    let toks: Vec<Tok> = lex(sql).into_iter().filter(|t| t.k != K::Comment).collect();
    let is = |i: usize, w: &str| toks.get(i).is_some_and(|t| t.k == K::Ident && sql[t.s..t.e].eq_ignore_ascii_case(w));
    if !(is(0, "COMMENT") && is(1, "ON") && (is(2, "TABLE") || is(2, "COLUMN"))) { return None; }
    let end = (3..toks.len()).find(|&i| is(i, "IS"))?;
    Some(toks[2..end].iter().filter(|t| t.k != K::Punct).map(|t| norm(sql, t)).collect())
}

/// The statements to run after a view's edited SQL (`sent`; it was `saved` before) for its comments. Those in `sent`
/// are all run, changed or not, so that they are there even if replacing the view has removed them. Before them, a
/// comment only `saved` has is removed, unless its column is gone from the view too (ORA-00904).
pub fn comment_statements(saved: &str, sent: &str) -> Vec<String> {
    let gone = gone_comments(saved, sent).into_iter().filter_map(|s| {
        let is = lex(s).into_iter().rfind(|t| t.k == K::Ident)?; // IS, before the text
        Some(format!("BEGIN\n  EXECUTE IMMEDIATE {};\nEXCEPTION WHEN OTHERS THEN\n  IF SQLCODE <> -904 THEN RAISE; END IF;\nEND;",
            literal(&format!("{} ''", &s[..is.e]))))
    });
    gone.chain(split_comments(sent).1.iter().map(|s| s.to_string())).collect()
}

/// The comments `saved` has for what has none in `sent`.
fn gone_comments<'a>(saved: &'a str, sent: &str) -> Vec<&'a str> {
    // (under another name the SQL makes another view: this one keeps its comments)
    let same = view_name(saved).is_some_and(|(_, n)| view_name(sent).is_some_and(|(_, m)| m == n));
    if !same { return vec![]; }
    let kept: Vec<_> = split_comments(sent).1.into_iter().map(comment_target).collect();
    split_comments(saved).1.into_iter().filter(|s| !kept.contains(&comment_target(s))).collect()
}

/// What is known of a view that has been replaced with `sent` (it was `saved` before), when not all the statements for
/// its comments have worked: it may have those of either text, so that the next `comment_statements` removes them all.
pub fn with_either_comments(saved: &str, sent: &str) -> String {
    let (view, new) = split_comments(sent);
    let all: Vec<String> = gone_comments(saved, sent).into_iter().chain(new).map(String::from).collect();
    with_comments(view, &all)
}

/// Whether `sql` creates or replaces a view.
pub fn creates_view(sql: &str) -> bool { view_head(sql.trim()).is_some() }

/// A query restricted by a WHERE condition on its result (its columns, under the names it shows).
/// The line breaks keep a line comment at the end of the query from swallowing the rest.
pub fn with_filter(sql: &str, filter: &str) -> String { shaped(sql, filter, "") }

/// The statement with each bind variable that has an expression replaced by it, in brackets, and the binds left to
/// bind. An expression is a value of kind Expression, or of kind Date that is no date in the database's form
/// (`SYSDATE`, `TRUNC(SYSDATE) - 1`). Strings and comments are left as they are.
pub fn with_expressions(sql: &str, binds: &crate::Binds) -> (String, crate::Binds) {
    use crate::BindKind::{Date, Expression};
    let exprs: Vec<(&str, &str)> = binds.iter()
        .filter_map(|(n, v, k)| {
            let v = v.as_deref()?;
            (*k == Expression || *k == Date && crate::regional::date_parts(v.trim()).is_none()).then_some((n.as_str(), v))
        })
        .collect();
    let rest: crate::Binds = binds.iter().filter(|(n, _, _)| !exprs.iter().any(|(e, _)| e == n)).cloned().collect();
    if exprs.is_empty() { return (sql.to_string(), rest); }
    let toks = lex(sql);
    let (mut out, mut last) = (String::with_capacity(sql.len()), 0);
    for (i, t) in toks.iter().enumerate() {
        if t.k != K::Punct || &sql[t.s..t.e] != ":" { continue; }
        let Some(n) = toks.get(i + 1).filter(|n| n.s == t.e && matches!(n.k, K::Ident | K::Num | K::Quoted)) else { continue };
        let before = i.checked_sub(1).map(|j| &toks[j]).filter(|b| b.e == t.s);
        if before.is_some_and(|b| matches!(b.k, K::Ident | K::Num | K::Quoted) || &sql[b.s..b.e] == ":") { continue; }
        let name = &sql[n.s..n.e];
        // (binds are named without quotes; an unquoted name matches in any case)
        let same = |e: &str| if n.k == K::Quoted { name.trim_matches('"') == e } else { name.eq_ignore_ascii_case(e) };
        if let Some((_, expr)) = exprs.iter().find(|(e, _)| same(e)) {
            out.push_str(&sql[last..t.s]);
            out.push('(');
            out.push_str(expr.trim());
            out.push(')');
            last = n.e;
        }
    }
    out.push_str(&sql[last..]);
    (out, rest)
}

/// The bind variables of a statement (`:name`, `:1`, `:"Name"`), each once, in the order they first appear; names
/// that differ only in case are one variable, as in Oracle. Strings, comments and `:=` are not binds; nor is anything
/// in CREATE statements, where `:NEW` and `:OLD` are a trigger's rows and binds cannot be given anyway.
pub fn bind_names(sql: &str) -> Vec<String> {
    let toks = lex(sql);
    let first = toks.iter().find(|t| t.k != K::Comment);
    if first.is_some_and(|t| t.k == K::Ident && sql[t.s..t.e].eq_ignore_ascii_case("CREATE")) { return vec![]; }
    let text = |t: &Tok| &sql[t.s..t.e];
    let mut names: Vec<String> = vec![];
    for (i, t) in toks.iter().enumerate() {
        if t.k != K::Punct || text(t) != ":" { continue; }
        let Some(n) = toks.get(i + 1).filter(|n| n.s == t.e && matches!(n.k, K::Ident | K::Num | K::Quoted)) else { continue };
        // a name or another colon right before it: not a bind (`x::y`, `a:b`)
        let before = i.checked_sub(1).map(|j| &toks[j]).filter(|b| b.e == t.s);
        if before.is_some_and(|b| matches!(b.k, K::Ident | K::Num | K::Quoted) || text(b) == ":") { continue; }
        let name = text(n);
        let key = |x: &str| if x.starts_with('"') { x.to_string() } else { x.to_uppercase() };
        if !names.iter().any(|m| key(m) == key(name)) { names.push(name.to_string()); }
    }
    names
}

/// The bracket next to the cursor (`cursor` and the result are character positions): the one just before it, else
/// the one just after it, and its partner, None when it has none. Brackets in strings, comments and quoted names do
/// not count.
pub fn bracket_pair(text: &str, cursor: usize) -> Option<(usize, Option<usize>)> {
    let is_bracket = |c: char| c == '(' || c == ')';
    let mut chars = text.chars().skip(cursor.saturating_sub(1));
    let (before, after) = if cursor == 0 { (None, chars.next()) } else { (chars.next(), chars.next()) };
    let at = if before.is_some_and(is_bracket) { cursor - 1 } else if after.is_some_and(is_bracket) { cursor } else { return None };
    // brackets as code (not in strings or comments), by byte position
    let toks = lex(text);
    let brackets: Vec<(usize, bool)> = toks.iter().filter(|t| t.k == K::Punct && is_bracket(text[t.s..].chars().next().unwrap_or(' ')))
        .map(|t| (t.s, &text[t.s..t.e] == "(")).collect();
    let byte = text.char_indices().nth(at).map(|(b, _)| b)?;
    let k = brackets.iter().position(|&(b, _)| b == byte)?;
    let mut depth = 0i32;
    let partner = if brackets[k].1 {
        brackets[k + 1..].iter().find(|&&(_, open)| { depth += if open { 1 } else { -1 }; depth < 0 })
    } else {
        brackets[..k].iter().rev().find(|&&(_, open)| { depth += if open { -1 } else { 1 }; depth < 0 })
    };
    let char_at = |b: usize| text[..b].chars().count();
    Some((at, partner.map(|&(b, _)| char_at(b))))
}

/// Whether `text` has SQL*Plus's SET SERVEROUTPUT, which `split_script` leaves out, on one of its lines.
pub fn sets_serveroutput(text: &str) -> bool {
    let toks = lex(text);
    let code: Vec<&Tok> = toks.iter().filter(|t| t.k != K::Comment).collect();
    code.windows(2).any(|w| serveroutput(text, w[0], w[1]))
}

/// Two tokens that begin SET SERVEROUTPUT (it can be shortened to SERVEROUT).
fn serveroutput(text: &str, a: &Tok, b: &Tok) -> bool {
    let b = (b.k == K::Ident).then(|| text[b.s..b.e].to_uppercase());
    a.k == K::Ident && text[a.s..a.e].eq_ignore_ascii_case("SET") && b.is_some_and(|b| b.len() >= 9 && "SERVEROUTPUT".starts_with(&b))
}

/// The statements of a script, as byte ranges of `text`, without the comments between them. A SQL statement ends at
/// its `;` (which the range includes); a PL/SQL block or unit (DECLARE, BEGIN, CREATE PROCEDURE / FUNCTION / PACKAGE
/// / TRIGGER / TYPE), whose code has `;` of its own, ends at a `/` alone on a line (which the range leaves out), as
/// in SQL*Plus. A statement left open at the end of the text ends there. SQL*Plus's `SET SERVEROUTPUT ON` between
/// statements is left out: what they print is shown anyway.
pub fn split_script(text: &str) -> Vec<std::ops::Range<usize>> {
    let toks = lex(text);
    let word = |t: &Tok| (t.k == K::Ident).then(|| text[t.s..t.e].to_uppercase());
    let alone = |t: &Tok| {
        let a = text[..t.s].rfind('\n').map_or(0, |n| n + 1);
        let z = text[t.e..].find('\n').map_or(text.len(), |n| t.e + n);
        text[a..t.s].trim().is_empty() && text[t.e..z].trim().is_empty()
    };
    // whether the statement starting at token i is PL/SQL
    let is_unit = |i: usize| {
        let words: Vec<String> = toks[i..].iter().filter(|t| t.k != K::Comment).take(5).map_while(word).collect();
        let w = |k: usize| words.get(k).map_or("", String::as_str);
        match w(0) {
            "DECLARE" | "BEGIN" => true,
            "CREATE" => {
                let mut k = 1;
                while matches!(w(k), "OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE") { k += 1; }
                matches!(w(k), "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TRIGGER" | "TYPE" | "LIBRARY")
            }
            _ => false,
        }
    };
    // where the line of a SET SERVEROUTPUT starting at token i ends
    let serveroutput = |i: usize| {
        toks.get(i + 1).is_some_and(|b| serveroutput(text, &toks[i], b))
            .then(|| text[toks[i].s..].find('\n').map_or(text.len(), |n| toks[i].s + n))
    };
    let (mut out, mut start, mut unit, mut last_end, mut skip_to) = (vec![], None::<usize>, false, 0, 0);
    for (i, t) in toks.iter().enumerate() {
        if t.k == K::Comment || t.s < skip_to { continue; }
        if let Some(end) = start.is_none().then(|| serveroutput(i)).flatten() { skip_to = end; continue; }
        let s = &text[t.s..t.e];
        if t.k == K::Punct && s == "/" && alone(t) {
            if let Some(a) = start.take() { out.push(a..last_end); }
            continue;
        }
        if start.is_none() {
            start = Some(t.s);
            unit = is_unit(i);
        }
        last_end = t.e;
        if t.k == K::Punct && s == ";" && !unit {
            out.push(start.take().unwrap()..t.e);
        }
    }
    if let Some(a) = start { out.push(a..last_end); }
    out
}

/// A CREATE statement of a PL/SQL unit: what it creates (PROCEDURE, PACKAGE BODY, …), its owner if written, its name,
/// and the byte where the source starts that Oracle numbers the lines of compile errors from.
#[derive(Debug, PartialEq)]
pub struct CreatedUnit { pub kind: String, pub owner: Option<String>, pub name: String, pub at: usize }

/// What a `CREATE [OR REPLACE] PROCEDURE / FUNCTION / PACKAGE [BODY] / TRIGGER / TYPE [BODY]` statement creates; None
/// for other statements. Oracle stores a unit's source from its keyword on (`PROCEDURE p IS …`), and counts the lines
/// of its errors from there; a trigger's errors from its PL/SQL block (DECLARE or BEGIN).
pub fn created_unit(sql: &str) -> Option<CreatedUnit> {
    let toks = lex(sql);
    let code: Vec<&Tok> = toks.iter().filter(|t| t.k != K::Comment).collect();
    let word = |k: usize| code.get(k).filter(|t| t.k == K::Ident).map(|t| sql[t.s..t.e].to_uppercase()).unwrap_or_default();
    if word(0) != "CREATE" { return None; }
    let mut k = 1;
    while matches!(word(k).as_str(), "OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE") { k += 1; }
    let key = k;
    let mut kind = word(k);
    if !matches!(kind.as_str(), "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TRIGGER" | "TYPE") { return None; }
    k += 1;
    if matches!(kind.as_str(), "PACKAGE" | "TYPE") && word(k) == "BODY" { kind += " BODY"; k += 1; }
    if word(k) == "IF" && word(k + 1) == "NOT" && word(k + 2) == "EXISTS" { k += 3; }
    let name = |k: usize| code.get(k).filter(|t| matches!(t.k, K::Ident | K::Quoted)).map(|t| norm(sql, t));
    let dot = code.get(k + 1).is_some_and(|t| t.k == K::Punct && &sql[t.s..t.e] == ".");
    let (owner, name) = if dot { (Some(name(k)?), name(k + 2)?) } else { (None, name(k)?) };
    let mut at = code[key].s;
    if kind == "TRIGGER" {
        // (a compound trigger's timing points have blocks of their own: its lines are counted from its keyword)
        let rest = || code.iter().skip(k).map(|t| (t, sql[t.s..t.e].to_uppercase()));
        if !rest().any(|(t, w)| t.k == K::Ident && w == "COMPOUND") {
            if let Some((t, _)) = rest().find(|(t, w)| t.k == K::Ident && (w == "DECLARE" || w == "BEGIN")) { at = t.s; }
        }
    }
    Some(CreatedUnit { kind, owner, name, at })
}

/// DBMS_METADATA gives a trigger as two statements, with nothing between them: CREATE TRIGGER, and `ALTER TRIGGER …
/// ENABLE` (or DISABLE). The first one alone, and the second one; a text without it as it is.
pub fn trigger_state(sql: &str) -> (&str, Option<&str>) {
    if created_unit(sql).is_none_or(|u| u.kind != "TRIGGER") { return (sql, None); }
    let toks = lex(sql);
    let code: Vec<&Tok> = toks.iter().filter(|t| t.k != K::Comment).collect();
    let is = |t: &Tok, w: &str| sql[t.s..t.e].eq_ignore_ascii_case(w);
    let end = code.len() - code.iter().rev().take_while(|t| is(t, ";")).count();
    let Some(alter) = code[..end].iter().rposition(|t| t.k == K::Ident && is(t, "ALTER")) else { return (sql, None) };
    // ALTER TRIGGER [owner .] name ENABLE
    let c = &code[alter..end];
    if !matches!(c.len(), 4 | 6) || !is(c[1], "TRIGGER") || !(is(c[c.len() - 1], "ENABLE") || is(c[c.len() - 1], "DISABLE")) { return (sql, None); }
    (sql[..c[0].s].trim_end().trim_end_matches('/').trim_end(), Some(&sql[c[0].s..c[c.len() - 1].e]))
}

/// The statement that compiles an object again (names as in the dictionary); None for a type of object that is not
/// compiled. PL/SQL keeps the settings it was compiled with (REUSE SETTINGS: its debug information, for one), not the
/// session's. A package or type is compiled with its body.
pub fn recompile(kind: &str, owner: &str, name: &str) -> Option<String> {
    let q = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
    let n = format!("{}.{}", q(owner), q(name));
    Some(match kind {
        "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TRIGGER" | "TYPE" => format!("ALTER {kind} {n} COMPILE REUSE SETTINGS"),
        "PACKAGE BODY" => format!("ALTER PACKAGE {n} COMPILE BODY REUSE SETTINGS"),
        "TYPE BODY" => format!("ALTER TYPE {n} COMPILE BODY REUSE SETTINGS"),
        "VIEW" | "MATERIALIZED VIEW" | "SYNONYM" | "JAVA SOURCE" => format!("ALTER {kind} {n} COMPILE"),
        "PUBLIC SYNONYM" => format!("ALTER PUBLIC SYNONYM {} COMPILE", q(name)),
        "JAVA CLASS" => format!("ALTER JAVA CLASS {n} RESOLVE"),
        _ => return None,
    })
}

/// The line and column (both from 0, the column in chars) of byte `at` of `text`.
pub fn line_col(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at];
    (before.matches('\n').count(), before.rsplit('\n').next().unwrap_or("").chars().count())
}

/// The statement of a script the cursor (a byte position) is in: the last one starting at or before it, else the
/// first one.
pub fn statement_at(text: &str, cursor: usize) -> Option<std::ops::Range<usize>> {
    let all = split_script(text);
    all.iter().rev().find(|r| r.start <= cursor).or(all.first()).cloned()
}

/// Whether a statement is a ROLLBACK (also one to a savepoint).
pub fn is_rollback(sql: &str) -> bool {
    lex(sql).iter().find(|t| t.k != K::Comment).is_some_and(|t| t.k == K::Ident && sql[t.s..t.e].eq_ignore_ascii_case("ROLLBACK"))
}

/// A statement without the comments (and spaces) before and after it: `-- all rows` on the line above a query, or after
/// its `;`. Its first word then tells what it is, and its last character whether it ends with `;` or `/`.
pub fn without_edge_comments(sql: &str) -> &str {
    let toks = lex(sql);
    let mut code = toks.iter().filter(|t| t.k != K::Comment);
    match (code.next(), code.next_back()) {
        (Some(a), Some(b)) => &sql[a.s..b.e],
        (Some(a), None) => &sql[a.s..a.e],
        _ => "",
    }
}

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

/// A SQL literal for a value of a result column, as the grid has it: dates and timestamps with an explicit format and
/// numbers as numbers, so the comparison does not depend on the session's date format or decimal separator.
pub fn typed_literal(v: &str, kind: crate::regional::ColKind) -> String {
    use crate::regional::ColKind;
    match kind {
        ColKind::Number if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b".-+Ee".contains(&b))
            && v.bytes().any(|b| b.is_ascii_digit()) => v.to_string(),
        ColKind::Date => format!("TO_DATE({}, 'YYYY-MM-DD HH24:MI:SS')", literal(v)),
        // with a time zone: "2026-11-20 14:05:09.250000 +02:00"
        ColKind::Timestamp if v.matches(' ').count() >= 2 => format!("TO_TIMESTAMP_TZ({}, 'YYYY-MM-DD HH24:MI:SS.FF TZH:TZM')", literal(v)),
        ColKind::Timestamp => format!("TO_TIMESTAMP({}, 'YYYY-MM-DD HH24:MI:SS.FF')", literal(v)),
        _ => literal(v),
    }
}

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
    use super::{bind_names, bracket_pair, split_script, statement_at, view_name, with_expressions};
    use crate::BindKind::{Date, Expression, Text};

    #[test]
    fn expressions() {
        let binds = vec![("D".to_string(), Some("SYSDATE - 7".to_string()), Expression), ("ID".to_string(), Some("5".to_string()), Text),
            ("E".to_string(), None, Expression), ("T".to_string(), Some("TRUNC(SYSDATE)".to_string()), Date),
            ("D2".to_string(), Some("2026-11-30 00:00:00".to_string()), Date)];
        let (sql, rest) = with_expressions("select * from t where d >= :d and id = :id and x = ':d' and y = :D -- :d\n \
            and e = :e and t = :t and d2 = :d2", &binds);
        assert_eq!(sql, "select * from t where d >= (SYSDATE - 7) and id = :id and x = ':d' and y = (SYSDATE - 7) -- :d\n \
            and e = :e and t = (TRUNC(SYSDATE)) and d2 = :d2");
        // an expression left empty (NULL) is bound as NULL, and a date as a date
        assert_eq!(rest.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), vec!["ID", "E", "D2"]);
    }

    #[test]
    fn rollbacks() {
        assert!(super::is_rollback("-- undo\nRollback;") && super::is_rollback("rollback to savepoint a"));
        assert!(!super::is_rollback("-- rollback\ncommit") && !super::is_rollback("select rollback from t") && !super::is_rollback(""));
    }

    #[test]
    fn recompile() {
        let r = |k| super::recompile(k, "HR", "My\"Obj");
        assert_eq!(r("PACKAGE BODY").unwrap(), "ALTER PACKAGE \"HR\".\"My\"\"Obj\" COMPILE BODY REUSE SETTINGS");
        assert_eq!(r("VIEW").unwrap(), "ALTER VIEW \"HR\".\"My\"\"Obj\" COMPILE");
        assert_eq!(r("PUBLIC SYNONYM").unwrap(), "ALTER PUBLIC SYNONYM \"My\"\"Obj\" COMPILE");
        assert!(r("TABLE").is_none() && r("JOB").is_none() && r("INDEX").is_none());
    }

    #[test]
    fn scripts() {
        let t = "-- head\ncreate view v as select 1 a from dual;\n\ncomment on table v is 'x; y';\n\
            begin\n  null;\nend;\n/\ncreate or replace procedure p is begin null; end p;\n/\nselect 2 from dual -- no ;\n";
        let parts: Vec<&str> = split_script(t).into_iter().map(|r| &t[r]).collect();
        assert_eq!(parts, vec!["create view v as select 1 a from dual;", "comment on table v is 'x; y';",
            "begin\n  null;\nend;", "create or replace procedure p is begin null; end p;", "select 2 from dual"]);
        // a statement without its ; before a /
        assert_eq!(split_script("select 1 from dual\n/\n").len(), 1);
        // a division is not a /
        assert_eq!(split_script("select 4 / 2 from dual;").len(), 1);
        assert!(split_script("-- only a comment\n").is_empty());
        // SQL*Plus's SET SERVEROUTPUT is no statement, with or without a `;`
        for set in ["SET SERVEROUTPUT ON", "set serveroutput on size unlimited;", "Set ServerOut On"] {
            let t = format!("{set}\nBEGIN p; END;\n/\n{set}\nselect 1 from dual;");
            let parts: Vec<&str> = split_script(&t).into_iter().map(|r| &t[r]).collect();
            assert_eq!(parts, ["BEGIN p; END;", "select 1 from dual;"], "{set}");
        }
        assert!(super::sets_serveroutput("-- test\nset serveroutput on\n") && !super::sets_serveroutput("-- set serveroutput on\n"));
        // (an UPDATE's SET of a column called so is its own)
        assert_eq!(split_script("update t\nset serveroutput = 1;").len(), 1);
        let at = |c: usize| statement_at(t, c).map(|r| &t[r]);
        assert_eq!(at(0), Some("create view v as select 1 a from dual;")); // in the comment before the first one
        assert_eq!(at(t.find("comment on").unwrap() + 3), Some("comment on table v is 'x; y';"));
        assert_eq!(at(t.find("x; y").unwrap() + 6), Some("comment on table v is 'x; y';")); // after its ;
    }

    #[test]
    fn view_names() {
        assert_eq!(view_name("create or replace view emp_v as select 1 a from dual"), Some((None, "EMP_V".into())));
        assert_eq!(view_name("CREATE VIEW hr.\"Emp V\" (a) AS SELECT 1 FROM dual"), Some((Some("HR".into()), "Emp V".into())));
        assert_eq!(view_name("select 1 from dual"), None);
    }

    #[test]
    fn brackets() {
        let t = "f(a, (b), ')') -- (";
        assert_eq!(bracket_pair(t, 2), Some((1, Some(13)))); // after "f("
        assert_eq!(bracket_pair(t, 1), Some((1, Some(13)))); // before it
        assert_eq!(bracket_pair(t, 14), Some((13, Some(1))));
        assert_eq!(bracket_pair(t, 6), Some((5, Some(7))));
        assert_eq!(bracket_pair(t, 4), None); // no bracket next to the cursor
        assert_eq!(bracket_pair(t, 11), None); // in a string
        assert_eq!(bracket_pair(t, 18), None); // in a comment
        assert_eq!(bracket_pair("(a", 1), Some((0, None)));
        assert_eq!(bracket_pair("ї(а)", 2), Some((1, Some(3)))); // character positions, not bytes
    }

    #[test]
    fn binds() {
        assert_eq!(bind_names("select * from t where a = :p_id and b in (:1, :P_ID) and c = ':not' -- :no\n and d = :\"Mixed\""),
            vec!["p_id", "1", "\"Mixed\""]);
        assert_eq!(bind_names("begin x := :val; end;"), vec!["val"]);
        assert_eq!(bind_names("-- trigger\ncreate trigger t before insert on e for each row begin :new.id := 1; end;"), Vec::<String>::new());
        assert_eq!(bind_names("select to_char(sysdate, 'HH24:MI') from dual"), Vec::<String>::new());
        assert_eq!(bind_names("select a from t where b = :b /* :c */"), vec!["b"]);
    }

    #[test]
    fn edge_comments() {
        use super::without_edge_comments as w;
        assert_eq!(w("-- all rows\nselect * from t"), "select * from t");
        assert_eq!(w("/* a */ -- b\n  select 1 from dual; -- c\n"), "select 1 from dual;");
        assert_eq!(w("select '--' x from dual /* y */"), "select '--' x from dual");
        assert_eq!(w("begin\n  null; -- inside\nend;\n/\n-- after"), "begin\n  null; -- inside\nend;\n/");
        assert_eq!(w("-- only a comment"), "");
        assert_eq!(w("  "), "");
    }

    #[test]
    fn typed_literals() {
        use crate::regional::ColKind;
        assert_eq!(typed_literal("-1234.5", ColKind::Number), "-1234.5");
        assert_eq!(typed_literal("1.5E+20", ColKind::Number), "1.5E+20");
        assert_eq!(typed_literal("1; drop", ColKind::Number), "'1; drop'");
        assert_eq!(typed_literal("2026-11-20 14:05:09", ColKind::Date), "TO_DATE('2026-11-20 14:05:09', 'YYYY-MM-DD HH24:MI:SS')");
        assert_eq!(typed_literal("2026-11-20 14:05:09.25", ColKind::Timestamp),
            "TO_TIMESTAMP('2026-11-20 14:05:09.25', 'YYYY-MM-DD HH24:MI:SS.FF')");
        assert_eq!(typed_literal("2026-11-20 14:05:09.25 +02:00", ColKind::Timestamp),
            "TO_TIMESTAMP_TZ('2026-11-20 14:05:09.25 +02:00', 'YYYY-MM-DD HH24:MI:SS.FF TZH:TZM')");
        assert_eq!(typed_literal("O'Neil", ColKind::Other), "'O''Neil'");
    }

    #[test]
    fn view_comments() {
        let view = "CREATE OR REPLACE FORCE VIEW \"HR\".\"V\" (\"A\") AS \n  select 1 a from dual";
        let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let c = own(&["COMMENT ON TABLE \"V\" IS 'x; y'", "COMMENT ON COLUMN \"V\".\"A\" IS 'It''s\n\nA'"]);
        let text = with_comments(view, &c);
        assert_eq!(text, format!("{view};\n\n{};\n{};", c[0], c[1]));
        assert_eq!(split_comments(&text), (view, vec![c[0].as_str(), c[1].as_str()]));
        // no comments: the text as it is
        assert_eq!(with_comments(view, &[]), view);
        assert_eq!(split_comments("create view v as select 1 a from dual;"), ("create view v as select 1 a from dual;", vec![]));
        // a view that ends with a line comment, or in a function's `;`
        let noted = format!("{view} -- one");
        assert_eq!(with_comments(&noted, &c), format!("{noted}\n;\n\n{};\n{};", c[0], c[1]));
        assert_eq!(split_comments(&with_comments(&noted, &c)).0, noted);
        let func = "create view v as with function f return number is begin return 1; end; select f a from dual";
        assert_eq!(split_comments(&with_comments(func, &c)), (func, vec![c[0].as_str(), c[1].as_str()]));
        // written by hand, the last one without its `;`; only comments at the end are taken off
        let hand = "create view v as select 1 a from dual;\n-- about it\ncomment on table v is 'x' ;\ncomment on column v.a is 'y'";
        assert_eq!(split_comments(hand), ("create view v as select 1 a from dual", vec!["comment on table v is 'x'", "comment on column v.a is 'y'"]));
        for t in ["comment on table v is 'x';", "create view v as select 1 a from dual; select 2 from dual;",
            "select 1 a from dual; comment on table v is 'x';"] {
            assert_eq!(split_comments(t), (t, vec![]));
        }
    }

    #[test]
    fn comments_run_after_a_view() {
        let saved = "CREATE OR REPLACE VIEW \"V\" AS SELECT 1 A, 2 B FROM DUAL;\n\nCOMMENT ON TABLE \"V\" IS 'It is';\nCOMMENT ON COLUMN \"V\".\"B\" IS 'b';";
        // unchanged ones too; the same target written another way is not removed
        let sent = "create or replace view v as select 1 a, 2 b from dual;\ncomment on table v is 'New';\ncomment on column v.b is 'b';";
        assert_eq!(comment_statements(saved, sent), ["comment on table v is 'New'", "comment on column v.b is 'b'"]);
        // one taken out is removed, first
        let sent = "create or replace view v as select 1 a from dual;\ncomment on column v.a is 'a';";
        let run = comment_statements(saved, sent);
        assert_eq!(run.len(), 3);
        assert!(run[0].contains("EXECUTE IMMEDIATE 'COMMENT ON TABLE \"V\" IS ''''';"), "{}", run[0]);
        assert!(run[1].contains("EXECUTE IMMEDIATE 'COMMENT ON COLUMN \"V\".\"B\" IS ''''';"), "{}", run[1]);
        assert_eq!(run[2], "comment on column v.a is 'a'");
        // another view, or a new one: nothing to remove
        assert!(comment_statements(saved, "create view w as select 1 a from dual").is_empty());
        assert!(comment_statements("", "create view w as select 1 a from dual").is_empty());
    }

    #[test]
    fn comments_not_all_set() {
        // A's comment may have been set and those of the view and B not removed: taken out, all three are removed
        let saved = "CREATE OR REPLACE VIEW \"V\" AS SELECT 1 A, 2 B FROM DUAL;\n\nCOMMENT ON TABLE \"V\" IS 'It is';\nCOMMENT ON COLUMN \"V\".\"B\" IS 'b';";
        let sent = "create or replace view v as select 1 a, 2 b from dual;\ncomment on column v.a is 'a';";
        let known = with_either_comments(saved, sent);
        assert!(known.starts_with("create or replace view v as select 1 a, 2 b from dual;\n"), "{known}");
        assert_eq!(split_comments(&known).1.len(), 3, "{known}");
        assert_eq!(comment_statements(&known, sent).len(), 3);
        assert_eq!(comment_statements(&known, "create or replace view v as select 1 a, 2 b from dual").len(), 3);
        // the comments of the view it was before, under another name, are not this one's
        let known = with_either_comments(saved, "create view w as select 1 a from dual;\ncomment on table w is 'w';");
        assert_eq!(split_comments(&known).1, ["comment on table w is 'w'"]);
    }

    #[test]
    fn view_checks() {
        let tmp = "RUSTORA_CHK_1";
        let (sql, name) = view_check("CREATE OR REPLACE FORCE EDITIONABLE VIEW \"HR\".\"EMP_V\" (\"ID\", \"NAME\") AS \n  select id, name from emp", tmp).unwrap();
        assert_eq!(sql, "CREATE NOFORCE VIEW \"HR\".\"RUSTORA_CHK_1\" (\"ID\", \"NAME\") AS \n  select id, name from emp");
        assert_eq!(name, "\"HR\".\"RUSTORA_CHK_1\"");
        let (sql, name) = view_check("  create or replace view v as select * from dual with read only;", tmp).unwrap();
        assert_eq!(sql, "CREATE NOFORCE VIEW \"RUSTORA_CHK_1\" as select * from dual with read only;");
        assert_eq!(name, "\"RUSTORA_CHK_1\"");
        let (sql, _) = view_check("-- note\ncreate /* x */ no force view hr . v(a) as select 1 a from dual", tmp).unwrap();
        assert_eq!(sql, "CREATE NOFORCE VIEW hr.\"RUSTORA_CHK_1\"(a) as select 1 a from dual");
        assert!(view_check("select * from dual", tmp).is_none());
        assert!(view_check("create table t (a number)", tmp).is_none());
        assert!(view_check("create materialized view mv as select 1 from dual", tmp).is_none());
        assert!(creates_view("CREATE OR REPLACE VIEW type_v AS SELECT 1 x FROM dual"));
        assert!(!creates_view("create or replace type t as object (a number)"));
    }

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

    #[test]
    fn trigger_states() {
        let unit = "CREATE OR REPLACE TRIGGER \"HR\".\"T\" before insert on emp\nbegin null; end t;";
        assert_eq!(trigger_state(&format!("{unit}\n\nALTER TRIGGER \"HR\".\"T\" DISABLE")), (unit, Some("ALTER TRIGGER \"HR\".\"T\" DISABLE")));
        assert_eq!(trigger_state(&format!("{unit}\n/\nalter trigger t enable;\n")), (unit, Some("alter trigger t enable")));
        assert_eq!(trigger_state(unit), (unit, None));
        let other = "CREATE PROCEDURE p IS BEGIN NULL; END; ALTER TRIGGER t ENABLE";
        assert_eq!(trigger_state(other), (other, None));
        let inside = "CREATE TRIGGER t before insert on emp begin execute immediate 'x'; /* ALTER TRIGGER t ENABLE */ end;";
        assert_eq!(trigger_state(inside), (inside, None));
    }

    #[test]
    fn created_units() {
        use super::{created_unit, line_col, CreatedUnit};
        let u = |kind: &str, owner: Option<&str>, name: &str, at: usize| Some(CreatedUnit { kind: kind.into(), owner: owner.map(Into::into), name: name.into(), at });
        let sql = "-- note\ncreate or replace\n  procedure hr.p_x(a number) is\nbegin null; end;";
        assert_eq!(created_unit(sql), u("PROCEDURE", Some("HR"), "P_X", sql.find("procedure").unwrap()));
        assert_eq!(line_col(sql, sql.find("procedure").unwrap()), (2, 2));
        assert_eq!(created_unit("CREATE PACKAGE BODY \"Pk\" AS END;"), u("PACKAGE BODY", None, "Pk", 7));
        assert_eq!(created_unit("create or replace editionable type t as object (a number);"), u("TYPE", None, "T", 30));
        // a trigger's lines count from its block
        let trg = "create trigger trg before insert on emp for each row\ndeclare n number;\nbegin null; end;";
        assert_eq!(created_unit(trg).unwrap().at, trg.find("declare").unwrap());
        let trg = "create trigger trg after insert on emp\nbegin null; end;";
        assert_eq!(created_unit(trg).unwrap().at, trg.find("begin").unwrap());
        let trg = "create trigger trg for insert on emp compound trigger\nbefore statement is begin null; end before statement;\nend;";
        assert_eq!(created_unit(trg).unwrap().at, 7);
        assert_eq!(created_unit("create view v as select 1 x from dual"), None);
        assert_eq!(created_unit("create table procedure_log (a number)"), None);
    }
}
