//! The Edit comments dialog, opened from a view's tab: the view's own comment and its columns', and on its DDL tab the
//! statements OK runs (`common::table::view_comments_sql`).

use crate::app::{default_button, dialog_button, dialog_closed};
use crate::i18n::tr;
use crate::table_editor::field;
use common::table::{view_comments_sql, TableDef};
use eframe::egui;
use egui_extras::{Column, TableBuilder};

pub struct CommentsEdit {
    pub owner: String,
    /// The view as loaded, and with the comments as edited.
    pub orig: TableDef,
    pub def: TableDef,
    ddl: bool,
    /// The statements are running.
    pub busy: bool,
    /// Why the last attempt failed.
    pub error: Option<String>,
}

pub enum Answer { Apply(Vec<String>), Cancel }

impl CommentsEdit {
    pub fn new(owner: String, view: TableDef) -> Self {
        Self { owner, def: view.clone(), orig: view, ddl: false, busy: false, error: None }
    }
}

/// Draws the dialog; returns what was answered.
pub fn show(ctx: &egui::Context, e: &mut CommentsEdit) -> Option<Answer> {
    let mut answer = None;
    let stmts = view_comments_sql(&e.orig, &e.def);
    let m = egui::Modal::new(egui::Id::unique("edit_comments")).show(ctx, |ui| {
        ui.set_width(680.);
        ui.heading(tr("Edit comments"));
        ui.add_enabled_ui(!e.busy, |ui| {
            egui::Grid::new("comments_head").num_columns(2).spacing([16., 6.]).show(ui, |ui| {
                ui.label(tr("Owner"));
                ui.add(egui::TextEdit::singleline(&mut e.owner.as_str()).desired_width(340.));
                ui.end_row();
                ui.label(tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut e.def.name.as_str()).desired_width(340.));
                ui.end_row();
            });
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut e.ddl, false, tr("Comments"));
                ui.selectable_value(&mut e.ddl, true, "DDL");
            });
            ui.separator();
            // as high as the columns need, if there is room; the same on both tabs, for the buttons to stay where they are
            let room = (ctx.content_rect().height() - 320.).clamp(120., 420.);
            let height = (100. + 28. * e.def.columns.len() as f32).clamp(180_f32.min(room), room);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), height), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_height(height);
                if e.ddl {
                    let mut text = if stmts.is_empty() { tr("No changes").to_string() } else { stmts.join(";\n") + ";" };
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_rows(5).desired_width(f32::INFINITY));
                    });
                } else {
                    comments(ui, &e.orig, &mut e.def);
                }
            });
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
    // Esc or a click outside, unless that would lose what has been typed
    if m.should_close() && answer.is_none() && !e.busy && stmts.is_empty() { answer = Some(Answer::Cancel); }
    if matches!(answer, Some(Answer::Cancel)) { dialog_closed(ctx); }
    answer
}

/// The view's comment, and the columns with theirs. Edited ones are in the "changed" color, as in the table editor.
fn comments(ui: &mut egui::Ui, orig: &TableDef, def: &mut TableDef) {
    let warn = ui.visuals().warn_fg_color;
    let changed = |same: bool| (!same).then_some(warn);
    ui.label(tr("View comment"));
    let color = changed(def.comment == orig.comment);
    let mut view = egui::TextEdit::multiline(&mut def.comment).desired_rows(2).desired_width(f32::INFINITY);
    if let Some(c) = color { view = view.text_color(c); }
    ui.add(view);
    ui.add_space(6.);
    // (every row is drawn, not only those in sight, so that Tab goes on to the next one)
    TableBuilder::new(ui).striped(true).resizable(true).max_scroll_height(f32::INFINITY).min_scrolled_height(0.).auto_shrink([false, false])
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(170.).at_least(60.).clip(true)).column(Column::initial(120.).at_least(40.).clip(true))
        .column(Column::remainder().at_least(150.).clip(true))
        .header(20., |mut h| {
            for name in ["Column", "Type", "Comment"].map(tr) { h.col(|ui| { ui.strong(name); }); }
        })
        .body(|mut body| for (i, c) in def.columns.iter_mut().enumerate() {
            let same = orig.columns.get(i).is_some_and(|o| o.comment == c.comment);
            body.row(24., |mut row| {
                row.col(|ui| { ui.label(&c.name); });
                row.col(|ui| { ui.label(&c.data_type); });
                row.col(|ui| { ui.add(field(&mut c.comment, f32::INFINITY, changed(same))); });
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::table::ColumnDef;

    #[test]
    fn draws_with_many_columns() {
        let columns = (0..200).map(|i| ColumnDef { name: format!("C{i}"), data_type: "NUMBER".into(), ..Default::default() }).collect();
        let mut e = CommentsEdit::new("HR".into(), TableDef { name: "V".into(), columns, ..Default::default() });
        egui::__run_test_ctx(|ctx| { show(ctx, &mut e); });
        e.def.columns[3].comment = "third".into();
        e.ddl = true;
        egui::__run_test_ctx(|ctx| { show(ctx, &mut e); });
        assert_eq!(view_comments_sql(&e.orig, &e.def), ["COMMENT ON COLUMN \"V\".\"C3\" IS 'third'"]);
    }
}
