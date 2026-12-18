//! A Scheduler job's tab: its Details (a form to change it, with its state and run counts), Run log (the tab's result
//! grid, drawn by the app) and SQL (the DBMS_SCHEDULER calls that create it). A new job is created from the same form.
use crate::i18n::{tr, trf};
use common::scheduler::{self, Command, JobDef, JobState, JOB_TYPES};
use common::table::dict_name;
use eframe::egui::{self, RichText};

#[derive(PartialEq, Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum Section { Details, Log, Sql }

pub struct JobView {
    /// The job's dictionary name; None until a new job is created.
    pub name: Option<String>,
    pub section: Section,
    /// The job as the database has it, and the form's values.
    saved: Option<JobDef>,
    pub edit: JobDef,
    state: Option<JobState>,
    /// The job runs a program rather than a type and action, and follows a named schedule rather than dates.
    by_program: bool,
    by_schedule: bool,
    /// The details could not be read.
    error: Option<String>,
    ddl: Option<Result<String, String>>,
    /// Details or SQL are being loaded; a change or command is running.
    loading: bool,
    busy: bool,
    log_started: bool,
    /// How the last change or command went.
    message: Option<Result<String, String>>,
    /// Drop was clicked: asking whether to drop the job.
    confirm_drop: bool,
    /// The session has uncommitted changes: DBMS_SCHEDULER calls would commit them, so none are made.
    tx_open: bool,
}

const TX_OPEN: &str = "Commit or roll back first: scheduler calls commit the open transaction";

pub enum Action {
    None,
    Load,
    /// Create or change the job with this PL/SQL.
    Apply(String),
    Command(Command),
    /// Interrupt the running statement.
    Stop,
}

/// Examples for the repeat interval (calendar syntax).
const INTERVALS: &[(&str, &str)] = &[
    ("Every 15 minutes", "FREQ=MINUTELY; INTERVAL=15"),
    ("Every hour", "FREQ=HOURLY; BYMINUTE=0; BYSECOND=0"),
    ("Every day at 02:00", "FREQ=DAILY; BYHOUR=2; BYMINUTE=0; BYSECOND=0"),
    ("Working days at 08:00", "FREQ=WEEKLY; BYDAY=MON,TUE,WED,THU,FRI; BYHOUR=8; BYMINUTE=0; BYSECOND=0"),
    ("Every Sunday at 23:00", "FREQ=WEEKLY; BYDAY=SUN; BYHOUR=23; BYMINUTE=0; BYSECOND=0"),
    ("First day of the month", "FREQ=MONTHLY; BYMONTHDAY=1; BYHOUR=0; BYMINUTE=0; BYSECOND=0"),
];

impl JobView {
    /// An existing job (its dictionary name), or a new one.
    pub fn new(name: Option<String>) -> Self {
        let edit = JobDef { job_type: "PLSQL_BLOCK".into(), action: "BEGIN\n  NULL;\nEND;".into(), enabled: true, auto_drop: false,
            ..Default::default() };
        Self { name, section: Section::Details, saved: None, edit, state: None, by_program: false, by_schedule: false, error: None,
            ddl: None, loading: false, busy: false, log_started: false, message: None, confirm_drop: false, tx_open: false }
    }

    pub fn is_new(&self) -> bool { self.name.is_none() }

    /// The tab's title.
    pub fn title(&self) -> String {
        match &self.name { Some(n) => format!("Job: {n}"), None => "Job: (new)".into() }
    }

