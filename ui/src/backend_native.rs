//! Desktop backend: calls Oracle in-process on worker threads. No sockets are opened.
use common::{debug::*, table::{TableDef, TriggerInfo}, *};
use db::Connection;
use std::{collections::HashMap, sync::{Arc, Mutex}};

#[derive(Default, Clone)]
pub struct Backend {
    conn: Arc<Mutex<Option<Arc<Connection>>>>,
    /// Kept (in memory only) for the debugger's own sessions.
    login: Arc<Mutex<Option<ConnectReq>>>,
    debugger: Arc<db::debug::Debugger>,
    /// Open query cursors by result tab.
    cursors: Arc<Mutex<HashMap<u64, db::Cursor>>>,
}

fn spawn<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
    cb: impl FnOnce(Result<T, String>) + Send + 'static,
) {
    std::thread::spawn(move || cb(f().map_err(|e| e.to_string())));
}

impl Backend {
    fn get(&self) -> anyhow::Result<Arc<Connection>> {
        self.conn.lock().unwrap().clone().ok_or_else(|| anyhow::anyhow!("not connected"))
    }
    pub fn connect(&self, r: ConnectReq, cb: impl FnOnce(Result<(), String>) + Send + 'static) {
        let (slot, login, debugger) = (self.conn.clone(), self.login.clone(), self.debugger.clone());
        spawn(move || {
            *slot.lock().unwrap() = Some(Arc::new(db::connect(&r)?));
            *login.lock().unwrap() = Some(r);
            debugger.stop();
            Ok(())
        }, cb);
    }
    /// Ends the session: the debugger stops, cursors close, and the connection closes once no running call uses it.
    pub fn disconnect(&self) {
        let c = self.conn.lock().unwrap().take();
        *self.login.lock().unwrap() = None;
        self.cursors.lock().unwrap().clear();
        let debugger = self.debugger.clone();
        std::thread::spawn(move || { debugger.stop(); drop(c); });
    }
    pub fn objects(&self, r: ObjReq, cb: impl FnOnce(Result<Vec<ObjItem>, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::objects(&c, &r) }, cb);
    }
    /// Compiles an object again.
    pub fn recompile(&self, r: ObjReq, cb: impl FnOnce(Result<Recompiled, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::recompile(&c, &r) }, cb);
    }
    pub fn source(&self, r: ObjReq, cb: impl FnOnce(Result<SourceResp, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::source(&c, &r) }, cb);
    }
    pub fn columns(&self, table: String, cb: impl FnOnce(Result<Vec<String>, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::columns(&c, &table) }, cb);
    }
    pub fn save(&self, r: SaveReq, cb: impl FnOnce(Result<String, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::save(&c, &r) }, cb);
    }
    pub fn table(&self, name: String, cb: impl FnOnce(Result<TableDef, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::table_def(&c, &name) }, cb);
    }
    /// Facts about a table, view or sequence (`r.kind`), as (label, value) pairs.
    pub fn details(&self, r: ObjReq, cb: impl FnOnce(Result<Vec<(String, String)>, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::object_details(&c, &r.name, &r.kind) }, cb);
    }
    pub fn triggers(&self, table: String, cb: impl FnOnce(Result<Vec<TriggerInfo>, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::table_triggers(&c, &table) }, cb);
    }
    pub fn exec(&self, stmts: Vec<String>, cb: impl FnOnce(Result<String, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::exec_all(&c, &stmts) }, cb);
    }
    pub fn declaration(&self, name: String, cb: impl FnOnce(Result<Declaration, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::declaration(&c, &name) }, cb);
    }
    pub fn search(&self, r: SearchReq, cb: impl FnOnce(Result<SearchResp, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::search_source(&c, &r) }, cb);
    }
    pub fn debug_template(&self, r: ObjReq, cb: impl FnOnce(Result<DebugTemplate, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::debug::template(&c, &r.kind, &r.name) }, cb);
    }
    pub fn debug_start(&self, r: DebugStart, cb: impl FnOnce(Result<DebugState, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || {
            let login = me.login.lock().unwrap().clone().ok_or_else(|| anyhow::anyhow!("not connected"))?;
            me.debugger.start(&login, &r)
        }, cb);
    }
    pub fn debug_step(&self, r: DebugStep, cb: impl FnOnce(Result<DebugState, String>) + Send + 'static) {
        let d = self.debugger.clone();
        spawn(move || d.step(&r), cb);
    }
    pub fn debug_break(&self, r: DebugBreak, cb: impl FnOnce(Result<(), String>) + Send + 'static) {
        let d = self.debugger.clone();
        spawn(move || d.breakpoint(&r), cb);
    }
    pub fn debug_values(&self, names: Vec<String>, cb: impl FnOnce(Result<Vec<(String, String)>, String>) + Send + 'static) {
        let d = self.debugger.clone();
        spawn(move || d.values(&names), cb);
    }
    pub fn debug_stop(&self) {
        let d = self.debugger.clone();
        std::thread::spawn(move || d.stop());
    }
    /// Runs a statement; a query returns `page` rows and, with `cursor`, keeps the rest for `fetch`.
    pub fn run(&self, sql: String, page: usize, cursor: Option<u64>, autocommit: bool, shape: (String, String), cb: impl FnOnce(Result<RunOut, String>) + Send + 'static) {
        self.run_req(RunReq { sql, page, cursor, autocommit, filter: shape.0, order: shape.1, binds: Binds::new(), output: false }, cb)
    }
    /// Runs a statement as asked: with values for its bind variables, and reading its DBMS_OUTPUT.
    pub fn run_req(&self, r: RunReq, cb: impl FnOnce(Result<RunOut, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || {
            if let Some(id) = r.cursor { me.cursors.lock().unwrap().remove(&id); }
            let c = me.get()?;
            let (resp, cur) = db::run_out(&c, &r)?;
            if let (Some(id), Some(cur)) = (r.cursor, cur) { me.cursors.lock().unwrap().insert(id, cur); }
            Ok(resp)
        }, cb);
    }
    pub fn fetch(&self, r: FetchReq, cb: impl FnOnce(Result<FetchResp, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || {
            let mut cur = me.cursors.lock().unwrap().remove(&r.cursor).ok_or_else(|| anyhow::anyhow!("the query is no longer open; run it again"))?;
            let (rows, more) = cur.fetch(r.rows)?;
            if cur.keep() { me.cursors.lock().unwrap().insert(r.cursor, cur); }
            Ok(FetchResp { rows, more })
        }, cb);
    }
    /// Writes a new value to a BLOB cell of a result's table.
    pub fn lob_write(&self, r: LobWriteReq, cb: impl FnOnce(Result<LobWritten, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || {
            let c = me.get()?;
            let size = if r.clob { db::write_clob(&c, &r)? } else {
                let mut cursors = me.cursors.lock().unwrap();
                let cur = cursors.get_mut(&r.cursor).ok_or_else(|| anyhow::anyhow!("the query is no longer open; run it again"))?;
                cur.write_lob(&c, &r)?
            };
            Ok(LobWritten { size, open_tx: db::open_tx(&c)? })
        }, cb);
    }
    /// Reads part of a BLOB cell of a result.
    pub fn lob(&self, r: LobReq, cb: impl FnOnce(Result<LobChunk, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || {
            let mut cursors = me.cursors.lock().unwrap();
            let cur = cursors.get_mut(&r.cursor).ok_or_else(|| anyhow::anyhow!("the query is no longer open; run it again"))?;
            cur.read_lob(r.row, r.col, r.offset, r.len)
        }, cb);
    }
    /// Commits (or rolls back) the transaction; returns whether one is still open.
    pub fn end_tx(&self, commit: bool, cb: impl FnOnce(Result<bool, String>) + Send + 'static) {
        let me = self.clone();
        spawn(move || { let c = me.get()?; db::end_tx(&c, commit)?; db::open_tx(&c) }, cb);
    }
    /// Interrupts the statement or fetch running on the connection.
    pub fn cancel(&self) {
        if let Ok(c) = self.get() { std::thread::spawn(move || { let _ = db::cancel(&c); }); }
    }
    /// Closes a result tab's cursor.
    pub fn close(&self, cursor: u64) { self.cursors.lock().unwrap().remove(&cursor); }
}
