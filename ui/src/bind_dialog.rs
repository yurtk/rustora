//! The dialog that asks for the values of a statement's bind variables (`:name`) before it runs, and the type each is
//! passed as: text, a number or a date (typed in the regional formats of Settings). Values are kept by name, and saved
//! with the app's settings, so the next run (also after a restart) offers them again.

use crate::app::{default_button, dialog_button, dialog_closed};
use crate::i18n::tr;
use common::regional::{ColKind, Regional};
use common::{BindKind, Binds};
use eframe::egui;
use std::collections::HashMap;

/// A bind variable's entered value: the text as typed, whether it is NULL, and its type.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq, Debug)]
pub struct Saved {
    pub value: String,
    pub null: bool,
    #[serde(default)]
    pub kind: BindKind,
}

/// The values entered so far, by `key`.
pub type Remembered = HashMap<String, Saved>;

/// Values saved by earlier versions (text and NULL only), as values of the text type.
pub fn upgrade(old: HashMap<String, (String, bool)>) -> Remembered {
    old.into_iter().map(|(k, (value, null))| (k, Saved { value, null, kind: BindKind::Text })).collect()
}

/// Oracle's identity of a bind name: unquoted names are case-insensitive.
fn key(name: &str) -> String { if name.starts_with('"') { name.to_string() } else { name.to_uppercase() } }

pub struct BindAsk {
    /// The tab whose statement waits for the values, and whether it runs as a script.
    pub tab: u64,
    pub script: bool,
    /// Name (as written), and its value.
    rows: Vec<(String, Saved)>,
    /// The first field still has to take the focus.
    focus: bool,
}

impl BindAsk {
    pub fn new(tab: u64, names: Vec<String>, remembered: &Remembered, script: bool) -> Self {
        let rows = names.into_iter().map(|n| {
            let v = remembered.get(&key(&n)).cloned().unwrap_or_default();
            (n, v)
        }).collect();
        Self { tab, script, rows, focus: true }
    }

    /// Keeps the entered values for the next time.
    pub fn remember(&self, remembered: &mut Remembered) {
        for (n, v) in &self.rows { remembered.insert(key(n), v.clone()); }
    }
}

/// The values to bind for `names`: the remembered ones, NULL for the others. Numbers and dates typed in the regional
/// formats are put in the database's form (the database's own form works too).
pub fn binds(names: Vec<String>, remembered: &Remembered, regional: &Regional) -> Binds {
    names.into_iter().map(|n| {
        let saved = remembered.get(&key(&n)).cloned().unwrap_or_default();
        // (an empty value is NULL, as Oracle takes an empty string; a number or date could not be read from it)
        let value = (!saved.null && !saved.value.trim().is_empty()).then(|| {
            let col = match saved.kind { BindKind::Number => ColKind::Number, BindKind::Date => ColKind::Date, _ => ColKind::Other };
            regional.parse(&saved.value, col).unwrap_or(saved.value)
        });
        // (the name as Oracle knows it: without the quotes, which the bind call does not take)
        (n.trim_matches('"').to_string(), value, saved.kind)
    }).collect()
}

/// Draws the dialog; returns true to run with the values, false to cancel. `regional` gives the formats numbers and
/// dates are typed in.
pub fn show(ctx: &egui::Context, a: &mut BindAsk, regional: &Regional) -> Option<bool> {
    let mut answer = None;
    // examples of the formats, as hints in empty fields
    // (a date's field also takes an expression: what is no date is put into the statement)
    let date_hint = format!("{} · TRUNC(SYSDATE)", regional.show("2026-11-30 14:05:00", ColKind::Date));
    let number_hint = regional.show("1234.5", ColKind::Number).into_owned();
    let m = egui::Modal::new(egui::Id::unique("bind_values")).show(ctx, |ui| {
        ui.heading(tr("Enter bind values"));
        ui.label(tr("Text is converted by Oracle where it is compared with a number or a date; choose Number or Date \
            for values used in calculations or functions (TRUNC(:d), :d + 1)."));
        ui.label(tr("An Expression is SQL put into the statement in place of the variable (SYSDATE - 7)."));
        ui.add_space(6.);
        egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.6).show(ui, |ui| {
            egui::Grid::new("bind_values_grid").num_columns(4).spacing([12., 6.]).show(ui, |ui| {
                ui.strong(tr("Name"));
                ui.strong(tr("Type"));
                ui.strong(tr("Value"));
                ui.strong("NULL");
                ui.end_row();
                for (i, (n, v)) in a.rows.iter_mut().enumerate() {
                    ui.label(format!(":{n}"));
                    let label = |k: BindKind| tr(match k {
                        BindKind::Text => "Text", BindKind::Number => "Number", BindKind::Date => "Date", BindKind::Expression => "Expression",
                    });
                    egui::ComboBox::from_id_salt(("bind_kind", i)).width(90.).selected_text(label(v.kind)).show_ui(ui, |ui| {
                        for k in [BindKind::Text, BindKind::Number, BindKind::Date, BindKind::Expression] {
                            let r = ui.selectable_value(&mut v.kind, k, label(k));
                            if k == BindKind::Expression {
                                r.on_hover_text(tr("SQL put into the statement in place of the variable, e.g. SYSDATE - 7 or TRUNC(SYSDATE, 'MM')"));
                            }
                        }
                    });
                    let hint = match v.kind {
                        BindKind::Date => date_hint.as_str(), BindKind::Number => number_hint.as_str(), BindKind::Expression => "SYSDATE - 7",
                        BindKind::Text => "",
                    };
                    let r = ui.add_enabled(!v.null, egui::TextEdit::singleline(&mut v.value).hint_text(hint).min_size(egui::vec2(240., 0.)));
                    if std::mem::take(&mut a.focus) { r.request_focus(); }
                    // Enter in a field runs
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { answer = Some(true); }
                    ui.checkbox(&mut v.null, "").on_hover_text(tr("Bind NULL instead of a value"));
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
        let mut a = BindAsk::new(1, vec!["p_id".into(), "\"Mixed\"".into(), "d".into()], &mem, false);
        a.rows[0].1.value = "42".into();
        a.rows[1].1.null = true;
        a.rows[2].1 = Saved { value: "30.11.2026".into(), null: false, kind: BindKind::Date };
        a.remember(&mut mem);
        let reg = Regional { date: "DD.MM.YYYY".into(), ..Default::default() };
        // the same names, written in another case, get the same values; the date in the database's form
        assert_eq!(binds(vec!["P_ID".into(), "\"Mixed\"".into(), "D".into(), "other".into()], &mem, &reg), vec![
            ("P_ID".into(), Some("42".into()), BindKind::Text), ("Mixed".into(), None, BindKind::Text),
            ("D".into(), Some("2026-11-30 00:00:00".into()), BindKind::Date), ("other".into(), None, BindKind::Text)]);
        assert_eq!(BindAsk::new(2, vec!["P_Id".into()], &mem, false).rows[0].1.value, "42");
        // values saved by an earlier version
        let old = upgrade(HashMap::from([("X".to_string(), ("7".to_string(), false))]));
        assert_eq!(old["X"], Saved { value: "7".into(), null: false, kind: BindKind::Text });
    }
}
