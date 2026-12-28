//! A table's, view's or sequence's tab, opened by double-clicking it in the object browser (a sequence has only the
//! Details and SQL sections): its Columns, Data, Triggers, Details
//! (row count, size, statistics, ...) and SQL (DDL) sections, each loaded when first shown. The Data section is the result grid of the tab itself, drawn by the app.
//! A view's SQL can be edited and applied (CREATE OR REPLACE VIEW, and the COMMENT ON statements after it), and its
//! comments also in a dialog; a table's SQL is read-only. Triggers can be enabled, disabled and opened in an editor of
//! their own.

use crate::i18n::{tr, trf};
use common::table::{TableDef, TriggerInfo};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

#[derive(PartialEq, Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum Section { Columns, Data, Triggers, Details, Sql }

pub struct TableView {
    /// The table's name, as in the dictionary.
    pub name: String,
    /// A view: no structure editor, and the SQL section shows CREATE VIEW.
    pub view: bool,
    /// A sequence: only its Details and SQL (read-only).
    pub seq: bool,
    /// A synonym: only its Details and SQL, and Open target.
    pub syn: bool,
    /// A database link: only its Details and SQL, and Test.
    pub link: bool,
    /// A Java class or resource (its type, `JAVA CLASS` / `JAVA RESOURCE`): only its Details and SQL.
    pub java: Option<&'static str>,
    /// A materialized view: Columns, Data, Details and SQL, all read-only.
    pub mview: bool,
    /// One of the database's objects (its type: PUBLIC SYNONYM, PUBLIC DATABASE LINK, RECYCLE BIN, TABLESPACE, USER): only
    /// its Details and SQL.
    pub db: Option<&'static str>,
    /// Edit was clicked before the Details were loaded: the dialog opens once they are.
    edit_pending: bool,
    /// A view not created yet: only its SQL section, which Create (Apply) runs.
    new: bool,
    pub section: Section,
    columns: Option<Result<TableDef, String>>,
    ddl: Option<Result<String, String>>,
    triggers: Option<Result<Vec<TriggerInfo>, String>>,
    /// (label, value) pairs, labels in English.
    details: Option<Result<Vec<(String, String)>, String>>,
    /// The trigger whose DDL is shown, by name (kept across a reload).
    trigger: Option<String>,
    /// How the last Enable or Disable went.
    switched: Option<Result<String, String>>,
    /// A view's SQL as loaded or last applied, to tell whether it has been edited.
    ddl_saved: String,
    /// The last Apply has not set all the comments: the view may have others than its SQL here.
    comments_unset: bool,
    /// The edited SQL is being run.
    applying: bool,
    /// How the last Apply went.
    applied: Option<Result<String, String>>,
    /// The Data section's query has been started.
    data_started: bool,
    /// Columns or DDL are being loaded.
    loading: bool,
}

pub enum Action {
    None, Load, Edit, /** Run a view's edited SQL. */ Apply(String), /** Interrupt it. */ Stop,
    /** Enable or disable a trigger: the statement. */ Switch(String), /** Open a trigger in an editor tab. */ OpenTrigger(String),
    /** Edit a sequence's settings, as its Details give them. */ EditSeq(Vec<(String, String)>),
    /** Edit a materialized view's settings, as its Details give them. */ EditMview(Vec<(String, String)>),
    /** Load the Details (whatever section is shown), for Edit. */ LoadDetails,
    /** Edit a view's comments and its columns', as its Columns give them. */ EditComments(Box<TableDef>),
    /** Open the object a synonym (its name) stands for. */ OpenTarget(String),
    /** Try a database link (its name). */ TestLink(String),
    /** Restore an object from the recycle bin (FLASHBACK TABLE), or purge it (`purge`): the statement, and the
    object's original name. */ Recycle { sql: String, purge: bool, what: String },
}

impl TableView {
    pub fn new(name: String, view: bool) -> Self {
        Self { name, view, seq: false, syn: false, link: false, java: None, mview: false, db: None, edit_pending: false, new: false, section: Section::Columns, columns: None, ddl: None, triggers: None, details: None, trigger: None, switched: None, ddl_saved: String::new(), comments_unset: false, applying: false, applied: None,
            data_started: false, loading: false }
    }

    /// A sequence's tab: its Details first.
    pub fn sequence(name: String) -> Self {
        let mut v = Self::new(name, false);
        v.seq = true;
        v.section = Section::Details;
        v
    }

