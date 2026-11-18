//! PL/SQL debugger on DBMS_DEBUG.
//!
//! Two sessions of their own (with the user's login): the *target* session switches debugging on and runs the test
//! script, and blocks in it whenever the program is suspended; the *debugger* session attaches to it and drives it
//! (synchronize, continue with step flags, breakpoints, variable values, backtrace). The target runs on a thread of
//! its own. Code is debuggable when compiled with debug information, and the user needs the DEBUG CONNECT SESSION
//! privilege. Changes made by the debugged code are rolled back at the end.

use anyhow::{anyhow, Result};
use common::{debug::*, ConnectReq};
use oracle::{sql_type::{OracleType, ToSql}, Connection};
use std::{collections::HashMap, sync::Mutex, thread::JoinHandle};

pub struct DebugSession {
    dbg: Connection,
    /// The target session's thread; returns the program's DBMS_OUTPUT and outcome.
    target: Option<JoinHandle<String>>,
    /// Breakpoint numbers DBMS_DEBUG gave.
    breakpoints: HashMap<Breakpoint, i64>,
    last_unit: Option<Unit>,
}

/// DBMS_DEBUG namespace of a unit kind.
fn namespace(kind: &str) -> &'static str {
    match kind {
        "PACKAGE BODY" | "TYPE BODY" => "DBMS_DEBUG.Namespace_pkg_body",
        "TRIGGER" => "DBMS_DEBUG.Namespace_trigger",
        _ => "DBMS_DEBUG.Namespace_pkgspec_or_toplevel",
    }
}

fn libunittype(kind: &str) -> &'static str {
    match kind {
        "PROCEDURE" => "DBMS_DEBUG.LibunitType_procedure",
        "FUNCTION" => "DBMS_DEBUG.LibunitType_function",
        "PACKAGE" => "DBMS_DEBUG.LibunitType_package",
        "PACKAGE BODY" => "DBMS_DEBUG.LibunitType_package_body",
        "TRIGGER" => "DBMS_DEBUG.LibunitType_trigger",
        _ => "DBMS_DEBUG.LibunitType_Unknown",
    }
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

/// Recompiles a unit with debug information.
fn compile_debug(c: &Connection, u: &Unit) -> Result<()> {
    let n = format!("\"{}\".\"{}\"", u.owner, u.name);
    let sql = match u.kind.as_str() {
        "PACKAGE" | "PACKAGE BODY" => format!("ALTER PACKAGE {n} COMPILE DEBUG"),
        "TYPE" | "TYPE BODY" => format!("ALTER TYPE {n} COMPILE DEBUG"),
        k => format!("ALTER {k} {n} COMPILE DEBUG"),
    };
    c.execute(&sql, &[]).map_err(|e| anyhow!("{sql}: {e}"))?;
    Ok(())
}

/// Runs the test script in the target session; returns its DBMS_OUTPUT and how it ended.
fn run_target(c: Connection, script: String) -> String {
    let res = c.execute(&script, &[]);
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
    let _ = c.execute("BEGIN DBMS_DEBUG.DEBUG_OFF; END;", &[]);
    let _ = c.rollback();
    match res {
        Ok(_) => out + "Finished. Changes made by the program were rolled back.",
        Err(e) => out + &format!("Ended with an error: {e}"),
    }
}

impl DebugSession {
    /// Opens the two sessions, starts the script and waits until it is suspended at its first line.
    pub fn start(login: &ConnectReq, r: &DebugStart) -> Result<(Self, DebugState)> {
        let target = crate::connect(login)?;
        let dbg = crate::connect(login)?;
        if let Some(u) = &r.compile { compile_debug(&target, u)?; }
        let st = target.execute_named(
            "BEGIN :id := DBMS_DEBUG.INITIALIZE; DBMS_DEBUG.DEBUG_ON; DBMS_OUTPUT.ENABLE(NULL); END;",
            &[("id", &OracleType::Varchar2(128))]).map_err(hint)?;
        let id: String = st.bind_value("id")?;
        dbg.execute_named("BEGIN DBMS_DEBUG.ATTACH_SESSION(:id); END;", &[("id", &id)]).map_err(hint)?;
        let script = r.script.trim_end().trim_end_matches('/').trim_end().to_string();
        let thread = std::thread::spawn(move || run_target(target, script));
        let mut s = Self { dbg, target: Some(thread), breakpoints: HashMap::new(), last_unit: None };
        let mut state = s.wait("DBMS_DEBUG.SYNCHRONIZE(ri, info)", &r.watches)?;
        for bp in &r.breakpoints {
            if let Err(e) = s.breakpoint(bp, true) { state.warnings.push(e.to_string()); }
        }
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
        self.wait(&format!("DBMS_DEBUG.CONTINUE(ri, {flags}, info)"), &r.watches)
    }

