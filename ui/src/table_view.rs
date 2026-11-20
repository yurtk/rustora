//! A table's or view's tab, opened by double-clicking it in the object browser: its Columns, Data and SQL (DDL)
//! sections, each loaded when first shown. The Data section is the result grid of the tab itself, drawn by the app.
//! A view's SQL can be edited and applied (CREATE OR REPLACE VIEW); a table's is read-only.

use crate::i18n::tr;
use common::table::TableDef;
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

#[derive(PartialEq, Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum Section { Columns, Data, Sql }

pub struct TableView {
    /// The table's name, as in the dictionary.
    pub name: String,
    /// A view: no structure editor, and the SQL section shows CREATE VIEW.
    pub view: bool,
    pub section: Section,
    columns: Option<Result<TableDef, String>>,
    ddl: Option<Result<String, String>>,
    /// A view's SQL as loaded or last applied, to tell whether it has been edited.
    ddl_saved: String,
    /// The edited SQL is being run.
    applying: bool,
    /// How the last Apply went.
    applied: Option<Result<String, String>>,
    /// The Data section's query has been started.
    data_started: bool,
    /// Columns or DDL are being loaded.
    loading: bool,
}

pub enum Action { None, Load, Edit, /** Run a view's edited SQL. */ Apply(String), /** Interrupt it. */ Stop }

impl TableView {
    pub fn new(name: String, view: bool) -> Self {
        Self { name, view, section: Section::Columns, columns: None, ddl: None, ddl_saved: String::new(), applying: false, applied: None,
            data_started: false, loading: false }
    }

    pub fn columns_loaded(&mut self, r: Result<TableDef, String>) {
        self.columns = Some(r);
        self.loading = false;
    }

    pub fn ddl_loaded(&mut self, r: Result<String, String>) {
        self.ddl_saved = r.clone().unwrap_or_default();
        self.ddl = Some(r);
        self.applied = None;
        self.loading = false;
    }

    /// A view's SQL differs from what the database has.
    pub fn edited(&self) -> bool {
        self.view && matches!(&self.ddl, Some(Ok(t)) if t.trim() != self.ddl_saved.trim())
    }

    /// The edited SQL to run, if there is any and it is not running already.
    pub fn apply(&mut self) -> Option<String> {
        if !self.edited() || self.applying { return None; }
        self.applying = true;
        self.applied = None;
        self.ddl.clone()?.ok()
    }

    /// The edited SQL has been run. When it worked, the database has this text, and the columns may have changed.
    pub fn apply_done(&mut self, sent: String, r: Result<String, String>) {
        self.applying = false;
        if r.is_ok() {
            self.ddl_saved = sent;
            self.columns = None;
        }
        self.applied = Some(r);
    }

    /// Marks the current section as being loaded (or reloaded).
    pub fn loading(&mut self) {
        if self.section == Section::Data { self.data_started = true; } else { self.loading = true; }
    }

    fn needs_load(&self) -> bool {
        match self.section {
            Section::Columns => self.columns.is_none() && !self.loading,
            Section::Sql => self.ddl.is_none() && !self.loading,
            Section::Data => !self.data_started,
        }
    }
}

/// The section buttons. Asks for a section's content the first time it is shown.
pub fn header(ui: &mut egui::Ui, v: &mut TableView) -> Action {
    let mut action = Action::None;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut v.section, Section::Columns, tr("Columns"));
        ui.selectable_value(&mut v.section, Section::Data, tr("Data"));
        ui.selectable_value(&mut v.section, Section::Sql, "SQL");
        ui.separator();
        if ui.button(tr("Refresh")).on_hover_text(tr("Load this section again (F5)")).clicked() { action = Action::Load; }
        if !v.view && ui.button(tr("Edit table…")).on_hover_text(tr("Open the table structure editor")).clicked() { action = Action::Edit; }
        if v.view && v.section == Section::Sql {
            let edited = v.edited();
            if ui.add_enabled(edited && !v.applying, egui::Button::new(tr("Apply")))
                .on_hover_text(tr("Run this SQL: it replaces the view (F5)")).clicked() {
                if let Some(sql) = v.apply() { action = Action::Apply(sql); }
            }
            if ui.add_enabled(edited && !v.applying, egui::Button::new(tr("Revert"))).on_hover_text(tr("Discard the edits")).clicked() {
                v.ddl = Some(Ok(v.ddl_saved.clone()));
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

/// The Columns or SQL section. A view's SQL is edited with `edit_view`: the app's SQL editor.
pub fn body(ui: &mut egui::Ui, v: &mut TableView, edit_view: impl FnOnce(&mut egui::Ui, &mut String)) {
    match v.section {
        Section::Columns => match &v.columns {
            Some(Ok(def)) => columns(ui, def),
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
}

fn columns(ui: &mut egui::Ui, def: &TableDef) {
    if !def.comment.is_empty() { ui.label(&def.comment); }
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let mut tb = TableBuilder::new(ui).striped(true).resizable(true);
        for w in [34., 190., 150., 60., 170.] { tb = tb.column(Column::initial(w).clip(true)); }
        tb = tb.column(Column::remainder().at_least(200.).clip(true));
        tb.header(20., |mut h| {
            for name in ["PK", "Column", "Type", "Null?", "Default", "Comment"].map(tr) {
                h.col(|ui| { ui.strong(name); });
            }
        })
        .body(|body| body.rows(18., def.columns.len(), |mut row| {
            let c = &def.columns[row.index()];
            row.col(|ui| { if c.pk { ui.label("PK"); } });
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
        ui.add(egui::TextEdit::multiline(&mut read_only).code_editor().layouter(&mut layouter).desired_width(f32::INFINITY));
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
    }
}
