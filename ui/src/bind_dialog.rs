//! The dialog that asks for the values of a statement's bind variables (`:name`) before it runs. Values are kept by
//! name, and saved with the app's settings, so the next run (also after a restart) offers them again.

use crate::app::{default_button, dialog_button, dialog_closed};
use crate::i18n::tr;
use common::Binds;
use eframe::egui;
use std::collections::HashMap;

/// The values entered so far, by `key`: the text, and whether it is NULL.
pub type Remembered = HashMap<String, (String, bool)>;

/// Oracle's identity of a bind name: unquoted names are case-insensitive.
fn key(name: &str) -> String { if name.starts_with('"') { name.to_string() } else { name.to_uppercase() } }

pub struct BindAsk {
    /// The tab whose statement waits for the values, and whether it runs as a script.
    pub tab: u64,
    pub script: bool,
    /// Name (as written), value, NULL.
    rows: Vec<(String, String, bool)>,
    /// The first field still has to take the focus.
    focus: bool,
}

impl BindAsk {
    pub fn new(tab: u64, names: Vec<String>, remembered: &Remembered, script: bool) -> Self {
        let rows = names.into_iter().map(|n| {
            let (v, null) = remembered.get(&key(&n)).cloned().unwrap_or_default();
            (n, v, null)
        }).collect();
        Self { tab, script, rows, focus: true }
    }

    /// Keeps the entered values for the next time.
    pub fn remember(&self, remembered: &mut Remembered) {
        for (n, v, null) in &self.rows { remembered.insert(key(n), (v.clone(), *null)); }
    }
}

/// The values to bind for `names`: the remembered ones, NULL for the others.
pub fn binds(names: Vec<String>, remembered: &Remembered) -> Binds {
    names.into_iter().map(|n| {
        let v = remembered.get(&key(&n)).filter(|(_, null)| !null).map(|(v, _)| v.clone());
        // (the name as Oracle knows it: without the quotes, which the bind call does not take)
        (n.trim_matches('"').to_string(), v)
    }).collect()
}

/// Draws the dialog; returns true to run with the values, false to cancel.
pub fn show(ctx: &egui::Context, a: &mut BindAsk) -> Option<bool> {
    let mut answer = None;
    let m = egui::Modal::new(egui::Id::unique("bind_values")).show(ctx, |ui| {
        ui.heading(tr("Enter bind values"));
        ui.label(tr("Values are passed as text; Oracle converts them to the type they are compared with."));
        ui.add_space(6.);
        egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.6).show(ui, |ui| {
            egui::Grid::new("bind_values_grid").num_columns(3).spacing([12., 6.]).show(ui, |ui| {
                ui.strong(tr("Name"));
                ui.strong(tr("Value"));
                ui.strong("NULL");
                ui.end_row();
                for (n, v, null) in a.rows.iter_mut() {
                    ui.label(format!(":{n}"));
                    let r = ui.add_enabled(!*null, egui::TextEdit::singleline(v).min_size(egui::vec2(240., 0.)));
                    if std::mem::take(&mut a.focus) { r.request_focus(); }
                    // Enter in a field runs
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { answer = Some(true); }
                    ui.checkbox(null, "").on_hover_text(tr("Bind NULL instead of a value"));
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if default_button(ui, tr("Run")).clicked() { answer = Some(true); }
            if dialog_button(ui, tr("Cancel")).clicked() { answer = Some(false); }
        });
    });
    if m.should_close() && answer.is_none() { answer = Some(false); } // Esc or a click outside
    if answer.is_some() { dialog_closed(ctx); }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_values() {
        let mut mem = Remembered::new();
        let mut a = BindAsk::new(1, vec!["p_id".into(), "\"Mixed\"".into()], &mem, false);
        a.rows[0].1 = "42".into();
        a.rows[1].2 = true;
        a.remember(&mut mem);
        // the same names, written in another case, get the same values
        assert_eq!(binds(vec!["P_ID".into(), "\"Mixed\"".into(), "other".into()], &mem),
            vec![("P_ID".into(), Some("42".into())), ("Mixed".into(), None), ("other".into(), None)]);
        assert_eq!(BindAsk::new(2, vec!["P_Id".into()], &mem, false).rows[0].1, "42");
    }
}
