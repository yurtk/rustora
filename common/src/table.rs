//! Table structure editing: the table definition shown in the editor, and the DDL that turns the definition loaded
//! from the database into the edited one (or creates a new table).
//!
//! Names are kept as the user writes them: a plain name (`emp_id`) means the upper-cased Oracle name, a name in
//! double quotes (`"Mixed"`) is taken literally. Names loaded from the dictionary are in the same form.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct TableDef {
    pub name: String,
    pub comment: String,
    pub columns: Vec<ColumnDef>,
    /// Name of the existing primary key constraint; empty when there is none. A new key, or one replacing a key with a
    /// system-generated name (SYS_C...), is named `<TABLE>_PK`.
    pub pk_name: String,
    /// Unique, check and foreign key constraints (the primary key is the columns' `pk` flag).
    #[serde(default)]
    pub constraints: Vec<ConstraintDef>,
    /// Indexes other than those backing the primary key and unique constraints.
    #[serde(default)]
    pub indexes: Vec<IndexDef>,
    #[serde(default)]
    pub storage: StorageDef,
    /// The indexes backing the primary key and unique constraints: shown, but managed through the constraints.
    #[serde(default)]
    pub key_indexes: Vec<KeyIndex>,
}

/// An index backing a primary key or unique constraint.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct KeyIndex {
    pub index: IndexDef,
    /// The constraint's name, in the editor's form.
    pub constraint: String,
}

/// A trigger on a table or view, as USER_TRIGGERS describes it, with its DDL.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct TriggerInfo {
    /// As in the dictionary.
    pub name: String,
    /// `BEFORE EACH ROW`, `AFTER STATEMENT`, `INSTEAD OF`, `COMPOUND`, ...
    pub timing: String,
    /// `INSERT OR UPDATE OR DELETE`, ...
    pub event: String,
    /// `ENABLED` or `DISABLED`.
    pub status: String,
    /// The WHEN condition; empty when there is none.
    pub when: String,
    /// The object's status: `VALID` or `INVALID`.
    pub valid: String,
    pub ddl: String,
}

impl TriggerInfo {
    pub fn enabled(&self) -> bool { self.status == "ENABLED" }

    /// The statement that enables or disables the trigger.
    pub fn switch_sql(&self, enable: bool) -> String {
        format!("ALTER TRIGGER {} {}", display_name(&self.name), if enable { "ENABLE" } else { "DISABLE" })
    }
}

/// Physical storage settings. An empty field is "not specified": a new table gets Oracle's default, and on an
/// existing table nothing is changed.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct StorageDef {
    pub tablespace: String,
    /// `NONE`, `BASIC` or `ADVANCED` (row store compress advanced, formerly "for OLTP").
    pub compression: String,
    /// `NONE` (no parallel), `DEFAULT` or a degree.
    pub parallel: String,
    /// `YES` or `NO`.
    pub logging: String,
    pub pct_free: String,
    pub pct_used: String,
    pub ini_trans: String,
    pub freelists: String,
    pub freelist_groups: String,
    /// `DEFAULT`, `KEEP` or `RECYCLE`.
    pub buffer_pool: String,
    /// Sizes: bytes or a number with K, M, G or T.
    pub initial: String,
    pub next: String,
    pub min_extents: String,
    /// `UNLIMITED` or a number.
    pub max_extents: String,
    pub pct_increase: String,
}

/// `DROP TABLE` for a table named as in the dictionary, with CASCADE CONSTRAINTS (the foreign keys of other tables
/// that refer to it) and PURGE (not into the recycle bin).
pub fn drop_table_sql(name: &str, cascade: bool, purge: bool) -> String {
    let mut s = format!("DROP TABLE {}", display_name(name));
    if cascade { s += " CASCADE CONSTRAINTS"; }
    if purge { s += " PURGE"; }
    s
}

/// A sequence's settings as edited: numbers as typed (an empty minimum or maximum is NOMINVALUE / NOMAXVALUE), and
/// a cache of 0 for NOCACHE.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct SeqDef {
    /// In the editor's form (see `display_name`).
    pub name: String,
    /// A value to restart at; empty to leave the sequence where it is.
    pub start: String,
    pub increment: String,
    pub min: String,
    pub max: String,
    pub cache: String,
    pub cycle: bool,
    pub order: bool,
}

/// Oracle's largest MAXVALUE, what NOMAXVALUE stands for: shown as empty.
const NOMAX: &str = "9999999999999999999999999999";

impl SeqDef {
    /// A sequence's settings from its Details (`db::object_details`, labels in English).
    pub fn from_details(name: &str, details: &[(String, String)]) -> Self {
        let get = |l: &str| details.iter().find(|(k, _)| k == l).map(|(_, v)| v.clone()).unwrap_or_default();
        let max = get("Maximum value");
        SeqDef {
            name: display_name(name), start: String::new(), increment: get("Increment by"), min: get("Minimum value"),
            max: if max == NOMAX { String::new() } else { max },
            cache: get("Cache size"), cycle: get("Cycle") == "YES", order: get("Order") == "YES",
        }
    }
}

