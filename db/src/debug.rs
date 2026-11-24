//! PL/SQL debugger on DBMS_DEBUG.
//!
//! Two sessions of their own (with the user's login): the *target* session switches debugging on and runs the test
//! script, and blocks in it whenever the program is suspended; the *debugger* session attaches to it and drives it
//! (synchronize, continue with step flags, breakpoints, variable values, backtrace). The target runs on a thread of
//! its own. Code is debuggable when compiled with debug information, and the user needs the DEBUG CONNECT SESSION
//! privilege. Changes made by the debugged code are rolled back at the end.

use anyhow::{anyhow, Result};
use common::{debug::*, ConnectReq};
use oracle::{sql_type::OracleType, Connection};
use std::{collections::HashMap, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, thread::JoinHandle};

/// The connect string of a debug session. PL/SQL debugging needs both sessions on a dedicated server (through
/// shared or pooled DRCP servers the program's session, once suspended in DBMS_DEBUG, never answers the debugger)
/// and on one instance (DBMS_DEBUG's messages do not cross instances of a RAC database; a service name may spread
/// sessions over them). An Easy Connect string (`host[:port]/service[:server][/instance]`) becomes a descriptor with
/// SERVER=DEDICATED and, when given, INSTANCE_NAME; other strings (TNS aliases, descriptors, Easy Connect Plus with
/// `?` parameters) are left as they are.
pub fn debug_connect(cs: &str, instance: Option<&str>) -> String {
    let t = cs.trim();
    if t.contains(['(', '?', '@', ' ']) { return cs.to_string(); }
    let body = t.strip_prefix("//").unwrap_or(t);
    let Some((hostport, rest)) = body.split_once('/') else { return cs.to_string() }; // a TNS alias, or no service
    let (service, inst) = match rest.split_once('/') { Some((s, i)) => (s, Some(i)), None => (rest, None) };
    let service = service.split(':').next().unwrap_or_default(); // a server type given is replaced
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h, p),
        _ => (hostport, "1521"),
    };
    if host.is_empty() || service.is_empty() { return cs.to_string(); }
    let inst = instance.or(inst).filter(|i| !i.is_empty()).map_or(String::new(), |i| format!("(INSTANCE_NAME={i})"));
    format!("(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST={host})(PORT={port}))(CONNECT_DATA=(SERVICE_NAME={service}){inst}(SERVER=DEDICATED)))")
}

#[cfg(test)]
mod tests {
    #[test]
    fn debug_connect_strings() {
        use super::debug_connect as dc;
        let d = |h: &str, p: &str, s: &str, i: &str| format!(
            "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST={h})(PORT={p}))(CONNECT_DATA=(SERVICE_NAME={s}){i}(SERVER=DEDICATED)))");
        assert_eq!(dc("ora:1521/oxt", None), d("ora", "1521", "oxt", ""));
        assert_eq!(dc("ora:1521/oxt", Some("oxt2")), d("ora", "1521", "oxt", "(INSTANCE_NAME=oxt2)"));
        assert_eq!(dc("//db/orcl:shared", None), d("db", "1521", "orcl", ""));
        assert_eq!(dc("db:1522/orcl/inst1", None), d("db", "1522", "orcl", "(INSTANCE_NAME=inst1)"));
        assert_eq!(dc("ORCL", Some("x")), "ORCL"); // a TNS alias
        let desc = "(DESCRIPTION=(ADDRESS=(HOST=db)(PORT=1521))(CONNECT_DATA=(SERVICE_NAME=orcl)))";
        assert_eq!(dc(desc, None), desc);
        assert_eq!(dc("tcps://db:2484/orcl?wallet_location=/w", None), "tcps://db:2484/orcl?wallet_location=/w");
    }
}

/// What a DBMS_DEBUG call that waits for the program came back with.
enum Got {
    /// Nothing within its timeout (a second): the program is still running, or has not come yet.
    Timeout,
    /// The program has ended.
    Ended,
    /// The program stopped: on which line, why (words for the reasons shown), and how deep in
    /// its call stack (the frame number for GET_VALUE and the call stack's current frame).
    Stopped { line: usize, reason: String, depth: i64, unit: Option<Unit> },
}

