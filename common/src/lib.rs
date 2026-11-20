use serde::{Deserialize, Serialize};

pub mod regional;
pub mod scheduler;
pub mod outline;
pub mod debug;
pub mod sql;
pub mod table;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ConnectReq {
    pub user: String,
    pub password: String,
    pub connect_string: String,
    /// Connect as: empty (normal), `SYSDBA` or `SYSOPER`.
    #[serde(default)]
    pub privilege: String,
}
#[derive(Serialize, Deserialize)]
pub struct ConnectResp { pub session: String }
/// `kind` is an Oracle object type (TABLE, VIEW, PACKAGE BODY...). `name` is empty when listing.
/// For /api/columns only `name` is used (`TABLE` or `OWNER.TABLE`).
#[derive(Serialize, Deserialize)]
pub struct ObjReq { pub kind: String, pub name: String }
#[derive(Serialize, Deserialize)]
pub struct SourceResp { pub text: String }
#[derive(Serialize, Deserialize)]
pub struct RunReq {
    pub sql: String,
    /// Rows returned at first by a query.
    #[serde(default = "default_page")]
    pub page: usize,
    /// Keep the query's cursor open under this id (a result tab) so `FetchReq` can read more rows.
    #[serde(default)]
    pub cursor: Option<u64>,
    /// Commit after the statement (auto-commit mode); otherwise the transaction stays open.
    #[serde(default = "yes")]
    pub autocommit: bool,
    /// For a query: a WHERE condition applied to its rows; empty for none.
    #[serde(default)]
    pub filter: String,
    /// For a query: an ORDER BY list for its rows (`2 DESC`); empty to keep the query's own order.
    #[serde(default)]
    pub order: String,
}
fn default_page() -> usize { 500 }
fn yes() -> bool { true }

/// A statement's result and whether the session has a transaction open afterwards (uncommitted changes or locks).
#[derive(Serialize, Deserialize)]
pub struct RunOut { pub resp: RunResp, pub open_tx: bool }

/// Read up to `rows` more rows from the cursor a `RunReq` left open.
#[derive(Serialize, Deserialize, Clone)]
pub struct FetchReq { pub cursor: u64, pub rows: usize }
#[derive(Serialize, Deserialize)]
pub struct FetchResp { pub rows: Vec<Vec<Option<String>>>, pub more: bool }
#[derive(Serialize, Deserialize)]
pub enum RunResp {
    /// Cell values as text, None for NULL. `edit` is set when the rows can be edited and saved back. `more`: the
    /// query has more rows than were returned (fetch them with `FetchReq`).
    /// `types`: what each column holds, to show dates and numbers in the user's regional format.
    Rows { columns: Vec<String>, rows: Vec<Vec<Option<String>>>, edit: Option<EditInfo>, #[serde(default)] more: bool,
        #[serde(default)] types: Vec<regional::ColKind> },
    Message(String),
}

/// How the rows of a query result map to rows of a table.
#[derive(Serialize, Deserialize, Clone)]
pub struct EditInfo {
    /// The table as written in the query.
    pub table: String,
    /// Result columns that identify a row, with their column names: one ROWID column, or a primary / unique key.
    pub key: Vec<(usize, String)>,
    /// Table column behind each result column; None for expressions and ROWID, which are not editable.
    pub cols: Vec<Option<String>>,
}

/// Changed cells to write back with UPDATE statements, one per row; each must hit exactly one row.
#[derive(Serialize, Deserialize, Clone)]
pub struct SaveReq {
    pub table: String,
    pub key_cols: Vec<String>,
    pub rows: Vec<RowEdit>,
    /// Rows to delete: the original values of their key columns.
    #[serde(default)]
    pub deletes: Vec<Vec<Option<String>>>,
    /// Rows to insert: (column, value) pairs.
    #[serde(default)]
    pub inserts: Vec<Vec<(String, Option<String>)>>,
    /// Commit the saved rows (auto-commit mode); otherwise they join the open transaction.
    #[serde(default = "yes")]
    pub autocommit: bool,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct RowEdit {
    /// The original values of the key columns.
    pub key: Vec<Option<String>>,
    /// (column, new value) pairs.
    pub set: Vec<(String, Option<String>)>,
}

/// Search for text in the source of the current user's stored code and views.
#[derive(Serialize, Deserialize, Clone)]
pub struct SearchReq { pub text: String, pub match_case: bool }
/// One source line containing the searched text. `kind` is the object type (PACKAGE BODY, VIEW, ...), `line` 1-based.
#[derive(Serialize, Deserialize, Clone)]
pub struct SourceHit { pub kind: String, pub name: String, pub line: usize, pub text: String }
#[derive(Serialize, Deserialize, Clone)]
pub struct SearchResp {
    pub hits: Vec<SourceHit>,
    /// More lines matched than were returned.
    pub truncated: bool,
}

/// The definition of the object a name in the SQL editor refers to ("Open declaration").
#[derive(Serialize, Deserialize, Clone)]
pub struct Declaration {
    /// Object type (TABLE, PACKAGE, ...), owner and name, as resolved by Oracle (synonyms followed).
    pub kind: String,
    pub owner: String,
    pub name: String,
    /// The object belongs to the current user (its tab can be edited and compiled like one opened from the browser).
    pub own: bool,
    /// DDL, or for PL/SQL the specification.
    pub text: String,
    /// The package member the name pointed to (PKG.PROC), to jump to.
    pub member: Option<String>,
}

/// The error of a call that was interrupted (Stop): ORA-01013, user requested cancel of current operation.
pub fn is_cancelled(e: &str) -> bool { e.contains("ORA-01013") }