    /// The sequence has been changed (and maybe renamed, `name` as in the dictionary): its sections are loaded again.
    pub fn altered(&mut self, name: String) {
        self.name = name;
        self.details = None;
        self.ddl = None;
    }

    /// A database link's tab: its Details first.
    pub fn link(name: String) -> Self {
        let mut v = Self::new(name, false);
        v.link = true;
        v.section = Section::Details;
        v
    }

    /// A Java class's or resource's tab (`kind` JAVA CLASS or JAVA RESOURCE): its Details first.
    pub fn java(name: String, kind: &'static str) -> Self {
        let mut v = Self::new(name, false);
        v.java = Some(kind);
        v.section = Section::Details;
        v
    }

    /// One of the database's objects' tab (`kind`): its Details first.
    pub fn database(name: String, kind: &'static str) -> Self {
        let mut v = Self::new(name, false);
        v.db = Some(kind);
        v.section = Section::Details;
        v
    }

    /// Only Details and SQL: a sequence, synonym, database link, Java class or resource, one of the database's objects.
    pub fn details_only(&self) -> bool { self.seq || self.syn || self.link || self.java.is_some() || self.db.is_some() }

    /// A synonym's tab: its Details first.
    pub fn synonym(name: String) -> Self {
        let mut v = Self::new(name, false);
        v.syn = true;
        v.section = Section::Details;
        v
    }

    /// A materialized view's tab.
    pub fn mview(name: String) -> Self {
        let mut v = Self::new(name, false);
        v.mview = true;
        v
    }

    /// The dictionary's type of the object.
    pub fn kind(&self) -> &'static str {
        if let Some(k) = self.db.or(self.java) { k } else if self.seq { "SEQUENCE" } else if self.syn { "SYNONYM" } else if self.link { "DATABASE LINK" } else if self.mview { "MATERIALIZED VIEW" } else if self.view { "VIEW" } else { "TABLE" }
    }

    /// A view to create: its SQL section with a CREATE VIEW to complete.
    pub fn new_view() -> Self {
        let mut v = Self::new(String::new(), true);
        v.new = true;
        v.section = Section::Sql;
        v.ddl = Some(Ok("CREATE OR REPLACE VIEW new_view AS\nSELECT *\n  FROM dual".into()));
        v
    }

    pub fn is_new(&self) -> bool { self.new }

    /// The SQL section's text, when it has been loaded (or typed).
    pub fn sql_text(&self) -> Option<String> { self.ddl.clone()?.ok() }

    /// The new view has been created under `name` (as in the dictionary): the tab is now that view's.
    pub fn created(&mut self, name: String) {
        self.name = name;
        self.new = false;
    }

    pub fn columns_loaded(&mut self, r: Result<TableDef, String>) {
        self.columns = Some(r);
        self.loading = false;
    }

    pub fn triggers_loaded(&mut self, r: Result<Vec<TriggerInfo>, String>) {
        // the shown trigger stays shown; otherwise the first one
        if let Ok(list) = &r {
            if !self.trigger.as_ref().is_some_and(|n| list.iter().any(|t| &t.name == n)) {
                self.trigger = list.first().map(|t| t.name.clone());
            }
        }
        self.triggers = Some(r);
        self.loading = false;
    }

    pub fn details_loaded(&mut self, r: Result<Vec<(String, String)>, String>) {
        self.details = Some(r);
        self.loading = false;
    }

    /// An Enable or Disable has been run; the triggers are loaded again.
    pub fn switch_done(&mut self, r: Result<String, String>) {
        self.switched = Some(r);
        self.triggers = None;
    }

    pub fn ddl_loaded(&mut self, r: Result<String, String>) {
        self.ddl_saved = r.clone().unwrap_or_default();
        self.ddl = Some(r);
        self.comments_unset = false;
        self.applied = None;
        self.loading = false;
    }

    /// A view's SQL differs from what the database has (or may, after some comments have not been set).
    pub fn edited(&self) -> bool {
        self.view && matches!(&self.ddl, Some(Ok(t)) if self.comments_unset || t.trim() != self.ddl_saved.trim())
    }

    /// The edited SQL to run, if there is any and it is not running already.
    pub fn apply(&mut self) -> Option<String> {
        if !self.edited() || self.applying { return None; }
        self.applying = true;
        self.applied = None;
        self.ddl.clone()?.ok()
    }

    /// The edited SQL has been run. When it worked, the database has this text, and the view's columns, rows and
    /// details may have changed: they are read again when next shown.
    pub fn apply_done(&mut self, sent: String, r: Result<String, String>) {
        self.applying = false;
        if r.is_ok() {
            self.ddl_saved = sent;
            self.comments_unset = false;
            self.columns = None;
            self.details = None;
            self.data_started = false;
        }
        self.applied = Some(r);
    }

    /// The statements that set the comments, to run once the view has been replaced with `sent`.
    pub fn comment_statements(&self, sent: &str) -> Vec<String> { common::sql::comment_statements(&self.ddl_saved, sent) }

    /// As `apply_done`, when the view has been replaced but its comments have not all been set: Apply can be tried again.
    pub fn comments_failed(&mut self, sent: &str, e: String) {
        self.apply_done(common::sql::with_either_comments(&self.ddl_saved, sent), Ok(String::new()));
        self.comments_unset = true;
        self.applied = Some(Err(e));
    }

    /// The comments have been changed in the dialog: what shows them is read again when next shown.
    pub fn commented(&mut self) {
        self.columns = None;
        self.details = None;
        self.ddl = None;
    }

    /// Marks the current section as being loaded (or reloaded).
    pub fn loading(&mut self) {
        if self.section == Section::Data { self.data_started = true; } else { self.loading = true; }
    }

    fn needs_load(&self) -> bool {
        if self.new { return false; }
        match self.section {
            Section::Columns => self.columns.is_none() && !self.loading,
            Section::Sql => self.ddl.is_none() && !self.loading,
            Section::Triggers => self.triggers.is_none() && !self.loading,
            Section::Details => self.details.is_none() && !self.loading,
            Section::Data => !self.data_started,
        }
    }
}

