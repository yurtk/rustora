use serde::{Deserialize, Serialize};

pub mod regional;
pub mod scheduler;
pub mod blocks;
pub mod compare;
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
/// An object of the browser's list: its name, and whether its status in the dictionary is INVALID (it did not compile, or
/// something it uses has changed since).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ObjItem { pub name: String, #[serde(default)] pub invalid: bool }
/// How recompiling an object ended: whether it is still invalid, and its errors and warnings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Recompiled { pub invalid: bool, pub errors: Vec<CompileError> }
#[derive(Serialize, Deserialize)]
pub struct SourceResp {
    pub text: String,
    /// A view's COMMENT ON statements, for its own comment and its columns'.
    #[serde(default)]
    pub comments: Vec<String>,
}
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
    /// Values of the statement's bind variables, by name (as written after the colon); None is NULL.
    #[serde(default)]
    pub binds: Binds,
    /// Return what the statement prints with DBMS_OUTPUT.
    #[serde(default)]
    pub output: bool,
}
/// Bind variables' values by name, and the type each is bound as; None is NULL. A number is in the database's form
/// (`1234.5`), a date in the grid's (`2026-11-30` or `2026-11-30 14:05:00`).
pub type Binds = Vec<(String, Option<String>, BindKind)>;

/// The type a bind variable's value is passed as.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BindKind {
    /// VARCHAR2: Oracle converts it where it is compared with a number or date.
    #[default]
    Text,
    Number,
    /// DATE (with its time of day).
    Date,
    /// SQL put into the statement in place of the variable, in brackets (`SYSDATE - 7`): not bound.
    Expression,
}
fn default_page() -> usize { 500 }
fn yes() -> bool { true }

/// A statement's result and whether the session has a transaction open afterwards (uncommitted changes or locks).
#[derive(Serialize, Deserialize)]
pub struct RunOut {
    pub resp: RunResp,
    pub open_tx: bool,
    /// The lines it printed with DBMS_OUTPUT, when they were asked for.
    #[serde(default)]
    pub output: Vec<String>,
    /// It printed more than is returned.
    #[serde(default)]
    pub output_cut: bool,
    /// Why its output could not be read.
    #[serde(default)]
    pub output_error: Option<String>,
}

/// Read up to `rows` more rows from the cursor a `RunReq` left open.
#[derive(Serialize, Deserialize, Clone)]
pub struct FetchReq { pub cursor: u64, pub rows: usize }
#[derive(Serialize, Deserialize)]
pub struct FetchResp { pub rows: Vec<Vec<Option<String>>>, pub more: bool }

/// Read part of a BLOB cell of a result: up to `len` bytes from `offset` (0-based) of row `row`, column `col` of the
/// result tab `cursor`. The result keeps its BLOBs readable until it is run again or closed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct LobReq { pub cursor: u64, pub row: usize, pub col: usize, pub offset: u64, pub len: usize }
/// Write a new value to a BLOB cell of a result (its row identified by `key`: the table's key columns or ROWID, with
/// their values as the grid has them), and keep the new value readable for the cell.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LobWriteReq {
    pub cursor: u64,
    pub row: usize,
    pub col: usize,
    pub table: String,
    pub column: String,
    pub key: Vec<(String, Option<String>)>,
    #[serde(with = "base64")]
    pub data: Vec<u8>,
    /// Commit the change (auto-commit mode); otherwise it joins the open transaction.
    pub autocommit: bool,
    /// A CLOB cell: `data` is the new text in UTF-8 (the result keeps nothing to read again: the grid has the text).
    #[serde(default)]
    pub clob: bool,
}
/// The largest value a `LobWriteReq` writes: a file opened for a BLOB is sent in one request.
pub const LOB_WRITE_MAX: usize = 256 << 20;

/// A BLOB written: its new size (a CLOB's in characters), and whether the session has a transaction open.
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct LobWritten { pub size: u64, pub open_tx: bool }

/// A part of a BLOB and the BLOB's whole size in bytes.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LobChunk { pub size: u64, #[serde(with = "base64")] pub data: Vec<u8> }

/// Bytes as Base64 text in JSON (a third larger, where an array of numbers would be three to four times).
mod base64 {
    use serde::{Deserialize, Deserializer, Serializer};
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(b: &[u8]) -> String {
        let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
        for c in b.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for k in 0..4 {
                s.push(if k <= c.len() { ABC[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
            }
        }
        s
    }

    pub fn decode(s: &str) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(s.len() / 4 * 3);
        let (mut n, mut bits) = (0u32, 0);
        for ch in s.bytes().filter(|&c| c != b'=') {
            let v = ABC.iter().position(|&a| a == ch).ok_or("invalid Base64")? as u32;
            n = n << 6 | v;
            bits += 6;
            if bits >= 8 { bits -= 8; out.push((n >> bits) as u8); }
        }
        Ok(out)
    }

    pub fn serialize<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&encode(b)) }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        decode(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }

    #[test]
    fn round_trip() {
        for b in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar", &[0, 255, 128, 7]] {
            assert_eq!(decode(&encode(b)).unwrap(), b);
        }
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(b"fo"), "Zm8=");
    }
}
#[derive(Serialize, Deserialize)]
pub enum RunResp {
    /// Cell values as text, None for NULL. `edit` is set when the rows can be edited and saved back. `more`: the
    /// query has more rows than were returned (fetch them with `FetchReq`).
    /// `types`: what each column holds, to show dates and numbers in the user's regional format.
    Rows { columns: Vec<String>, rows: Vec<Vec<Option<String>>>, edit: Option<EditInfo>, #[serde(default)] more: bool,
        #[serde(default)] types: Vec<regional::ColKind> },
    Message(String),
    /// A PL/SQL unit was created (or replaced), and compiled: its errors and warnings, none when it compiled cleanly.
    Compiled(Vec<CompileError>),
    /// The statement failed with this error, after printing something with DBMS_OUTPUT (else the run itself is an error).
    Failed(String),
}

/// An error or warning of compiling a PL/SQL unit (a row of ALL_ERRORS): where it is in the unit's stored source (line
/// and column from 1, see `sql::created_unit`), and its message (`PLS-00201: identifier 'X' must be declared`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CompileError {
    pub line: usize,
    pub position: usize,
    pub text: String,
    pub warning: bool,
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