    /// The details query ran: `row` is the job's row, None when there is no such job.
    pub fn details_loaded(&mut self, r: Result<Option<Vec<Option<String>>>, String>) {
        self.loading = false;
        let name = self.name.clone().unwrap_or_default();
        match r.and_then(|row| row.and_then(|row| scheduler::parse(&name, &row)).ok_or_else(|| trf!("There is no job {} (dropped?)", name))) {
            Ok((def, state)) => {
                self.by_program = !def.program.is_empty();
                self.by_schedule = !def.schedule.is_empty();
                self.edit = def.clone();
                self.saved = Some(def);
                self.state = Some(state);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn ddl_loaded(&mut self, r: Result<String, String>) {
        self.loading = false;
        self.ddl = Some(r);
    }

    /// The form's job, without the action or dates it does not use.
    fn effective(&self) -> JobDef {
        let mut j = self.edit.clone();
        if self.by_program { (j.job_type, j.action) = Default::default(); } else { j.program.clear(); }
        if self.by_schedule { (j.start_date, j.repeat_interval, j.end_date) = Default::default(); } else { j.schedule.clear(); }
        j
    }

    /// The PL/SQL that would create or change the job now; Ok(None) when nothing changed.
    fn pending(&self) -> Result<Option<String>, String> {
        match &self.saved {
            _ if self.is_new() => scheduler::create_sql(&self.effective()).map(Some),
            Some(old) => scheduler::alter_sql(old, &self.effective()),
            None => Ok(None),
        }
    }

    /// The form has changes not applied yet (for a new job: anything typed).
    pub fn edited(&self) -> bool {
        if self.is_new() { return !self.edit.name.trim().is_empty(); }
        self.saved.as_ref().is_some_and(|s| *s != self.effective())
    }

    /// The PL/SQL to run for Apply / Create (F5), if the form is complete and nothing is running.
    pub fn apply(&mut self) -> Option<String> {
        if self.busy { return None; }
        if self.tx_open { self.message = Some(Err(tr(TX_OPEN).into())); return None; }
        match self.pending() {
            Ok(Some(sql)) => { self.busy = true; self.message = None; Some(sql) }
            Ok(None) => None,
            Err(e) => { self.message = Some(Err(e)); None }
        }
    }

    pub fn command_started(&mut self) {
        self.busy = true;
        self.message = None;
    }

    /// A change or command ended. A created job gets its name; after anything that worked the details are read again.
    pub fn done(&mut self, what: &str, r: Result<String, String>) {
        self.busy = false;
        if r.is_ok() && self.is_new() {
            self.name = Some(dict_name(self.edit.name.trim()));
        }
        if r.is_ok() {
            self.saved = None; // read again
            self.ddl = None;
            self.log_started = false;
        }
        self.message = Some(r.map(|m| if m.is_empty() || m == "Done" { trf!("{}: done", tr(what)) } else { format!("{}: {m}", tr(what)) }));
    }

    /// Marks the current section as being loaded.
    pub fn loading(&mut self) {
        if self.section == Section::Log { self.log_started = true; } else { self.loading = true; }
    }

    fn needs_load(&self) -> bool {
        if self.is_new() || self.loading || self.busy { return false; }
        match self.section {
            Section::Details => self.saved.is_none() && self.error.is_none(),
            Section::Sql => self.ddl.is_none(),
            Section::Log => !self.log_started,
        }
    }
}

/// The section buttons and the job's commands. Asks for a section's content when it is first shown.
/// `tx_open`: the session has uncommitted changes, which any DBMS_SCHEDULER call would commit.
pub fn header(ui: &mut egui::Ui, v: &mut JobView, tx_open: bool) -> Action {
    let mut action = Action::None;
    v.tx_open = tx_open;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut v.section, Section::Details, tr("Details"));
        ui.add_enabled_ui(!v.is_new(), |ui| {
            ui.selectable_value(&mut v.section, Section::Log, tr("Run log"));
            ui.selectable_value(&mut v.section, Section::Sql, "SQL");
        });
        ui.separator();
        if !v.is_new() {
            if ui.button(tr("Refresh")).on_hover_text(tr("Load this section again (F5)")).clicked() { action = Action::Load; }
            ui.separator();
            let enabled = v.saved.as_ref().map(|s| s.enabled);
            let running = v.state.as_ref().is_some_and(|s| s.state == "RUNNING");
            let free = !v.busy && !tx_open && v.saved.is_some();
            let why = if tx_open { tr(TX_OPEN) } else { "" };
            let mut cmd = |ui: &mut egui::Ui, c: Command, on: bool, hint: &str| {
                let hint = if why.is_empty() { tr(hint) } else { why };
                if ui.add_enabled(free && on, egui::Button::new(tr(c.label()))).on_hover_text(hint).on_disabled_hover_text(hint).clicked() {
                    action = Action::Command(c);
                }
            };
            cmd(ui, Command::Run, true, "Start the job now, in the background, whatever its schedule");
            if enabled == Some(true) {
                cmd(ui, Command::Disable, true, "Stop scheduling the job");
            } else {
                cmd(ui, Command::Enable, true, "Schedule the job");
            }
            cmd(ui, Command::Stop, running, "Stop the running job");
            if ui.add_enabled(free, egui::Button::new(tr("Drop…"))).on_hover_text(if why.is_empty() { tr("Delete the job") } else { why }).clicked() {
                v.confirm_drop = true;
            }
        }
        if v.loading || v.busy { ui.spinner(); }
        if v.busy && ui.button(tr("Cancel")).on_hover_text(tr("Interrupt the running statement")).clicked() { action = Action::Stop; }
    });
    if v.confirm_drop {
        let name = v.name.clone().unwrap_or_default();
        let mut answer = None::<bool>;
        let m = egui::Modal::new(egui::Id::unique(("drop_job", &name))).show(ui.ctx(), |ui| {
            ui.heading(trf!("Drop job {}?", name));
            ui.label(tr("The job is deleted; its run log stays until the scheduler purges it. This cannot be undone."));
            ui.add_space(4.);
            ui.horizontal(|ui| {
                if ui.button(tr("Drop")).clicked() { answer = Some(true); }
                if ui.button(tr("Cancel")).clicked() { answer = Some(false); }
            });
        });
        if m.should_close() && answer.is_none() { answer = Some(false); }
        if let Some(yes) = answer {
            v.confirm_drop = false;
            if yes { action = Action::Command(Command::Drop); }
        }
    }
    ui.separator();
    if matches!(action, Action::None) && v.needs_load() { action = Action::Load; }
    action
}