/// The section buttons. Asks for a section's content the first time it is shown.
pub fn header(ui: &mut egui::Ui, v: &mut TableView) -> Action {
    let mut action = Action::None;
    ui.horizontal(|ui| {
        if v.new {
            // only the SQL, until the view exists
            ui.selectable_value(&mut v.section, Section::Sql, "SQL");
            ui.separator();
            if ui.add_enabled(v.edited() && !v.applying, egui::Button::new(tr("Create")))
                .on_hover_text(tr("Run this SQL: it creates the view (F5)")).clicked() {
                if let Some(sql) = v.apply() { action = Action::Apply(sql); }
            }
            if v.applying {
                ui.spinner();
                if ui.button(tr("Stop")).on_hover_text(tr("Interrupt the running statement")).clicked() { action = Action::Stop; }
            }
            return;
        }
        if !v.details_only() {
            ui.selectable_value(&mut v.section, Section::Columns, tr("Columns"));
            // a view's SQL is what it is, so it comes right after the columns
            if v.view { ui.selectable_value(&mut v.section, Section::Sql, "SQL"); }
            ui.selectable_value(&mut v.section, Section::Data, tr("Data"));
            if !v.mview {
                let triggers = match &v.triggers { Some(Ok(t)) => trf!("Triggers ({})", t.len()), _ => tr("Triggers").to_string() };
                ui.selectable_value(&mut v.section, Section::Triggers, triggers);
            }
        }
        ui.selectable_value(&mut v.section, Section::Details, tr("Details"));
        if !v.view { ui.selectable_value(&mut v.section, Section::Sql, "SQL"); }
        ui.separator();
        if ui.button(tr("Refresh")).on_hover_text(tr("Load this section again (F5)")).clicked() { action = Action::Load; }
        if v.seq || v.mview {
            // (the dialog starts from the Details: they are loaded first when they are not yet)
            let details = match &v.details { Some(Ok(d)) => Some(d.clone()), _ => None };
            let tip = tr(if v.seq { "Change the sequence's settings" } else { "Change how the materialized view is refreshed, and its comment" });
            let clicked = ui.add_enabled(!v.edit_pending, egui::Button::new(tr("Edit…"))).on_hover_text(tip).clicked();
            match details {
                Some(d) if clicked || v.edit_pending => {
                    v.edit_pending = false;
                    action = if v.seq { Action::EditSeq(d) } else { Action::EditMview(d) };
                }
                // a failed load ends the wait: its error is in the Details section
                _ if v.edit_pending && matches!(v.details, Some(Err(_))) => v.edit_pending = false,
                None if clicked && !v.loading => {
                    v.edit_pending = true;
                    action = Action::LoadDetails;
                }
                _ => {}
            }
        }
        // a view's Columns: its comments, as they are shown there
        if v.view && v.section == Section::Columns {
            // (the SQL has the comments too: applying it later would bring the old ones back)
            let edited = v.edited();
            let def = match &v.columns { Some(Ok(d)) if !v.loading => Some(d), _ => None };
            let mut button = ui.add_enabled(def.is_some() && !edited && !v.applying, egui::Button::new(tr("Edit comments…")))
                .on_hover_text(tr("Change the comments of the view and its columns"));
            if edited { button = button.on_disabled_hover_text(tr("Apply or revert the changes to the SQL first")); }
            if let (true, Some(d)) = (button.clicked(), def) { action = Action::EditComments(Box::new(d.clone())); }
        }
        // a synonym: the object it stands for, as "Open declaration" opens it
        if (v.syn || v.db == Some("PUBLIC SYNONYM")) && ui.button(tr("Open target")).on_hover_text(tr("Open the object the synonym stands for")).clicked() {
            action = Action::OpenTarget(v.name.clone());
        }
        // an object in the recycle bin: Restore (a table that can be), Purge… (a table or index that can be)
        if let Some(Ok(d)) = v.details.as_ref().filter(|_| v.db == Some("RECYCLE BIN")) {
            let get = |l: &str| d.iter().find(|(k, _)| k == l).map_or("", |(_, v)| v.as_str());
            let (kind, orig) = (get("Type").to_string(), get("Original name").to_string());
            let bin = format!("\"{}\"", v.name.rsplit(" · ").next().unwrap_or(&v.name).replace('"', "\"\""));
            if kind == "TABLE" && get("Can be restored") == "YES" && ui.button(tr("Restore"))
                .on_hover_text(tr("FLASHBACK TABLE … TO BEFORE DROP: the table comes back under its original name, with its indexes, \
                    triggers and constraints (not when another table has that name now)")).clicked() {
                action = Action::Recycle { sql: format!("FLASHBACK TABLE {bin} TO BEFORE DROP"), purge: false, what: orig.clone() };
            }
            if (kind == "TABLE" || kind == "INDEX") && get("Can be purged") == "YES" && ui.button(tr("Purge…"))
                .on_hover_text(tr("Remove it from the recycle bin for good: it cannot be restored then")).clicked() {
                action = Action::Recycle { sql: format!("PURGE {kind} {bin}"), purge: true, what: orig };
            }
        }
        if (v.link || v.db == Some("PUBLIC DATABASE LINK")) && ui.button(tr("Test")).on_hover_text(tr("Check that the link works: SELECT 1 FROM dual over it")).clicked() {
            action = Action::TestLink(v.name.clone());
        }
        if !v.view && !v.details_only() && !v.mview && ui.button(tr("Edit table…")).on_hover_text(tr("Open the table structure editor")).clicked() { action = Action::Edit; }
        if v.view && v.section == Section::Sql {
            let edited = v.edited();
            if ui.add_enabled(edited && !v.applying, egui::Button::new(tr("Apply")))
                .on_hover_text(tr("Run this SQL: it replaces the view (F5)")).clicked() {
                if let Some(sql) = v.apply() { action = Action::Apply(sql); }
            }
            if ui.add_enabled(edited && !v.applying, egui::Button::new(tr("Revert"))).on_hover_text(tr("Discard the edits")).clicked() {
                // (which comments the view has is only known to the database: its SQL is read again)
                v.ddl = if v.comments_unset { None } else { Some(Ok(v.ddl_saved.clone())) };
                v.applied = None;
            }
        }
        if v.loading || v.applying { ui.spinner(); }
        if v.applying && ui.button(tr("Stop")).on_hover_text(tr("Interrupt the running statement")).clicked() { action = Action::Stop; }
    });
    ui.separator();
    if matches!(action, Action::None) && v.needs_load() { action = Action::Load; }
    action
}

