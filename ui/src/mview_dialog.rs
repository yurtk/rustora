//! The Edit materialized view dialog, opened from a materialized view's tab: how and when it is refreshed, query
//! rewrite, its comment, and on its DDL tab the statements OK runs (`common::table::mview_alter_sql`). Its query and
//! name cannot be changed this way (that takes dropping and creating it again).

use crate::app::{default_button, dialog_button, dialog_closed};
use crate::i18n::tr;
use common::table::{mview_alter_sql, MviewDef};
use eframe::egui;

pub struct MviewEdit {
    pub owner: String,
    /// The materialized view as loaded, and as edited.
    pub orig: MviewDef,
    pub def: MviewDef,
    /// Its last refresh and staleness, shown as they are.
    last_refresh: String,
    staleness: String,
    tab: Tab,
    /// The statements are running.
    pub busy: bool,
    /// Why the last attempt failed.
    pub error: Option<String>,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab { Refresh, Comment, Ddl }

pub enum Answer { Apply(Vec<String>), Cancel }

impl MviewEdit {
    /// From the materialized view's Details (labels in English).
    pub fn new(owner: String, name: &str, details: &[(String, String)]) -> Self {
        let get = |l: &str| details.iter().find(|(k, _)| k == l).map(|(_, v)| v.clone()).unwrap_or_default();
        let orig = MviewDef::from_details(name, details);
        Self { owner, def: orig.clone(), orig, last_refresh: get("Last refresh"), staleness: get("Staleness"), tab: Tab::Refresh,
            busy: false, error: None }
    }
}

/// Draws the dialog; returns what was answered.
pub fn show(ctx: &egui::Context, e: &mut MviewEdit) -> Option<Answer> {
    let mut answer = None;
    let stmts = mview_alter_sql(&e.orig, &e.def);
    let m = egui::Modal::new(egui::Id::unique("edit_mview")).show(ctx, |ui| {
        ui.set_width(520.);
        ui.heading(tr("Edit materialized view"));
        ui.add_enabled_ui(!e.busy, |ui| {
            egui::Grid::new("mview_head").num_columns(2).spacing([16., 6.]).show(ui, |ui| {
                ui.label(tr("Owner"));
                ui.add(egui::TextEdit::singleline(&mut e.owner.as_str()).desired_width(340.));
                ui.end_row();
                ui.label(tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut e.def.name.as_str()).desired_width(340.))
                    .on_hover_text(tr("A materialized view cannot be renamed"));
                ui.end_row();
            });
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut e.tab, Tab::Refresh, tr("Refresh options"));
                ui.selectable_value(&mut e.tab, Tab::Comment, tr("Comment"));
                ui.selectable_value(&mut e.tab, Tab::Ddl, "DDL");
            });
            ui.separator();
            match e.tab {
                Tab::Refresh => refresh(ui, e),
                Tab::Comment => { ui.add(egui::TextEdit::multiline(&mut e.def.comment).desired_rows(4).desired_width(f32::INFINITY)); }
                Tab::Ddl => {
                    let mut text = if stmts.is_empty() { tr("No changes").to_string() } else { stmts.join(";\n") + ";" };
                    ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_rows(5).desired_width(f32::INFINITY));
                }
            }
        });
        if let Some(err) = &e.error { ui.colored_label(ui.visuals().error_fg_color, err); }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            let ready = !e.busy && !stmts.is_empty();
            if ui.add_enabled_ui(ready, |ui| dialog_button(ui, tr("OK"))).inner.on_hover_text(tr("Run the statements on the DDL tab")).clicked() {
                answer = Some(Answer::Apply(stmts.clone()));
            }
            // the safe choice is the default: Enter cancels
            if default_button(ui, tr("Cancel")).clicked() { answer = Some(Answer::Cancel); }
            if e.busy { ui.spinner(); }
        });
    });
    if m.should_close() && answer.is_none() && !e.busy { answer = Some(Answer::Cancel); } // Esc or a click outside
    if matches!(answer, Some(Answer::Cancel)) { dialog_closed(ctx); }
    answer
}

fn refresh(ui: &mut egui::Ui, e: &mut MviewEdit) {
    let d = &mut e.def;
    let never = d.method == "NEVER";
    egui::Grid::new("mview_refresh").num_columns(2).spacing([16., 6.]).show(ui, |ui| {
        ui.label(tr("Refresh method"));
        let label = |m: &str| tr(match m { "COMPLETE" => "Complete", "FAST" => "Fast", "FORCE" => "Force", "NEVER" => "Never", _ => "(unknown)" });
        egui::ComboBox::from_id_salt("mview_method").width(340.).selected_text(label(&d.method)).show_ui(ui, |ui| {
            for m in ["COMPLETE", "FAST", "FORCE", "NEVER"] { ui.selectable_value(&mut d.method, m.to_string(), label(m)); }
        });
        ui.end_row();
        ui.add_enabled_ui(!never, |ui| ui.label(tr("Refresh mode")));
        ui.add_enabled_ui(!never, |ui| {
            let label = |m: &str| tr(match m { "DEMAND" => "On demand", "COMMIT" => "On commit", _ => "(unknown)" });
            egui::ComboBox::from_id_salt("mview_mode").width(340.).selected_text(label(&d.mode)).show_ui(ui, |ui| {
                for m in ["DEMAND", "COMMIT"] { ui.selectable_value(&mut d.mode, m.to_string(), label(m)); }
            });
        });
        ui.end_row();
        ui.add_enabled_ui(!never, |ui| ui.label(tr("First refresh")))
            .response.on_hover_text(tr("When it is refreshed first: a date expression; empty: leave it as it is"));
        ui.add_enabled(!never, egui::TextEdit::singleline(&mut d.start).hint_text("SYSDATE + 1/24").desired_width(340.));
        ui.end_row();
        ui.add_enabled_ui(!never, |ui| ui.label(tr("Next refresh")))
            .response.on_hover_text(tr("When it is refreshed after each refresh: a date expression; empty: leave it as it is"));
        ui.add_enabled(!never, egui::TextEdit::singleline(&mut d.next).hint_text("TRUNC(SYSDATE) + 1 + 4/24").desired_width(340.));
        ui.end_row();
        ui.label(tr("Query rewrite"));
        ui.checkbox(&mut d.rewrite, tr("Enabled"));
        ui.end_row();
    });
    ui.add_space(6.);
    ui.label(egui::RichText::new(tr("Refresh state")).strong());
    egui::Grid::new("mview_state").num_columns(2).spacing([16., 4.]).show(ui, |ui| {
        let dash = |v: &str| if v.is_empty() { "—".to_string() } else { v.to_string() };
        ui.label(tr("Last refresh"));
        ui.label(dash(&e.last_refresh));
        ui.end_row();
        ui.label(tr("Staleness"));
        ui.label(dash(&e.staleness));
        ui.end_row();
    });
}