/// The Details or SQL section. Returns Apply when Create / Apply was clicked.
pub fn body(ui: &mut egui::Ui, v: &mut JobView) -> Action {
    let mut action = Action::None;
    match v.section {
        Section::Details => {
            if let Some(e) = &v.error { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); return action; }
            if !v.is_new() && v.saved.is_none() { ui.weak(tr("Loading…")); return action; }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| action = details(ui, v));
        }
        Section::Sql => match &v.ddl {
            Some(Ok(t)) => code(ui, t),
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
            None => { ui.weak(tr("Loading…")); }
        },
        Section::Log => {}
    }
    action
}

fn details(ui: &mut egui::Ui, v: &mut JobView) -> Action {
    let mut action = Action::None;
    let note = |ui: &mut egui::Ui, t: &str| { ui.label(RichText::new(t).weak()); };
    ui.add_enabled_ui(!v.busy, |ui| {
        egui::Grid::new("job_form").num_columns(2).spacing([12., 6.]).show(ui, |ui| {
            ui.label(tr("Name"));
            if v.is_new() {
                ui.add(egui::TextEdit::singleline(&mut v.edit.name).desired_width(300.).hint_text("NIGHTLY_LOAD"));
            } else {
                ui.label(RichText::new(v.name.clone().unwrap_or_default()).strong());
            }
            ui.end_row();

            ui.label(tr("Runs"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut v.by_program, false, tr("An action"));
                ui.radio_value(&mut v.by_program, true, tr("A program"));
            });
            ui.end_row();
            if v.by_program {
                ui.label(tr("Program"));
                ui.add(egui::TextEdit::singleline(&mut v.edit.program).desired_width(300.).hint_text(tr("program name")));
                ui.end_row();
            } else {
                ui.label(tr("Job type"));
                egui::ComboBox::from_id_salt("job_type").width(200.).selected_text(v.edit.job_type.clone()).show_ui(ui, |ui| {
                    for t in JOB_TYPES { ui.selectable_value(&mut v.edit.job_type, t.to_string(), *t); }
                });
                ui.end_row();
                ui.label(tr("Action"));
                ui.vertical(|ui| {
                    let font = egui::TextStyle::Monospace.resolve(ui.style());
                    let dark = ui.visuals().dark_mode;
                    let mut layouter = |ui: &egui::Ui, t: &dyn egui::TextBuffer, _w: f32| {
                        ui.fonts_mut(|f| f.layout_job(crate::app::highlight(t.as_str(), font.clone(), dark)))
                    };
                    ui.add(egui::TextEdit::multiline(&mut v.edit.action).code_editor().desired_rows(5).desired_width(520.)
                        .layouter(&mut layouter));
                    note(ui, match v.edit.job_type.as_str() {
                        "PLSQL_BLOCK" => tr("An anonymous block: BEGIN … END;"),
                        "STORED_PROCEDURE" => tr("A procedure name, such as PKG.PROC; arguments are not set here"),
                        "EXECUTABLE" => tr("An operating system program on the database server; needs a credential"),
                        "CHAIN" => tr("The name of a chain"),
                        _ => tr("The script to run"),
                    });
                });
                ui.end_row();
            }

            ui.label(tr("When"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut v.by_schedule, false, tr("Dates and interval"));
                ui.radio_value(&mut v.by_schedule, true, tr("A named schedule"));
            });
            ui.end_row();
            if v.by_schedule {
                ui.label(tr("Schedule"));
                ui.add(egui::TextEdit::singleline(&mut v.edit.schedule).desired_width(300.).hint_text(tr("schedule name")));
                ui.end_row();
            } else {
                let date_hint = tr("YYYY-MM-DD HH24:MI:SS, then optionally a time zone (Europe/Kiev, +02:00)");
                ui.label(tr("Start"));
                ui.add(egui::TextEdit::singleline(&mut v.edit.start_date).desired_width(300.).hint_text(tr("empty: as soon as enabled")))
                    .on_hover_text(date_hint);
                ui.end_row();
                ui.label(tr("Repeat interval"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut v.edit.repeat_interval).desired_width(420.).font(egui::TextStyle::Monospace)
                        .hint_text(tr("empty: runs once")))
                        .on_hover_text(tr("Calendar syntax: FREQ=DAILY; BYHOUR=2; … or a PL/SQL date expression such as SYSTIMESTAMP + 1"));
                    ui.menu_button("▾", |ui| {
                        for (label, value) in INTERVALS {
                            if ui.button(tr(label)).on_hover_text(*value).clicked() { v.edit.repeat_interval = value.to_string(); ui.close(); }
                        }
                    });
                });
                ui.end_row();
                ui.label(tr("End"));
                ui.add(egui::TextEdit::singleline(&mut v.edit.end_date).desired_width(300.).hint_text(tr("empty: never")))
                    .on_hover_text(date_hint);
                ui.end_row();
            }

            ui.label(tr("Job class"));
            ui.add(egui::TextEdit::singleline(&mut v.edit.job_class).desired_width(300.).hint_text("DEFAULT_JOB_CLASS"));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut v.edit.enabled, tr("Enabled")).on_hover_text(tr("Scheduled to run; a disabled job runs only with Run now"));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut v.edit.auto_drop, tr("Drop the job when it has run for the last time"));
            ui.end_row();
            ui.label(tr("Comments"));
            ui.add(egui::TextEdit::singleline(&mut v.edit.comments).desired_width(420.));
            ui.end_row();
        });
    });

    ui.add_space(6.);
    ui.horizontal(|ui| {
        let pending = v.pending();
        let ready = matches!(pending, Ok(Some(_))) && !v.busy && !v.tx_open;
        let label = tr(if v.is_new() { "Create" } else { "Apply" });
        let hint = tr(if v.tx_open { TX_OPEN } else { "Run the PL/SQL shown below (F5)" });
        if ui.add_enabled(ready, egui::Button::new(label)).on_hover_text(hint).on_disabled_hover_text(hint).clicked() {
            if let Some(sql) = v.apply() { action = Action::Apply(sql); }
        }
        if !v.is_new() && ui.add_enabled(v.edited() && !v.busy, egui::Button::new(tr("Revert"))).on_hover_text(tr("Discard the changes")).clicked() {
            if let Some(s) = v.saved.clone() {
                v.by_program = !s.program.is_empty();
                v.by_schedule = !s.schedule.is_empty();
                v.edit = s;
            }
            v.message = None;
        }
    });
    match &v.message {
        Some(Ok(m)) => { ui.label(m); }
        Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); }
        None => {}
    }
    // what Create / Apply will run
    if let Ok(Some(sql)) | Err(sql) = v.pending().map_err(|e| format!("-- {e}")) {
        ui.add_space(4.);
        ui.label(RichText::new(tr(if v.is_new() { "PL/SQL to create the job" } else { "PL/SQL to apply the changes" })).strong());
        code(ui, &sql);
    }

    if let Some(s) = &v.state {
        ui.add_space(6.);
        ui.separator();
        ui.label(RichText::new(tr("State")).strong());
        egui::Grid::new("job_state").num_columns(2).spacing([12., 4.]).show(ui, |ui| {
            let none = |s: &str| if s.is_empty() { "-".to_string() } else { s.to_string() };
            for (k, val) in [("State", &s.state), ("Runs", &s.run_count), ("Failures", &s.failure_count), ("Last start", &s.last_start),
                ("Last run took", &scheduler::duration_text(&s.last_duration)), ("Next run", &s.next_run), ("Arguments", &s.arguments)] {
                ui.label(tr(k));
                ui.label(none(val));
                ui.end_row();
            }
        });
    }

    action
}

