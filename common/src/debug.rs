//! PL/SQL debugging (DBMS_DEBUG) requests and state, shared by the UI and the database layer.

use serde::{Deserialize, Serialize};

/// A stored program unit. `kind` is its USER_SOURCE type: PROCEDURE, FUNCTION, PACKAGE, PACKAGE BODY, TRIGGER,
/// TYPE or TYPE BODY.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct Unit { pub owner: String, pub name: String, pub kind: String }

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct Breakpoint { pub unit: Unit, pub line: usize }

/// What the debug tab starts with: the unit to debug, its source (for setting breakpoints before starting) and a
/// test script calling it.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DebugTemplate { pub unit: Unit, pub source: Vec<String>, pub script: String }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DebugStart {
    /// Anonymous PL/SQL block run in the debugged session.
    pub script: String,
    /// Recompile this unit with debug information first.
    pub compile: Option<Unit>,
    /// The unit being debugged (its source is read before the program starts).
    #[serde(default)]
    pub unit: Option<Unit>,
    pub breakpoints: Vec<Breakpoint>,
    pub watches: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum StepKind {
    /// Into the next call.
    Into,
    /// To the next line, over calls.
    Over,
    /// Out of the current unit.
    Out,
    /// To the next breakpoint (or the end).
    Run,
    /// Stop the program.
    Abort,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DebugStep { pub kind: StepKind, pub watches: Vec<String> }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DebugBreak { pub bp: Breakpoint, pub on: bool }

/// Where the debugged program stopped.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DebugState {
    /// The program has ended; `output` holds its DBMS_OUTPUT and result.
    pub finished: bool,
    /// The unit it stopped in; None in the test script (anonymous block).
    pub unit: Option<Unit>,
    pub line: usize,
    /// Source of `unit`, sent when it differs from the previous stop.
    pub source: Option<Vec<String>>,
    /// Why it stopped (breakpoint, exception, ...), empty for a step.
    pub reason: String,
    /// Call stack, as DBMS_DEBUG.PRINT_BACKTRACE lists it.
    pub stack: Vec<String>,
    /// Watch name and value.
    pub values: Vec<(String, String)>,
    pub output: String,
    /// Problems that did not stop the session (a breakpoint that could not be set, ...).
    pub warnings: Vec<String>,
}

/// SQL type for a variable of an argument's type in the generated test script (from ALL_ARGUMENTS fields).
pub fn script_type(data_type: &str, type_owner: Option<&str>, type_name: Option<&str>, type_subname: Option<&str>) -> String {
    match data_type {
        "VARCHAR2" | "VARCHAR" | "CHAR" | "LONG" => "VARCHAR2(32767)".into(),
        "NVARCHAR2" | "NCHAR" => "NVARCHAR2(32767)".into(),
        "RAW" => "RAW(32767)".into(),
        "NUMBER" | "FLOAT" | "INTEGER" | "BINARY_INTEGER" | "PLS_INTEGER" | "BINARY_FLOAT" | "BINARY_DOUBLE" | "DATE" | "CLOB"
        | "NCLOB" | "BLOB" | "BOOLEAN" | "ROWID" => data_type.to_string(),
        t if t.starts_with("TIMESTAMP") || t.starts_with("INTERVAL") => t.to_string(),
        // records, collections, objects, %ROWTYPE: the named type
        _ => match (type_owner, type_name, type_subname) {
            (Some(o), Some(n), Some(s)) => format!("{o}.{n}.{s}"),
            (Some(o), Some(n), None) => format!("{o}.{n}"),
            (None, Some(n), _) => n.to_string(),
            _ => data_type.to_string(),
        },
    }
}

/// One argument of a subprogram, as needed to write a call to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Arg { pub name: String, pub in_out: String, pub sql_type: String }

/// Test script calling `call` (e.g. `PKG.PROC`) with `args`; `ret` is a function's return type. Every argument gets a
/// variable; IN values are left NULL for the user to fill in; OUT values and the result are printed with DBMS_OUTPUT.
pub fn test_script(call: &str, args: &[Arg], ret: Option<&str>) -> String {
    let var = |a: &Arg| format!("v_{}", a.name.to_lowercase());
    let mut s = String::from("DECLARE\n");
    if let Some(t) = ret { s += &format!("  v_result {t};\n"); }
    for a in args { s += &format!("  {} {};\n", var(a), a.sql_type); }
    s += "BEGIN\n";
    for a in args.iter().filter(|a| a.in_out != "OUT") {
        // records and objects cannot be set to NULL: they are left for the user to fill in
        if a.sql_type.contains('.') { s += &format!("  -- {}: set the {} value of {}\n", var(a), a.in_out, a.name); }
        else { s += &format!("  {} := NULL; -- {} {}\n", var(a), a.in_out, a.name); }
    }
    let params: Vec<String> = args.iter().map(|a| format!("{} => {}", a.name.to_lowercase(), var(a))).collect();
    let call = if params.is_empty() { call.to_string() } else { format!("{call}({})", params.join(", ")) };
    match ret {
        Some(_) => s += &format!("  v_result := {call};\n"),
        None => s += &format!("  {call};\n"),
    }
    let printable = |t: &str| !(t.contains('.') || matches!(t, "BOOLEAN" | "BLOB") || t.starts_with("RAW"));
    if ret.is_some_and(printable) { s += "  DBMS_OUTPUT.PUT_LINE('result = ' || v_result);\n"; }
    for a in args.iter().filter(|a| a.in_out != "IN" && printable(&a.sql_type)) {
        s += &format!("  DBMS_OUTPUT.PUT_LINE('{} = ' || {});\n", a.name.to_lowercase(), var(a));
    }
    s + "END;\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_for_a_function() {
        let args = vec![
            Arg { name: "P_ID".into(), in_out: "IN".into(), sql_type: script_type("NUMBER", None, None, None) },
            Arg { name: "P_NAME".into(), in_out: "OUT".into(), sql_type: script_type("VARCHAR2", None, None, None) },
            Arg { name: "P_REC".into(), in_out: "IN/OUT".into(), sql_type: script_type("PL/SQL RECORD", Some("HR"), Some("PKG"), Some("T_REC")) },
        ];
        assert_eq!(test_script("PKG.GET_EMP", &args, Some("DATE")), "\
DECLARE
  v_result DATE;
  v_p_id NUMBER;
  v_p_name VARCHAR2(32767);
  v_p_rec HR.PKG.T_REC;
BEGIN
  v_p_id := NULL; -- IN P_ID
  -- v_p_rec: set the IN/OUT value of P_REC
  v_result := PKG.GET_EMP(p_id => v_p_id, p_name => v_p_name, p_rec => v_p_rec);
  DBMS_OUTPUT.PUT_LINE('result = ' || v_result);
  DBMS_OUTPUT.PUT_LINE('p_name = ' || v_p_name);
END;
");
        assert_eq!(test_script("DO_IT", &[], None), "DECLARE\nBEGIN\n  DO_IT;\nEND;\n");
    }
}