/// The Columns, Triggers, Details or SQL section. A view's SQL is edited with `edit_view`: the app's SQL editor.
pub fn body(ui: &mut egui::Ui, v: &mut TableView, edit_view: impl FnOnce(&mut egui::Ui, &mut String)) -> Action {
    let mut action = Action::None;
    match v.section {
        Section::Triggers => match &v.triggers {
            Some(Ok(list)) => action = triggers(ui, list, &mut v.trigger, &v.switched),
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
            None => { ui.weak(tr("Loading…")); }
        },
        Section::Details => match &v.details {
            Some(Ok(list)) => details(ui, list),
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
            None => { ui.weak(tr("Loading…")); }
        },
        Section::Columns => match &v.columns {
            Some(Ok(def)) => columns(ui, def, v.view),
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
            None => { ui.weak(tr("Loading…")); }
        },
        Section::Sql => {
            match &v.applied {
                Some(Ok(m)) => { ui.label(m); }
                Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
                None => {}
            }
            let (view, busy) = (v.view, v.applying);
            match &mut v.ddl {
                Some(Ok(text)) if view => { ui.add_enabled_ui(!busy, |ui| edit_view(ui, text)); }
                Some(Ok(text)) => ddl(ui, text),
                Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
                None => { ui.weak(tr("Loading…")); }
            }
        }
        Section::Data => {}
    }
    action
}

