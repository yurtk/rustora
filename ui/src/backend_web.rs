//! Browser backend: same API as the native one, over HTTP to the `server` gateway.
use common::{debug::*, table::{TableDef, TriggerInfo}, *};
use serde::{de::DeserializeOwned, Serialize};
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
pub struct Backend { session: Arc<Mutex<Option<String>>> }

impl Backend {
    fn post<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B, cb: impl FnOnce(Result<T, String>) + Send + 'static) {
        let mut req = ehttp::Request::post_json(path, body).unwrap();
        if let Some(s) = self.session.lock().unwrap().clone() { req.headers.insert("x-session", s); }
        ehttp::fetch(req, move |res| cb(res.and_then(|r| if r.ok {
            serde_json::from_slice(&r.bytes).map_err(|e| e.to_string())
        } else {
            Err(r.text().unwrap_or("request failed").to_string())
        })));
    }
    pub fn connect(&self, r: ConnectReq, cb: impl FnOnce(Result<(), String>) + Send + 'static) {
        let slot = self.session.clone();
        self.post("/api/connect", &r, move |x: Result<ConnectResp, String>| {
            cb(x.map(|c| { *slot.lock().unwrap() = Some(c.session); }))
        });
    }
    /// Ends the session on the gateway (its connection closes there).
    pub fn disconnect(&self) {
        self.post("/api/disconnect", &(), |_: Result<(), String>| {});
        *self.session.lock().unwrap() = None;
    }
    pub fn objects(&self, r: ObjReq, cb: impl FnOnce(Result<Vec<ObjItem>, String>) + Send + 'static) { self.post("/api/objects", &r, cb) }
    /// Compiles an object again.
    pub fn recompile(&self, r: ObjReq, cb: impl FnOnce(Result<Recompiled, String>) + Send + 'static) { self.post("/api/recompile", &r, cb) }
    pub fn source(&self, r: ObjReq, cb: impl FnOnce(Result<SourceResp, String>) + Send + 'static) { self.post("/api/source", &r, cb) }
    pub fn columns(&self, table: String, cb: impl FnOnce(Result<Vec<String>, String>) + Send + 'static) {
        self.post("/api/columns", &ObjReq { kind: String::new(), name: table }, cb)
    }
    pub fn save(&self, r: SaveReq, cb: impl FnOnce(Result<String, String>) + Send + 'static) { self.post("/api/save", &r, cb) }
    pub fn details(&self, r: ObjReq, cb: impl FnOnce(Result<Vec<(String, String)>, String>) + Send + 'static) {
        self.post("/api/details", &r, cb)
    }
    pub fn triggers(&self, table: String, cb: impl FnOnce(Result<Vec<TriggerInfo>, String>) + Send + 'static) {
        self.post("/api/triggers", &ObjReq { kind: "TABLE".into(), name: table }, cb)
    }
    pub fn table(&self, name: String, cb: impl FnOnce(Result<TableDef, String>) + Send + 'static) {
        self.post("/api/table", &ObjReq { kind: "TABLE".into(), name }, cb)
    }
    pub fn exec(&self, stmts: Vec<String>, cb: impl FnOnce(Result<String, String>) + Send + 'static) { self.post("/api/exec", &stmts, cb) }
    pub fn declaration(&self, name: String, cb: impl FnOnce(Result<Declaration, String>) + Send + 'static) {
        self.post("/api/declaration", &name, cb)
    }
    pub fn search(&self, r: SearchReq, cb: impl FnOnce(Result<SearchResp, String>) + Send + 'static) { self.post("/api/search", &r, cb) }
    pub fn debug_template(&self, r: ObjReq, cb: impl FnOnce(Result<DebugTemplate, String>) + Send + 'static) { self.post("/api/debug/template", &r, cb) }
    pub fn debug_start(&self, r: DebugStart, cb: impl FnOnce(Result<DebugState, String>) + Send + 'static) { self.post("/api/debug/start", &r, cb) }
    pub fn debug_step(&self, r: DebugStep, cb: impl FnOnce(Result<DebugState, String>) + Send + 'static) { self.post("/api/debug/step", &r, cb) }
    pub fn debug_break(&self, r: DebugBreak, cb: impl FnOnce(Result<(), String>) + Send + 'static) { self.post("/api/debug/break", &r, cb) }
    pub fn debug_values(&self, names: Vec<String>, cb: impl FnOnce(Result<Vec<(String, String)>, String>) + Send + 'static) {
        self.post("/api/debug/values", &names, cb)
    }
    pub fn debug_stop(&self) { self.post("/api/debug/stop", &(), |_: Result<(), String>| {}) }
    pub fn run(&self, sql: String, page: usize, cursor: Option<u64>, autocommit: bool, shape: (String, String), cb: impl FnOnce(Result<RunOut, String>) + Send + 'static) {
        self.run_req(RunReq { sql, page, cursor, autocommit, filter: shape.0, order: shape.1, binds: Binds::new(), output: false }, cb)
    }
    /// Runs a statement as asked: with values for its bind variables, and reading its DBMS_OUTPUT.
    pub fn run_req(&self, r: RunReq, cb: impl FnOnce(Result<RunOut, String>) + Send + 'static) {
        self.post("/api/run", &r, cb)
    }
    pub fn end_tx(&self, commit: bool, cb: impl FnOnce(Result<bool, String>) + Send + 'static) { self.post("/api/end_tx", &commit, cb) }
    pub fn fetch(&self, r: FetchReq, cb: impl FnOnce(Result<FetchResp, String>) + Send + 'static) { self.post("/api/fetch", &r, cb) }
    pub fn lob_write(&self, r: LobWriteReq, cb: impl FnOnce(Result<LobWritten, String>) + Send + 'static) {
        self.post("/api/lob_write", &r, cb)
    }
    pub fn lob(&self, r: LobReq, cb: impl FnOnce(Result<LobChunk, String>) + Send + 'static) { self.post("/api/lob", &r, cb) }
    /// Interrupts the statement or fetch running on the session's connection.
    pub fn cancel(&self) { self.post("/api/cancel", &(), |_: Result<(), String>| {}) }
    pub fn close(&self, cursor: u64) { self.post("/api/close", &cursor, |_: Result<(), String>| {}) }
}
