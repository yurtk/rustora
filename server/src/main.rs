//! HTTP gateway used ONLY by the web build. The desktop app calls `db` directly and opens no port.
use axum::{extract::State, http::{HeaderMap, StatusCode}, routing::post, Json, Router};
use common::*;
use db::Connection;
use serde::Serialize;
use std::{collections::HashMap, sync::{atomic::AtomicBool, Arc, Mutex}};
use tower_http::services::ServeDir;

/// A browser's database session, with its login (for the debugger's own sessions) and debug session.
struct Session {
    conn: Arc<Connection>,
    login: ConnectReq,
    debugger: db::debug::Debugger,
    /// Open query cursors by the browser's result tab id.
    cursors: Mutex<HashMap<u64, db::Cursor>>,
}
type Sessions = Arc<Mutex<HashMap<String, Arc<Session>>>>;
type Rsp<T> = Result<Json<T>, (StatusCode, String)>;

fn bad<E: ToString>(e: E) -> (StatusCode, String) { (StatusCode::BAD_REQUEST, e.to_string()) }

fn session(s: &Sessions, h: &HeaderMap) -> Result<Arc<Session>, (StatusCode, String)> {
    let id = h.get("x-session").and_then(|v| v.to_str().ok()).unwrap_or("");
    s.lock().unwrap().get(id).cloned().ok_or((StatusCode::UNAUTHORIZED, "not connected".into()))
}

fn conn(s: &Sessions, h: &HeaderMap) -> Result<Arc<Connection>, (StatusCode, String)> { Ok(session(s, h)?.conn.clone()) }

async fn blocking<T: Serialize + Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Rsp<T> {
    tokio::task::spawn_blocking(f).await.map_err(bad)?.map(Json).map_err(bad)
}

/// Ctrl+C / SIGTERM handling. The Oracle client library can replace the process's signal handlers when it
/// loads or connects, which made Ctrl+C appear dead. So the flag-setting handlers are (re)installed at
/// startup and after every successful connect, and a plain OS thread (independent of the tokio runtime and
/// of any blocked database calls) watches the flag and exits the process.
static STOP: std::sync::LazyLock<Arc<AtomicBool>> = std::sync::LazyLock::new(Default::default);

fn install_signal_handlers() {
    #[cfg(unix)]
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register(sig, STOP.clone());
    }
}