/// Name and value pairs, as the dictionary has them; a value it has none for (statistics never gathered) is a dash.
fn details(ui: &mut egui::Ui, list: &[(String, String)]) {
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("details").striped(true).num_columns(2).spacing([24., 4.]).show(ui, |ui| {
            for (label, value) in list {
                ui.strong(tr(label));
                if value.is_empty() { ui.weak("—"); } else { ui.add(egui::Label::new(value).selectable(true)); }
                ui.end_row();
            }
        });
    });
}

/// The triggers, the selected one's DDL below them, and Enable / Disable and Open for it.
fn triggers(ui: &mut egui::Ui, list: &[TriggerInfo], shown: &mut Option<String>, switched: &Option<Result<String, String>>) -> Action {
    let mut action = Action::None;
    if list.is_empty() {
        ui.weak(tr("No triggers"));
        return action;
    }
    let sel = list.iter().find(|t| shown.as_ref() == Some(&t.name));
    ui.horizontal(|ui| {
        let Some(t) = sel else { return };
        let label = tr(if t.enabled() { "Disable" } else { "Enable" });
        let tip = tr(if t.enabled() { "Switch the trigger off: ALTER TRIGGER … DISABLE" } else { "Switch the trigger on: ALTER TRIGGER … ENABLE" });
        if ui.button(label).on_hover_text(tip).clicked() { action = Action::Switch(t.switch_sql(!t.enabled())); }
        if ui.button(tr("Open")).on_hover_text(tr("Open the trigger in an editor tab, to change and compile it")).clicked() {
            action = Action::OpenTrigger(t.name.clone());
        }
        match switched {
            Some(Ok(m)) => { ui.label(m); }
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
            None => {}
        }
    });
    let (warn, weak) = (ui.visuals().warn_fg_color, ui.visuals().weak_text_color());
    // the list takes up to a third of the height, the DDL the rest (not `clamp`: one or two triggers need less than 60,
    // and it panics when the minimum is above the maximum)
    let list_height = (ui.available_height() / 3.).max(60.).min(20. + 18. * list.len() as f32);
    ui.push_id("triggers", |ui| {
        let mut tb = TableBuilder::new(ui).striped(true).resizable(true).sense(egui::Sense::click()).max_scroll_height(list_height)
            .min_scrolled_height(0.).vscroll(true);
        for w in [210., 160., 210., 80., 70.] { tb = tb.column(Column::initial(w).clip(true)); }
        tb = tb.column(Column::remainder().at_least(150.).clip(true));
        tb.header(20., |mut h| {
            for name in ["Trigger", "Type", "Event", "Status", "Valid"].map(tr) {
                h.col(|ui| { ui.strong(name); });
            }
            h.col(|ui| { ui.strong("WHEN"); }); // the SQL keyword, as the condition is SQL
        })
        .body(|body| body.rows(18., list.len(), |mut row| {
            let t = &list[row.index()];
            row.set_selected(shown.as_ref() == Some(&t.name));
            let off = |text: &str, on: bool| if on { RichText::new(text) } else { RichText::new(text).color(weak) };
            row.col(|ui| { ui.label(off(&t.name, t.enabled())); });
            row.col(|ui| { ui.label(off(&t.timing, t.enabled())); });
            row.col(|ui| { ui.label(off(&t.event, t.enabled())); });
            row.col(|ui| { ui.label(tr(if t.enabled() { "Enabled" } else { "Disabled" })); });
            row.col(|ui| {
                if t.valid == "VALID" { ui.label(tr("Yes")); } else { ui.colored_label(warn, tr("No")); }
            });
            row.col(|ui| { ui.label(RichText::new(&t.when).monospace()); });
            let r = row.response();
            if r.clicked() { *shown = Some(t.name.clone()); }
            if r.double_clicked() { action = Action::OpenTrigger(t.name.clone()); }
        }));
    });
    ui.separator();
    if let Some(t) = sel { ddl(ui, &t.ddl); }
    action
}