/// The statements that turn sequence `orig` into `new`: ALTER SEQUENCE with the changed settings, a restart at
/// `new.start` (ALTER SEQUENCE … RESTART START WITH, Oracle 18c on), and a RENAME; an error for a value that is no
/// whole number.
pub fn seq_alter_sql(orig: &SeqDef, new: &SeqDef) -> Result<Vec<String>, String> {
    let int = |v: &str, what: &str| {
        let t = v.trim();
        if t.is_empty() || t.strip_prefix('-').unwrap_or(t).bytes().all(|b| b.is_ascii_digit()) && t != "-" { Ok(t.to_string()) }
        else { Err(format!("{what} must be a whole number")) }
    };
    let (inc, min, max, cache, start) = (int(&new.increment, "Increment")?, int(&new.min, "Min value")?, int(&new.max, "Max value")?,
        int(&new.cache, "Cache size")?, int(&new.start, "Start with")?);
    if inc.is_empty() || inc == "0" { return Err("Increment must be a whole number other than 0".into()); }
    if !cache.is_empty() && cache != "0" && cache.parse::<i64>().map_or(true, |c| c < 2) { return Err("Cache size must be 2 or more".into()); }
    let name = display_name(&dict_name(&orig.name));
    let mut parts = vec![];
    if inc != orig.increment.trim() { parts.push(format!("INCREMENT BY {inc}")); }
    if min != orig.min.trim() { parts.push(if min.is_empty() { "NOMINVALUE".into() } else { format!("MINVALUE {min}") }); }
    if max != orig.max.trim() { parts.push(if max.is_empty() { "NOMAXVALUE".into() } else { format!("MAXVALUE {max}") }); }
    let no_cache = |c: &str| c.is_empty() || c == "0";
    if cache != orig.cache.trim() && !(no_cache(&cache) && no_cache(orig.cache.trim())) {
        parts.push(if no_cache(&cache) { "NOCACHE".into() } else { format!("CACHE {cache}") });
    }
    if new.cycle != orig.cycle { parts.push(if new.cycle { "CYCLE" } else { "NOCYCLE" }.into()); }
    if new.order != orig.order { parts.push(if new.order { "ORDER" } else { "NOORDER" }.into()); }
    let mut v = vec![];
    if !parts.is_empty() { v.push(format!("ALTER SEQUENCE {name} {}", parts.join(" "))); }
    if !start.is_empty() { v.push(format!("ALTER SEQUENCE {name} RESTART START WITH {start}")); }
    let new_name = new.name.trim();
    if new_name.is_empty() { return Err("The name must not be empty".into()); }
    if dict_name(new_name) != dict_name(&orig.name) { v.push(format!("RENAME {name} TO {}", display_name(&dict_name(new_name)))); }
    Ok(v)
}

/// A materialized view's settings as edited: how it is refreshed (USER_MVIEWS' REFRESH_MODE `DEMAND` / `COMMIT` and
/// REFRESH_METHOD `COMPLETE` / `FAST` / `FORCE` / `NEVER`), when (date expressions; empty to leave them), query rewrite
/// and its comment.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct MviewDef {
    /// In the editor's form (see `display_name`).
    pub name: String,
    pub mode: String,
    pub method: String,
    pub start: String,
    pub next: String,
    pub rewrite: bool,
    pub comment: String,
}

impl MviewDef {
    /// A materialized view's settings from its Details (`db::object_details`, labels in English).
    pub fn from_details(name: &str, details: &[(String, String)]) -> Self {
        let get = |l: &str| details.iter().find(|(k, _)| k == l).map(|(_, v)| v.clone()).unwrap_or_default();
        MviewDef {
            name: display_name(name), mode: get("Refresh mode"), method: get("Refresh method"), start: String::new(),
            next: String::new(), rewrite: get("Query rewrite") == "YES", comment: get("Comment"),
        }
    }
}

/// The statements that turn materialized view `orig` into `new`: ALTER MATERIALIZED VIEW … REFRESH (method, mode,
/// START WITH, NEXT) or NEVER REFRESH, ENABLE / DISABLE QUERY REWRITE, and COMMENT ON MATERIALIZED VIEW.
pub fn mview_alter_sql(orig: &MviewDef, new: &MviewDef) -> Vec<String> {
    let name = display_name(&dict_name(&orig.name));
    let mut v = vec![];
    if new.method == "NEVER" {
        if orig.method != "NEVER" { v.push(format!("ALTER MATERIALIZED VIEW {name} NEVER REFRESH")); }
    } else {
        let mut refresh = vec![];
        if new.method != orig.method { refresh.push(new.method.clone()); }
        if new.mode != orig.mode && matches!(new.mode.as_str(), "DEMAND" | "COMMIT") { refresh.push(format!("ON {}", new.mode)); }
        if !new.start.trim().is_empty() { refresh.push(format!("START WITH {}", new.start.trim())); }
        if !new.next.trim().is_empty() { refresh.push(format!("NEXT {}", new.next.trim())); }
        if !refresh.is_empty() { v.push(format!("ALTER MATERIALIZED VIEW {name} REFRESH {}", refresh.join(" "))); }
    }
    if new.rewrite != orig.rewrite {
        v.push(format!("ALTER MATERIALIZED VIEW {name} {} QUERY REWRITE", if new.rewrite { "ENABLE" } else { "DISABLE" }));
    }
    if new.comment != orig.comment { v.push(format!("COMMENT ON MATERIALIZED VIEW {name} IS {}", quote(&new.comment))); }
    v
}

/// The statements that give view `new` its comments, its own and its columns', where they differ from `orig`'s; an
/// empty one removes the comment. (A view's own comment is set with COMMENT ON TABLE.) The names are quoted, as
/// DBMS_METADATA has them: a column may be named by a reserved word.
pub fn view_comments_sql(orig: &TableDef, new: &TableDef) -> Vec<String> {
    let q = |n: &str| format!("\"{}\"", dict_name(n));
    let view = q(&new.name);
    let mut v = vec![];
    if new.comment != orig.comment { v.push(format!("COMMENT ON TABLE {view} IS {}", quote(&new.comment))); }
    for c in &new.columns {
        let before = orig.columns.iter().find(|o| o.name == c.name).map_or("", |o| o.comment.as_str());
        if c.comment != before { v.push(format!("COMMENT ON COLUMN {view}.{} IS {}", q(&c.name), quote(&c.comment))); }
    }
    v
}

/// `DROP VIEW` for a view named as in the dictionary, with CASCADE CONSTRAINTS (the foreign keys that refer to the
/// view's own constraints). A view has no PURGE: it does not go to the recycle bin.
pub fn drop_view_sql(name: &str, cascade: bool) -> String {
    let mut s = format!("DROP VIEW {}", display_name(name));
    if cascade { s += " CASCADE CONSTRAINTS"; }
    s
}

