use anyhow::Result;
use common::{sql::Item, table::{display_name, size_text, ColumnDef, ConKind, ConstraintDef, IndexDef, KeyIndex, StorageDef, TableDef, TriggerInfo}, *};
use oracle::sql_type::{Lob as _, ToSql};
use common::regional::ColKind;
use std::collections::HashMap;
pub use oracle::Connection;

pub mod debug;

pub fn connect(r: &ConnectReq) -> Result<Connection> {
    let mut c = oracle::Connector::new(&r.user, &r.password, &r.connect_string);
    match r.privilege.as_str() {
        "SYSDBA" => { c.privilege(oracle::Privilege::Sysdba); }
        "SYSOPER" => { c.privilege(oracle::Privilege::Sysoper); }
        _ => {}
    }
    Ok(c.connect()?)
}

/// The current user's objects of a type, with the invalid ones marked, in the order of their characters' codes (digits before letters:
/// `SQ_185_TTN` before `SQ_PROV`), whatever linguistic sort the session's language sets.
pub fn objects(c: &Connection, r: &ObjReq) -> Result<Vec<ObjItem>> {
    // the database's objects, which are no user's (the browser's ⛁ list)
    let sql = match r.kind.as_str() {
        "PUBLIC SYNONYM" => "SELECT object_name, status FROM all_objects WHERE owner = 'PUBLIC' AND object_type = 'SYNONYM'",
        // (ALL_OBJECTS lists only the user's own database links: public ones are in ALL_DB_LINKS)
        "PUBLIC DATABASE LINK" => "SELECT db_link, NULL FROM all_db_links WHERE owner = 'PUBLIC'",
        "TABLESPACE" => "SELECT tablespace_name, NULL FROM user_tablespaces",
        "USER" => "SELECT username, NULL FROM all_users",
        "RECYCLE BIN" => return Ok(recycle_bin(c)?.into_iter().map(|name| ObjItem { name, invalid: false }).collect()),
        _ => "SELECT object_name, status FROM user_objects WHERE object_type = :1",
    };
    let kind: &[&dyn ToSql] = if sql.contains(":1") { &[&r.kind] } else { &[] };
    let rs = c.query_as::<(String, Option<String>)>(sql, kind)?;
    let mut items = rs.map(|r| r.map(|(name, status)| ObjItem { name, invalid: status.as_deref() == Some("INVALID") }))
        .collect::<Result<Vec<_>, _>>()?;
    items.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

/// The errors and warnings of an object's last compile (`owner`: None for the session's current schema).
fn compile_errors(c: &Connection, owner: Option<&str>, kind: &str, name: &str) -> Result<Vec<CompileError>> {
    let rows = c.query_as::<(usize, usize, String, Option<String>)>(
        "SELECT line, position, text, attribute FROM all_errors
          WHERE owner = NVL(:1, SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')) AND name = :2 AND type = :3
          ORDER BY sequence", &[&owner, &name, &kind])?;
    Ok(rows.map(|r| r.map(|(line, position, text, attr)| CompileError {
        line, position, text: text.trim_end().to_string(), warning: attr.as_deref() == Some("WARNING") }))
        .collect::<Result<Vec<_>, _>>()?)
}

/// Compiles one of the current user's objects, or a public synonym, again. Compiling one with errors is no failure: they
/// are in the result.
pub fn recompile(c: &Connection, r: &ObjReq) -> Result<Recompiled> {
    let public = r.kind == "PUBLIC SYNONYM";
    // (by its owner: the session's current schema may be another one)
    let owner = if public { "PUBLIC".to_string() } else { c.query_row_as::<String>("SELECT USER FROM dual", &[])? };
    let Some(sql) = common::sql::recompile(&r.kind, &owner, &r.name) else { anyhow::bail!("{} {} cannot be compiled", r.kind, r.name) };
    c.execute(&sql, &[])?;
    let kind = if public { "SYNONYM" } else { r.kind.as_str() };
    let status = c.query_as::<String>("SELECT status FROM all_objects WHERE owner = :1 AND object_name = :2 AND object_type = :3",
        &[&owner, &r.name, &kind])?.next().transpose()?;
    Ok(Recompiled { invalid: status.as_deref() == Some("INVALID"), errors: compile_errors(c, Some(&owner), kind, &r.name)? })
}

/// The current user's recycle bin, the last dropped first: `ORIGINAL · TYPE · BIN$…` (the last part is the name an
/// entry is opened by, see `recycle_name`).
fn recycle_bin(c: &Connection) -> Result<Vec<String>> {
    let rs = c.query_as::<(Option<String>, Option<String>, String)>(
        "SELECT original_name, type, object_name FROM user_recyclebin ORDER BY droptime DESC, object_name", &[])?;
    rs.map(|r| r.map(|(o, t, n)| format!("{} · {} · {n}", o.unwrap_or_default(), t.unwrap_or_default())).map_err(Into::into)).collect()
}

/// The name in the recycle bin of an entry as listed by `recycle_bin` (a name as it is stays as it is).
pub fn recycle_name(entry: &str) -> &str { entry.rsplit(" · ").next().unwrap_or(entry) }

/// What can be done with an object in the recycle bin, as SQL to run in an editor: restore it, or purge it.
fn recycle_sql(c: &Connection, name: &str) -> Result<String> {
    let Some(r) = c.query("SELECT original_name, type, droptime, can_undrop, can_purge FROM user_recyclebin WHERE object_name = :n", &[&name])?
        .next().transpose()? else { anyhow::bail!("{name} is not in the recycle bin") };
    let col = |i: usize| -> Result<String> { Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default()) };
    let (orig, kind, dropped, undrop, purge) = (col(0)?, col(1)?, col(2)?, col(3)?, col(4)?);
    let q = format!("\"{}\"", name.replace('"', "\"\""));
    let mut t = format!("-- {orig}: {} dropped {dropped}\n", kind.to_lowercase());
    if kind == "TABLE" && undrop == "YES" {
        t += &format!("\n-- restore it (with its indexes, triggers and constraints):\nFLASHBACK TABLE {q} TO BEFORE DROP;\n");
        t += &format!("-- or under another name:\n-- FLASHBACK TABLE {q} TO BEFORE DROP RENAME TO new_name;\n");
    } else {
        t += "\n-- it is restored with its table (FLASHBACK TABLE … TO BEFORE DROP)\n";
    }
    if purge == "YES" && (kind == "TABLE" || kind == "INDEX") {
        t += &format!("\n-- remove it for good (it cannot be restored then):\n-- PURGE {kind} {q};\n");
    }
    Ok(t)
}

pub fn source(c: &Connection, r: &ObjReq) -> Result<SourceResp> {
    // the database's objects: public ones in the PUBLIC schema; tablespaces and users have no schema
    let (kind, schema) = match r.kind.as_str() {
        "PUBLIC SYNONYM" => ("SYNONYM", Some("PUBLIC")),
        "PUBLIC DATABASE LINK" => ("DB_LINK", Some("PUBLIC")),
        "TABLESPACE" | "USER" => (r.kind.as_str(), None),
        "RECYCLE BIN" => return Ok(SourceResp { text: recycle_sql(c, recycle_name(&r.name))?, comments: vec![] }),
        _ => ("", None),
    };
    if !kind.is_empty() {
        let text = c.query_row_as::<String>("SELECT DBMS_METADATA.GET_DDL(:1, :2, :3) FROM dual", &[&kind, &r.name, &schema])?;
        return Ok(SourceResp { text: text.trim().to_string(), comments: vec![] });
    }
    // scheduler objects: DBMS_SCHEDULER calls that create them
    // (DBMS_METADATA's names: scheduler objects are DBMS_SCHEDULER calls, a database link is a DB_LINK)
    let kind = match r.kind.as_str() {
        "JOB" | "PROGRAM" | "SCHEDULE" | "CHAIN" => "PROCOBJ".to_string(),
        "DATABASE LINK" => "DB_LINK".to_string(),
        k => k.replace(' ', "_"),
    };
    let text = c.query_row_as::<String>("SELECT DBMS_METADATA.GET_DDL(:1, :2) FROM dual", &[&kind, &r.name])?;
    let comments = if r.kind == "VIEW" { view_comments(c, &r.name)? } else { vec![] };
    Ok(SourceResp { text: text.trim().to_string(), comments })
}

/// The COMMENT ON statements for the comments a view of the current user and its columns have.
fn view_comments(c: &Connection, name: &str) -> Result<Vec<String>> {
    let comment = c.query_as::<Option<String>>("SELECT comments FROM user_tab_comments WHERE table_name = :t", &[&name])?
        .next().transpose()?.flatten().unwrap_or_default();
    let columns = c.query_as::<(String, String)>(
        "SELECT c.column_name, cc.comments FROM user_tab_columns c
           JOIN user_col_comments cc ON cc.table_name = c.table_name AND cc.column_name = c.column_name
          WHERE c.table_name = :t AND cc.comments IS NOT NULL ORDER BY c.column_id", &[&name])?
        .map(|r| r.map(|(name, comment)| ColumnDef { name: display_name(&name), comment, ..Default::default() }))
        .collect::<Result<Vec<_>, _>>()?;
    let def = TableDef { name: display_name(name), comment, columns, ..Default::default() };
    Ok(common::table::view_comments_sql(&TableDef::default(), &def))
}

/// Resolves a name as written in SQL or PL/SQL (`EMP`, `HR.EMP`, `PKG.PROC`, a synonym, ...) to the object it
/// refers to, and fetches its definition: DDL from DBMS_METADATA (a package's or type's specification only), or for
/// PL/SQL of other users that DBMS_METADATA may not show, the stored source.
pub fn declaration(c: &Connection, name: &str) -> Result<Declaration> {
    use oracle::sql_type::OracleType;
    let v = OracleType::Varchar2(128);
    // NAME_RESOLVE contexts: PL/SQL, table or view, sequence, trigger, type, index
    let mut found = None;
    for ctx in [1i64, 0, 2, 3, 7, 9] {
        let st = c.execute_named(
            "DECLARE s VARCHAR2(128); p1 VARCHAR2(128); p2 VARCHAR2(128); l VARCHAR2(128); t NUMBER; o NUMBER;
             BEGIN
               DBMS_UTILITY.NAME_RESOLVE(:n, :ctx, s, p1, p2, l, t, o);
               :p1 := p1; :p2 := p2; :o := o;
             EXCEPTION WHEN OTHERS THEN :o := NULL;
             END;", &[("n", &name), ("ctx", &ctx), ("p1", &v), ("p2", &v), ("o", &OracleType::Int64)])?;
        if let Some(o) = st.bind_value::<_, Option<i64>>("o")? {
            found = Some((o, st.bind_value::<_, Option<String>>("p1")?, st.bind_value::<_, Option<String>>("p2")?));
            break;
        }
    }
    let Some((object_id, p1, p2)) = found else { anyhow::bail!("{name} is not a database object you can open") };
    let (kind, owner, oname): (String, String, String) =
        c.query_row_as("SELECT object_type, owner, object_name FROM all_objects WHERE object_id = :1", &[&object_id])?;
    let user: String = c.query_row_as("SELECT USER FROM dual", &[])?;
    // PKG.MEMBER: part1 is the package, part2 the member
    let member = p1.is_some().then_some(p2).flatten();
    let ddl_kind = match kind.as_str() {
        "PACKAGE" => "PACKAGE_SPEC".to_string(),
        "TYPE" => "TYPE_SPEC".to_string(),
        k => k.replace(' ', "_"),
    };
    let ddl = c.query_row_as::<String>("SELECT DBMS_METADATA.GET_DDL(:1, :2, :3) FROM dual", &[&ddl_kind, &oname, &owner]);
    let text = match ddl {
        Ok(t) => t.trim().to_string(),
        Err(e) => {
            // no rights to DBMS_METADATA for another user's object: its PL/SQL source is often still visible
            let lines = c.query_as::<Option<String>>(
                "SELECT text FROM all_source WHERE owner = :1 AND name = :2 AND type = :3 ORDER BY line", &[&owner, &oname, &kind])?
                .collect::<Result<Vec<_>, _>>()?;
            if lines.is_empty() { return Err(e.into()); }
            format!("-- {kind} {owner}.{oname}, from ALL_SOURCE\n{}", lines.into_iter().flatten().collect::<String>().trim_end())
        }
    };
    Ok(Declaration { kind, own: owner == user, owner, name: oname, text, member })
}

/// Owner and name of the table / view that `name` (in `owner`, default the current user) refers to, following
/// private, then public synonyms.
fn resolve(c: &Connection, owner: Option<&str>, name: &str) -> Result<Option<(String, String)>> {
    let direct = c.query_as::<(String, String)>(
        "SELECT owner, object_name FROM all_objects
          WHERE owner = NVL(:o, USER) AND object_name = :t AND object_type IN ('TABLE', 'VIEW')", &[&owner, &name])?.next();
    if let Some(r) = direct { return Ok(Some(r?)); }
    Ok(c.query_as::<(String, String)>(
        "SELECT table_owner, table_name FROM all_synonyms
          WHERE owner IN (NVL(:o, USER), 'PUBLIC') AND synonym_name = :t ORDER BY DECODE(owner, 'PUBLIC', 1, 0)",
        &[&owner, &name])?.next().transpose()?)
}

fn table_columns(c: &Connection, owner: &str, table: &str) -> Result<Vec<String>> {
    Ok(c.query_as::<String>("SELECT column_name FROM all_tab_columns WHERE owner = :o AND table_name = :t ORDER BY column_id",
        &[&owner, &table])?.collect::<Result<Vec<_>, _>>()?)
}

/// Column names of a table/view, `name` being `TABLE` or `OWNER.TABLE` (already normalized: unquoted parts
/// upper-cased). Synonyms are followed.
pub fn columns(c: &Connection, name: &str) -> Result<Vec<String>> {
    let (owner, table) = match name.split_once('.') { Some((o, t)) => (Some(o), t), None => (None, name) };
    match resolve(c, owner, table)? {
        Some((o, t)) => table_columns(c, &o, &t),
        None => Ok(vec![]),
    }
}

/// Whether the result of `sql` can be edited: it must select from a single table, and include its ROWID or all
/// columns of a primary key, unique constraint or unique index.
fn edit_info(c: &Connection, sql: &str, columns: &[String]) -> Result<Option<EditInfo>> {
    let Some(q) = common::sql::single_table(sql) else { return Ok(None) };
    let stars = q.items.iter().filter(|i| **i == Item::Star).count();
    let fixed = q.items.len() - stars;
    if stars > 1 || columns.len() < fixed || (stars == 0 && columns.len() != fixed) { return Ok(None); }
    // what each result column is; `*` covers the columns not taken by the other items
    let mut src = vec![];
    for it in &q.items {
        if *it == Item::Star {
            let at = src.len();
            src.extend(columns[at..at + columns.len() - fixed].iter().map(|n| Item::Col(n.clone())));
        } else {
            src.push(it.clone());
        }
    }
    let Some((owner, table)) = resolve(c, q.owner.as_deref(), &q.table)? else { return Ok(None) };
    let tcols = table_columns(c, &owner, &table)?;
    let cols: Vec<Option<String>> = src.iter()
        .map(|s| match s { Item::Col(n) if tcols.contains(n) => Some(n.clone()), _ => None })
        .collect();
    let key = if let Some(i) = src.iter().position(|s| *s == Item::Rowid) {
        vec![(i, "ROWID".to_string())]
    } else {
        let rows = c.query_as::<(String, String, String)>(
            "SELECT kind, name, col FROM (
               SELECT 'P' || c.constraint_type kind, c.constraint_name name, cc.column_name col, cc.position pos
                 FROM all_constraints c JOIN all_cons_columns cc
                   ON cc.owner = c.owner AND cc.constraint_name = c.constraint_name AND cc.table_name = c.table_name
                WHERE c.owner = :o AND c.table_name = :t AND c.constraint_type IN ('P', 'U') AND c.status = 'ENABLED'
               UNION ALL
               SELECT 'Z', i.index_name, ic.column_name, ic.column_position
                 FROM all_indexes i JOIN all_ind_columns ic ON ic.index_owner = i.owner AND ic.index_name = i.index_name
                WHERE i.table_owner = :o2 AND i.table_name = :t2 AND i.uniqueness = 'UNIQUE')
             ORDER BY kind, name, pos", &[&owner, &table, &owner, &table])?
            .collect::<Result<Vec<_>, _>>()?;
        // the first key whose columns are all in the result (a constraint and its index often share a name: a key is
        // its kind and name)
        let mut groups: Vec<((String, String), Vec<String>)> = vec![];
        for (kind, name, col) in rows {
            let id = (kind, name);
            match groups.last_mut() {
                Some((n, cs)) if *n == id => cs.push(col),
                _ => groups.push((id, vec![col])),
            }
        }
        groups.iter()
            .map(|(_, cs)| cs.iter().map(|k| cols.iter().position(|c| c.as_ref() == Some(k)).map(|i| (i, k.clone()))).collect::<Option<Vec<_>>>())
            .find_map(|k| k)
            .unwrap_or_default()
    };
    if key.is_empty() || cols.iter().all(Option::is_none) { return Ok(None); }
    Ok(Some(EditInfo { table: q.table_sql, key, cols }))
}

/// The forms the grid's values are in (as the driver writes dates and numbers): text bound to DATE, TIMESTAMP and
/// NUMBER columns is read in these.
const RAW_NLS: [(&str, &str); 4] = [
    ("NLS_DATE_FORMAT", "YYYY-MM-DD HH24:MI:SS"),
    ("NLS_TIMESTAMP_FORMAT", "YYYY-MM-DD HH24:MI:SS.FF"),
    ("NLS_TIMESTAMP_TZ_FORMAT", "YYYY-MM-DD HH24:MI:SS.FF TZH:TZM"),
    ("NLS_NUMERIC_CHARACTERS", ".,"),
];

fn alter_session<'a>(params: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let set: Vec<String> = params.into_iter().map(|(k, v)| format!("{k} = '{}'", v.replace('\'', "''"))).collect();
    format!("ALTER SESSION SET {}", set.join(" "))
}

/// Runs `f` with the session reading text as dates and numbers in the grid's forms (RAW_NLS), then puts the
/// session's own formats (from its language and territory) back.
fn with_raw_nls<T>(c: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let names: Vec<&str> = RAW_NLS.iter().map(|p| p.0).collect();
    let before = c.query_as::<(String, String)>(
        "SELECT parameter, value FROM nls_session_parameters WHERE parameter IN (:1, :2, :3, :4)",
        &[&names[0], &names[1], &names[2], &names[3]])?.collect::<Result<Vec<_>, _>>()?;
    c.execute(&alter_session(RAW_NLS), &[])?;
    let r = f();
    let restored = c.execute(&alter_session(before.iter().map(|(k, v)| (k.as_str(), v.as_str()))), &[]);
    let r = r?;
    restored?;
    Ok(r)
}

/// Writes changes back: DELETEs, then one UPDATE per edited row, then INSERTs. Every DELETE and UPDATE must hit exactly
/// one row, otherwise all of it is undone (to a savepoint, so other uncommitted work of a manual-commit session is kept).
/// Committed in auto-commit mode.
pub fn save(c: &Connection, r: &SaveReq) -> Result<String> {
    c.execute("SAVEPOINT rustora_save", &[])?;
    // the values come as the grid has them (2026-11-20 14:05:09, 1234.5), whatever the session's language and territory
    let res = with_raw_nls(c, || -> Result<()> {
        for (n, key) in r.deletes.iter().enumerate() {
            let cond = r.key_cols.iter().enumerate().map(|(i, k)| Ok(format!("{} = :{}", ident(k)?, i + 1)))
                .collect::<Result<Vec<_>>>()?;
            let sql = format!("DELETE FROM {} WHERE {}", r.table, cond.join(" AND "));
            let params: Vec<&dyn ToSql> = key.iter().map(|k| k as &dyn ToSql).collect();
            let hit = c.execute(&sql, &params).and_then(|st| st.row_count()).map_err(|e| anyhow::anyhow!("deleted row {}: {e}", n + 1))?;
            if hit != 1 { anyhow::bail!("deleted row {}: {hit} rows matched instead of 1", n + 1); }
        }
        for (n, row) in r.rows.iter().enumerate() {
            // a column edited in two result columns: the last value wins
            let mut set: Vec<&(String, Option<String>)> = vec![];
            for s in &row.set {
                set.retain(|x| x.0 != s.0);
                set.push(s);
            }
            let assign = set.iter().enumerate().map(|(i, (col, _))| Ok(format!("{} = :{}", ident(col)?, i + 1)))
                .collect::<Result<Vec<_>>>()?;
            let cond = r.key_cols.iter().enumerate().map(|(i, k)| Ok(format!("{} = :{}", ident(k)?, set.len() + i + 1)))
                .collect::<Result<Vec<_>>>()?;
            let sql = format!("UPDATE {} SET {} WHERE {}", r.table, assign.join(", "), cond.join(" AND "));
            let params: Vec<&dyn ToSql> = set.iter().map(|s| &s.1 as &dyn ToSql)
                .chain(row.key.iter().map(|k| k as &dyn ToSql)).collect();
            let hit = c.execute(&sql, &params).and_then(|st| st.row_count()).map_err(|e| anyhow::anyhow!("row {}: {e}", n + 1))?;
            if hit != 1 { anyhow::bail!("row {}: {hit} rows matched instead of 1", n + 1); }
        }
        for (n, values) in r.inserts.iter().enumerate() {
            // a column edited in two result columns: the last value wins
            let mut set: Vec<&(String, Option<String>)> = vec![];
            for s in values {
                set.retain(|x| x.0 != s.0);
                set.push(s);
            }
            let names = set.iter().map(|s| ident(&s.0)).collect::<Result<Vec<_>>>()?;
            let binds: Vec<String> = (1..=set.len()).map(|i| format!(":{i}")).collect();
            let sql = format!("INSERT INTO {} ({}) VALUES ({})", r.table, names.join(", "), binds.join(", "));
            let params: Vec<&dyn ToSql> = set.iter().map(|s| &s.1 as &dyn ToSql).collect();
            c.execute(&sql, &params).map_err(|e| anyhow::anyhow!("new row {}: {e}", n + 1))?;
        }
        Ok(())
    });
    let done = save_summary(r);
    match res {
        Ok(()) if r.autocommit => { c.commit()?; Ok(done) }
        Ok(()) => Ok(format!("{done}, not committed")),
        Err(e) => { c.execute("ROLLBACK TO SAVEPOINT rustora_save", &[])?; Err(anyhow::anyhow!("{e}; nothing was saved")) }
    }
}

/// Writes a new text to a CLOB cell's row in its table: an UPDATE by the row's key, committed in auto-commit mode.
/// Returns the text's length in characters.
pub fn write_clob(c: &Connection, r: &LobWriteReq) -> Result<u64> {
    use oracle::sql_type::OracleType;
    let text = String::from_utf8(r.data.clone())?;
    let cond = r.key.iter().enumerate().map(|(i, (k, _))| Ok(format!("{} = :{}", ident(k)?, i + 2)))
        .collect::<Result<Vec<_>>>()?;
    let update = format!("UPDATE {} SET {} = :1 WHERE {}", r.table, ident(&r.column)?, cond.join(" AND "));
    let value = (&text, &OracleType::CLOB);
    let params: Vec<&dyn ToSql> = std::iter::once(&value as &dyn ToSql).chain(r.key.iter().map(|k| &k.1 as &dyn ToSql)).collect();
    c.execute("SAVEPOINT rustora_lob", &[])?;
    // the key values come as the grid has them (dates as 2026-11-20 14:05:09)
    let res = with_raw_nls(c, || -> Result<()> {
        let hit = c.execute(&update, &params)?.row_count()?;
        if hit != 1 { anyhow::bail!("{hit} rows matched instead of 1"); }
        Ok(())
    });
    match res {
        Ok(()) => { if r.autocommit { c.commit()?; } Ok(text.chars().count() as u64) }
        Err(e) => { c.execute("ROLLBACK TO SAVEPOINT rustora_lob", &[])?; Err(e) }
    }
}

/// A column name of the dictionary for a statement: quoted, except ROWID.
fn ident(n: &str) -> Result<String> {
    if n == "ROWID" { Ok(n.to_string()) }
    else if n.contains('"') { Err(anyhow::anyhow!("bad column name {n}")) }
    else { Ok(format!("\"{n}\"")) }
}

/// "2 row(s) saved, 1 inserted, 3 deleted", leaving out what did not happen.
fn save_summary(r: &SaveReq) -> String {
    let mut parts = vec![];
    if !r.rows.is_empty() { parts.push(format!("{} row(s) saved", r.rows.len())); }
    if !r.inserts.is_empty() { parts.push(format!("{} row(s) inserted", r.inserts.len())); }
    if !r.deletes.is_empty() { parts.push(format!("{} row(s) deleted", r.deletes.len())); }
    parts.join(", ")
}

/// Type as written in DDL, from USER_TAB_COLUMNS fields.
fn type_text(t: &str, len: Option<i64>, char_len: Option<i64>, char_used: Option<&str>, prec: Option<i64>, scale: Option<i64>) -> String {
    match t {
        "NUMBER" => match (prec, scale) {
            (None, Some(0)) => "INTEGER".into(),
            (None, _) => "NUMBER".into(),
            (Some(p), Some(0) | None) => format!("NUMBER({p})"),
            (Some(p), Some(s)) => format!("NUMBER({p},{s})"),
        },
        "VARCHAR2" | "CHAR" if char_used == Some("C") => format!("{t}({} CHAR)", char_len.unwrap_or(0)),
        "VARCHAR2" | "CHAR" | "RAW" => format!("{t}({})", len.unwrap_or(0)),
        "NVARCHAR2" | "NCHAR" => format!("{t}({})", char_len.unwrap_or(0)),
        "FLOAT" => prec.map_or("FLOAT".into(), |p| format!("FLOAT({p})")),
        _ => t.to_string(),
    }
}

/// Definition of a table of the current user, `name` as in the dictionary.
pub fn table_def(c: &Connection, name: &str) -> Result<TableDef> {
    let comment = c.query_as::<Option<String>>("SELECT comments FROM user_tab_comments WHERE table_name = :t", &[&name])?
        .next().transpose()?.flatten().unwrap_or_default();
    let pk = c.query_as::<(String, String)>(
        "SELECT c.constraint_name, cc.column_name FROM user_constraints c
           JOIN user_cons_columns cc ON cc.constraint_name = c.constraint_name AND cc.table_name = c.table_name
          WHERE c.table_name = :t AND c.constraint_type = 'P' ORDER BY cc.position", &[&name])?
        .collect::<Result<Vec<_>, _>>()?;
    let rows = c.query(
        "SELECT c.column_name, c.data_type, c.data_length, c.char_length, c.char_used, c.data_precision, c.data_scale,
                c.nullable, c.data_default, cc.comments
           FROM user_tab_columns c
           LEFT JOIN user_col_comments cc ON cc.table_name = c.table_name AND cc.column_name = c.column_name
          WHERE c.table_name = :t ORDER BY c.column_id", &[&name])?;
    let mut columns = vec![];
    for r in rows {
        let r = r?;
        let col: String = r.get(0)?;
        let ty: String = r.get(1)?;
        let char_used: Option<String> = r.get(4)?;
        let name = display_name(&col);
        columns.push(ColumnDef {
            orig: Some(name.clone()),
            name,
            data_type: type_text(&ty, r.get(2)?, r.get(3)?, char_used.as_deref(), r.get(5)?, r.get(6)?),
            nullable: r.get::<_, String>(7)? == "Y",
            default: r.get::<_, Option<String>>(8)?.unwrap_or_default().trim().to_string(),
            comment: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
            pk: pk.iter().any(|p| p.1 == col),
        });
    }
    if columns.is_empty() { anyhow::bail!("table {name} not found"); }
    let (constraints, used) = constraints(c, name)?;
    // the indexes the primary key and unique constraints use (an index's name may differ from its constraint's)
    let (mut indexes, mut key_indexes) = (vec![], vec![]);
    for index in self::indexes(c, name)? {
        match used.iter().find(|(ix, _)| index.orig.as_deref() == Some(display_name(ix).as_str())) {
            Some((_, constraint)) => key_indexes.push(KeyIndex { index, constraint: constraint.clone() }),
            None => indexes.push(index),
        }
    }
    Ok(TableDef {
        name: display_name(name), comment, columns, pk_name: pk.first().map(|p| p.0.clone()).unwrap_or_default(),
        constraints, indexes, storage: storage(c, name)?, key_indexes,
    })
}

/// Facts about a table, view, materialized view, sequence, synonym, database link, Java class or resource (`kind`) of
/// the current user, `name` as in the dictionary, as (label, value)
/// pairs: from USER_OBJECTS, USER_TABLES and its statistics, segments and partitioning, USER_VIEWS or USER_SEQUENCES. Labels are in English, to
/// be translated where they are shown; a value is empty when the dictionary has none (a table never analyzed).
pub fn object_details(c: &Connection, name: &str, kind: &str) -> Result<Vec<(String, String)>> {
    if ["PUBLIC SYNONYM", "PUBLIC DATABASE LINK", "TABLESPACE", "USER", "RECYCLE BIN"].contains(&kind) {
        return database_object_details(c, name, kind);
    }
    let view = kind == "VIEW";
    let mut v: Vec<(String, String)> = vec![];
    let mut put = |label: &str, value: Option<String>| v.push((label.into(), value.unwrap_or_default().trim().to_string()));
    const TIME: &str = "'YYYY-MM-DD HH24:MI:SS'";
    let kind = match kind {
        "VIEW" | "SEQUENCE" | "MATERIALIZED VIEW" | "SYNONYM" | "DATABASE LINK" | "JAVA CLASS" | "JAVA RESOURCE" => kind,
        _ => "TABLE",
    };
    let Some(o) = c.query(&format!(
        "SELECT TO_CHAR(created, {TIME}), TO_CHAR(last_ddl_time, {TIME}), status
           FROM user_objects WHERE object_name = :n AND object_type = :k"), &[&name, &kind])?.next().transpose()? else {
        anyhow::bail!("{} {name} not found", kind.to_lowercase());
    };
    // (a database link's name, with its dots, and a Java name, with its slashes, are shown as they are)
    let raw = kind == "DATABASE LINK" || kind.starts_with("JAVA");
    put("Name", Some(if raw { name.to_string() } else { display_name(name) }));
    put("Created", o.get(0)?);
    put("Last DDL", o.get(1)?);
    put("Status", o.get(2)?);
    if kind.starts_with("JAVA") {
        if kind == "JAVA CLASS" {
            if let Some(j) = c.query("SELECT kind, accessibility, is_abstract, is_final, is_inner, is_debug, source, super, outer
                                        FROM user_java_classes WHERE name = :n", &[&name])?.next().transpose()? {
                let labels = ["Kind", "Accessibility", "Abstract", "Final", "Inner", "Debug", "Source", "Superclass", "Outer class"];
                for (i, label) in labels.iter().enumerate() { put(label, j.get(i)?); }
            }
        }
        return Ok(v);
    }
    if kind == "DATABASE LINK" {
        if let Some(l) = c.query("SELECT username, host FROM user_db_links WHERE db_link = :l", &[&name])?.next().transpose()? {
            put("User", l.get(0)?);
            put("Host", l.get(1)?);
        }
        return Ok(v);
    }
    if kind == "SYNONYM" {
        let Some(s) = c.query("SELECT table_owner, table_name, db_link FROM user_synonyms WHERE synonym_name = :s", &[&name])?
            .next().transpose()? else { return Ok(v) };
        for (label, value) in synonym_target(c, s.get(0)?, s.get(1)?, s.get(2)?)? { put(label, value); }
        return Ok(v);
    }
    if kind == "SEQUENCE" {
        let Some(s) = c.query(
            "SELECT TO_CHAR(min_value), TO_CHAR(max_value), TO_CHAR(increment_by), cycle_flag, order_flag, TO_CHAR(cache_size),
                    TO_CHAR(last_number)
               FROM user_sequences WHERE sequence_name = :s", &[&name])?.next().transpose()? else { return Ok(v) };
        for (i, label) in ["Minimum value", "Maximum value", "Increment by", "Cycle", "Order", "Cache size", "Last number"].iter().enumerate() {
            let value: Option<String> = s.get(i)?;
            // (Y / N flags as the other details' YES / NO)
            put(label, value.map(|x| match x.as_str() { "Y" => "YES".into(), "N" => "NO".into(), _ => x }));
        }
        return Ok(v);
    }
    let comments = if kind == "MATERIALIZED VIEW" { "SELECT comments FROM user_mview_comments WHERE mview_name = :t" }
        else { "SELECT comments FROM user_tab_comments WHERE table_name = :t" };
    put("Comment", c.query_as::<Option<String>>(comments, &[&name])?.next().transpose()?.flatten());
    // a materialized view: how and when it is refreshed; then what its table has, as for a table
    if kind == "MATERIALIZED VIEW" {
        if let Some(m) = c.query(&format!(
            "SELECT refresh_mode, refresh_method, build_mode, fast_refreshable, last_refresh_type, TO_CHAR(last_refresh_date, {TIME}),
                    staleness, compile_state, updatable, rewrite_enabled, TO_CHAR(query_len)
               FROM user_mviews WHERE mview_name = :m"), &[&name])?.next().transpose()? {
            let labels = ["Refresh mode", "Refresh method", "Build mode", "Fast refreshable", "Last refresh type", "Last refresh",
                "Staleness", "Compile state", "Updatable", "Query rewrite", "Query length"];
            for (i, label) in labels.iter().enumerate() {
                let value: Option<String> = m.get(i)?;
                put(label, value.map(|x| match x.as_str() { "Y" => "YES".into(), "N" => "NO".into(), _ => x }));
            }
        }
    }
    let one = |sql: &str| -> Result<Option<String>> { Ok(c.query_as::<Option<String>>(sql, &[&name])?.next().transpose()?.flatten()) };
    if view {
        put("Text length", one("SELECT TO_CHAR(text_length) FROM user_views WHERE view_name = :v")?);
        // WITH READ ONLY and WITH CHECK OPTION are constraints of types O and V
        let yes = |t: &str| -> Result<Option<String>> {
            Ok(Some(if one(&format!("SELECT 'Y' FROM user_constraints WHERE table_name = :v AND constraint_type = '{t}' AND ROWNUM = 1"))?
                .is_some() { "YES" } else { "NO" }.into()))
        };
        put("Read only", yes("O")?);
        put("Check option", yes("V")?);
        put("Triggers", one("SELECT TO_CHAR(COUNT(*)) FROM user_triggers WHERE table_name = :v")?);
        return Ok(v);
    }
    let t = c.query(&format!(
        "SELECT TO_CHAR(num_rows), TO_CHAR(blocks), TO_CHAR(empty_blocks), TO_CHAR(avg_row_len), TO_CHAR(sample_size),
                TO_CHAR(last_analyzed, {TIME}), tablespace_name, logging, partitioned, temporary, iot_type, compression,
                TRIM(degree), row_movement, TRIM(cache), read_only, nested, duration
           FROM user_tables WHERE table_name = :t"), &[&name])?.next().transpose()?;
    let Some(t) = t else { return Ok(v) }; // (an object table, say)
    let text = |i: usize| -> Result<Option<String>> { Ok(t.get::<_, Option<String>>(i)?) };
    put("Rows", text(0)?);
    put("Blocks", text(1)?);
    put("Empty blocks", text(2)?);
    put("Average row length", text(3)?);
    put("Sample size", text(4)?);
    put("Last analyzed", text(5)?);
    put("Statistics stale", one("SELECT stale_stats FROM user_tab_statistics WHERE table_name = :t AND object_type = 'TABLE'")?);
    let bytes = c.query_as::<Option<i64>>("SELECT SUM(bytes) FROM user_segments WHERE segment_name = :t AND segment_type LIKE 'TABLE%'",
        &[&name])?.next().transpose()?.flatten();
    put("Size", bytes.map(|b| size_shown(b as u64)));
    put("Tablespace", text(6)?);
    put("Logging", text(7)?);
    let partitioned = text(8)?;
    put("Partitioned", partitioned.clone());
    if partitioned.as_deref() == Some("YES") {
        if let Some(p) = c.query("SELECT partitioning_type, subpartitioning_type, TO_CHAR(partition_count) FROM user_part_tables WHERE table_name = :t",
            &[&name])?.next().transpose()? {
            let sub: Option<String> = p.get(1)?;
            let how: Option<String> = p.get(0)?;
            put("Partitioning", how.map(|h| match sub.as_deref() { Some(s) if s != "NONE" => format!("{h} / {s}"), _ => h }));
            put("Partitions", p.get(2)?);
        }
    }
    let temporary = text(9)?;
    put("Temporary", match (temporary.as_deref(), text(17)?) {
        (Some("Y"), Some(d)) => Some(format!("YES ({})", d.trim_start_matches("SYS$"))),
        (Some("Y"), None) => Some("YES".into()),
        _ => Some("NO".into()),
    });
    put("Index-organized", Some(if text(10)?.is_some() { "YES" } else { "NO" }.into()));
    put("Compression", text(11)?);
    put("Parallel degree", text(12)?);
    put("Row movement", text(13)?);
    put("Cache", text(14)?.map(|c| if c == "Y" { "YES".into() } else if c == "N" { "NO".into() } else { c }));
    put("Read only", text(15)?);
    put("Nested", text(16)?);
    put("Indexes", one("SELECT TO_CHAR(COUNT(*)) FROM user_indexes WHERE table_name = :t")?);
    put("Triggers", one("SELECT TO_CHAR(COUNT(*)) FROM user_triggers WHERE table_name = :t")?);
    Ok(v)
}

/// A size in bytes, as `12.5 MB (13107200 bytes)`.
/// A synonym's target (owner, object, database link) as Details rows.
fn synonym_target(c: &Connection, owner: Option<String>, object: String, link: Option<String>) -> Result<Vec<(&'static str, Option<String>)>> {
    let mut v = vec![];
    let mut target = match &owner { Some(o) => format!("{}.{}", display_name(o), display_name(&object)), None => display_name(&object) };
    if let Some(l) = &link { target += &format!("@{l}"); }
    v.push(("Target", Some(target)));
    v.push(("Database link", link.clone()));
    // the object it stands for, when it is in this database and can be seen (another synonym's target is not followed)
    if link.is_none() {
        let found = c.query("SELECT object_type, status FROM all_objects WHERE owner = :o AND object_name = :n AND object_type NOT IN
                ('PACKAGE BODY', 'TYPE BODY', 'TABLE PARTITION', 'INDEX PARTITION') ORDER BY object_type",
            &[&owner.unwrap_or_default(), &object])?.next().transpose()?;
        match found {
            Some(t) => { v.push(("Target type", t.get(0)?)); v.push(("Target status", t.get(1)?)); }
            // (not there, or not visible to this user: shown as a dash)
            None => v.push(("Target type", None)),
        }
    }
    Ok(v)
}

/// Details of the database's objects, which are no user's: a public synonym or database link, a tablespace, a user,
/// an object in the current user's recycle bin (labels in English). What needs access to DBA views (a tablespace's
/// size, another user's account) is left out without it.
fn database_object_details(c: &Connection, name: &str, kind: &str) -> Result<Vec<(String, String)>> {
    const TIME: &str = "'YYYY-MM-DD HH24:MI:SS'";
    let mut v: Vec<(String, String)> = vec![];
    let mut put = |label: &str, value: Option<String>| v.push((label.into(), value.unwrap_or_default().trim().to_string()));
    let not_found = || anyhow::anyhow!("{} {name} not found", kind.to_lowercase());
    // (a query of a DBA view fails without access to it: its rows are then left out)
    let first = |sql: &str, name: &str| c.query(sql, &[&name]).ok().and_then(|mut r| r.next()).and_then(|r| r.ok());
    match kind {
        "PUBLIC DATABASE LINK" => {
            // (not in ALL_OBJECTS, which lists only the user's own database links)
            let l = c.query(&format!("SELECT TO_CHAR(created, {TIME}), username, host FROM all_db_links WHERE owner = 'PUBLIC' AND db_link = :l"),
                &[&name])?.next().transpose()?.ok_or_else(not_found)?;
            put("Name", Some(name.to_string()));
            put("Created", l.get(0)?);
            put("User", l.get(1)?);
            put("Host", l.get(2)?);
        }
        "PUBLIC SYNONYM" => {
            let o = c.query(&format!("SELECT TO_CHAR(created, {TIME}), TO_CHAR(last_ddl_time, {TIME}), status FROM all_objects
                    WHERE owner = 'PUBLIC' AND object_name = :n AND object_type = 'SYNONYM'"), &[&name])?.next().transpose()?.ok_or_else(not_found)?;
            put("Name", Some(name.to_string()));
            put("Created", o.get(0)?);
            put("Last DDL", o.get(1)?);
            put("Status", o.get(2)?);
            if let Some(s) = c.query("SELECT table_owner, table_name, db_link FROM all_synonyms WHERE owner = 'PUBLIC' AND synonym_name = :s",
                &[&name])?.next().transpose()? {
                for (label, value) in synonym_target(c, s.get(0)?, s.get(1)?, s.get(2)?)? { put(label, value); }
            }
        }
        "TABLESPACE" => {
            let t = c.query("SELECT status, contents, TO_CHAR(block_size), logging, extent_management, allocation_type,
                    segment_space_management, bigfile FROM user_tablespaces WHERE tablespace_name = :t", &[&name])?
                .next().transpose()?.ok_or_else(not_found)?;
            put("Name", Some(name.to_string()));
            let labels = ["Status", "Contents", "Block size", "Logging", "Extent management", "Allocation type",
                "Segment space management", "Bigfile"];
            for (i, label) in labels.iter().enumerate() { put(label, t.get(i)?); }
            let temp = t.get::<_, Option<String>>(1)?.as_deref() == Some("TEMPORARY");
            let files = if temp { "dba_temp_files" } else { "dba_data_files" };
            if let Some(f) = first(&format!("SELECT COUNT(*), SUM(bytes), SUM(GREATEST(maxbytes, bytes)) FROM {files} WHERE tablespace_name = :t"), name) {
                let (n, size, max): (u64, Option<u64>, Option<u64>) = (f.get(0)?, f.get(1)?, f.get(2)?);
                put("Data files", Some(n.to_string()));
                put("Size", size.map(size_shown));
                put("Max size", max.map(size_shown));
                if !temp {
                    if let Some(free) = first("SELECT SUM(bytes) FROM dba_free_space WHERE tablespace_name = :t", name) {
                        let free: Option<u64> = free.get(0)?;
                        put("Used", size.map(|s| size_shown(s.saturating_sub(free.unwrap_or(0)))));
                        put("Free", Some(size_shown(free.unwrap_or(0))));
                    }
                }
            }
            if let Some(q) = first("SELECT bytes, max_bytes FROM user_ts_quotas WHERE tablespace_name = :t", name) {
                let (used, max): (u64, i64) = (q.get(0)?, q.get(1)?);
                put("Your usage", Some(size_shown(used)));
                put("Your quota", Some(if max < 0 { "UNLIMITED".into() } else { size_shown(max as u64) }));
            }
            if let Some(u) = c.query("SELECT default_tablespace, temporary_tablespace FROM user_users", &[])?.next().transpose()? {
                let (d, tmp): (Option<String>, Option<String>) = (u.get(0)?, u.get(1)?);
                let yes = d.as_deref() == Some(name) || tmp.as_deref() == Some(name);
                put("Your default", Some(if yes { "YES" } else { "NO" }.into()));
            }
        }
        "USER" => {
            let u = c.query(&format!("SELECT TO_CHAR(user_id), TO_CHAR(created, {TIME}) FROM all_users WHERE username = :u"), &[&name])?
                .next().transpose()?.ok_or_else(not_found)?;
            put("Name", Some(name.to_string()));
            put("User ID", u.get(0)?);
            put("Created", u.get(1)?);
            // the account: any user's with access to DBA_USERS, else the current user's own
            let cols = format!("account_status, TO_CHAR(lock_date, {TIME}), TO_CHAR(expiry_date, {TIME}), default_tablespace, temporary_tablespace");
            let account = first(&format!("SELECT {cols}, profile FROM dba_users WHERE username = :u"), name)
                .or_else(|| first(&format!("SELECT {cols}, NULL FROM user_users WHERE username = :u"), name));
            if let Some(a) = account {
                let labels = ["Account status", "Locked", "Expires", "Default tablespace", "Temporary tablespace", "Profile"];
                for (i, label) in labels.iter().enumerate() { put(label, a.get(i)?); }
            }
            if let Some(n) = first("SELECT TO_CHAR(COUNT(*)) FROM all_objects WHERE owner = :u", name) { put("Objects you can see", n.get(0)?); }
        }
        _ => {
            // RECYCLE BIN
            let n = recycle_name(name);
            let r = c.query("SELECT original_name, type, operation, ts_name, createtime, droptime, TO_CHAR(dropscn), partition_name,
                    can_undrop, can_purge, TO_CHAR(space) FROM user_recyclebin WHERE object_name = :n", &[&n])?
                .next().transpose()?.ok_or_else(|| anyhow::anyhow!("{n} is not in the recycle bin"))?;
            let labels = ["Original name", "Type", "Operation", "Tablespace", "Created", "Dropped", "Drop SCN", "Partition",
                "Can be restored", "Can be purged", "Space (blocks)"];
            for (i, label) in labels.iter().enumerate() { put(label, r.get(i)?); }
            put("Name in recycle bin", Some(n.to_string()));
        }
    }
    Ok(v)
}

fn size_shown(b: u64) -> String {
    let (n, u) = [(1u64 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")].into_iter().find(|(m, _)| b >= *m).unwrap_or((1, ""));
    if u.is_empty() { format!("{b} bytes") } else { format!("{:.1} {u} ({b} bytes)", b as f64 / n as f64) }
}

/// The triggers of a table or view of the current user, `name` as in the dictionary, with their DDL.
pub fn table_triggers(c: &Connection, name: &str) -> Result<Vec<TriggerInfo>> {
    // name, type, event, status, WHEN, object status
    type Row = (String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
    let rows = c.query_as::<Row>(
        "SELECT t.trigger_name, t.trigger_type, t.triggering_event, t.status, t.when_clause, o.status
           FROM user_triggers t
           LEFT JOIN user_objects o ON o.object_name = t.trigger_name AND o.object_type = 'TRIGGER'
          WHERE t.table_name = :t AND t.base_object_type IN ('TABLE', 'VIEW')
          ORDER BY t.trigger_name", &[&name])?;
    let mut out = vec![];
    for r in rows {
        let (name, timing, event, status, when, valid) = r?;
        // (without the privilege DBMS_METADATA needs, the trigger is listed without its DDL)
        let ddl = c.query_row_as::<String>("SELECT DBMS_METADATA.GET_DDL('TRIGGER', :1) FROM dual", &[&name])
            .map(|t| t.trim().to_string()).unwrap_or_else(|e| format!("-- {e}"));
        let text = |v: Option<String>| v.unwrap_or_default().trim().to_string();
        out.push(TriggerInfo { name, timing: text(timing), event: text(event), status: text(status), when: text(when),
            valid: text(valid), ddl });
    }
    Ok(out)
}

/// Storage settings of a table from USER_TABLES (fields Oracle leaves NULL, e.g. with automatic segment space
/// management, stay empty); none for a view.
fn storage(c: &Connection, table: &str) -> Result<StorageDef> {
    let Some(r) = c.query(
        "SELECT tablespace_name, pct_free, pct_used, ini_trans, freelists, freelist_groups, logging, buffer_pool,
                initial_extent, next_extent, min_extents, max_extents, pct_increase, compression, compress_for, TRIM(degree)
           FROM user_tables WHERE table_name = :t", &[&table])?.next().transpose()? else { return Ok(StorageDef::default()) };
    let num = |i: usize| -> Result<String> { Ok(r.get::<_, Option<i64>>(i)?.map(|n| n.to_string()).unwrap_or_default()) };
    let text = |i: usize| -> Result<String> { Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default()) };
    let size = |i: usize| -> Result<String> { Ok(r.get::<_, Option<i64>>(i)?.map(|n| size_text(n as u64)).unwrap_or_default()) };
    let max = r.get::<_, Option<i64>>(11)?;
    Ok(StorageDef {
        tablespace: text(0).map(|t| if t.is_empty() { t } else { display_name(&t) })?,
        pct_free: num(1)?, pct_used: num(2)?, ini_trans: num(3)?, freelists: num(4)?, freelist_groups: num(5)?,
        logging: text(6)?,
        buffer_pool: text(7)?,
        initial: size(8)?, next: size(9)?, min_extents: num(10)?,
        // MAXEXTENTS UNLIMITED is stored as 2147483645
        max_extents: match max { Some(n) if n >= 2147483645 => "UNLIMITED".into(), Some(n) => n.to_string(), None => String::new() },
        pct_increase: num(12)?,
        compression: match (text(13)?.as_str(), text(14)?.as_str()) {
            ("ENABLED", "BASIC") => "BASIC".into(),
            ("ENABLED", "ADVANCED" | "OLTP") => "ADVANCED".into(),
            ("DISABLED", _) => "NONE".into(),
            _ => String::new(), // other kinds (e.g. hybrid columnar) are left alone
        },
        parallel: match text(15)?.as_str() { "1" => "NONE".into(), d => d.to_string() },
    })
}

/// The name of an index backing a primary key or unique constraint, and the constraint's (in the editor's form).
type KeyIndexName = (String, String);

/// Unique, check and foreign key constraints of a table, and the indexes that back its primary key and unique
/// constraints, each with the constraint's name. NOT NULL checks are left out (they are the columns' Not null flag).
fn constraints(c: &Connection, table: &str) -> Result<(Vec<ConstraintDef>, Vec<KeyIndexName>)> {
    let cols = |owner: &str, name: &str| -> Result<String> {
        let v = c.query_as::<String>(
            "SELECT column_name FROM all_cons_columns WHERE owner = :o AND constraint_name = :n ORDER BY position",
            &[&owner, &name])?.collect::<Result<Vec<_>, _>>()?;
        Ok(v.iter().map(|n| display_name(n)).collect::<Vec<_>>().join(", "))
    };
    let rows = c.query(
        "SELECT constraint_name, constraint_type, search_condition, generated, r_owner, r_constraint_name, delete_rule,
                index_name, USER
           FROM user_constraints WHERE table_name = :t AND constraint_type IN ('P', 'U', 'C', 'R')
          ORDER BY DECODE(constraint_type, 'U', 1, 'R', 2, 3), constraint_name", &[&table])?;
    let (mut v, mut key_indexes) = (vec![], vec![]);
    for r in rows {
        let r = r?;
        let (name, kind): (String, String) = (r.get(0)?, r.get(1)?);
        let user: String = r.get(8)?;
        if let Some(ix) = r.get::<_, Option<String>>(7)? { key_indexes.push((ix, display_name(&name))); }
        let mut d = ConstraintDef { orig: Some(display_name(&name)), name: display_name(&name), ..Default::default() };
        match kind.as_str() {
            "U" => { d.kind = ConKind::Unique; d.columns = cols(&user, &name)?; }
            "C" => {
                let cond = r.get::<_, Option<String>>(2)?.unwrap_or_default();
                if r.get::<_, String>(3)? == "GENERATED NAME" && cond.trim_end().ends_with("IS NOT NULL") { continue; }
                d.kind = ConKind::Check;
                d.condition = cond.trim().to_string();
            }
            "R" => {
                let (r_owner, r_name): (String, String) = (r.get(4)?, r.get(5)?);
                let r_table = c.query_row_as::<String>(
                    "SELECT table_name FROM all_constraints WHERE owner = :o AND constraint_name = :n", &[&r_owner, &r_name])?;
                d.kind = ConKind::Foreign;
                d.columns = cols(&user, &name)?;
                d.ref_table = if r_owner == user { display_name(&r_table) } else { format!("{}.{}", display_name(&r_owner), display_name(&r_table)) };
                d.ref_columns = cols(&r_owner, &r_name)?;
                d.on_delete = match r.get::<_, Option<String>>(6)?.as_deref() { Some(x @ ("CASCADE" | "SET NULL")) => x.into(), _ => String::new() };
            }
            _ => continue, // the primary key is edited with the columns
        }
        v.push(d);
    }
    Ok((v, key_indexes))
}

/// Normal (B-tree, maybe function-based or reversed) indexes of a table.
fn indexes(c: &Connection, table: &str) -> Result<Vec<IndexDef>> {
    let idx = c.query_as::<(String, String)>(
        "SELECT index_name, uniqueness FROM user_indexes WHERE table_name = :t AND index_type LIKE '%NORMAL%' ORDER BY index_name",
        &[&table])?.collect::<Result<Vec<_>, _>>()?;
    let mut v = vec![];
    for (name, uniqueness) in idx {
        let rows = c.query(
            "SELECT ic.column_name, ic.descend, ie.column_expression
               FROM user_ind_columns ic
               LEFT JOIN user_ind_expressions ie ON ie.index_name = ic.index_name AND ie.column_position = ic.column_position
              WHERE ic.index_name = :n ORDER BY ic.column_position", &[&name])?;
        let mut cols = vec![];
        for r in rows {
            let r = r?;
            let col: String = r.get(0)?;
            // expression columns (function-based and DESC indexes) have a system name and the expression
            let mut item = match r.get::<_, Option<String>>(2)? {
                Some(e) => {
                    let e = e.trim().to_string();
                    let inner = e.trim_matches('"');
                    if e.starts_with('"') && e.ends_with('"') && display_name(inner) == inner { inner.to_string() } else { e }
                }
                None => display_name(&col),
            };
            if r.get::<_, String>(1)? == "DESC" { item += " DESC"; }
            cols.push(item);
        }
        v.push(IndexDef { orig: Some(display_name(&name)), name: display_name(&name), unique: uniqueness == "UNIQUE", columns: cols.join(", ") });
    }
    Ok(v)
}

/// Runs statements in order, stopping at the first failure. DDL commits by itself; DML is committed at the end.
pub fn exec_all(c: &Connection, stmts: &[String]) -> Result<String> {
    for (i, s) in stmts.iter().enumerate() {
        c.execute(s, &[]).map_err(|e| anyhow::anyhow!("statement {} of {} failed: {e}\n{s}", i + 1, stmts.len()))?;
    }
    c.commit()?;
    Ok(format!("{} statement(s) executed", stmts.len()))
}

/// Lines of the current user's stored code (USER_SOURCE: packages, procedures, functions, triggers, types) and
/// views that contain `r.text`, at most 1000. Lines are searched one by one, so text spanning lines is not found.
pub fn search_source(c: &Connection, r: &SearchReq) -> Result<SearchResp> {
    const MAX: usize = 1000;
    if r.text.trim().is_empty() { anyhow::bail!("nothing to search for"); }
    let sql = if r.match_case {
        "SELECT type, name, line, text FROM user_source WHERE INSTR(text, :q) > 0 ORDER BY type, name, line"
    } else {
        "SELECT type, name, line, text FROM user_source WHERE INSTR(UPPER(text), UPPER(:q)) > 0 ORDER BY type, name, line"
    };
    let (mut hits, mut truncated) = (vec![], false);
    for row in c.query_as::<(String, String, i64, Option<String>)>(sql, &[&r.text])? {
        if hits.len() >= MAX { truncated = true; break; }
        let (kind, name, line, text) = row?;
        hits.push(SourceHit { kind, name, line: line as usize, text: text.unwrap_or_default().trim_end().to_string() });
    }
    // view text is a LONG, which SQL cannot search: it is searched here
    let fold = |s: &str| if r.match_case { s.to_string() } else { s.to_uppercase() };
    let q = fold(&r.text);
    'views: for row in c.query_as::<(String, Option<String>)>("SELECT view_name, text FROM user_views ORDER BY view_name", &[])? {
        let (name, text) = row?;
        for (i, l) in text.unwrap_or_default().lines().enumerate() {
            if !fold(l).contains(&q) { continue; }
            if hits.len() >= MAX { truncated = true; break 'views; }
            hits.push(SourceHit { kind: "VIEW".into(), name: name.clone(), line: i + 1, text: l.trim_end().to_string() });
        }
    }
    Ok(SearchResp { hits, truncated })
}

/// What a column holds, for the grid's regional formats.
fn col_kind(t: &oracle::sql_type::OracleType) -> common::regional::ColKind {
    use oracle::sql_type::OracleType as T;
    match t {
        T::Number(..) | T::Float(_) | T::BinaryFloat | T::BinaryDouble | T::Int64 | T::UInt64 => ColKind::Number,
        T::Date => ColKind::Date,
        T::Timestamp(_) | T::TimestampTZ(_) | T::TimestampLTZ(_) => ColKind::Timestamp,
        T::BLOB => ColKind::Blob,
        T::CLOB | T::NCLOB => ColKind::Clob,
        _ => ColKind::Other,
    }
}

/// A BLOB of a fetched row, to read its content later (see `Cursor::read_lob`).
struct Lob(oracle::sql_type::Blob);
// SAFETY: the locator is only an ODPI-C handle. rust-oracle creates its context in threaded mode
// (DPI_MODE_CREATE_THREADED), in which ODPI-C handles may be used from any thread; the cursor that owns it is only
// used by one thread at a time (it is kept in a Mutex), like the result set beside it.
unsafe impl Send for Lob {}

/// A fetched row: its cells, and the locators of its BLOB cells by column.
type FetchedRow = (Vec<Option<String>>, Vec<(usize, Lob)>);

/// An open query whose remaining rows can be fetched page by page. It also keeps the BLOBs of the rows fetched so
/// far, by row and column: the grid shows their size, and their content is read when asked for.
pub struct Cursor {
    rs: oracle::ResultSet<'static, oracle::Row>,
    columns: usize,
    /// The BLOB columns.
    blobs: Vec<bool>,
    /// The row read ahead to know whether there are more.
    next: Option<FetchedRow>,
    /// Rows handed out so far.
    done: usize,
    lobs: HashMap<(usize, usize), Lob>,
}

impl Cursor {
    /// Up to `n` more rows, and whether there are rows after them.
    pub fn fetch(&mut self, n: usize) -> Result<(Vec<Vec<Option<String>>>, bool)> {
        let mut rows: Vec<FetchedRow> = self.next.take().into_iter().collect();
        while rows.len() < n + 1 {
            let Some(r) = self.rs.next() else { break };
            let r = r?;
            let mut lobs = vec![];
            let mut cells = Vec::with_capacity(self.columns);
            for (i, &blob) in self.blobs.iter().enumerate() {
                cells.push(if blob {
                    // a BLOB's size only: the content is read in parts when it is viewed
                    match r.get::<_, Option<oracle::sql_type::Blob>>(i)? {
                        Some(b) => {
                            let size = b.size()?;
                            lobs.push((i, Lob(b)));
                            Some(size.to_string())
                        }
                        None => None,
                    }
                } else {
                    r.get::<_, Option<String>>(i).ok().flatten()
                });
            }
            rows.push((cells, lobs));
        }
        if rows.len() > n { self.next = rows.pop(); }
        let mut out = Vec::with_capacity(rows.len());
        for (cells, lobs) in rows {
            for (c, l) in lobs { self.lobs.insert((self.done, c), l); }
            self.done += 1;
            out.push(cells);
        }
        Ok((out, self.next.is_some()))
    }

    /// Whether the cursor is still needed: it has rows to fetch, or BLOBs to read or write (one that is NULL, too).
    pub fn keep(&self) -> bool { self.next.is_some() || self.done > 0 && self.blobs.contains(&true) }

    /// Writes a new value to a BLOB cell's row in its table (a CLOB's: `write_clob`), and keeps the new value's locator for the cell. Returns
    /// the new size.
    pub fn write_lob(&mut self, c: &Connection, r: &LobWriteReq) -> Result<u64> {
        use oracle::sql_type::{Blob, OracleType};
        let cond = r.key.iter().enumerate().map(|(i, (k, _))| Ok(format!("{} = :{}", ident(k)?, i + 2)))
            .collect::<Result<Vec<_>>>()?;
        let col = ident(&r.column)?;
        let update = format!("UPDATE {} SET {col} = :1 WHERE {}", r.table, cond.join(" AND "));
        let data = (&r.data, &OracleType::BLOB);
        let keys: Vec<&dyn ToSql> = r.key.iter().map(|k| &k.1 as &dyn ToSql).collect();
        let params: Vec<&dyn ToSql> = std::iter::once(&data as &dyn ToSql).chain(keys.iter().copied()).collect();
        c.execute("SAVEPOINT rustora_lob", &[])?;
        // the key values come as the grid has them (dates as 2026-11-20 14:05:09)
        let res = with_raw_nls(c, || -> Result<Option<Blob>> {
            let hit = c.execute(&update, &params)?.row_count()?;
            if hit != 1 { anyhow::bail!("{hit} rows matched instead of 1"); }
            // the new value, for reading it again later
            let select = format!("SELECT {col} FROM {} WHERE {}", r.table,
                r.key.iter().enumerate().map(|(i, (k, _))| Ok(format!("{} = :{}", ident(k)?, i + 1))).collect::<Result<Vec<_>>>()?.join(" AND "));
            let row = c.statement(&select).lob_locator().build()?.query_row(&keys)?;
            Ok(row.get::<_, Option<Blob>>(0)?)
        });
        match res {
            Ok(b) => {
                if r.autocommit { c.commit()?; }
                let size = match b {
                    Some(b) => { let n = b.size()?; self.lobs.insert((r.row, r.col), Lob(b)); n }
                    None => { self.lobs.remove(&(r.row, r.col)); 0 }
                };
                Ok(size)
            }
            Err(e) => { c.execute("ROLLBACK TO SAVEPOINT rustora_lob", &[])?; Err(e) }
        }
    }

    /// Up to `len` bytes of the BLOB in row `row`, column `col` (0-based, of all rows fetched), from byte `offset`.
    pub fn read_lob(&mut self, row: usize, col: usize, offset: u64, len: usize) -> Result<common::LobChunk> {
        use std::io::{Read, Seek, SeekFrom};
        let Lob(b) = self.lobs.get_mut(&(row, col)).ok_or_else(|| anyhow::anyhow!("no BLOB at row {}, column {}", row + 1, col + 1))?;
        let size = b.size()?;
        let len = len.min(size.saturating_sub(offset) as usize);
        let mut data = vec![0; len];
        b.seek(SeekFrom::Start(offset))?;
        let mut got = 0;
        while got < len {
            let n = b.read(&mut data[got..])?;
            if n == 0 { break; }
            got += n;
        }
        data.truncate(got);
        Ok(common::LobChunk { size, data })
    }
}

/// Whether the session has a transaction open (uncommitted changes or row locks).
pub fn open_tx(c: &Connection) -> Result<bool> {
    Ok(c.query_row_as::<Option<String>>("SELECT DBMS_TRANSACTION.LOCAL_TRANSACTION_ID FROM dual", &[])?.is_some())
}

/// Interrupts the call running on the connection (from another thread): it fails with ORA-01013, and the session
/// stays usable.
pub fn cancel(c: &Connection) -> Result<()> {
    c.break_execution()?;
    Ok(())
}

/// Commits or rolls back the session's transaction.
pub fn end_tx(c: &Connection, commit: bool) -> Result<()> {
    if commit { c.commit()? } else { c.rollback()? }
    Ok(())
}

/// Runs a statement (committing it in auto-commit mode) and reports whether a transaction is open afterwards, and, when
/// `r.output` asks for it, what the statement printed with DBMS_OUTPUT. A failed statement is an error, unless it
/// printed something first: then it is a `RunResp::Failed` with that output.
pub fn run_out(c: &Connection, r: &RunReq) -> Result<(RunOut, Option<Cursor>)> {
    let on = if r.output { collect_printed(c) } else { Ok(()) };
    let res = run(c, &r.sql, r.page, r.autocommit, &r.filter, &r.order, &r.binds);
    let mut out = Output::default();
    let read = on.and_then(|()| if r.output { printed(c, &mut out) } else { Ok(()) });
    // (a database that is not open has no DBMS_OUTPUT: nothing to tell about)
    let output_error = read.err().map(|e| e.to_string()).filter(|e| !e.contains("ORA-01219"));
    let (resp, cur) = match res {
        // (when the output was not read either, the statement's own error is what matters)
        Err(e) if !out.lines.is_empty() => (RunResp::Failed(e.to_string()), None),
        res => res?,
    };
    Ok((RunOut { resp, open_tx: open_tx(c)?, output: out.lines, output_cut: out.cut, output_error }, cur))
}

/// DBMS_OUTPUT returned for one statement: bytes and lines at most (a runaway loop can print without end).
const OUTPUT_BYTES: usize = 5_000_000;
const OUTPUT_LINES: usize = 100_000;

/// Has the session collect what it prints from here on. What is left there from before is dropped: printed by a trigger
/// the grid's Save fired, say, or past the limits above.
fn collect_printed(c: &Connection) -> Result<()> {
    c.execute(
        "DECLARE l VARCHAR2(32767); s INTEGER;
         BEGIN
           DBMS_OUTPUT.ENABLE(NULL);
           LOOP DBMS_OUTPUT.GET_LINE(l, s); EXIT WHEN s = 1; END LOOP;
         END;", &[])?;
    Ok(())
}

/// Takes the lines the session printed with DBMS_OUTPUT, up to the limits above.
fn printed(c: &Connection, out: &mut Output) -> Result<()> {
    loop {
        let (text, long, done) = read_printed(c)?;
        out.add(&text, long);
        if done || out.cut { return Ok(()); }
    }
}

/// The next lines in DBMS_OUTPUT's buffer, each ended by a line feed, as many as one VARCHAR2 takes; then the line that
/// did not fit, if one was read (it may be 32767 bytes long itself); and whether the buffer is empty now.
///
/// Both come in pieces of 8000 characters, at most 32000 bytes each. The driver would bind a longer text as a temporary
/// LOB, which this statement, cached and run after every other, is better off without.
fn read_printed(c: &Connection) -> Result<(String, Option<String>, bool)> {
    use oracle::sql_type::OracleType;
    const TEXT: [&str; 4] = ["o1", "o2", "o3", "o4"];
    const LONG: [&str; 5] = ["l1", "l2", "l3", "l4", "l5"];
    let piece = OracleType::Varchar2(8000);
    let mut binds: Vec<(&str, &dyn ToSql)> = TEXT.iter().chain(&LONG).map(|n| (*n, &piece as &dyn ToSql)).collect();
    binds.push(("s", &OracleType::Int64));
    let st = c.execute_named(
        "DECLARE l VARCHAR2(32767); s INTEGER; b VARCHAR2(32767);
         BEGIN
           LOOP
             DBMS_OUTPUT.GET_LINE(l, s);
             EXIT WHEN s = 1 OR NVL(LENGTHB(b), 0) + NVL(LENGTHB(l), 0) > 31999;
             b := b || l || CHR(10);
           END LOOP;
           IF s = 1 THEN l := NULL; END IF;
           :o1 := SUBSTR(b, 1, 8000); :o2 := SUBSTR(b, 8001, 8000); :o3 := SUBSTR(b, 16001, 8000); :o4 := SUBSTR(b, 24001, 8000);
           :l1 := SUBSTR(l, 1, 8000); :l2 := SUBSTR(l, 8001, 8000); :l3 := SUBSTR(l, 16001, 8000); :l4 := SUBSTR(l, 24001, 8000);
           :l5 := SUBSTR(l, 32001, 8000);
           :s := s;
         END;", &binds)?;
    let joined = |names: &[&str]| names.iter().map(|n| Ok(st.bind_value::<_, Option<String>>(*n)?.unwrap_or_default())).collect::<Result<String>>();
    let (text, long) = (joined(&TEXT)?, joined(&LONG)?);
    Ok((text, (!long.is_empty()).then_some(long), st.bind_value::<_, i64>("s")? != 0))
}

/// The lines printed, up to the limits.
#[derive(Default)]
struct Output { lines: Vec<String>, bytes: usize, cut: bool }

impl Output {
    /// Adds lines, each ended by a line feed, and one more. (A printed line with line feeds in it becomes several.)
    fn add(&mut self, text: &str, long: Option<String>) {
        for l in text.split_terminator('\n').chain(long.iter().flat_map(|l| l.split('\n'))) {
            if self.lines.len() >= OUTPUT_LINES || self.bytes >= OUTPUT_BYTES { self.cut = true; return; }
            self.bytes += l.len();
            self.lines.push(l.trim_end_matches('\r').to_string());
        }
    }
}

/// Bind variables' values as typed values for the driver: text as it is, a number as NUMBER, a date as DATE.
fn bind_values(binds: &Binds) -> Result<Vec<(&str, Box<dyn oracle::sql_type::ToSql + '_>)>> {
    use oracle::sql_type::{OracleType, Timestamp, ToSql};
    binds.iter().map(|(name, v, kind)| {
        let value: Box<dyn ToSql> = match kind {
            BindKind::Text | BindKind::Expression => Box::new(v.clone()),
            BindKind::Number => {
                // (checked here, for a message that names the variable)
                if let Some(n) = v.as_deref().filter(|n| n.trim().parse::<f64>().is_err()) {
                    anyhow::bail!("the value of :{name} is not a number: {n}");
                }
                Box::new(Typed(v.as_ref().map(|n| n.trim().to_string()), OracleType::Number(0, -127)))
            }
            BindKind::Date => {
                let ts = match v.as_deref().map(str::trim) {
                    None => None,
                    Some(d) => {
                        let p = common::regional::date_parts(d).ok_or_else(|| anyhow::anyhow!("the value of :{name} is not a date: {d}"))?;
                        Some(Timestamp::new(p.0, p.1, p.2, p.3, p.4, p.5, 0)?)
                    }
                };
                Box::new(Typed(ts, OracleType::Date))
            }
        };
        Ok((name.as_str(), value))
    }).collect()
}

/// A value bound as the given Oracle type (the driver's own pair takes only references).
struct Typed<T>(T, oracle::sql_type::OracleType);

impl<T: oracle::sql_type::ToSql> oracle::sql_type::ToSql for Typed<T> {
    fn oratype(&self, _: &Connection) -> oracle::Result<oracle::sql_type::OracleType> { Ok(self.1.clone()) }
    fn to_sql(&self, val: &mut oracle::SqlValue) -> oracle::Result<()> { self.0.to_sql(val) }
}

/// Runs a statement. A query returns its first `page` rows, and its cursor when it has more. Other statements are
/// committed in auto-commit mode. A query's rows can be filtered and sorted (`filter`, `order`). `binds` gives the
/// values of its bind variables, by name.
pub fn run(c: &Connection, sql: &str, page: usize, autocommit: bool, filter: &str, order: &str, binds: &Binds)
    -> Result<(RunResp, Option<Cursor>)> {
    // parameters given as expressions go into the text; the others are bound
    let (sql, binds) = common::sql::with_expressions(sql, binds);
    let (sql, binds) = (sql.as_str(), &binds);
    let typed = bind_values(binds)?;
    let named: Vec<(&str, &dyn oracle::sql_type::ToSql)> = typed.iter().map(|(n, v)| (*n, v.as_ref())).collect();
    // (comments before or after the statement would hide its first word, and its closing `;` or `/`)
    let t = common::sql::without_edge_comments(sql).trim_end_matches('/').trim();
    if t.is_empty() { anyhow::bail!("nothing to run: the text is only comments"); }
    let l = t.to_lowercase();
    if l.starts_with("select") || l.starts_with("with") {
        // `filter` and `order` wrap the query; its rows still come from the same table, so editing is decided on the original
        let filtered = (!filter.trim().is_empty() || !order.trim().is_empty()).then(|| common::sql::shaped(t, filter, order));
        // LOBs as locators (by default they come as their whole content): a BLOB is read only when it is viewed
        let rs = c.statement(filtered.as_deref().unwrap_or_else(|| t.trim_end_matches(';'))).lob_locator().build()?
            .into_result_set_named::<oracle::Row>(&named)?;
        let columns: Vec<String> = rs.column_info().iter().map(|ci| ci.name().to_string()).collect();
        let types: Vec<ColKind> = rs.column_info().iter().map(|ci| col_kind(ci.oracle_type())).collect();
        let blobs = types.iter().map(|k| *k == ColKind::Blob).collect();
        let mut cur = Cursor { rs, columns: columns.len(), blobs, next: None, done: 0, lobs: HashMap::new() };
        let (rows, more) = cur.fetch(page.max(1))?;
        // A failed dictionary lookup only makes the result read-only.
        let edit = edit_info(c, t, &columns).ok().flatten();
        let keep = cur.keep();
        return Ok((RunResp::Rows { columns, rows, edit, more, types }, keep.then_some(cur)));
    }
    let head: String = l.chars().take(60).collect();
    // (a view whose name or columns contain one of those words is still a view)
    let is_unit = head.starts_with("declare") || head.starts_with("begin")
        || (head.starts_with("create") && !common::sql::creates_view(t)
            && ["procedure", "function", "package", "trigger", "type"].iter().any(|k| head.contains(k)));
    // a trigger as DBMS_METADATA gives it: its ALTER TRIGGER … ENABLE / DISABLE is a statement of its own
    let (t, state) = if is_unit { common::sql::trigger_state(t) } else { (t, None) };
    let stmt = c.execute_named(if is_unit { t } else { t.trim_end_matches(';') }, &named)?;
    let n = stmt.row_count().unwrap_or(0);
    if autocommit { c.commit()?; }
    if head.starts_with("create") && is_unit {
        if let Some(u) = common::sql::created_unit(t) {
            // (the owner as written, else the schema the statement created it in)
            let errors = compile_errors(c, u.owner.as_deref(), &u.kind, &u.name)?;
            // (CREATE OR REPLACE enables a disabled trigger. One with errors is disabled again too, as it would fail every
            // change of its table; its compile errors matter more than a failure here)
            if let Some(Err(e)) = state.map(|s| c.execute(s, &[])) {
                if errors.is_empty() { return Err(e.into()); }
            }
            return Ok((RunResp::Compiled(errors), None));
        }
    }
    let note = if autocommit { "" } else { " (not committed)" };
    Ok((RunResp::Message(format!("OK, {n} row(s) affected{note}")), None))
}


#[cfg(test)]
mod tests {
    #[test]
    fn printed_lines() {
        let mut o = super::Output::default();
        // an empty line stays; the line that did not fit comes after the others
        o.add("one\n\ntwo\r\n", Some("long\nline".into()));
        o.add("", None);
        o.add("last\n", None);
        assert_eq!(o.lines, ["one", "", "two", "long", "line", "last"]);
        assert!(!o.cut);
        // more lines than are shown
        let mut o = super::Output::default();
        o.add(&"x\n".repeat(super::OUTPUT_LINES), None);
        assert!(!o.cut);
        o.add("y\n", None);
        assert!(o.cut && o.lines.len() == super::OUTPUT_LINES);
    }

    #[test]
    fn object_order() {
        // (the order objects() gives: by character code)
        let mut v = vec!["SQ_PROV", "SQ_185_TTN", "SQ_A", "SQ1"];
        v.sort_unstable();
        assert_eq!(v, vec!["SQ1", "SQ_185_TTN", "SQ_A", "SQ_PROV"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(super::size_shown(512), "512 bytes");
        assert_eq!(super::size_shown(65536), "64.0 KB (65536 bytes)");
        assert_eq!(super::size_shown(13107200), "12.5 MB (13107200 bytes)");
        assert_eq!(super::size_shown(3 << 30), "3.0 GB (3221225472 bytes)");
    }
}
