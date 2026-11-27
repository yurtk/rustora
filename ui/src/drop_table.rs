//! The Drop dialog for a table or view, opened from the object browser's menu: the owner and name, Cascade
//! Constraints and (for a table) Purge, and the statement it runs on its SQL tab.

use crate::app::{default_button, dialog_button, dialog_closed};
use crate::i18n::{tr, trf};
use common::table::{drop_table_sql, drop_view_sql};
use eframe::egui;

pub struct DropTable {
    pub owner: String,
    /// As in the dictionary.
    pub name: String,
    /// A view: DROP VIEW, which has no PURGE (a view does not go to the recycle bin).
    pub view: bool,
    cascade: bool,
    purge: bool,
    sql_tab: bool,
    /// The statement is running.
    pub busy: bool,
    /// Why the last attempt failed.
    pub error: Option<String>,
}

pub enum Answer { Drop(String), Cancel }

impl DropTable {
    pub fn new(owner: String, name: String, view: bool) -> Self {
        Self { owner, name, view, cascade: false, purge: false, sql_tab: false, busy: false, error: None }
    }

    pub fn sql(&self) -> String {
        if self.view { drop_view_sql(&self.name, self.cascade) } else { drop_table_sql(&self.name, self.cascade, self.purge) }
    }
}

/// Draws the dialog; `tx_open` warns that the statement commits the open transaction.
pub fn show(ctx: &egui::Context, d: &mut DropTable, tx_open: bool) -> Option<Answer> {
    let mut answer = None;
    let m = egui::Modal::new(egui::Id::unique("drop_table")).show(ctx, |ui| {
        ui.set_width(420.);
        ui.heading(tr("Drop"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut d.sql_tab, false, tr("Prompts"));
            ui.selectable_value(&mut d.sql_tab, true, "SQL");
        });
        ui.separator();
        ui.add_enabled_ui(!d.busy, |ui| {
            if d.sql_tab {
                let mut sql = d.sql() + ";";
                ui.add(egui::TextEdit::multiline(&mut sql).code_editor().desired_rows(4).desired_width(f32::INFINITY).interactive(true));
            } else {
                egui::Grid::new("drop_table_prompts").num_columns(2).spacing([16., 6.]).show(ui, |ui| {
                    ui.label(tr("Owner"));
                    ui.add(egui::TextEdit::singleline(&mut d.owner.as_str()).desired_width(260.));
                    ui.end_row();
                    ui.label(tr("Name"));
                    ui.add(egui::TextEdit::singleline(&mut d.name.as_str()).desired_width(260.));
                    ui.end_row();
                    ui.label(tr("Cascade constraints"));
                    // (a view can have declared, unenforced primary and unique keys, which foreign keys may refer to)
                    let tip = tr(if d.view { "Also drop the foreign keys that refer to this view's primary or unique key" }
                        else { "Also drop the foreign keys of other tables that refer to this one" });
                    ui.checkbox(&mut d.cascade, "").on_hover_text(tip);
                    ui.end_row();
                    if !d.view {
                        ui.label(tr("Purge"));
                        ui.checkbox(&mut d.purge, "").on_hover_text(tr("Drop at once, not into the recycle bin (FLASHBACK TABLE cannot bring it back)"));
                        ui.end_row();
                    }
                });
            }
            ui.add_space(6.);
            if d.view {
                ui.label(trf!("Are you sure you want to drop the view {}?", d.name));
                ui.label(tr("The view's data stays in its tables, but the view itself cannot be restored."));
            } else {
                ui.label(trf!("Are you sure you want to drop the table {}?", d.name));
                ui.label(tr(if d.purge { "Its data is lost: this cannot be undone." }
                    else { "It goes to the recycle bin, from where FLASHBACK TABLE can restore it." }));
            }
            if tx_open {
                ui.colored_label(ui.visuals().warn_fg_color, tr(if d.view { "DROP VIEW commits the open transaction." }
                    else { "DROP TABLE commits the open transaction." }));
            }
        });
        if let Some(e) = &d.error { ui.colored_label(ui.visuals().error_fg_color, e); }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if ui.add_enabled_ui(!d.busy, |ui| dialog_button(ui, tr("Apply"))).inner.clicked() { answer = Some(Answer::Drop(d.sql())); }
            // the safe choice is the default: Enter cancels
            if default_button(ui, tr("Cancel")).clicked() { answer = Some(Answer::Cancel); }
            if d.busy { ui.spinner(); }
        });
    });
    if m.should_close() && answer.is_none() && !d.busy { answer = Some(Answer::Cancel); } // Esc or a click outside
    if matches!(answer, Some(Answer::Cancel)) { dialog_closed(ctx); }
    answer
}