/// Highlighted, read-only code that can be selected and copied.
fn code(ui: &mut egui::Ui, text: &str) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let dark = ui.visuals().dark_mode;
    let mut layouter = |ui: &egui::Ui, t: &dyn egui::TextBuffer, _w: f32| {
        ui.fonts_mut(|f| f.layout_job(crate::app::highlight(t.as_str(), font.clone(), dark)))
    };
    egui::ScrollArea::both().id_salt(text.len()).auto_shrink([false, true]).show(ui, |ui| {
        let mut read_only = text;
        let r = ui.add(egui::TextEdit::multiline(&mut read_only).code_editor().layouter(&mut layouter).desired_width(f32::INFINITY));
        crate::app::drag_scroll(ui, &r);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(enabled: &str) -> Vec<Option<String>> {
        ["PLSQL_BLOCK", "BEGIN NULL; END;", "", "", "FREQ=DAILY", "", "", "DEFAULT_JOB_CLASS", enabled, "FALSE", "", "SCHEDULED",
            "0", "0", "", "", "", "0"].iter().map(|s| (!s.is_empty()).then(|| s.to_string())).collect()
    }

    #[test]
    fn edits_an_existing_job() {
        let mut v = JobView::new(Some("NIGHTLY".into()));
        assert!(v.needs_load());
        v.loading();
        assert!(!v.needs_load());
        v.details_loaded(Ok(Some(row("TRUE"))));
        assert!(!v.edited() && v.apply().is_none());
        v.edit.repeat_interval = "FREQ=HOURLY".into();
        assert!(v.edited());
        let sql = v.apply().unwrap();
        assert!(sql.contains("'repeat_interval', 'FREQ=HOURLY'"));
        assert!(v.apply().is_none()); // not twice at once
        v.done("Apply", Ok("Done".into()));
        assert!(v.needs_load()); // read again
        // switching to a program drops the action
        v.details_loaded(Ok(Some(row("TRUE"))));
        v.by_program = true;
        v.edit.program = "P".into();
        let sql = v.pending().unwrap().unwrap();
        assert!(sql.contains("'program_name', 'P'") && sql.contains("SET_ATTRIBUTE_NULL('NIGHTLY', 'job_action')"));
    }

    #[test]
    fn creates_a_job() {
        let mut v = JobView::new(None);
        assert!(!v.needs_load() && !v.edited());
        assert!(v.apply().is_none()); // no name yet
        assert!(matches!(v.message, Some(Err(_))));
        v.edit.name = "my_job".into();
        assert!(v.edited());
        assert!(v.apply().unwrap().contains("CREATE_JOB"));
        v.done("Create", Err("ORA-27477: exists".into()));
        assert!(v.is_new());
        v.apply().unwrap();
        v.done("Create", Ok("Done".into()));
        assert_eq!(v.name.as_deref(), Some("MY_JOB"));
        assert_eq!(v.title(), "Job: MY_JOB");
        assert!(v.needs_load());
    }

    #[test]
    fn missing_job() {
        let mut v = JobView::new(Some("GONE".into()));
        v.details_loaded(Ok(None));
        assert!(v.error.as_deref().unwrap().contains("no job GONE"));
        assert!(!v.needs_load()); // stays shown until Refresh
    }
}
