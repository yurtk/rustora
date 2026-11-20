//! Oracle Scheduler jobs (DBMS_SCHEDULER): reading a job's attributes, and the PL/SQL that creates, changes, runs,
//! enables, disables, stops and drops it. Everything is plain SQL text, run like a statement typed in the editor.
use crate::sql::literal;
use crate::table::{dict_name, display_name};

/// What a job runs (JOB_TYPE). Programs give the job its action instead.
pub const JOB_TYPES: &[&str] = &["PLSQL_BLOCK", "STORED_PROCEDURE", "EXECUTABLE", "CHAIN", "SQL_SCRIPT", "EXTERNAL_SCRIPT", "BACKUP_SCRIPT"];

/// The format dates are read and written in: time zone region or offset last (`2026-11-20 14:05:00 EUROPE/KIEV`).
const TS_FORMAT: &str = "YYYY-MM-DD HH24:MI:SS TZR";

/// A job's editable attributes, as text. Dates are `YYYY-MM-DD HH24:MI:SS [time zone]`, empty for none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobDef {
    /// The job's name, as typed (`NIGHTLY_LOAD`, `"MixedCase"`).
    pub name: String,
    pub job_type: String,
    pub action: String,
    /// The program the job runs, instead of a type and action.
    pub program: String,
    pub start_date: String,
    pub repeat_interval: String,
    pub end_date: String,
    /// A named schedule, instead of start / repeat / end.
    pub schedule: String,
    pub job_class: String,
    pub enabled: bool,
    pub auto_drop: bool,
    pub comments: String,
}

/// What the dictionary says about a job besides its attributes: state and run statistics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobState {
    pub state: String,
    pub run_count: String,
    pub failure_count: String,
    pub last_start: String,
    pub last_duration: String,
    pub next_run: String,
    pub arguments: String,
}

/// The query for a job's attributes and state (one row; see `parse`). `name` is the dictionary name.
pub fn details_sql(name: &str) -> String {
    let ts = |c: &str| format!("TO_CHAR({c}, '{TS_FORMAT}')");
    format!("SELECT job_type, job_action, program_name, {}, repeat_interval, {}, schedule_name, job_class, enabled, \
        auto_drop, comments, state, run_count, failure_count, {}, TO_CHAR(last_run_duration), {}, number_of_arguments \
        FROM user_scheduler_jobs WHERE job_name = {}",
        ts("start_date"), ts("end_date"), ts("last_start_date"), ts("next_run_date"), literal(name))
}

/// A row of `details_sql`. Named schedules show as `schedule_name`, their dates are not repeated in the job.
pub fn parse(name: &str, row: &[Option<String>]) -> Option<(JobDef, JobState)> {
    if row.len() < 18 { return None; }
    let s = |i: usize| row[i].clone().unwrap_or_default();
    let yes = |i: usize| s(i).eq_ignore_ascii_case("TRUE");
    let (schedule, start) = (s(6), s(3));
    // a job using a named schedule reports it as SYS-qualified, `"SYS"."DAILY"` etc.: shown as written
    let def = JobDef {
        name: display_name(name), job_type: s(0), action: s(1), program: s(2), start_date: if schedule.is_empty() { start } else { String::new() },
        repeat_interval: s(4), end_date: s(5), schedule, job_class: s(7), enabled: yes(8), auto_drop: yes(9), comments: s(10),
    };
    let state = JobState { state: s(11), run_count: s(12), failure_count: s(13), last_start: s(14), last_duration: s(15), next_run: s(16),
        arguments: s(17) };
    Some((def, state))
}

