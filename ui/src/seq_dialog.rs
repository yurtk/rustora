//! The Edit sequence dialog, opened from a sequence's tab: its name and settings (start, increment, minimum and maximum,
//! cache, cycle, order), and on its DDL tab the statements OK runs (`common::table::seq_alter_sql`).

use crate::app::{default_button, dialog_button, dialog_closed};
use crate::i18n::tr;
use common::table::{seq_alter_sql, SeqDef};
use eframe::egui;

pub struct SeqEdit {
    pub owner: String,
    /// The sequence as loaded, and as edited.
    pub orig: SeqDef,
    pub def: SeqDef,
    ddl_tab: bool,
    /// The statements are running.
    pub busy: bool,
    /// Why the last attempt failed.
    pub error: Option<String>,
}

pub enum Answer { Apply(Vec<String>), Cancel }

impl SeqEdit {
    pub fn new(owner: String, orig: SeqDef) -> Self {
        Self { owner, def: orig.clone(), orig, ddl_tab: false, busy: false, error: None }
    }
}

/// Draws the dialog; returns what was answered.
pub fn show(ctx: &egui::Context, e: &mut SeqEdit) -> Option<Answer> {
    let mut answer = None;
    let stmts = seq_alter_sql(&e.orig, &e.def);
    let m = egui::Modal::new(egui::Id::unique("edit_sequence")).show(ctx, |ui| {
        ui.set_width(440.);
        ui.heading(tr("Edit sequence"));
        ui.add_enabled_ui(!e.busy, |ui| {
            egui::Grid::new("seq_head").num_columns(2).spacing([16., 6.]).show(ui, |ui| {
                ui.label(tr("Owner"));
                ui.add(egui::TextEdit::singleline(&mut e.owner.as_str()).desired_width(280.));
                ui.end_row();
                ui.label(tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut e.def.name).desired_width(280.));
                ui.end_row();
            });
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut e.ddl_tab, false, tr("Properties"));
                ui.selectable_value(&mut e.ddl_tab, true, "DDL");
            });
            ui.separator();
            if e.ddl_tab {
                let mut text = match &stmts {
                    Ok(s) if s.is_empty() => tr("No changes").to_string(),
                    Ok(s) => s.join(";\n") + ";",
                    Err(err) => err.clone(),
                };
                ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_rows(5).desired_width(f32::INFINITY));
            } else {
                properties(ui, &mut e.def);
            }
        });
        if let Err(err) = &stmts { ui.colored_label(ui.visuals().error_fg_color, tr_check(err)); }
        if let Some(err) = &e.error { ui.colored_label(ui.visuals().error_fg_color, err); }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            let ready = !e.busy && stmts.as_ref().is_ok_and(|s| !s.is_empty());
            if ui.add_enabled_ui(ready, |ui| dialog_button(ui, tr("OK"))).inner.on_hover_text(tr("Run the statements on the DDL tab")).clicked() {
                if let Ok(s) = &stmts { answer = Some(Answer::Apply(s.clone())); }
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

/// A message of `seq_alter_sql`, translated.
fn tr_check(err: &str) -> String { tr(err).to_string() }

fn properties(ui: &mut egui::Ui, d: &mut SeqDef) {
    let field = |ui: &mut egui::Ui, v: &mut String, hint: &str| { ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(280.)); };
    egui::Grid::new("seq_props").num_columns(2).spacing([16., 6.]).show(ui, |ui| {
        ui.label(tr("Start with")).on_hover_text(tr("Restart the sequence at this value (ALTER SEQUENCE … RESTART, Oracle 18c on); empty: leave it where it is"));
        field(ui, &mut d.start, "");
        ui.end_row();
        ui.label(tr("Increment"));
        field(ui, &mut d.increment, "1");
        ui.end_row();
        ui.label(tr("Min value"));
        field(ui, &mut d.min, "NOMINVALUE");
        ui.end_row();
        ui.label(tr("Max value"));
        field(ui, &mut d.max, "NOMAXVALUE");
        ui.end_row();
        ui.label(tr("Cache"));
        let mut cached = !(d.cache.trim().is_empty() || d.cache.trim() == "0");
        egui::ComboBox::from_id_salt("seq_cache").width(280.).selected_text(tr(if cached { "Cache" } else { "No cache" })).show_ui(ui, |ui| {
            if ui.selectable_value(&mut cached, false, tr("No cache")).clicked() { d.cache = "0".into(); }
            if ui.selectable_value(&mut cached, true, tr("Cache")).clicked() && (d.cache.trim().is_empty() || d.cache.trim() == "0") {
                d.cache = "20".into();
            }
        });
        ui.end_row();
        ui.add_enabled(cached, egui::Label::new(tr("Cache size")));
        ui.add_enabled_ui(cached, |ui| field(ui, &mut d.cache, ""));
        ui.end_row();
        ui.label(tr("Cycle"));
        egui::ComboBox::from_id_salt("seq_cycle").width(280.).selected_text(tr(if d.cycle { "Cycle" } else { "No cycle" })).show_ui(ui, |ui| {
            ui.selectable_value(&mut d.cycle, false, tr("No cycle"));
            ui.selectable_value(&mut d.cycle, true, tr("Cycle"));
        });
        ui.end_row();
        ui.label(tr("Order"));
        egui::ComboBox::from_id_salt("seq_order").width(280.).selected_text(tr(if d.order { "Order" } else { "No order" })).show_ui(ui, |ui| {
            ui.selectable_value(&mut d.order, false, tr("No order"));
            ui.selectable_value(&mut d.order, true, tr("Order"));
        });
        ui.end_row();
    });
}