fn spawn_stop_watcher() {
    std::thread::spawn(|| loop {
        if STOP.load(std::sync::atomic::Ordering::Relaxed) {
            println!("\nshutting down");
            std::process::exit(0);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    });
}

async fn connect(State(s): State<Sessions>, Json(r): Json<ConnectReq>) -> Rsp<ConnectResp> {
    let login = r.clone();
    let c = tokio::task::spawn_blocking(move || db::connect(&r)).await.map_err(bad)?.map_err(bad)?;
    let id = uuid::Uuid::new_v4().to_string();
    s.lock().unwrap().insert(id.clone(), Arc::new(Session { conn: Arc::new(c), login, debugger: Default::default(), cursors: Default::default() }));
    install_signal_handlers(); // in case the Oracle client just replaced them
    Ok(Json(ConnectResp { session: id }))
}
/// Ends a session: its debugger stops, and its connection closes once no running call uses it.
async fn disconnect(State(s): State<Sessions>, h: HeaderMap) -> Rsp<()> {
    let id = h.get("x-session").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let Some(ss) = s.lock().unwrap().remove(&id) else { return Ok(Json(())) };
    blocking(move || { ss.debugger.stop(); Ok(()) }).await
}
async fn objects(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<Vec<ObjItem>> {
    let c = conn(&s, &h)?;
    blocking(move || db::objects(&c, &r)).await
}
async fn recompile(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<Recompiled> {
    let c = conn(&s, &h)?;
    blocking(move || db::recompile(&c, &r)).await
}
async fn source(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<SourceResp> {
    let c = conn(&s, &h)?;
    blocking(move || db::source(&c, &r)).await
}
async fn columns(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<Vec<String>> {
    let c = conn(&s, &h)?;
    blocking(move || db::columns(&c, &r.name)).await
}
async fn save(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<SaveReq>) -> Rsp<String> {
    let c = conn(&s, &h)?;
    blocking(move || db::save(&c, &r)).await
}
async fn table(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<common::table::TableDef> {
    let c = conn(&s, &h)?;
    blocking(move || db::table_def(&c, &r.name)).await
}
async fn details(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<Vec<(String, String)>> {
    let c = conn(&s, &h)?;
    blocking(move || db::object_details(&c, &r.name, &r.kind)).await
}
async fn triggers(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<Vec<common::table::TriggerInfo>> {
    let c = conn(&s, &h)?;
    blocking(move || db::table_triggers(&c, &r.name)).await
}
async fn exec(State(s): State<Sessions>, h: HeaderMap, Json(stmts): Json<Vec<String>>) -> Rsp<String> {
    let c = conn(&s, &h)?;
    blocking(move || db::exec_all(&c, &stmts)).await
}
async fn declaration(State(s): State<Sessions>, h: HeaderMap, Json(name): Json<String>) -> Rsp<Declaration> {
    let c = conn(&s, &h)?;
    blocking(move || db::declaration(&c, &name)).await
}
async fn search(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<SearchReq>) -> Rsp<SearchResp> {
    let c = conn(&s, &h)?;
    blocking(move || db::search_source(&c, &r)).await
}
async fn debug_template(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<ObjReq>) -> Rsp<debug::DebugTemplate> {
    let c = conn(&s, &h)?;
    blocking(move || db::debug::template(&c, &r.kind, &r.name)).await
}
async fn debug_start(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<debug::DebugStart>) -> Rsp<debug::DebugState> {
    let ss = session(&s, &h)?;
    blocking(move || ss.debugger.start(&ss.login, &r)).await
}
async fn debug_step(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<debug::DebugStep>) -> Rsp<debug::DebugState> {
    let ss = session(&s, &h)?;
    blocking(move || ss.debugger.step(&r)).await
}
async fn debug_break(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<debug::DebugBreak>) -> Rsp<()> {
    let ss = session(&s, &h)?;
    blocking(move || ss.debugger.breakpoint(&r)).await
}
async fn debug_values(State(s): State<Sessions>, h: HeaderMap, Json(names): Json<Vec<String>>) -> Rsp<Vec<(String, String)>> {
    let ss = session(&s, &h)?;
    blocking(move || ss.debugger.values(&names)).await
}
async fn debug_stop(State(s): State<Sessions>, h: HeaderMap) -> Rsp<()> {
    let ss = session(&s, &h)?;
    blocking(move || { ss.debugger.stop(); Ok(()) }).await
}
async fn run(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<RunReq>) -> Rsp<RunOut> {
    let ss = session(&s, &h)?;
    blocking(move || {
        if let Some(id) = r.cursor { ss.cursors.lock().unwrap().remove(&id); }
        let (resp, cur) = db::run_out(&ss.conn, &r)?;
        if let (Some(id), Some(cur)) = (r.cursor, cur) { ss.cursors.lock().unwrap().insert(id, cur); }
        Ok(resp)
    }).await
}
async fn fetch(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<FetchReq>) -> Rsp<FetchResp> {
    let ss = session(&s, &h)?;
    blocking(move || {
        let mut cur = ss.cursors.lock().unwrap().remove(&r.cursor).ok_or_else(|| anyhow::anyhow!("the query is no longer open; run it again"))?;
        let (rows, more) = cur.fetch(r.rows)?;
        if cur.keep() { ss.cursors.lock().unwrap().insert(r.cursor, cur); }
        Ok(FetchResp { rows, more })
    }).await
}
async fn lob_write(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<LobWriteReq>) -> Rsp<LobWritten> {
    let ss = session(&s, &h)?;
    blocking(move || {
        let size = if r.clob { db::write_clob(&ss.conn, &r)? } else {
            let mut cursors = ss.cursors.lock().unwrap();
            let cur = cursors.get_mut(&r.cursor).ok_or_else(|| anyhow::anyhow!("the query is no longer open; run it again"))?;
            cur.write_lob(&ss.conn, &r)?
        };
        Ok(LobWritten { size, open_tx: db::open_tx(&ss.conn)? })
    }).await
}
async fn lob(State(s): State<Sessions>, h: HeaderMap, Json(r): Json<LobReq>) -> Rsp<LobChunk> {
    let ss = session(&s, &h)?;
    blocking(move || {
        let mut cursors = ss.cursors.lock().unwrap();
        let cur = cursors.get_mut(&r.cursor).ok_or_else(|| anyhow::anyhow!("the query is no longer open; run it again"))?;
        cur.read_lob(r.row, r.col, r.offset, r.len)
    }).await
}
async fn end_tx(State(s): State<Sessions>, h: HeaderMap, Json(commit): Json<bool>) -> Rsp<bool> {
    let c = conn(&s, &h)?;
    blocking(move || { db::end_tx(&c, commit)?; db::open_tx(&c) }).await
}
/// Interrupts the call running on the session's connection; it runs beside it (the connection is not locked).
async fn cancel(State(s): State<Sessions>, h: HeaderMap) -> Rsp<()> {
    let c = conn(&s, &h)?;
    blocking(move || db::cancel(&c)).await
}
async fn close(State(s): State<Sessions>, h: HeaderMap, Json(cursor): Json<u64>) -> Rsp<()> {
    session(&s, &h)?.cursors.lock().unwrap().remove(&cursor);
    Ok(Json(()))
}

#[tokio::main]
async fn main() {
    install_signal_handlers();
    spawn_stop_watcher();
    #[cfg(not(unix))]
    tokio::spawn(async { let _ = tokio::signal::ctrl_c().await; std::process::exit(0) });
    let app = Router::new()
        .route("/api/connect", post(connect))
        .route("/api/disconnect", post(disconnect))
        .route("/api/objects", post(objects))
        .route("/api/source", post(source))
        .route("/api/recompile", post(recompile))
        .route("/api/columns", post(columns))
        .route("/api/run", post(run))
        .route("/api/fetch", post(fetch))
        .route("/api/lob", post(lob))
        // (a file's content, in Base64; the default limit is 2 MB)
        .route("/api/lob_write", post(lob_write).layer(axum::extract::DefaultBodyLimit::max(common::LOB_WRITE_MAX / 3 * 4 + (1 << 20))))
        .route("/api/close", post(close))
        .route("/api/cancel", post(cancel))
        .route("/api/end_tx", post(end_tx))
        .route("/api/save", post(save))
        .route("/api/table", post(table))
        .route("/api/triggers", post(triggers))
        .route("/api/details", post(details))
        .route("/api/exec", post(exec))
        .route("/api/search", post(search))
        .route("/api/declaration", post(declaration))
        .route("/api/debug/template", post(debug_template))
        .route("/api/debug/start", post(debug_start))
        .route("/api/debug/step", post(debug_step))
        .route("/api/debug/break", post(debug_break))
        .route("/api/debug/values", post(debug_values))
        .route("/api/debug/stop", post(debug_stop))
        .fallback_service(ServeDir::new(std::env::var("UI_DIST").unwrap_or("ui/dist".into())))
        .with_state(Sessions::default());
    let addr = std::env::var("BIND").unwrap_or("127.0.0.1:8080".into());
    println!("listening on http://{addr}");
    axum::serve(tokio::net::TcpListener::bind(addr).await.unwrap(), app).await.unwrap();
}