/// A date as typed, as a SQL expression: `TO_TIMESTAMP_TZ(…)`, NULL when empty. The time and the time zone may be
/// left out (midnight; the session's time zone).
pub fn date_expr(v: &str) -> Result<String, String> {
    let v = v.trim();
    if v.is_empty() { return Ok("NULL".into()); }
    let mut parts = v.split_whitespace();
    let date = parts.next().unwrap_or_default();
    let time = parts.next();
    let zone = parts.next();
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let d: Vec<&str> = date.split('-').collect();
    let date_ok = d.len() == 3 && digits(d[0], 4) && digits(d[1], 2) && digits(d[2], 2);
    let tf = match time.map(|t| t.split(':').collect::<Vec<_>>()) {
        None => Some(""),
        Some(t) if t.len() == 2 && t.iter().all(|p| (1..=2).contains(&p.len()) && digits(p, p.len())) => Some(" HH24:MI"),
        Some(t) if t.len() == 3 && t.iter().all(|p| (1..=2).contains(&p.len()) && digits(p, p.len())) => Some(" HH24:MI:SS"),
        _ => None,
    };
    let zone_ok = zone.is_none_or(|z| z.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_+-:".contains(&b)));
    match (date_ok, tf, zone_ok, parts.next()) {
        (true, Some(tf), true, None) => {
            let fmt = format!("YYYY-MM-DD{tf}{}", if zone.is_some() { " TZR" } else { "" });
            Ok(format!("TO_TIMESTAMP_TZ({}, '{fmt}')", literal(v)))
        }
        _ => Err(format!("\"{v}\" is not a date: write it as YYYY-MM-DD HH:MI:SS, optionally with a time zone")),
    }
}

/// The job's name as DBMS_SCHEDULER takes it: a literal of the name as typed (`'NIGHTLY'`, `'"MixedCase"'`).
fn name_arg(name: &str) -> String { literal(&display_name(&dict_name(name.trim()))) }

/// Checks what a job needs before it is created or changed.
pub fn check(j: &JobDef) -> Result<(), String> {
    if dict_name(j.name.trim()).is_empty() { return Err("The job needs a name".into()); }
    if j.program.trim().is_empty() && (j.job_type.trim().is_empty() || j.action.trim().is_empty()) {
        return Err("The job needs a type and an action, or a program".into());
    }
    date_expr(&j.start_date)?;
    date_expr(&j.end_date)?;
    Ok(())
}

/// BEGIN DBMS_SCHEDULER.CREATE_JOB(…); END; for a new job. Only the given attributes are passed, so Oracle picks
/// the CREATE_JOB form that fits: an action or a program, and a schedule or start / repeat / end.
pub fn create_sql(j: &JobDef) -> Result<String, String> {
    check(j)?;
    let mut args = vec![("job_name", name_arg(&j.name))];
    let text = |v: &str| (!v.trim().is_empty()).then(|| literal(v.trim()));
    if j.program.trim().is_empty() {
        args.push(("job_type", literal(j.job_type.trim())));
        args.push(("job_action", literal(&j.action)));
    } else {
        args.push(("program_name", literal(j.program.trim())));
    }
    if let Some(s) = text(&j.schedule) {
        args.push(("schedule_name", s));
    } else {
        if !j.start_date.trim().is_empty() { args.push(("start_date", date_expr(&j.start_date)?)); }
        if let Some(r) = text(&j.repeat_interval) { args.push(("repeat_interval", r)); }
        if !j.end_date.trim().is_empty() { args.push(("end_date", date_expr(&j.end_date)?)); }
    }
    if let Some(c) = text(&j.job_class) { args.push(("job_class", c)); }
    args.push(("enabled", bool_sql(j.enabled).into()));
    args.push(("auto_drop", bool_sql(j.auto_drop).into()));
    if let Some(c) = text(&j.comments) { args.push(("comments", c)); }
    let list = args.iter().map(|(k, v)| format!("    {k} => {v}")).collect::<Vec<_>>().join(",\n");
    Ok(format!("BEGIN\n  DBMS_SCHEDULER.CREATE_JOB(\n{list});\nEND;"))
}

fn bool_sql(b: bool) -> &'static str { if b { "TRUE" } else { "FALSE" } }

/// The PL/SQL that turns job `old` into `new` (SET_ATTRIBUTE calls, ENABLE / DISABLE); None when nothing changed.
/// An enabled job is disabled while its attributes change, so it is not checked half-changed, and enabled again
/// afterwards if it is to stay enabled.
pub fn alter_sql(old: &JobDef, new: &JobDef) -> Result<Option<String>, String> {
    check(new)?;
    let n = name_arg(&old.name);
    let mut sets = vec![];
    let mut set = |attr: &str, value: Option<String>| sets.push(match value {
        Some(v) => format!("  DBMS_SCHEDULER.SET_ATTRIBUTE({n}, '{attr}', {v});"),
        None => format!("  DBMS_SCHEDULER.SET_ATTRIBUTE_NULL({n}, '{attr}');"),
    });
    let text = |v: &str| (!v.trim().is_empty()).then(|| literal(v.trim()));
    let changed = |a: &str, b: &str| a.trim() != b.trim();
    if changed(&old.program, &new.program) { set("program_name", text(&new.program)); }
    if changed(&old.job_type, &new.job_type) { set("job_type", text(&new.job_type)); }
    if old.action != new.action { set("job_action", (!new.action.trim().is_empty()).then(|| literal(&new.action))); }
    if changed(&old.schedule, &new.schedule) { set("schedule_name", text(&new.schedule)); }
    if changed(&old.start_date, &new.start_date) {
        let d = date_expr(&new.start_date)?;
        set("start_date", (d != "NULL").then_some(d));
    }
    if changed(&old.repeat_interval, &new.repeat_interval) { set("repeat_interval", text(&new.repeat_interval)); }
    if changed(&old.end_date, &new.end_date) {
        let d = date_expr(&new.end_date)?;
        set("end_date", (d != "NULL").then_some(d));
    }
    if changed(&old.job_class, &new.job_class) { set("job_class", text(&new.job_class)); }
    if old.auto_drop != new.auto_drop { set("auto_drop", Some(bool_sql(new.auto_drop).into())); }
    if old.comments != new.comments { set("comments", text(&new.comments)); }
    if sets.is_empty() && old.enabled == new.enabled { return Ok(None); }
    let mut lines = vec!["BEGIN".to_string()];
    if !sets.is_empty() && old.enabled { lines.push(format!("  DBMS_SCHEDULER.DISABLE({n});")); }
    lines.extend(sets.iter().cloned());
    if new.enabled && (!old.enabled || !sets.is_empty()) { lines.push(format!("  DBMS_SCHEDULER.ENABLE({n});")); }
    if !new.enabled && old.enabled && sets.is_empty() { lines.push(format!("  DBMS_SCHEDULER.DISABLE({n});")); }
    lines.push("END;".into());
    Ok(Some(lines.join("\n")))
}

/// A one-click job command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command { Run, Enable, Disable, Stop, Drop }

impl Command {
    pub fn label(self) -> &'static str {
        match self { Command::Run => "Run now", Command::Enable => "Enable", Command::Disable => "Disable", Command::Stop => "Stop", Command::Drop => "Drop" }
    }
}