/// What Stop uses while a debug call runs: a flag that the waits check, and the two sessions, whose running calls it
/// breaks (as a query's Stop does). Any call can then be given up: compiling (which waits while another session uses
/// the unit), switching debugging on, attaching, waiting for the program.
///
/// It also keeps the step under way ("running to the next breakpoint") and, on Stop, what Oracle says the two
/// sessions were waiting for (read over a connection of its own: a blocked session cannot tell), for the message.
#[derive(Default)]
pub struct Cancel {
    flag: AtomicBool,
    /// The sessions whose running calls Stop breaks, named.
    conns: Mutex<Vec<(&'static str, Arc<Connection>)>>,
    login: Mutex<Option<ConnectReq>>,
    /// The sessions, named, by SID.
    sids: Mutex<Vec<(&'static str, i64, String)>>,
    step: Mutex<String>,
    report: Mutex<String>,
}

impl Cancel {
    fn reset(&self, login: Option<&ConnectReq>) {
        self.flag.store(false, Ordering::Relaxed);
        self.conns.lock().unwrap().clear();
        self.sids.lock().unwrap().clear();
        *self.login.lock().unwrap() = login.cloned();
        self.step.lock().unwrap().clear();
        self.report.lock().unwrap().clear();
    }
    /// A session to break on Stop, and to report on.
    /// Returns the session's instance name.
    fn add(&self, name: &'static str, c: &Arc<Connection>) -> Option<String> {
        self.conns.lock().unwrap().push((name, c.clone()));
        let r = c.query_row_as::<(i64, Option<String>, Option<String>)>(
            "SELECT TO_NUMBER(SYS_CONTEXT('USERENV', 'SID')), SYS_CONTEXT('USERENV', 'INSTANCE_NAME'),
                    SYS_CONTEXT('USERENV', 'SERVER_HOST') FROM dual", &[]).ok()?;
        let (sid, instance, host) = r;
        let place = format!("instance {} on {}", instance.clone().unwrap_or_default(), host.unwrap_or_default());
        self.sids.lock().unwrap().push((name, sid, place));
        instance
    }
    /// The step under way, named for the message after Stop.
    fn at(&self, step: impl Into<String>) { *self.step.lock().unwrap() = step.into(); }
    fn requested(&self) -> bool { self.flag.load(Ordering::Relaxed) }
    fn stop(&self) {
        self.flag.store(true, Ordering::Relaxed);
        *self.report.lock().unwrap() = self.sessions();
        for (_, c) in self.conns.lock().unwrap().iter() { let _ = c.break_execution(); }
    }
    /// "Debugging stopped while setting a breakpoint at KUB.DIVIDE line 9. Debugger session (SID 51): ACTIVE, …"
    fn message(&self) -> String {
        let step = self.step.lock().unwrap().clone();
        let report = self.report.lock().unwrap().clone();
        if step.is_empty() { format!("Debugging stopped. {report}") } else { format!("Debugging stopped while {step}. {report}") }
    }
    /// What the sessions are doing, from V$SESSION (which needs the privilege to read it).
    fn sessions(&self) -> String {
        let sids = self.sids.lock().unwrap().clone();
        let Some(login) = self.login.lock().unwrap().clone() else { return String::new() };
        if sids.is_empty() { return String::new(); }
        let c = match crate::connect(&login) { Ok(c) => c, Err(e) => return format!("(The sessions' state could not be read: {e})") };
        sids.iter().map(|(name, sid, place)| {
            match c.query_row_as::<(Option<String>, Option<String>, Option<i64>, Option<i64>)>(
                "SELECT status, event, seconds_in_wait, blocking_session FROM v$session WHERE sid = :1", &[sid]) {
                Ok((status, event, secs, blocker)) => format!("{name} (SID {sid}, {place}): {}, waiting for \"{}\" ({} s){}.",
                    status.unwrap_or_default(), event.unwrap_or_default(), secs.unwrap_or(0),
                    blocker.map_or(String::new(), |b| format!(", blocked by SID {b}"))),
                // (V$SESSION is not readable for every user)
                Err(_) => format!("{name}: SID {sid}, {place}."),
            }
        }).collect::<Vec<_>>().join(" ")
    }
}

pub struct DebugSession {
    dbg: Arc<Connection>,
    /// The target session's thread; returns the program's DBMS_OUTPUT and outcome.
    target: Option<JoinHandle<String>>,
    /// Breakpoint numbers DBMS_DEBUG gave.
    breakpoints: HashMap<Breakpoint, i64>,
    last_unit: Option<Unit>,
    cancel: Arc<Cancel>,
    /// For reading the dictionary (units' source): neither debug session.
    dict: Arc<Connection>,
    /// The current frame's number (the call stack's depth where the program stopped).
    depth: i64,
    /// What DBMS_DEBUG last said about the stop, for the message after Stop ("DBMS_DEBUG reason 3, breakpoint 1").
    said: String,
    /// Units' source, read before the program starts where it can be (as SQL Developer does), else when first shown.
    sources: HashMap<Unit, Vec<String>>,
}

/// Explains the usual reasons debugging cannot start.
fn hint(e: oracle::Error) -> anyhow::Error {
    let s = e.to_string();
    if s.contains("ORA-01031") || s.contains("ORA-30683") {
        anyhow!("{s}\nDebugging needs the DEBUG CONNECT SESSION privilege (GRANT DEBUG CONNECT SESSION TO <user>).")
    } else {
        anyhow!(s)
    }
}

fn source(c: &Connection, u: &Unit) -> Result<Vec<String>> {
    let rows = c.query_as::<Option<String>>(
        "SELECT text FROM all_source WHERE owner = :o AND name = :n AND type = :t ORDER BY line",
        &[&u.owner, &u.name, &u.kind])?;
    rows.map(|r| Ok(r?.unwrap_or_default().trim_end_matches(['\n', '\r']).to_string())).collect()
}

/// How long compiling with debug information may wait for other sessions to stop using the unit.
const COMPILE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether a unit (a package's or type's specification and body both) is compiled with debug information already.
fn debug_compiled(c: &Connection, u: &Unit) -> bool {
    let kinds = match u.kind.as_str() {
        "PACKAGE" | "PACKAGE BODY" => vec!["PACKAGE", "PACKAGE BODY"],
        "TYPE" | "TYPE BODY" => vec!["TYPE", "TYPE BODY"],
        k => vec![k],
    };
    // ALL_PROBE_OBJECTS.DEBUGINFO, as debuggers check it ('T': compiled with debug information)
    if let Ok(rows) = c.query_as::<(String, Option<String>)>(
        "SELECT object_type, debuginfo FROM all_probe_objects WHERE owner = :o AND object_name = :n", &[&u.owner, &u.name]) {
        let rows: Vec<(String, Option<String>)> = rows.filter_map(Result::ok).filter(|r| kinds.contains(&r.0.as_str())).collect();
        if !rows.is_empty() { return rows.iter().all(|r| r.1.as_deref() == Some("T")); }
    }
    let rows = c.query_as::<(String, Option<String>)>(
        "SELECT type, plsql_debug FROM all_plsql_object_settings WHERE owner = :o AND name = :n", &[&u.owner, &u.name]);
    let Ok(rows) = rows else { return false };
    let rows: Vec<(String, Option<String>)> = rows.filter_map(Result::ok).filter(|r| kinds.contains(&r.0.as_str())).collect();
    !rows.is_empty() && rows.iter().all(|r| r.1.as_deref() == Some("TRUE"))
}

/// The other sessions using a unit, as "SID 45 (rustora, ACTIVE)"; empty when they cannot be seen (V$ACCESS and
/// V$SESSION need the privilege to read them).
fn users_of(c: &Connection, u: &Unit) -> Vec<String> {
    let rows = c.query_as::<(i64, Option<String>, Option<String>, Option<String>)>(
        "SELECT s.sid, s.username, s.program, s.status FROM v$access a JOIN v$session s ON s.sid = a.sid
          WHERE a.owner = :o AND a.object = :n AND s.sid <> SYS_CONTEXT('USERENV', 'SID') ORDER BY s.sid",
        &[&u.owner, &u.name]);
    let Ok(rows) = rows else { return vec![] };
    rows.filter_map(Result::ok).map(|(sid, user, program, status)| {
        format!("SID {sid} ({})", [user, program, status].into_iter().flatten().collect::<Vec<_>>().join(", "))
    }).collect()
}

/// Recompiles a unit with debug information, unless it has it already. Oracle waits, without a limit, while another
/// session uses the unit (runs it, or is paused in it by a debugger): after COMPILE_WAIT the compile is broken off,
/// naming the sessions using it where they can be seen.
fn compile_debug(c: &Arc<Connection>, u: &Unit) -> Result<()> {
    use std::sync::atomic::AtomicBool;
    if debug_compiled(c, u) { return Ok(()); }
    let n = format!("\"{}\".\"{}\"", u.owner, u.name);
    let sql = match u.kind.as_str() {
        "PACKAGE" | "PACKAGE BODY" => format!("ALTER PACKAGE {n} COMPILE DEBUG"),
        "TYPE" | "TYPE BODY" => format!("ALTER TYPE {n} COMPILE DEBUG"),
        k => format!("ALTER {k} {n} COMPILE DEBUG"),
    };
    let (done, late) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let watchdog = {
        let (c, done, late) = (c.clone(), done.clone(), late.clone());
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < COMPILE_WAIT {
                if done.load(Ordering::Relaxed) { return; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if !done.load(Ordering::Relaxed) {
                late.store(true, Ordering::Relaxed);
                let _ = c.break_execution();
            }
        })
    };
    let res = c.execute(&sql, &[]);
    done.store(true, Ordering::Relaxed);
    let _ = watchdog.join();
    match res {
        Ok(_) => Ok(()),
        Err(_) if late.load(Ordering::Relaxed) => {
            let users = users_of(c, u);
            let who = if users.is_empty() { String::new() } else { format!(" Sessions using it: {}.", users.join("; ")) };
            Err(anyhow!("{}.{} is in use by another session, so it could not be recompiled within {} s.{who} \
                End that session (or wait until it is done) and Start again.", u.owner, u.name, COMPILE_WAIT.as_secs()))
        }
        Err(e) => Err(anyhow!("{sql}: {e}")),
    }
}

/// Runs the test script in the target session; returns its DBMS_OUTPUT and how it ended.
///
/// After the program, debugging is switched off first (as SQL Developer does): DEBUG_OFF is a PL/SQL call, and so
/// starts the interpreter under the debugger once more, which lets it run (see `release`); then DBMS_OUTPUT is read.
fn run_target(c: Arc<Connection>, script: String) -> String {
    let res = c.execute(&script, &[]);
    let _ = c.execute("BEGIN DBMS_DEBUG.DEBUG_OFF; END;", &[]);
    let mut out = String::new();
    let read = c.execute_named(
        "DECLARE l VARCHAR2(32767); s INTEGER; b VARCHAR2(32767);
         BEGIN
           LOOP
             DBMS_OUTPUT.GET_LINE(l, s);
             EXIT WHEN s = 1 OR NVL(LENGTH(b), 0) + NVL(LENGTH(l), 0) > 32000;
             b := b || l || CHR(10);
           END LOOP;
           :o := b;
         END;", &[("o", &OracleType::Varchar2(32767))]);
    if let Ok(Some(o)) = read.and_then(|st| st.bind_value::<_, Option<String>>("o")) { out = o; }
    let _ = c.rollback();
    match res {
        Ok(_) => out + "Finished. Changes made by the program were rolled back.",
        Err(e) => out + &format!("Ended with an error: {e}"),
    }
}

/// The DBMS_DEBUG calls are made as Oracle SQL Developer makes them (its session log): ATTACH_SESSION with
/// PROBE_VERSION and DEFAULT_TIMEOUT 60; SYNCHRONIZE and CONTINUE with DEFAULT_TIMEOUT 1, asking for the stack depth,
/// breakpoint and error information (not the program unit: that comes from PRINT_BACKTRACE), and SYNCHRONIZE again
/// while the program runs on; SET_BREAKPOINT with the namespace, owner, name and line only; GET_VALUE with the frame
/// number.
impl DebugSession {
    /// Opens the sessions, starts the script, and lets it run to the first breakpoint (with none, into the first unit
    /// it calls). Each step's error says which step it was ("compiling with debug information: ORA-…").
    pub fn start(login: &ConnectReq, r: &DebugStart, cancel: Arc<Cancel>) -> Result<(Self, DebugState)> {
        let at = |what: &'static str| move |e: anyhow::Error| anyhow!("{what}: {e}");
        cancel.at("opening the debug sessions");
        // both on a dedicated server, the debugger's on the program's instance (see `debug_connect`)
        let with = |cs: String| ConnectReq { connect_string: cs, ..login.clone() };
        let target = Arc::new(crate::connect(&with(debug_connect(&login.connect_string, None)))
            .map_err(at("opening the debugged session"))?);
        let instance = cancel.add("Program session", &target);
        let dbg = Arc::new(crate::connect(&with(debug_connect(&login.connect_string, instance.as_deref())))
            .map_err(at("opening the debugger's session"))?);
        let dbg_instance = cancel.add("Debugger session", &dbg);
        let dict = Arc::new(crate::connect(login).map_err(at("opening a session for the dictionary"))?);
        cancel.add("Dictionary session", &dict);
        if let (Some(a), Some(b)) = (&instance, &dbg_instance) {
            if a != b {
                anyhow::bail!("The program's session is on instance {a} and the debugger's on {b}: DBMS_DEBUG needs both \
                    on one instance. Connect with a SID or an instance name (host:port/service/instance).");
            }
        }
        if let Some(u) = &r.compile {
            cancel.at(format!("compiling {}.{} with debug information", u.owner, u.name));
            compile_debug(&target, u).map_err(at("compiling with debug information"))?;
        }
        // the source of the units to stop in, while nothing runs under the debugger
        let mut sources = HashMap::new();
        for u in r.compile.iter().chain(r.breakpoints.iter().map(|b| &b.unit)) {
            if sources.contains_key(u) { continue; }
            cancel.at(format!("reading the source of {}.{}", u.owner, u.name));
            sources.insert(u.clone(), source(&dict, u).map_err(at("reading the source"))?);
        }
        cancel.at("switching debugging on");
        // DBMS_OUTPUT, then a debug session ID of our own, unique to this run, and debugging switched on
        let on = |e: oracle::Error| anyhow!("switching debugging on: {e}");
        target.execute("BEGIN DBMS_OUTPUT.DISABLE; END;", &[]).map_err(on)?;
        target.execute("BEGIN DBMS_OUTPUT.ENABLE(NULL); END;", &[]).map_err(on)?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let wanted = format!("RUSTORA:{}:{nanos}", std::process::id());
        let st = target.execute_named(
            "DECLARE id VARCHAR2(128); BEGIN id := DBMS_DEBUG.INITIALIZE(:want, 0); DBMS_DEBUG.DEBUG_ON(TRUE); :id := id; END;",
            &[("want", &wanted), ("id", &OracleType::Varchar2(128))]).map_err(hint).map_err(at("switching debugging on"))?;
        let id: String = st.bind_value("id")?;
        cancel.at("attaching the debugger");
        dbg.execute_named(
            "DECLARE major BINARY_INTEGER; minor BINARY_INTEGER;
             BEGIN DBMS_DEBUG.ATTACH_SESSION(:id, 0); DBMS_DEBUG.PROBE_VERSION(major, minor); DBMS_DEBUG.default_timeout := 60; END;",
            &[("id", &id)]).map_err(hint).map_err(at("attaching the debugger"))?;
        let script = r.script.trim_end().trim_end_matches('/').trim_end().to_string();
        let thread = std::thread::spawn(move || run_target(target, script));
        let mut s = Self { dbg, target: Some(thread), breakpoints: HashMap::new(), last_unit: None, cancel, dict, depth: 0, said: String::new(), sources };
        s.cancel.at("waiting for the program to start");
        let Some(_) = s.wait("DBMS_DEBUG.SYNCHRONIZE(info, request)", 60).map_err(at("waiting for the program to start"))? else {
            let mut state = s.finish();
            // the script's session ended before it was ever suspended: it failed, or was not handed to the debugger
            state.warnings.push("The program ended without stopping in the debugger (see Output).".into());
            return Ok((s, state));
        };
        // as SQL Developer does next: a statement run in the program's session, through the debugger
        s.cancel.at(format!("running a statement in the program's session ({})", s.said));
        s.dbg.execute(
            "DECLARE results sys.dbms_debug_vc2coll; errm VARCHAR2(100);
             BEGIN
               DBMS_DEBUG.execute('DECLARE vc SYS.dbms_debug_vc2coll := SYS.dbms_debug_vc2coll(); '
                 || 'BEGIN vc.EXTEND(2); vc(1) := DBMS_SESSION.unique_session_id; vc(2) := NULL; :1 := vc; END;',
                 -1, 1, results, errm);
             END;", &[]).map_err(anyhow::Error::from).map_err(at("running a statement in the program's session"))?;
        let mut warnings = vec![];
        for bp in &r.breakpoints {
            if let Err(e) = s.breakpoint(bp, true) { warnings.push(e.to_string()); }
        }
        // to the first breakpoint; without any, into the first unit called
        let flags = if s.breakpoints.is_empty() { "DBMS_DEBUG.break_any_call + DBMS_DEBUG.break_exception" } else { "DBMS_DEBUG.break_exception" };
        s.cancel.at(format!("running to the first stop (before: {})", s.said));
        let mut state = s.go(&format!("DBMS_DEBUG.CONTINUE(info, {flags}, request)"), &r.watches)?;
        state.warnings.extend(warnings);
        Ok((s, state))
    }

    /// Resumes the program and waits until it stops again (or ends).
    pub fn step(&mut self, r: &DebugStep) -> Result<DebugState> {
        let flags = match r.kind {
            StepKind::Into => "DBMS_DEBUG.break_any_call + DBMS_DEBUG.break_exception",
            StepKind::Over => "DBMS_DEBUG.break_next_line + DBMS_DEBUG.break_exception",
            StepKind::Out => "DBMS_DEBUG.break_any_return + DBMS_DEBUG.break_exception",
            StepKind::Run => "DBMS_DEBUG.break_exception",
            StepKind::Abort => "DBMS_DEBUG.abort_execution",
        };
        self.cancel.at(format!("waiting for the program to stop (before: {})", self.said));
        self.go(&format!("DBMS_DEBUG.CONTINUE(info, {flags}, request)"), &r.watches)
    }

    /// Calls CONTINUE (`call`) and describes where the program stopped, or how it ended.
    fn go(&mut self, call: &str, watches: &[String]) -> Result<DebugState> {
        match self.wait(call, 1)? {
            None => Ok(self.finish()),
            Some((line, reason, unit)) => self.describe(line, reason, unit, watches),
        }
    }

    /// Calls SYNCHRONIZE or CONTINUE (`call`, with `info` and `request`; waiting `timeout` seconds), then SYNCHRONIZE
    /// while the program runs on (each waits a second), until it stops (its line and reason), ends (None), or Stop is
    /// pressed. SQL Developer waits a minute for the program's first stop, a second for the later ones.
    fn wait(&mut self, call: &str, timeout: u32) -> Result<Option<(usize, String, Option<Unit>)>> {
        let mut call = call.to_string();
        let mut timeout = timeout;
        loop {
            match self.dbms(&call, timeout)? {
                Got::Stopped { line, reason, depth, unit } => {
                    self.depth = depth;
                    return Ok(Some((line, reason, unit)));
                }
                Got::Ended => return Ok(None),
                Got::Timeout => {
                    if self.cancel.requested() { return Err(anyhow!("stopped")); }
                    // the program's session is done without the program stopping: it failed, or ran to its end
                    if self.target_done() { return Ok(None); }
                    call = "DBMS_DEBUG.SYNCHRONIZE(info, request)".into();
                    timeout = 1;
                }
            }
        }
    }

    /// One SYNCHRONIZE or CONTINUE, as SQL Developer makes it: DEFAULT_TIMEOUT is set to `timeout` before it, and back
    /// to 60 after it, each in a call of its own.
    fn dbms(&mut self, call: &str, timeout: u32) -> Result<Got> {
        self.dbg.execute(&format!("BEGIN DBMS_DEBUG.default_timeout := {timeout}; END;"), &[])?;
        let res = self.dbms_call(call);
        self.dbg.execute("BEGIN DBMS_DEBUG.default_timeout := 60; END;", &[])?;
        res
    }

    fn dbms_call(&mut self, call: &str) -> Result<Got> {
        let sql = format!(
            "DECLARE
               request BINARY_INTEGER := DBMS_DEBUG.info_getStackDepth + DBMS_DEBUG.info_getBreakpoint + DBMS_DEBUG.info_getOerInfo
                 + DBMS_DEBUG.info_getLineinfo;
               info DBMS_DEBUG.runtime_info;
               ret BINARY_INTEGER;
             BEGIN
               ret := {call};
               :owner := info.Program.Owner;
               :name := info.Program.Name;
               :kind := CASE info.Program.LibunitType WHEN DBMS_DEBUG.LibunitType_procedure THEN 'PROCEDURE'
                          WHEN DBMS_DEBUG.LibunitType_function THEN 'FUNCTION'
                          WHEN DBMS_DEBUG.LibunitType_package THEN 'PACKAGE'
                          WHEN DBMS_DEBUG.LibunitType_package_body THEN 'PACKAGE BODY'
                          WHEN DBMS_DEBUG.LibunitType_trigger THEN 'TRIGGER' END;
               :ret := ret;
               :said := 'DBMS_DEBUG returned ' || ret || ', reason ' || info.Reason || ', breakpoint ' || info.Breakpoint
                 || ', error ' || info.oer || ', depth ' || info.StackDepth;
               :timeout := CASE WHEN ret = DBMS_DEBUG.error_timeout THEN 1 ELSE 0 END;
               :ended := CASE WHEN info.terminated <> 0 OR info.Reason = DBMS_DEBUG.reason_exit THEN 1 ELSE 0 END;
               :reason := CASE info.Reason WHEN DBMS_DEBUG.reason_breakpoint THEN 'breakpoint'
                            WHEN DBMS_DEBUG.reason_exception THEN 'exception raised'
                            WHEN DBMS_DEBUG.reason_handler THEN 'exception handler' END;
               :depth := info.StackDepth;
               :lin := info.Line#;
             END;");
        let n = || OracleType::Int64;
        let st = self.dbg.execute_named(&sql, &[
            ("ret", &n()), ("said", &OracleType::Varchar2(300)), ("timeout", &n()), ("ended", &n()), ("reason", &OracleType::Varchar2(100)),
            ("depth", &n()), ("lin", &n()), ("owner", &OracleType::Varchar2(128)), ("name", &OracleType::Varchar2(128)),
            ("kind", &OracleType::Varchar2(30)),
        ])?;
        let int = |k: &str| -> Result<i64> { Ok(st.bind_value::<_, Option<i64>>(k)?.unwrap_or(0)) };
        self.said = st.bind_value::<_, Option<String>>("said")?.unwrap_or_default();
        if int("timeout")? != 0 { return Ok(Got::Timeout); }
        if int("ended")? != 0 { return Ok(Got::Ended); }
        let ret = int("ret")?;
        if ret != 0 { return Err(anyhow!("DBMS_DEBUG error {ret}")); }
        let text = |k: &str| -> Result<Option<String>> { Ok(st.bind_value::<_, Option<String>>(k)?.filter(|v| !v.is_empty())) };
        let unit = match (text("owner")?, text("name")?) {
            (Some(owner), Some(name)) => {
                let kind = match text("kind")? { Some(k) => k, None => self.unit_kind(&owner, &name)? };
                Some(Unit { kind, owner, name })
            }
            _ => None, // the test script
        };
        Ok(Got::Stopped {
            unit,
            line: int("lin")?.max(0) as usize,
            reason: st.bind_value::<_, Option<String>>("reason")?.unwrap_or_default(),
            depth: int("depth")?,
        })
    }

    /// Where the program stopped: its unit and the call stack (PRINT_BACKTRACE), the unit's source, the watches.
    fn describe(&mut self, line: usize, reason: String, unit: Option<Unit>, watches: &[String]) -> Result<DebugState> {
        let mut state = DebugState { line, reason, unit, ..Default::default() };
        // The call stack is the current position only: on some databases the program does not answer DBMS_DEBUG's
        // PRINT_BACKTRACE and PRINT_INSTANTIATIONS once it stops at a breakpoint, and the call cannot be broken off.
        if state.stack.is_empty() {
            state.stack = vec![match &state.unit { Some(u) => format!("{}.{}, line {line}", u.owner, u.name), None => format!("test script, line {line}") }];
        }
        if state.unit != self.last_unit {
            if let Some(u) = &state.unit {
                if !self.sources.contains_key(u) {
                    self.cancel.at(format!("reading the source of {}.{}", u.owner, u.name));
                    let text = source(&self.dict, u)?;
                    self.sources.insert(u.clone(), text);
                }
                state.source = self.sources.get(u).cloned();
            }
            self.last_unit = state.unit.clone();
        }
        if !watches.is_empty() {
            self.cancel.at(format!("reading the watched values (line {line}; {})", self.said));
            state.values = self.values(watches);
        }
        Ok(state)
    }

    /// The USER_SOURCE type of a unit PRINT_BACKTRACE does not name the type of (a type body, say).
    fn unit_kind(&self, owner: &str, name: &str) -> Result<String> {
        Ok(self.dict.query_as::<String>("SELECT type FROM all_source WHERE owner = :o AND name = :n AND line = 1",
            &[&owner, &name])?.next().transpose()?.unwrap_or_else(|| "PROCEDURE".into()))
    }

    /// Values of variables visible in the current frame.
    pub fn values(&self, names: &[String]) -> Vec<(String, String)> {
        names.iter().map(|n| {
            let r = self.dbg.execute_named(
                "DECLARE v VARCHAR2(32767); ret BINARY_INTEGER;
                 BEGIN
                   ret := DBMS_DEBUG.get_value(:n, :frame, v);
                   :v := CASE ret WHEN DBMS_DEBUG.success THEN v
                           WHEN DBMS_DEBUG.error_nullvalue THEN 'NULL'
                           WHEN DBMS_DEBUG.error_no_such_object THEN '(not visible here)'
                           WHEN DBMS_DEBUG.error_no_debug_info THEN '(no debug information)'
                           WHEN DBMS_DEBUG.error_indexed_table THEN '(collection)'
                           ELSE '(error ' || ret || ')' END;
                 END;", &[("n", &n.trim()), ("frame", &self.depth), ("v", &OracleType::Varchar2(32767))]);
            let v = r.and_then(|st| st.bind_value::<_, Option<String>>("v")).map(|v| v.unwrap_or_default());
            (n.clone(), v.unwrap_or_else(|e| format!("(error: {e})")))
        }).collect()
    }

    /// Sets or removes a breakpoint.
    pub fn breakpoint(&mut self, bp: &Breakpoint, on: bool) -> Result<()> {
        let what = || format!("{}.{} line {}", bp.unit.owner, bp.unit.name, bp.line);
        self.cancel.at(format!("{} a breakpoint at {} ({})", if on { "setting" } else { "removing" }, what(), self.said));
        if !on {
            let Some(n) = self.breakpoints.remove(bp) else { return Ok(()) };
            let st = self.dbg.execute_named(
                "DECLARE ret BINARY_INTEGER; BEGIN ret := DBMS_DEBUG.delete_breakpoint(:bp);
                   :err := CASE ret WHEN DBMS_DEBUG.success THEN NULL ELSE 'error ' || ret END; END;",
                &[("bp", &n), ("err", &OracleType::Varchar2(200))])?;
            if let Some(e) = st.bind_value::<_, Option<String>>("err")? { return Err(anyhow!("removing breakpoint at {}: {e}", what())); }
            return Ok(());
        }
        if self.breakpoints.contains_key(bp) { return Ok(()); }
        let ns = match bp.unit.kind.as_str() {
            "PACKAGE BODY" | "TYPE BODY" => "DBMS_DEBUG.Namespace_pkg_body",
            "TRIGGER" => "DBMS_DEBUG.Namespace_trigger",
            _ => "DBMS_DEBUG.Namespace_pkgspec_or_toplevel",
        };
        let line = bp.line as i64;
        let st = self.dbg.execute_named(&format!(
            "DECLARE pi DBMS_DEBUG.program_info; bn BINARY_INTEGER; ret BINARY_INTEGER;
             BEGIN
               pi.NameSpace := {ns}; pi.Owner := :o; pi.Name := :n; pi.Line# := :ln;
               ret := DBMS_DEBUG.set_breakpoint(pi, pi.Line#, bn);
               :err := CASE ret WHEN DBMS_DEBUG.success THEN NULL
                         WHEN DBMS_DEBUG.error_illegal_line THEN 'no code on that line'
                         WHEN DBMS_DEBUG.error_bad_handle THEN 'unit not found, or not compiled with debug information'
                         ELSE 'error ' || ret END;
               :bn := bn;
             END;"),
            &[("o", &bp.unit.owner), ("n", &bp.unit.name), ("ln", &line), ("err", &OracleType::Varchar2(200)), ("bn", &OracleType::Int64)])?;
        if let Some(e) = st.bind_value::<_, Option<String>>("err")? { return Err(anyhow!("breakpoint at {}: {e}", what())); }
        self.breakpoints.insert(bp.clone(), st.bind_value::<_, Option<i64>>("bn")?.unwrap_or(0));
        Ok(())
    }

    /// The program ended: collects its output.
    fn finish(&mut self) -> DebugState {
        self.release(false);
        // (never waits for a session that is still busy: its output is then not shown)
        let output = if self.target_done() {
            self.target.take().map(|t| t.join().unwrap_or_else(|_| "The debugged session failed.".into())).unwrap_or_default()
        } else {
            self.target = None;
            "The program's session has not finished; its output is not shown.".into()
        };
        DebugState { finished: true, output, ..Default::default() }
    }

    fn target_done(&self) -> bool { self.target.as_ref().is_none_or(|t| t.is_finished()) }

    /// Lets the program session's own calls after the program run (aborting the program first when `abort`), until
    /// its thread is done, for half a minute at most. Switching debugging off is a PL/SQL call, which starts the
    /// interpreter under the debugger again; unanswered, the session would stay suspended there (it does not notice a
    /// debugger leaving).
    fn release(&mut self, abort: bool) {
        let mut call = if abort { "DBMS_DEBUG.CONTINUE(info, DBMS_DEBUG.abort_execution, request)" } else { "DBMS_DEBUG.SYNCHRONIZE(info, request)" };
        for _ in 0..30 {
            if self.target_done() { return; }
            match self.dbms(call, 1) {
                // suspended again (in DEBUG_OFF): on, without breaks
                Ok(Got::Stopped { .. }) => { call = "DBMS_DEBUG.CONTINUE(info, 0 + DBMS_DEBUG.break_exception, request)"; continue; }
                Ok(_) => {}
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
            }
            call = "DBMS_DEBUG.SYNCHRONIZE(info, request)";
        }
    }
}

impl Drop for DebugSession {
    /// Aborts a program still under the debugger and lets its session switch debugging off (see `release`), then
    /// detaches.
    fn drop(&mut self) {
        if !self.target_done() { self.release(true); }
        let _ = self.dbg.execute("BEGIN DBMS_DEBUG.detach_session; END;", &[]);
    }
}

/// The debug session of a connection (at most one), as kept by the desktop backend and by the server.
/// A session ends when its program does, on an error, or on `stop`.
/// Stop works while a call runs (the session itself is locked then): see `Cancel`.
#[derive(Default)]
pub struct Debugger(Mutex<Option<DebugSession>>, Arc<Cancel>);

impl Debugger {
    pub fn start(&self, login: &ConnectReq, r: &DebugStart) -> Result<DebugState> {
        let mut slot = self.0.lock().unwrap();
        *slot = None; // a previous session is detached
        self.1.reset(Some(login));
        let res = DebugSession::start(login, r, self.1.clone());
        // after Stop, whatever came back: the window shows the debugging as ended, and the message says where
        if self.1.requested() { return Err(anyhow!(self.1.message())); }
        let (s, state) = res?;
        if !state.finished { *slot = Some(s); }
        Ok(state)
    }

    pub fn step(&self, r: &DebugStep) -> Result<DebugState> {
        let mut slot = self.0.lock().unwrap();
        let s = slot.as_mut().ok_or_else(|| anyhow!("no program is being debugged"))?;
        let mut res = s.step(r);
        if self.1.requested() { res = Err(anyhow!(self.1.message())); }
        if res.as_ref().map_or(true, |st| st.finished) { *slot = None; }
        res
    }

    pub fn breakpoint(&self, r: &DebugBreak) -> Result<()> {
        match self.0.lock().unwrap().as_mut() { Some(s) => s.breakpoint(&r.bp, r.on), None => Ok(()) }
    }

    pub fn values(&self, names: &[String]) -> Result<Vec<(String, String)>> {
        let slot = self.0.lock().unwrap();
        Ok(slot.as_ref().ok_or_else(|| anyhow!("no program is being debugged"))?.values(names))
    }

    /// Ends the debug session: a call in progress (of either session) is broken off first.
    pub fn stop(&self) {
        self.1.stop();
        *self.0.lock().unwrap() = None;
        self.1.conns.lock().unwrap().clear();
    }
}

/// The unit to debug for an object of the browser, its source, and a test script calling it.
pub fn template(c: &Connection, kind: &str, name: &str) -> Result<DebugTemplate> {
    let owner: String = c.query_row_as("SELECT USER FROM dual", &[])?;
    // a package's code is in its body
    let body = |k: &str| c.query_as::<String>("SELECT type FROM user_source WHERE name = :n AND type = :t AND line = 1", &[&name, &k])
        .map(|mut r| r.next().is_some());
    let unit_kind = match kind {
        "PACKAGE" if body("PACKAGE BODY")? => "PACKAGE BODY",
        "TYPE" if body("TYPE BODY")? => "TYPE BODY",
        k => k,
    };
    let unit = Unit { owner: owner.clone(), name: name.to_string(), kind: unit_kind.to_string() };
    let src = source(c, &unit)?;

    let script = match kind {
        "PROCEDURE" | "FUNCTION" => {
            let rows = arguments(c, "SELECT object_name, overload, argument_name, position, in_out, data_type, type_owner, type_name, type_subname
                FROM user_arguments WHERE object_name = :n AND package_name IS NULL AND data_level = 0 ORDER BY overload, sequence", name)?;
            rows.into_iter().next().map(|(_, args, ret)| test_script(name, &args, ret.as_deref())).unwrap_or_else(|| test_script(name, &[], None))
        }
        "PACKAGE" | "PACKAGE BODY" => {
            let subs = arguments(c, "SELECT object_name, overload, argument_name, position, in_out, data_type, type_owner, type_name, type_subname
                FROM user_arguments WHERE package_name = :n AND data_level = 0 ORDER BY object_name, overload, sequence", name)?;
            let mut s = String::from("-- Calls the first subprogram; to debug another, call it instead:\n");
            for (sub, args, _) in &subs {
                let list: Vec<&str> = args.iter().map(|a| a.name.as_str()).collect();
                s += &format!("--   {name}.{sub}({})\n", list.join(", "));
            }
            match subs.first() {
                Some((sub, args, ret)) => s + &test_script(&format!("{name}.{sub}"), args, ret.as_deref()),
                None => s + "BEGIN\n  NULL;\nEND;\n",
            }
        }
        _ => "-- Run code that uses this object, e.g. a statement that fires the trigger:\nBEGIN\n  NULL;\nEND;\n".into(),
    };
    Ok(DebugTemplate { unit, source: src, script })
}

/// Subprograms (name, arguments, function return type) from an ALL_ARGUMENTS query with the given columns.
fn arguments(c: &Connection, sql: &str, name: &str) -> Result<Vec<(String, Vec<Arg>, Option<String>)>> {
    let mut subs: Vec<(String, Option<String>, Vec<Arg>, Option<String>)> = vec![];
    for r in c.query(sql, &[&name])? {
        let r = r?;
        let (sub, overload): (String, Option<String>) = (r.get(0)?, r.get(1)?);
        if subs.last().is_none_or(|s| s.0 != sub || s.1 != overload) { subs.push((sub.clone(), overload.clone(), vec![], None)); }
        let cur = subs.last_mut().unwrap();
        let data_type: Option<String> = r.get(5)?;
        let Some(dt) = data_type else { continue }; // a subprogram without arguments
        let ty = script_type(&dt, r.get::<_, Option<String>>(6)?.as_deref(), r.get::<_, Option<String>>(7)?.as_deref(),
            r.get::<_, Option<String>>(8)?.as_deref());
        match r.get::<_, Option<String>>(2)? {
            None if r.get::<_, i64>(3)? == 0 => cur.3 = Some(ty), // a function's result
            None => {}
            Some(arg) => cur.2.push(Arg { name: arg, in_out: r.get(4)?, sql_type: ty }),
        }
    }
    Ok(subs.into_iter().map(|(n, _, a, r)| (n, a, r)).collect())
}