/// Bytes of a size written as `65536`, `64K`, `1M`, `2G` or `1T`.
pub fn size_bytes(s: &str) -> Option<u64> {
    let s = s.trim().to_uppercase();
    let (num, mul) = match s.chars().last()? {
        'K' => (&s[..s.len() - 1], 1u64 << 10),
        'M' => (&s[..s.len() - 1], 1 << 20),
        'G' => (&s[..s.len() - 1], 1 << 30),
        'T' => (&s[..s.len() - 1], 1 << 40),
        _ => (&s[..], 1),
    };
    num.trim().parse::<u64>().ok().map(|n| n * mul)
}

/// A byte count in the largest unit that divides it.
pub fn size_text(bytes: u64) -> String {
    for (u, m) in [("T", 1u64 << 40), ("G", 1 << 30), ("M", 1 << 20), ("K", 1 << 10)] {
        if bytes >= m && bytes % m == 0 { return format!("{}{u}", bytes / m); }
    }
    bytes.to_string()
}

fn check_storage(s: &StorageDef) -> Result<(), String> {
    let num = |v: &str, what: &str| if v.is_empty() || v.trim().parse::<u64>().is_ok() { Ok(()) } else { Err(format!("{what} must be a number")) };
    let size = |v: &str, what: &str| if v.is_empty() || size_bytes(v).is_some() { Ok(()) } else { Err(format!("{what} must be a size like 64K or 1M")) };
    num(&s.pct_free, "Percent free")?;
    num(&s.pct_used, "Percent used")?;
    num(&s.ini_trans, "Initrans")?;
    num(&s.freelists, "Freelists")?;
    num(&s.freelist_groups, "Freelist groups")?;
    num(&s.min_extents, "Min extents")?;
    num(&s.pct_increase, "Percent increase")?;
    size(&s.initial, "Initial extent")?;
    size(&s.next, "Next extent")?;
    if !s.max_extents.eq_ignore_ascii_case("UNLIMITED") { num(&s.max_extents, "Max extents")?; }
    if !matches!(s.parallel.to_uppercase().as_str(), "NONE" | "DEFAULT") { num(&s.parallel, "Parallel degree")?; }
    Ok(())
}

/// Storage clauses for the settings of `s` that are set and (when `o` is given) differ from `o`.
#[derive(Default)]
struct StorageParts {
    tablespace: Option<String>,
    /// Can be changed with ALTER TABLE: PCTFREE, PCTUSED, INITRANS, logging, compression, parallel.
    attrs: Vec<String>,
    /// STORAGE (...) settings ALTER TABLE can change.
    storage: Vec<String>,
    /// STORAGE (...) settings that only a MOVE can change: INITIAL, MINEXTENTS.
    move_storage: Vec<String>,
}

fn storage_parts(s: &StorageDef, o: Option<&StorageDef>) -> StorageParts {
    let up = |v: &str| v.trim().to_uppercase();
    let set = |f: fn(&StorageDef) -> &String| !f(s).trim().is_empty() && o.is_none_or(|o| up(f(o)) != up(f(s)));
    let size_set = |f: fn(&StorageDef) -> &String| !f(s).trim().is_empty() && o.is_none_or(|o| size_bytes(f(o)) != size_bytes(f(s)));
    let mut p = StorageParts::default();
    if set(|x| &x.tablespace) { p.tablespace = Some(ident(&s.tablespace)); }
    if set(|x| &x.pct_free) { p.attrs.push(format!("PCTFREE {}", s.pct_free.trim())); }
    if set(|x| &x.pct_used) { p.attrs.push(format!("PCTUSED {}", s.pct_used.trim())); }
    if set(|x| &x.ini_trans) { p.attrs.push(format!("INITRANS {}", s.ini_trans.trim())); }
    if size_set(|x| &x.initial) { p.move_storage.push(format!("INITIAL {}", up(&s.initial))); }
    if size_set(|x| &x.next) { p.storage.push(format!("NEXT {}", up(&s.next))); }
    if set(|x| &x.min_extents) { p.move_storage.push(format!("MINEXTENTS {}", s.min_extents.trim())); }
    if set(|x| &x.max_extents) { p.storage.push(format!("MAXEXTENTS {}", up(&s.max_extents))); }
    if set(|x| &x.pct_increase) { p.storage.push(format!("PCTINCREASE {}", s.pct_increase.trim())); }
    if set(|x| &x.freelists) { p.storage.push(format!("FREELISTS {}", s.freelists.trim())); }
    if set(|x| &x.freelist_groups) { p.storage.push(format!("FREELIST GROUPS {}", s.freelist_groups.trim())); }
    if set(|x| &x.buffer_pool) { p.storage.push(format!("BUFFER_POOL {}", up(&s.buffer_pool))); }
    if set(|x| &x.logging) { p.attrs.push(if up(&s.logging) == "NO" { "NOLOGGING" } else { "LOGGING" }.into()); }
    if set(|x| &x.compression) {
        p.attrs.push(match up(&s.compression).as_str() {
            "BASIC" => "COMPRESS",
            "ADVANCED" => "ROW STORE COMPRESS ADVANCED",
            _ => "NOCOMPRESS",
        }.into());
    }
    if set(|x| &x.parallel) {
        p.attrs.push(match up(&s.parallel).as_str() {
            "NONE" => "NOPARALLEL".into(),
            "DEFAULT" => "PARALLEL".into(),
            n => format!("PARALLEL {n}"),
        });
    }
    p
}