/// The PL/SQL of a command on the job with dictionary name `name`. "Run now" starts the job in the background, as
/// the scheduler would, not in this session.
pub fn command_sql(c: Command, name: &str) -> String {
    let n = literal(&display_name(name));
    let call = match c {
        Command::Run => format!("RUN_JOB({n}, use_current_session => FALSE)"),
        Command::Enable => format!("ENABLE({n})"),
        Command::Disable => format!("DISABLE({n})"),
        Command::Stop => format!("STOP_JOB({n})"),
        Command::Drop => format!("DROP_JOB({n})"),
    };
    format!("BEGIN DBMS_SCHEDULER.{call}; END;")
}

/// An interval as Oracle writes it (`+00 00:03:12.000000`, `+000000001 02:00:00.5`) as `00:03:12`, `1 d 02:00:01`
/// (seconds rounded); other text as it is.
pub fn duration_text(v: &str) -> String {
    let t = v.trim().trim_start_matches('+');
    let Some((days, time)) = t.split_once(' ') else { return v.to_string() };
    let p: Vec<&str> = time.split(':').collect();
    let (Ok(d), true) = (days.parse::<u64>(), p.len() == 3) else { return v.to_string() };
    let (Ok(h), Ok(m), Ok(s)) = (p[0].parse::<u64>(), p[1].parse::<u64>(), p[2].parse::<f64>()) else { return v.to_string() };
    let total = ((d * 24 + h) * 60 + m) * 60 + s.round() as u64;
    let (d, rest) = (total / 86_400, total % 86_400);
    let hms = format!("{:02}:{:02}:{:02}", rest / 3600, rest / 60 % 60, rest % 60);
    if d > 0 { format!("{d} d {hms}") } else { hms }
}