fn columns(ui: &mut egui::Ui, def: &TableDef, view: bool) {
    if !def.comment.is_empty() { ui.label(&def.comment); }
    egui::ScrollArea::horizontal().show(ui, |ui| {
        // (a view hardly ever has a primary key: Oracle only lets one be declared, without checking it)
        let pk = !view || def.columns.iter().any(|c| c.pk);
        let mut tb = TableBuilder::new(ui).striped(true).resizable(true);
        if pk { tb = tb.column(Column::initial(34.).clip(true)); } else { tb = tb.id_salt("columns_without_pk"); } // widths of its own
        for w in [190., 150., 60., 170.] { tb = tb.column(Column::initial(w).clip(true)); }
        tb = tb.column(Column::remainder().at_least(200.).clip(true));
        tb.header(20., |mut h| {
            if pk { h.col(|ui| { ui.strong("PK"); }); }
            for name in ["Column", "Type", "Null?", "Default", "Comment"].map(tr) {
                h.col(|ui| { ui.strong(name); });
            }
        })
        .body(|body| body.rows(18., def.columns.len(), |mut row| {
            let c = &def.columns[row.index()];
            if pk { row.col(|ui| { if c.pk { ui.label("PK"); } }); }
            row.col(|ui| { ui.label(&c.name); });
            row.col(|ui| { ui.label(&c.data_type); });
            row.col(|ui| { ui.label(tr(if c.nullable { "Yes" } else { "No" })); });
            row.col(|ui| { ui.label(RichText::new(&c.default).monospace()); });
            row.col(|ui| { ui.label(&c.comment); });
        }));
    });
}