/// Storage clauses of CREATE TABLE, each on its own line.
fn create_storage(s: &StorageDef) -> String {
    let p = storage_parts(s, None);
    let mut lines = vec![];
    // physical attributes come before STORAGE / TABLESPACE; logging, compression and parallel after them
    let (phys, rest): (Vec<&String>, Vec<&String>) = p.attrs.iter().partition(|a| a.starts_with("PCT") || a.starts_with("INITRANS"));
    if !phys.is_empty() { lines.push(phys.iter().map(|x| x.as_str()).collect::<Vec<_>>().join(" ")); }
    let storage: Vec<&String> = p.move_storage.iter().chain(&p.storage).collect();
    if !storage.is_empty() { lines.push(format!("STORAGE ({})", storage.iter().map(|x| x.as_str()).collect::<Vec<_>>().join(" "))); }
    if let Some(ts) = p.tablespace { lines.push(format!("TABLESPACE {ts}")); }
    lines.extend(rest.into_iter().cloned());
    lines.iter().map(|l| format!("\n{l}")).collect()
}

#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Debug)]
pub enum ConKind { #[default] Unique, Check, Foreign }

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct ConstraintDef {
    /// Name in the database; None for a constraint added in the editor.
    pub orig: Option<String>,
    /// Empty: Oracle generates a name.
    pub name: String,
    pub kind: ConKind,
    /// Unique / foreign key columns, comma-separated.
    pub columns: String,
    /// Check condition.
    pub condition: String,
    /// Foreign key: referenced table (`T` or `OWNER.T`).
    pub ref_table: String,
    /// Foreign key: referenced columns; empty means the referenced table's primary key.
    pub ref_columns: String,
    /// Foreign key: `CASCADE`, `SET NULL`, or empty for no action.
    pub on_delete: String,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct IndexDef {
    /// Name in the database; None for an index added in the editor.
    pub orig: Option<String>,
    pub name: String,
    pub unique: bool,
    /// Comma-separated columns or expressions, each optionally followed by ASC / DESC.
    pub columns: String,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct ColumnDef {
    /// The column's name in the database; None for a column added in the editor.
    pub orig: Option<String>,
    pub name: String,
    /// Full type, e.g. `VARCHAR2(30)`, `NUMBER(10,2)`, `DATE`.
    pub data_type: String,
    pub nullable: bool,
    /// Default expression, empty for none.
    pub default: String,
    pub comment: String,
    /// Part of the primary key (key column order is the column order).
    pub pk: bool,
}

/// SQL form of a name: plain names upper-cased, quoted ones kept, anything else quoted.
pub fn ident(n: &str) -> String {
    let n = n.trim();
    if n.len() >= 2 && n.starts_with('"') && n.ends_with('"') { return n.to_string(); }
    let up = n.to_uppercase();
    let plain = up.starts_with(|c: char| c.is_ascii_alphabetic())
        && up.chars().all(|c| c.is_ascii_alphanumeric() || "_$#".contains(c));
    if plain { up } else { format!("\"{n}\"") }
}

/// Dictionary form of a name: upper-cased unless quoted, without the quotes.
pub fn dict_name(n: &str) -> String { ident(n).trim_matches('"').to_string() }

/// Editor form of a dictionary name: plain upper-case names as they are, others in double quotes.
pub fn display_name(n: &str) -> String {
    if ident(n) == n { n.to_string() } else { format!("\"{n}\"") }
}

fn quote(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

fn same_type(a: &str, b: &str) -> bool {
    let n = |s: &str| s.to_uppercase().split_whitespace().collect::<String>();
    n(a) == n(b)
}

/// Items of a comma-separated list, split at top-level commas only.
fn items(s: &str) -> Vec<String> {
    let (mut v, mut cur, mut depth) = (vec![], String::new(), 0i32);
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => { v.push(std::mem::take(&mut cur)); continue; }
            _ => {}
        }
        cur.push(ch);
    }
    v.push(cur);
    v.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// SQL form of a column list: names as identifiers (with an optional ASC / DESC), expressions as written.
pub fn col_list(s: &str) -> String {
    let is_name = |n: &str| (n.len() >= 2 && n.starts_with('"') && n.ends_with('"'))
        || n.chars().all(|c| c.is_ascii_alphanumeric() || "_$#".contains(c));
    items(s).into_iter().map(|it| {
        let w: Vec<&str> = it.split_whitespace().collect();
        match w.as_slice() {
            [n] if is_name(n) => ident(n),
            [n, d] if is_name(n) && (d.eq_ignore_ascii_case("ASC") || d.eq_ignore_ascii_case("DESC")) => {
                format!("{} {}", ident(n), d.to_uppercase())
            }
            _ => it,
        }
    }).collect::<Vec<_>>().join(", ")
}

/// `OWNER.TABLE` or `TABLE` as identifiers.
fn table_ref(s: &str) -> String { s.split('.').map(ident).collect::<Vec<_>>().join(".") }

/// The constraint as written after `ADD CONSTRAINT <name>`.
fn con_body(c: &ConstraintDef) -> String {
    match c.kind {
        ConKind::Unique => format!("UNIQUE ({})", col_list(&c.columns)),
        ConKind::Check => format!("CHECK ({})", c.condition.trim()),
        ConKind::Foreign => {
            let mut s = format!("FOREIGN KEY ({}) REFERENCES {}", col_list(&c.columns), table_ref(&c.ref_table));
            if !c.ref_columns.trim().is_empty() { s += &format!(" ({})", col_list(&c.ref_columns)); }
            if !c.on_delete.trim().is_empty() { s += &format!(" ON DELETE {}", c.on_delete.trim().to_uppercase()); }
            s
        }
    }
}

fn add_con(tn: &str, c: &ConstraintDef) -> String {
    if c.name.trim().is_empty() { format!("ALTER TABLE {tn} ADD {}", con_body(c)) }
    else { format!("ALTER TABLE {tn} ADD CONSTRAINT {} {}", ident(&c.name), con_body(c)) }
}

fn create_index(tn: &str, i: &IndexDef) -> String {
    format!("CREATE {}INDEX {} ON {tn} ({})", if i.unique { "UNIQUE " } else { "" }, ident(&i.name), col_list(&i.columns))
}

fn col_def(c: &ColumnDef) -> String {
    let mut s = format!("{} {}", ident(&c.name), c.data_type.trim());
    if !c.default.trim().is_empty() { s += &format!(" DEFAULT {}", c.default.trim()); }
    if !c.nullable { s += " NOT NULL"; }
    s
}

/// Statements that create `t` (when `orig` is None) or change the table `orig` into `t`, in execution order.
/// Errors describe what is wrong with the definition.
pub fn ddl(orig: Option<&TableDef>, t: &TableDef) -> Result<Vec<String>, String> {
    if t.name.trim().is_empty() { return Err("The table needs a name".into()); }
    if t.columns.is_empty() { return Err("The table needs at least one column".into()); }
    for (i, c) in t.columns.iter().enumerate() {
        if c.name.trim().is_empty() { return Err(format!("Column {} has no name", i + 1)); }
        if c.data_type.trim().is_empty() { return Err(format!("Column {} has no type", ident(&c.name))); }
        if t.columns[..i].iter().any(|p| ident(&p.name) == ident(&c.name)) {
            return Err(format!("Column {} appears twice", ident(&c.name)));
        }
    }
    for (i, c) in t.constraints.iter().enumerate() {
        let what = if c.name.trim().is_empty() { format!("Constraint {}", i + 1) } else { format!("Constraint {}", ident(&c.name)) };
        match c.kind {
            ConKind::Check if c.condition.trim().is_empty() => return Err(format!("{what} has no condition")),
            ConKind::Unique | ConKind::Foreign if items(&c.columns).is_empty() => return Err(format!("{what} has no columns")),
            ConKind::Foreign if c.ref_table.trim().is_empty() => return Err(format!("{what} has no referenced table")),
            _ => {}
        }
        if !c.name.trim().is_empty() && t.constraints[..i].iter().any(|p| ident(&p.name) == ident(&c.name)) {
            return Err(format!("{what} appears twice"));
        }
    }
    check_storage(&t.storage)?;
    for (i, x) in t.indexes.iter().enumerate() {
        if x.name.trim().is_empty() { return Err(format!("Index {} has no name", i + 1)); }
        if items(&x.columns).is_empty() { return Err(format!("Index {} has no columns", ident(&x.name))); }
        if t.indexes[..i].iter().any(|p| ident(&p.name) == ident(&x.name)) {
            return Err(format!("Index {} appears twice", ident(&x.name)));
        }
    }
    let tn = ident(&t.name);
    let pk_name = if t.pk_name.is_empty() || t.pk_name.starts_with("SYS_") {
        ident(&format!("{}_PK", t.name.trim().trim_matches('"')))
    } else {
        ident(&t.pk_name)
    };
    let pk_cols: Vec<String> = t.columns.iter().filter(|c| c.pk).map(|c| ident(&c.name)).collect();
    let add_pk = |v: &mut Vec<String>| if !pk_cols.is_empty() {
        v.push(format!("ALTER TABLE {tn} ADD CONSTRAINT {pk_name} PRIMARY KEY ({})", pk_cols.join(", ")));
    };
    let mut v = vec![];
    let Some(o) = orig else {
        let mut parts: Vec<String> = t.columns.iter().map(|c| format!("  {}", col_def(c))).collect();
        if !pk_cols.is_empty() { parts.push(format!("  CONSTRAINT {pk_name} PRIMARY KEY ({})", pk_cols.join(", "))); }
        v.push(format!("CREATE TABLE {tn} (\n{}\n){}", parts.join(",\n"), create_storage(&t.storage)));
        v.extend(t.indexes.iter().map(|i| create_index(&tn, i)));
        v.extend(t.constraints.iter().map(|c| add_con(&tn, c)));
        if !t.comment.is_empty() { v.push(format!("COMMENT ON TABLE {tn} IS {}", quote(&t.comment))); }
        for c in t.columns.iter().filter(|c| !c.comment.is_empty()) {
            v.push(format!("COMMENT ON COLUMN {tn}.{} IS {}", ident(&c.name), quote(&c.comment)));
        }
        return Ok(v);
    };
    // existing constraints / indexes and what became of them (None: removed)
    let con_now = |oc: &ConstraintDef| t.constraints.iter().find(|c| c.orig.as_deref().is_some_and(|n| oc.orig.as_deref() == Some(n)));
    let idx_now = |oi: &IndexDef| t.indexes.iter().find(|i| i.orig.as_deref().is_some_and(|n| oi.orig.as_deref() == Some(n)));
    let same_con = |a: &ConstraintDef, b: &ConstraintDef| a.kind == b.kind && con_body(a) == con_body(b);
    let same_idx = |a: &IndexDef, b: &IndexDef| a.unique == b.unique && col_list(&a.columns) == col_list(&b.columns);

    let on = ident(&o.name);
    if on != tn { v.push(format!("ALTER TABLE {on} RENAME TO {tn}")); }
    let find = |name: &str| t.columns.iter().find(|c| c.orig.as_deref().is_some_and(|n| ident(n) == ident(name)));
    // the key, as original column names (new columns by their new name)
    let old_pk: Vec<String> = o.columns.iter().filter(|c| c.pk).map(|c| ident(&c.name)).collect();
    let new_pk: Vec<String> = t.columns.iter().filter(|c| c.pk)
        .map(|c| c.orig.as_deref().map_or_else(|| format!("new {}", ident(&c.name)), ident)).collect();
    let pk_changed = old_pk != new_pk;
    if pk_changed && !o.pk_name.is_empty() { v.push(format!("ALTER TABLE {tn} DROP CONSTRAINT {}", ident(&o.pk_name))); }
    // constraints and indexes that are removed or redefined go first (columns they use may be dropped next)
    for oc in &o.constraints {
        let Some(name) = &oc.orig else { continue };
        match con_now(oc) {
            Some(c) if same_con(oc, c) => {
                if ident(&c.name) != ident(name) && !c.name.trim().is_empty() {
                    v.push(format!("ALTER TABLE {tn} RENAME CONSTRAINT {} TO {}", ident(name), ident(&c.name)));
                }
            }
            _ => v.push(format!("ALTER TABLE {tn} DROP CONSTRAINT {}", ident(name))),
        }
    }
    for oi in &o.indexes {
        let Some(name) = &oi.orig else { continue };
        match idx_now(oi) {
            Some(i) if same_idx(oi, i) => {
                if ident(&i.name) != ident(name) { v.push(format!("ALTER INDEX {} RENAME TO {}", ident(name), ident(&i.name))); }
            }
            _ => v.push(format!("DROP INDEX {}", ident(name))),
        }
    }
    for oc in &o.columns {
        if find(&oc.name).is_none() { v.push(format!("ALTER TABLE {tn} DROP COLUMN {}", ident(&oc.name))); }
    }
    for c in &t.columns {
        let Some(oc) = c.orig.as_deref().and_then(|n| o.columns.iter().find(|oc| ident(&oc.name) == ident(n))) else { continue };
        if ident(&oc.name) != ident(&c.name) {
            v.push(format!("ALTER TABLE {tn} RENAME COLUMN {} TO {}", ident(&oc.name), ident(&c.name)));
        }
        let mut m = String::new();
        if !same_type(&oc.data_type, &c.data_type) { m += &format!(" {}", c.data_type.trim()); }
        if oc.default.trim() != c.default.trim() {
            m += &format!(" DEFAULT {}", if c.default.trim().is_empty() { "NULL" } else { c.default.trim() });
        }
        if oc.nullable != c.nullable { m += if c.nullable { " NULL" } else { " NOT NULL" }; }
        if !m.is_empty() { v.push(format!("ALTER TABLE {tn} MODIFY ({}{m})", ident(&c.name))); }
    }
    for c in t.columns.iter().filter(|c| c.orig.is_none()) {
        v.push(format!("ALTER TABLE {tn} ADD ({})", col_def(c)));
    }
    if pk_changed { add_pk(&mut v); }
    // new and redefined indexes, then constraints (a unique constraint can use an index created here)
    for i in &t.indexes {
        let before = i.orig.as_deref().and_then(|n| o.indexes.iter().find(|oi| oi.orig.as_deref() == Some(n)));
        if !before.is_some_and(|b| same_idx(b, i)) { v.push(create_index(&tn, i)); }
    }
    for c in &t.constraints {
        let before = c.orig.as_deref().and_then(|n| o.constraints.iter().find(|oc| oc.orig.as_deref() == Some(n)));
        if !before.is_some_and(|b| same_con(b, c)) { v.push(add_con(&tn, c)); }
    }
    // storage: tablespace, INITIAL and MINEXTENTS change only by moving the table (indexes are kept usable)
    let sp = storage_parts(&t.storage, Some(&o.storage));
    if sp.tablespace.is_some() || !sp.move_storage.is_empty() {
        let mut m = format!("ALTER TABLE {tn} MOVE");
        if let Some(ts) = &sp.tablespace { m += &format!(" TABLESPACE {ts}"); }
        if !sp.move_storage.is_empty() { m += &format!(" STORAGE ({})", sp.move_storage.join(" ")); }
        v.push(m + " UPDATE INDEXES");
    }
    let mut attrs = sp.attrs.clone();
    if !sp.storage.is_empty() { attrs.insert(0, format!("STORAGE ({})", sp.storage.join(" "))); }
    if !attrs.is_empty() { v.push(format!("ALTER TABLE {tn} {}", attrs.join(" "))); }
    if o.comment != t.comment { v.push(format!("COMMENT ON TABLE {tn} IS {}", quote(&t.comment))); }
    for c in &t.columns {
        let before = c.orig.as_deref().and_then(|n| o.columns.iter().find(|oc| ident(&oc.name) == ident(n))).map_or("", |oc| oc.comment.as_str());
        if before != c.comment { v.push(format!("COMMENT ON COLUMN {tn}.{} IS {}", ident(&c.name), quote(&c.comment))); }
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_comments() {
        let col = |name: &str, comment: &str| ColumnDef { name: name.into(), comment: comment.into(), ..Default::default() };
        let view = |comment: &str, columns| TableDef { name: "V_EMP".into(), comment: comment.into(), columns, ..Default::default() };
        let orig = view("", vec![col("ID", "Key"), col("\"Full name\"", ""), col("DATE", "Hired")]);
        assert!(view_comments_sql(&orig, &orig).is_empty());
        let new = view("The staff's list", vec![col("ID", ""), col("\"Full name\"", "First and last"), col("DATE", "Hired")]);
        assert_eq!(view_comments_sql(&orig, &new), [
            "COMMENT ON TABLE \"V_EMP\" IS 'The staff''s list'", "COMMENT ON COLUMN \"V_EMP\".\"ID\" IS ''",
            "COMMENT ON COLUMN \"V_EMP\".\"Full name\" IS 'First and last'"]);
        // all there are
        assert_eq!(view_comments_sql(&TableDef::default(), &orig), [
            "COMMENT ON COLUMN \"V_EMP\".\"ID\" IS 'Key'", "COMMENT ON COLUMN \"V_EMP\".\"DATE\" IS 'Hired'"]);
    }

    #[test]
    fn mviews() {
        let details: Vec<(String, String)> = [("Comment", ""), ("Refresh mode", "DEMAND"), ("Refresh method", "FAST"), ("Query rewrite", "NO")]
            .iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let orig = MviewDef::from_details("R$TB_COST", &details);
        assert_eq!(orig.name, "R$TB_COST"); // a plain name: no quotes
        assert!(mview_alter_sql(&orig, &orig).is_empty());
        let mut e = orig.clone();
        (e.method, e.mode, e.next, e.rewrite, e.comment) = ("COMPLETE".into(), "COMMIT".into(), "SYSDATE + 1".into(), true, "Cost's copy".into());
        assert_eq!(mview_alter_sql(&orig, &e), vec![
            "ALTER MATERIALIZED VIEW R$TB_COST REFRESH COMPLETE ON COMMIT NEXT SYSDATE + 1".to_string(),
            "ALTER MATERIALIZED VIEW R$TB_COST ENABLE QUERY REWRITE".to_string(),
            "COMMENT ON MATERIALIZED VIEW R$TB_COST IS 'Cost''s copy'".to_string()]);
        e = orig.clone();
        e.method = "NEVER".into();
        assert_eq!(mview_alter_sql(&orig, &e), vec!["ALTER MATERIALIZED VIEW R$TB_COST NEVER REFRESH".to_string()]);
    }

    #[test]
    fn sequences() {
        let details: Vec<(String, String)> = [("Minimum value", "1"), ("Maximum value", "9999999999999999999999999999"), ("Increment by", "1"),
            ("Cycle", "NO"), ("Order", "NO"), ("Cache size", "20"), ("Last number", "185")]
            .iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let orig = SeqDef::from_details("SQ_PROV", &details);
        assert_eq!((orig.max.as_str(), orig.cache.as_str(), orig.cycle), ("", "20", false));
        assert_eq!(seq_alter_sql(&orig, &orig), Ok(vec![])); // nothing changed
        let mut e = orig.clone();
        (e.increment, e.max, e.cache, e.cycle) = ("5".into(), "1000".into(), "0".into(), true);
        e.start = "200".into();
        e.name = "sq_prov2".into();
        assert_eq!(seq_alter_sql(&orig, &e), Ok(vec![
            "ALTER SEQUENCE SQ_PROV INCREMENT BY 5 MAXVALUE 1000 NOCACHE CYCLE".to_string(),
            "ALTER SEQUENCE SQ_PROV RESTART START WITH 200".to_string(),
            "RENAME SQ_PROV TO SQ_PROV2".to_string()]));
        e = orig.clone();
        e.min = String::new();
        assert_eq!(seq_alter_sql(&orig, &e), Ok(vec!["ALTER SEQUENCE SQ_PROV NOMINVALUE".to_string()]));
        e.increment = "x".into();
        assert!(seq_alter_sql(&orig, &e).is_err());
        e = orig.clone();
        e.cache = "1".into();
        assert!(seq_alter_sql(&orig, &e).is_err()); // a cache holds 2 values at least
    }

    #[test]
    fn drop_table() {
        assert_eq!(drop_table_sql("EMP", false, false), "DROP TABLE EMP");
        assert_eq!(drop_table_sql("EMP", true, true), "DROP TABLE EMP CASCADE CONSTRAINTS PURGE");
        assert_eq!(drop_table_sql("Mixed Case", false, true), "DROP TABLE \"Mixed Case\" PURGE");
        assert_eq!(drop_view_sql("EMP_V", false), "DROP VIEW EMP_V");
        assert_eq!(drop_view_sql("EMP_V", true), "DROP VIEW EMP_V CASCADE CONSTRAINTS");
    }

    fn col(name: &str, ty: &str, pk: bool) -> ColumnDef {
        ColumnDef { orig: None, name: name.into(), data_type: ty.into(), nullable: !pk, pk, ..Default::default() }
    }
    fn loaded(mut t: TableDef) -> TableDef {
        for c in &mut t.columns { c.orig = Some(c.name.clone()); }
        t
    }

    #[test]
    fn names() {
        assert_eq!(ident("emp_id"), "EMP_ID");
        assert_eq!(ident("\"Mixed\""), "\"Mixed\"");
        assert_eq!(ident("two words"), "\"two words\"");
        assert_eq!(display_name("EMP"), "EMP");
        assert_eq!(display_name("Mixed"), "\"Mixed\"");
    }

    #[test]
    fn create_table() {
        let mut t = TableDef { name: "emp".into(), comment: "People".into(), ..Default::default() };
        t.columns = vec![col("id", "NUMBER(10)", true), col("name", "VARCHAR2(50)", false)];
        t.columns[1].default = "'x'".into();
        t.columns[1].comment = "It's a name".into();
        assert_eq!(ddl(None, &t).unwrap(), vec![
            "CREATE TABLE EMP (\n  ID NUMBER(10) NOT NULL,\n  NAME VARCHAR2(50) DEFAULT 'x',\n  CONSTRAINT EMP_PK PRIMARY KEY (ID)\n)".to_string(),
            "COMMENT ON TABLE EMP IS 'People'".into(),
            "COMMENT ON COLUMN EMP.NAME IS 'It''s a name'".into(),
        ]);
    }

    #[test]
    fn alter_table() {
        let o = loaded(TableDef {
            name: "EMP".into(), pk_name: "SYS_C001".into(),
            columns: vec![col("ID", "NUMBER(10)", true), col("NAME", "VARCHAR2(50)", false), col("OLD", "DATE", false)],
            ..Default::default()
        });
        assert_eq!(ddl(Some(&o), &o).unwrap(), Vec::<String>::new());
        let mut t = o.clone();
        t.columns.remove(2);
        t.columns[1].name = "full_name".into();
        t.columns[1].data_type = "varchar2(100)".into();
        t.columns[1].nullable = false;
        t.columns[1].pk = true;
        t.columns.push(col("created", "DATE", false));
        t.columns[2].default = "SYSDATE".into();
        t.comment = "People".into();
        assert_eq!(ddl(Some(&o), &t).unwrap(), vec![
            "ALTER TABLE EMP DROP CONSTRAINT SYS_C001",
            "ALTER TABLE EMP DROP COLUMN OLD",
            "ALTER TABLE EMP RENAME COLUMN NAME TO FULL_NAME",
            "ALTER TABLE EMP MODIFY (FULL_NAME varchar2(100) NOT NULL)",
            "ALTER TABLE EMP ADD (CREATED DATE DEFAULT SYSDATE)",
            "ALTER TABLE EMP ADD CONSTRAINT EMP_PK PRIMARY KEY (ID, FULL_NAME)",
            "COMMENT ON TABLE EMP IS 'People'",
        ]);
    }

    #[test]
    fn constraints_and_indexes() {
        let mut o = loaded(TableDef { name: "EMP".into(), columns: vec![col("ID", "NUMBER", true), col("DEPT", "NUMBER", false)], ..Default::default() });
        let con = |n: &str, kind, cols: &str| ConstraintDef { orig: Some(n.into()), name: n.into(), kind, columns: cols.into(), ..Default::default() };
        let mut fk = con("EMP_DEPT_FK", ConKind::Foreign, "DEPT");
        fk.ref_table = "DEPT".into();
        let mut ck = con("EMP_ID_CK", ConKind::Check, "");
        ck.condition = "ID > 0".into();
        o.constraints = vec![fk, ck, con("EMP_UK", ConKind::Unique, "DEPT, ID")];
        o.indexes = vec![IndexDef { orig: Some("EMP_DEPT_IX".into()), name: "EMP_DEPT_IX".into(), unique: false, columns: "DEPT".into() }];
        assert_eq!(ddl(Some(&o), &o).unwrap(), Vec::<String>::new());

        let mut t = o.clone();
        t.constraints[0].on_delete = "cascade".into();   // redefined
        t.constraints[1].name = "emp_id_positive".into(); // renamed
        t.constraints.remove(2);                          // dropped
        t.constraints.push(ConstraintDef { name: String::new(), kind: ConKind::Unique, columns: "id, dept".into(), ..Default::default() });
        t.indexes[0].columns = "dept desc, upper(name)".into();
        t.indexes.push(IndexDef { orig: None, name: "emp_x".into(), unique: true, columns: "id".into() });
        assert_eq!(ddl(Some(&o), &t).unwrap(), vec![
            "ALTER TABLE EMP DROP CONSTRAINT EMP_DEPT_FK",
            "ALTER TABLE EMP RENAME CONSTRAINT EMP_ID_CK TO EMP_ID_POSITIVE",
            "ALTER TABLE EMP DROP CONSTRAINT EMP_UK",
            "DROP INDEX EMP_DEPT_IX",
            "CREATE INDEX EMP_DEPT_IX ON EMP (DEPT DESC, upper(name))",
            "CREATE UNIQUE INDEX EMP_X ON EMP (ID)",
            "ALTER TABLE EMP ADD CONSTRAINT EMP_DEPT_FK FOREIGN KEY (DEPT) REFERENCES DEPT ON DELETE CASCADE",
            "ALTER TABLE EMP ADD UNIQUE (ID, DEPT)",
        ]);

        let mut n = t.clone();
        n.constraints.truncate(1);
        n.indexes.truncate(1);
        n.constraints[0].ref_columns = "deptno".into();
        assert_eq!(&ddl(None, &n).unwrap()[1..3], [
            "CREATE INDEX EMP_DEPT_IX ON EMP (DEPT DESC, upper(name))",
            "ALTER TABLE EMP ADD CONSTRAINT EMP_DEPT_FK FOREIGN KEY (DEPT) REFERENCES DEPT (DEPTNO) ON DELETE CASCADE",
        ]);
        n.constraints[0].ref_table.clear();
        assert_eq!(ddl(None, &n).unwrap_err(), "Constraint EMP_DEPT_FK has no referenced table");
    }

    #[test]
    fn storage() {
        assert_eq!(size_bytes("64k"), Some(65536));
        assert_eq!(size_bytes("1M"), Some(1 << 20));
        assert_eq!(size_bytes("x"), None);
        assert_eq!(size_text(65536), "64K");
        assert_eq!(size_text(1000), "1000");

        let mut t = TableDef { name: "T".into(), columns: vec![col("A", "DATE", false)], ..Default::default() };
        t.storage = StorageDef {
            tablespace: "users".into(), pct_free: "10".into(), ini_trans: "1".into(), logging: "NO".into(),
            compression: "BASIC".into(), parallel: "4".into(), initial: "64k".into(), max_extents: "UNLIMITED".into(),
            ..Default::default()
        };
        assert_eq!(ddl(None, &t).unwrap()[0],
            "CREATE TABLE T (\n  A DATE\n)\nPCTFREE 10 INITRANS 1\nSTORAGE (INITIAL 64K MAXEXTENTS UNLIMITED)\nTABLESPACE USERS\nNOLOGGING\nCOMPRESS\nPARALLEL 4");

        let o = loaded(t.clone());
        let mut n = o.clone();
        n.storage.initial = "65536".into(); // same size, written differently
        n.storage.pct_used = String::new(); // cleared: left as it is
        assert_eq!(ddl(Some(&o), &n).unwrap(), Vec::<String>::new());
        n.storage.tablespace = "DATA".into();
        n.storage.min_extents = "2".into();
        n.storage.next = "1M".into();
        n.storage.pct_free = "20".into();
        n.storage.parallel = "NONE".into();
        n.storage.compression = "ADVANCED".into();
        assert_eq!(ddl(Some(&o), &n).unwrap(), vec![
            "ALTER TABLE T MOVE TABLESPACE DATA STORAGE (MINEXTENTS 2) UPDATE INDEXES",
            "ALTER TABLE T STORAGE (NEXT 1M) PCTFREE 20 ROW STORE COMPRESS ADVANCED NOPARALLEL",
        ]);
        n.storage.pct_free = "lots".into();
        assert_eq!(ddl(Some(&o), &n).unwrap_err(), "Percent free must be a number");
    }

    #[test]
    fn invalid_definitions() {
        let mut t = TableDef { name: "T".into(), ..Default::default() };
        assert!(ddl(None, &t).is_err());
        t.columns = vec![col("A", "DATE", false), col("a", "DATE", false)];
        assert_eq!(ddl(None, &t).unwrap_err(), "Column A appears twice");
    }
}