    /// Calls SYNCHRONIZE or CONTINUE (`call`, using `ri` and `info`) and describes where the program stopped.
    fn wait(&mut self, call: &str, watches: &[String]) -> Result<DebugState> {
        let sql = format!(
            "DECLARE
               ri DBMS_DEBUG.runtime_info;
               ret BINARY_INTEGER;
               info BINARY_INTEGER := DBMS_DEBUG.info_getStackDepth + DBMS_DEBUG.info_getBreakpoint + DBMS_DEBUG.info_getLineinfo;
             BEGIN
               ret := {call};
               :err := CASE ret WHEN DBMS_DEBUG.success THEN NULL
                         WHEN DBMS_DEBUG.error_timeout THEN 'timed out waiting for the debugged program'
                         WHEN DBMS_DEBUG.error_communication THEN 'lost contact with the debugged session'
                         ELSE 'DBMS_DEBUG error ' || ret END;
               :lin := ri.line#;
               :term := ri.terminated;
               :reason := CASE ri.reason WHEN DBMS_DEBUG.reason_breakpoint THEN 'breakpoint'
                            WHEN DBMS_DEBUG.reason_exception THEN 'exception raised'
                            WHEN DBMS_DEBUG.reason_handler THEN 'exception handler' END;
               :uname := ri.program.name;
               :uowner := ri.program.owner;
               :ns := CASE ri.program.namespace WHEN DBMS_DEBUG.Namespace_pkg_body THEN 'BODY'
                        WHEN DBMS_DEBUG.Namespace_trigger THEN 'TRIGGER' ELSE 'TOP' END;
             END;");
        let v = OracleType::Varchar2(4000);
        let st = self.dbg.execute_named(&sql, &[
            ("err", &v), ("lin", &OracleType::Int64), ("term", &OracleType::Int64), ("reason", &v),
            ("uname", &v), ("uowner", &v), ("ns", &v),
        ])?;
        let err: Option<String> = st.bind_value("err")?;
        let terminated = st.bind_value::<_, Option<i64>>("term")?.unwrap_or(0) != 0;
        if terminated { return Ok(self.finish()); }
        if let Some(e) = err { return Err(anyhow!(e)); }
        let line = st.bind_value::<_, Option<i64>>("lin")?.unwrap_or(0).max(0) as usize;
        let name: Option<String> = st.bind_value("uname")?;
        let owner: Option<String> = st.bind_value("uowner")?;
        let ns: String = st.bind_value::<_, Option<String>>("ns")?.unwrap_or_default();
        let mut state = DebugState {
            line,
            reason: st.bind_value::<_, Option<String>>("reason")?.unwrap_or_default(),
            ..Default::default()
        };
        state.unit = match (owner, name) {
            (Some(o), Some(n)) if !n.is_empty() => Some(Unit { kind: self.unit_kind(&o, &n, &ns)?, owner: o, name: n }),
            _ => None, // the test script
        };
        if state.unit != self.last_unit {
            if let Some(u) = &state.unit { state.source = Some(source(&self.dbg, u)?); }
            self.last_unit = state.unit.clone();
        }
        state.stack = self.backtrace()?;
        state.values = self.values(watches);
        Ok(state)
    }

    /// The USER_SOURCE type of a unit in a DBMS_DEBUG namespace.
    fn unit_kind(&self, owner: &str, name: &str, ns: &str) -> Result<String> {
        let kinds = match ns {
            "BODY" => "'PACKAGE BODY', 'TYPE BODY'",
            "TRIGGER" => "'TRIGGER'",
            _ => "'PROCEDURE', 'FUNCTION', 'PACKAGE', 'TYPE'",
        };
        let sql = format!("SELECT type FROM all_source WHERE owner = :o AND name = :n AND line = 1 AND type IN ({kinds})");
        Ok(self.dbg.query_as::<String>(&sql, &[&owner, &name])?.next().transpose()?.unwrap_or_else(|| "PROCEDURE".into()))
    }

    fn backtrace(&self) -> Result<Vec<String>> {
        let st = self.dbg.execute_named(
            "DECLARE l VARCHAR2(32767); BEGIN DBMS_DEBUG.PRINT_BACKTRACE(l); :bt := l; END;",
            &[("bt", &OracleType::Varchar2(32767))])?;
        let bt: Option<String> = st.bind_value("bt")?;
        Ok(bt.unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
    }

    /// Values of variables visible in the current frame.
    pub fn values(&self, names: &[String]) -> Vec<(String, String)> {
        names.iter().map(|n| {
            let r = self.dbg.execute_named(
                "DECLARE v VARCHAR2(32767); ret BINARY_INTEGER;
                 BEGIN
                   ret := DBMS_DEBUG.GET_VALUE(:n, 0, v, NULL);
                   :v := CASE ret WHEN DBMS_DEBUG.success THEN v
                           WHEN DBMS_DEBUG.error_nullvalue THEN 'NULL'
                           WHEN DBMS_DEBUG.error_no_such_object THEN '(not visible here)'
                           WHEN DBMS_DEBUG.error_no_debug_info THEN '(no debug information)'
                           WHEN DBMS_DEBUG.error_indexed_table THEN '(collection)'
                           ELSE '(error ' || ret || ')' END;
                 END;", &[("n", &n.trim()), ("v", &OracleType::Varchar2(32767))]);
            let v = r.and_then(|st| st.bind_value::<_, Option<String>>("v")).map(|v| v.unwrap_or_default());
            (n.clone(), v.unwrap_or_else(|e| format!("(error: {e})")))
        }).collect()
    }

    /// Sets or removes a breakpoint.
    pub fn breakpoint(&mut self, bp: &Breakpoint, on: bool) -> Result<()> {
        let what = || format!("{}.{} line {}", bp.unit.owner, bp.unit.name, bp.line);
        if !on {
            let Some(n) = self.breakpoints.remove(bp) else { return Ok(()) };
            let st = self.dbg.execute_named(
                "DECLARE ret BINARY_INTEGER; BEGIN ret := DBMS_DEBUG.DELETE_BREAKPOINT(:bp);
                   :err := CASE ret WHEN DBMS_DEBUG.success THEN NULL ELSE 'error ' || ret END; END;",
                &[("bp", &n), ("err", &OracleType::Varchar2(200))])?;
            if let Some(e) = st.bind_value::<_, Option<String>>("err")? { return Err(anyhow!("removing breakpoint at {}: {e}", what())); }
            return Ok(());
        }
        if self.breakpoints.contains_key(bp) { return Ok(()); }
        let sql = format!(
            "DECLARE pi DBMS_DEBUG.program_info; bp BINARY_INTEGER; ret BINARY_INTEGER;
             BEGIN
               pi.namespace := {}; pi.name := :n; pi.owner := :o; pi.dblink := NULL;
               pi.entrypointname := NULL; pi.libunittype := {};
               ret := DBMS_DEBUG.SET_BREAKPOINT(pi, :ln, bp);
               :err := CASE ret WHEN DBMS_DEBUG.success THEN NULL
                         WHEN DBMS_DEBUG.error_illegal_line THEN 'no code on that line'
                         WHEN DBMS_DEBUG.error_bad_handle THEN 'unit not found, or not compiled with debug information'
                         ELSE 'error ' || ret END;
               :bp := bp;
             END;", namespace(&bp.unit.kind), libunittype(&bp.unit.kind));
        let line = bp.line as i64;
        let params: [(&str, &dyn ToSql); 5] = [
            ("n", &bp.unit.name), ("o", &bp.unit.owner), ("ln", &line), ("err", &OracleType::Varchar2(200)), ("bp", &OracleType::Int64),
        ];
        let st = self.dbg.execute_named(&sql, &params)?;
        if let Some(e) = st.bind_value::<_, Option<String>>("err")? { return Err(anyhow!("breakpoint at {}: {e}", what())); }
        self.breakpoints.insert(bp.clone(), st.bind_value::<_, Option<i64>>("bp")?.unwrap_or(0));
        Ok(())
    }

    /// The program ended: collects its output.
    fn finish(&mut self) -> DebugState {
        let output = self.target.take().map(|t| t.join().unwrap_or_else(|_| "The debugged session failed.".into())).unwrap_or_default();
        DebugState { finished: true, output, ..Default::default() }
    }
}

impl Drop for DebugSession {
    /// Detaches; a program still running then goes on without the debugger.
    fn drop(&mut self) {
        let _ = self.dbg.execute("BEGIN DBMS_DEBUG.DETACH_SESSION; END;", &[]);
    }
}

/// The debug session of a connection (at most one), as kept by the desktop backend and by the server.
/// A session ends when its program does, on an error, or on `stop`.
#[derive(Default)]
pub struct Debugger(Mutex<Option<DebugSession>>);

impl Debugger {
    pub fn start(&self, login: &ConnectReq, r: &DebugStart) -> Result<DebugState> {
        let mut slot = self.0.lock().unwrap();
        *slot = None; // a previous session is detached
        let (s, state) = DebugSession::start(login, r)?;
        if !state.finished { *slot = Some(s); }
        Ok(state)
    }

    pub fn step(&self, r: &DebugStep) -> Result<DebugState> {
        let mut slot = self.0.lock().unwrap();
        let s = slot.as_mut().ok_or_else(|| anyhow!("no program is being debugged"))?;
        let res = s.step(r);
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

    pub fn stop(&self) { *self.0.lock().unwrap() = None; }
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