/// The DDL, highlighted; it can be selected and copied but not edited.
fn ddl(ui: &mut egui::Ui, text: &str) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let dark = ui.visuals().dark_mode;
    let mut layouter = |ui: &egui::Ui, t: &dyn egui::TextBuffer, _w: f32| {
        ui.fonts_mut(|f| f.layout_job(crate::app::highlight(t.as_str(), font.clone(), dark)))
    };
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        let mut read_only = text;
        let r = ui.add(egui::TextEdit::multiline(&mut read_only).code_editor().layouter(&mut layouter).desired_width(f32::INFINITY));
        crate::app::drag_scroll(ui, &r);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_sql_edits() {
        let mut v = TableView::new("EMP_V".into(), true);
        v.ddl_loaded(Ok("CREATE VIEW EMP_V AS SELECT 1 A FROM dual".into()));
        assert!(!v.edited() && v.apply().is_none());
        v.ddl = Some(Ok("CREATE VIEW EMP_V AS SELECT 2 A FROM dual".into()));
        assert!(v.edited());
        let sent = v.apply().unwrap();
        assert!(v.apply().is_none()); // not twice at once
        v.apply_done(sent.clone(), Err("ORA-00942".into()));
        assert!(v.edited()); // a failure keeps the edits
        let sent = v.apply().unwrap();
        v.apply_done(sent, Ok("done".into()));
        assert!(!v.edited() && v.columns.is_none());
        // a table's SQL is never "edited"
        let mut t = TableView::new("EMP".into(), false);
        t.ddl_loaded(Ok("CREATE TABLE EMP".into()));
        t.ddl = Some(Ok("x".into()));
        assert!(!t.edited());
    }

    #[test]
    fn triggers_section_draws_any_number() {
        for n in 0..6 {
            let list = (0..n).map(|k| TriggerInfo { name: format!("T{k}"), ..Default::default() }).collect();
            let mut v = TableView::new("EMP".into(), false);
            v.section = Section::Triggers;
            v.triggers_loaded(Ok(list));
            egui::__run_test_ui(|ui| { body(ui, &mut v, |_, _| {}); });
        }
    }

    #[test]
    fn triggers_keep_the_shown_one() {
        let t = |name: &str, status: &str| TriggerInfo { name: name.into(), status: status.into(), ..Default::default() };
        let mut v = TableView::new("EMP".into(), false);
        v.section = Section::Triggers;
        assert!(v.needs_load());
        v.loading();
        v.triggers_loaded(Ok(vec![t("EMP_BI", "ENABLED"), t("EMP_BU", "ENABLED")]));
        assert_eq!(v.trigger.as_deref(), Some("EMP_BI")); // the first one, at first
        v.trigger = Some("EMP_BU".into());
        assert_eq!(v.triggers.as_ref().unwrap().as_ref().unwrap()[1].switch_sql(false), "ALTER TRIGGER EMP_BU DISABLE");
        v.switch_done(Ok("done".into()));
        assert!(v.needs_load()); // loaded again, with the new status
        v.loading();
        v.triggers_loaded(Ok(vec![t("EMP_BI", "ENABLED"), t("EMP_BU", "DISABLED")]));
        assert_eq!(v.trigger.as_deref(), Some("EMP_BU"));
        v.triggers_loaded(Ok(vec![t("EMP_BI", "ENABLED")])); // dropped meanwhile
        assert_eq!(v.trigger.as_deref(), Some("EMP_BI"));
        assert!(t("x", "DISABLED").switch_sql(true).ends_with("x\" ENABLE"));
    }

    #[test]
    fn java_tab() {
        let v = TableView::java("com/acme/Util".into(), "JAVA CLASS");
        assert_eq!((v.section, v.kind(), v.details_only()), (Section::Details, "JAVA CLASS", true));
    }

    #[test]
    fn database_object_tab() {
        let v = TableView::database("USERS".into(), "TABLESPACE");
        assert_eq!((v.section, v.kind(), v.details_only()), (Section::Details, "TABLESPACE", true));
    }

    #[test]
    fn link_tab() {
        let v = TableView::link("REMOTE.EXAMPLE.COM".into());
        assert_eq!((v.section, v.kind(), v.details_only()), (Section::Details, "DATABASE LINK", true));
        assert!(v.needs_load() && !v.edited());
    }

    #[test]
    fn synonym_tab() {
        let v = TableView::synonym("S_PROD".into());
        assert_eq!((v.section, v.kind()), (Section::Details, "SYNONYM"));
        assert!(v.needs_load() && !v.edited());
    }

    #[test]
    fn mview_tab() {
        let v = TableView::mview("MV_SALES".into());
        assert_eq!((v.section, v.kind(), v.view), (Section::Columns, "MATERIALIZED VIEW", false));
        assert!(v.needs_load() && !v.edited()); // its SQL is read-only
    }

    #[test]
    fn sequence_tab() {
        let mut v = TableView::sequence("SQ_PROV".into());
        assert_eq!((v.section, v.kind()), (Section::Details, "SEQUENCE"));
        assert!(v.needs_load());
        v.loading();
        v.details_loaded(Ok(vec![("Last number".into(), "185".into())]));
        assert!(!v.needs_load() && !v.edited());
        v.section = Section::Sql;
        assert!(v.needs_load());
    }

    #[test]
    fn new_view() {
        let mut v = TableView::new_view();
        assert!(v.is_new() && v.section == Section::Sql && !v.needs_load());
        assert!(v.edited()); // the template is there to be run
        let sent = v.apply().unwrap();
        v.apply_done(sent.clone(), Err("ORA-00942".into()));
        assert!(v.is_new() && v.edited()); // not created: the SQL stays to be fixed
        let sent = v.apply().unwrap();
        v.apply_done(sent, Ok("done".into()));
        v.created("NEW_VIEW".into());
        assert!(!v.is_new() && !v.edited() && v.name == "NEW_VIEW");
        v.section = Section::Columns;
        assert!(v.needs_load()); // now a view like any other
    }

    #[test]
    fn an_applied_view_is_read_again() {
        let mut v = TableView::new("V_EMP".into(), true);
        for s in [Section::Columns, Section::Data, Section::Details, Section::Sql] {
            v.section = s;
            v.loading();
        }
        v.columns_loaded(Err("columns".into()));
        v.details_loaded(Ok(vec![]));
        v.ddl_loaded(Ok("CREATE OR REPLACE VIEW V_EMP AS SELECT 1 A FROM DUAL".into()));
        v.ddl = Some(Ok("CREATE OR REPLACE VIEW V_EMP AS SELECT 2 A FROM DUAL".into()));
        let sent = v.apply().unwrap();
        v.apply_done(sent.clone(), Err("ORA-00904".into()));
        for s in [Section::Columns, Section::Data, Section::Details] {
            v.section = s;
            assert!(!v.needs_load(), "{s:?}"); // not replaced: what was read stays
        }
        let sent = v.apply().unwrap();
        v.apply_done(sent, Ok("done".into()));
        for s in [Section::Columns, Section::Data, Section::Details] {
            v.section = s;
            assert!(v.needs_load(), "{s:?}"); // the rows of the old query, say, are not shown
        }
        v.section = Section::Sql;
        assert!(!v.needs_load() && !v.edited());
    }

    #[test]
    fn a_views_comments() {
        let mut v = TableView::new("V".into(), true);
        v.section = Section::Sql;
        let sql = "CREATE OR REPLACE VIEW V AS SELECT 1 A FROM DUAL;\n\nCOMMENT ON TABLE V IS 'x';";
        v.ddl_loaded(Ok(sql.into()));
        // applied with a new comment, which fails: the view is replaced, and Apply can be tried again
        v.ddl = Some(Ok(sql.replace("'x'", "'y'")));
        let sent = v.apply().unwrap();
        assert_eq!(v.comment_statements(&sent), ["COMMENT ON TABLE V IS 'y'"]);
        v.comments_failed(&sent, "ORA-01031".into());
        assert!(v.edited() && !v.applying && v.columns.is_none() && matches!(v.applied, Some(Err(_))));
        let sent = v.apply().unwrap();
        v.apply_done(sent, Ok("done".into()));
        assert!(!v.edited());
        // the comment is taken out, which fails: the next Apply removes it again
        v.ddl = Some(Ok("CREATE OR REPLACE VIEW V AS SELECT 1 A FROM DUAL;".into()));
        for _ in 0..2 {
            let sent = v.apply().unwrap();
            let run = v.comment_statements(&sent);
            assert!(run.len() == 1 && run[0].contains("COMMENT ON TABLE V IS"), "{run:?}");
            v.comments_failed(&sent, "ORA-01031".into());
        }
        // read from the database again, it is as it is there
        v.ddl_loaded(Ok(sql.into()));
        assert!(!v.edited());
        // changed in the dialog: every section that shows them is read again
        v.columns_loaded(Ok(TableDef::default()));
        v.details_loaded(Ok(vec![]));
        v.commented();
        for s in [Section::Columns, Section::Details, Section::Sql] {
            v.section = s;
            assert!(v.needs_load(), "{s:?}");
        }
    }

    /// The texts `f` draws.
    fn drawn(mut f: impl FnMut(&mut egui::Ui)) -> Vec<String> {
        let mut out = egui::Context::default().run_ui(egui::RawInput::default(), |ui| f(ui));
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|s| match &s.shape { egui::Shape::Text(t) => Some(t.galley.text().to_string()), _ => None }).collect()
    }

    #[test]
    fn a_view_shows_pk_only_when_it_has_one() {
        let column = |name: &str, pk| common::table::ColumnDef { name: name.into(), data_type: "NUMBER".into(), pk, ..Default::default() };
        let texts = |pk, view| {
            let def = TableDef { columns: vec![column("ID", pk), column("N", false)], ..Default::default() };
            drawn(|ui| columns(ui, &def, view))
        };
        let count = |t: &[String], what: &str| t.iter().filter(|t| *t == what).count();
        // (the header, and the key's column)
        for (pk, view, n) in [(false, true, 0), (true, true, 2), (false, false, 1), (true, false, 2)] {
            let t = texts(pk, view);
            assert_eq!(count(&t, "PK"), n, "{pk} {view}: {t:?}");
            for other in ["Column", "Type", "Null?", "Default", "Comment", "ID", "N"] { assert_eq!(count(&t, other), 1, "{other}: {t:?}"); }
        }
    }

    #[test]
    fn edit_comments_is_in_a_views_columns() {
        let shown = |v: &mut TableView| drawn(|ui| { header(ui, v); }).iter().any(|t| t == "Edit comments…");
        let mut v = TableView::new("V".into(), true);
        for s in [Section::Columns, Section::Sql, Section::Data, Section::Triggers, Section::Details] {
            v.section = s;
            assert_eq!(shown(&mut v), s == Section::Columns, "{s:?}");
        }
        assert!(!shown(&mut TableView::new("EMP".into(), false)) && !shown(&mut TableView::new_view()));
    }

    #[test]
    fn sections_load_once_when_first_shown() {
        let mut v = TableView::new("EMP".into(), false);
        assert!(v.needs_load()); // Columns, on opening
        v.loading();
        assert!(!v.needs_load()); // not again while loading
        v.columns_loaded(Err("no".into()));
        assert!(!v.needs_load()); // a failure stays shown until Refresh
        v.section = Section::Data;
        assert!(v.needs_load());
        v.loading();
        assert!(!v.needs_load());
        v.section = Section::Sql;
        assert!(v.needs_load());
        v.loading();
        v.ddl_loaded(Ok("CREATE TABLE EMP".into()));
        assert!(!v.needs_load());
        v.section = Section::Details;
        assert!(v.needs_load());
        v.loading();
        v.details_loaded(Ok(vec![("Rows".into(), "14".into())]));
        assert!(!v.needs_load());
    }
}