/// The job's runs, newest first. `full` adds the ERRORS and OUTPUT columns (Oracle 12.2 and later).
///
/// The times are TIMESTAMP WITH TIME ZONE with region names, which the client can read only when its time zone file
/// is as new as the database's (ORA-01805 otherwise, as with an older Instant Client). So they are converted on the
/// server, to plain timestamps in the session's time zone.
pub fn log_sql(name: &str, full: bool) -> String {
    let ts = |c: &str| format!("CAST({c} AT LOCAL AS TIMESTAMP) {c}");
    format!("select log_id, {}, status, error#,{} {}, {}, run_duration, cpu_used, session_id, additional_info \
        from user_scheduler_job_run_details where job_name = {} order by log_id desc",
        ts("log_date"), if full { " errors, output," } else { "" }, ts("req_start_date"), ts("actual_start_date"), literal(name))
}

/// The run log query failed for lack of the ERRORS / OUTPUT columns (an older database): run it without them.
pub fn log_fallback(sql: &str, name: &str, error: &str) -> Option<String> {
    (error.contains("ORA-00904") && sql == log_sql(name, true)).then(|| log_sql(name, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> JobDef {
        JobDef { name: "nightly".into(), job_type: "PLSQL_BLOCK".into(), action: "BEGIN load('x'); END;".into(),
            start_date: "2026-11-20 02:00".into(), repeat_interval: "FREQ=DAILY".into(), enabled: true, ..Default::default() }
    }

    #[test]
    fn dates() {
        assert_eq!(date_expr("").unwrap(), "NULL");
        assert_eq!(date_expr("2026-11-20").unwrap(), "TO_TIMESTAMP_TZ('2026-11-20', 'YYYY-MM-DD')");
        assert_eq!(date_expr("2026-11-20 2:05").unwrap(), "TO_TIMESTAMP_TZ('2026-11-20 2:05', 'YYYY-MM-DD HH24:MI')");
        assert_eq!(date_expr(" 2026-11-20 14:05:09 Europe/Kiev ").unwrap(),
            "TO_TIMESTAMP_TZ('2026-11-20 14:05:09 Europe/Kiev', 'YYYY-MM-DD HH24:MI:SS TZR')");
        assert_eq!(date_expr("2026-11-20 14:05:09 +02:00").unwrap(),
            "TO_TIMESTAMP_TZ('2026-11-20 14:05:09 +02:00', 'YYYY-MM-DD HH24:MI:SS TZR')");
        for bad in ["20.11.2026", "2026-11-20 14", "2026-11-20 14:05 x y", "2026-11-20 14:05 a'b", "tomorrow"] {
            assert!(date_expr(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn creates() {
        let sql = create_sql(&job()).unwrap();
        assert_eq!(sql, "BEGIN\n  DBMS_SCHEDULER.CREATE_JOB(\n    job_name => 'NIGHTLY',\n    job_type => 'PLSQL_BLOCK',\n    \
            job_action => 'BEGIN load(''x''); END;',\n    start_date => TO_TIMESTAMP_TZ('2026-11-20 02:00', 'YYYY-MM-DD HH24:MI'),\n    \
            repeat_interval => 'FREQ=DAILY',\n    enabled => TRUE,\n    auto_drop => FALSE);\nEND;");
        // a program and a named schedule replace the action and the dates
        let j = JobDef { name: "\"Mixed\"".into(), program: "LOAD_PROG".into(), schedule: "NIGHTS".into(), ..job() };
        let sql = create_sql(&j).unwrap();
        assert!(sql.contains("job_name => '\"Mixed\"'") && sql.contains("program_name => 'LOAD_PROG'") && sql.contains("schedule_name => 'NIGHTS'"));
        assert!(!sql.contains("job_type") && !sql.contains("start_date") && !sql.contains("repeat_interval"));
        assert!(create_sql(&JobDef { name: " ".into(), ..job() }).is_err());
        assert!(create_sql(&JobDef { action: String::new(), ..job() }).is_err());
        assert!(create_sql(&JobDef { start_date: "soon".into(), ..job() }).is_err());
    }

    #[test]
    fn alters() {
        let old = job();
        assert_eq!(alter_sql(&old, &old).unwrap(), None);
        let off = JobDef { enabled: false, ..old.clone() };
        assert_eq!(alter_sql(&old, &off).unwrap().unwrap(), "BEGIN\n  DBMS_SCHEDULER.DISABLE('NIGHTLY');\nEND;");
        assert_eq!(alter_sql(&off, &old).unwrap().unwrap(), "BEGIN\n  DBMS_SCHEDULER.ENABLE('NIGHTLY');\nEND;");
        let new = JobDef { repeat_interval: "FREQ=HOURLY".into(), end_date: "2027-01-01".into(), comments: "x".into(), ..old.clone() };
        assert_eq!(alter_sql(&old, &new).unwrap().unwrap(), "BEGIN\n  DBMS_SCHEDULER.DISABLE('NIGHTLY');\n  \
            DBMS_SCHEDULER.SET_ATTRIBUTE('NIGHTLY', 'repeat_interval', 'FREQ=HOURLY');\n  \
            DBMS_SCHEDULER.SET_ATTRIBUTE('NIGHTLY', 'end_date', TO_TIMESTAMP_TZ('2027-01-01', 'YYYY-MM-DD'));\n  \
            DBMS_SCHEDULER.SET_ATTRIBUTE('NIGHTLY', 'comments', 'x');\n  DBMS_SCHEDULER.ENABLE('NIGHTLY');\nEND;");
        // cleared values are set to NULL; a disabled job stays disabled
        let new = JobDef { repeat_interval: String::new(), start_date: String::new(), enabled: false, ..old.clone() };
        let sql = alter_sql(&old, &new).unwrap().unwrap();
        assert!(sql.contains("SET_ATTRIBUTE_NULL('NIGHTLY', 'repeat_interval')") && sql.contains("SET_ATTRIBUTE_NULL('NIGHTLY', 'start_date')"));
        assert!(sql.contains("DISABLE") && !sql.contains("ENABLE("));
    }

    #[test]
    fn reads_details() {
        let row: Vec<Option<String>> = ["PLSQL_BLOCK", "BEGIN NULL; END;", "", "2026-11-20 02:00:00 +02:00", "FREQ=DAILY", "",
            "", "DEFAULT_JOB_CLASS", "TRUE", "FALSE", "", "SCHEDULED", "3", "0", "", "", "", "0"]
            .iter().map(|s| (!s.is_empty()).then(|| s.to_string())).collect();
        let (def, state) = parse("NIGHTLY", &row).unwrap();
        assert_eq!(def.start_date, "2026-11-20 02:00:00 +02:00");
        assert!(def.enabled && !def.auto_drop && def.program.is_empty());
        assert_eq!((state.state.as_str(), state.run_count.as_str()), ("SCHEDULED", "3"));
        assert!(parse("X", &row[..5]).is_none());
        let full = log_sql("NIGHTLY", true);
        assert!(full.contains("CAST(log_date AT LOCAL AS TIMESTAMP) log_date") && full.contains("errors, output"));
        assert!(full.contains("CAST(actual_start_date AT LOCAL AS TIMESTAMP) actual_start_date") && !full.contains('*'));
        let basic = log_fallback(&full, "NIGHTLY", "ORA-00904: \"ERRORS\": invalid identifier").unwrap();
        assert!(!basic.contains("errors") && basic.ends_with("where job_name = 'NIGHTLY' order by log_id desc"));
        assert!(log_fallback(&basic, "NIGHTLY", "ORA-00904").is_none()); // only once
        assert!(log_fallback(&full, "NIGHTLY", "ORA-01805").is_none());
        assert_eq!(duration_text("+00 00:03:12.000000"), "00:03:12");
        assert_eq!(duration_text("+000000001 23:59:59.6"), "2 d 00:00:00");
        assert_eq!(duration_text(""), "");
        assert_eq!(duration_text("soon"), "soon");
        assert_eq!(command_sql(Command::Run, "NIGHTLY"), "BEGIN DBMS_SCHEDULER.RUN_JOB('NIGHTLY', use_current_session => FALSE); END;");
        assert_eq!(command_sql(Command::Drop, "Mixed"), "BEGIN DBMS_SCHEDULER.DROP_JOB('\"Mixed\"'); END;");
    }
}
