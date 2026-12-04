//! The Outline panel beside a SQL editor: the procedures and functions of the PL/SQL in it (packages, package and
//! type bodies, standalone units), to jump to; grouped by specification and body, with a filter.
use crate::i18n::{tr, trf};
use common::outline::Outline;
use eframe::egui::{self, RichText};

/// What was clicked: go to member `k`.
pub type Goto = Option<usize>;

/// The outline of `text`, read again only when the text changes.
#[derive(Default)]
pub struct OutlineCache {
    key: Option<(usize, u64)>,
    pub outline: Outline,
    /// The objects the text creates.
    pub units: Vec<common::compare::Unit>,
}

impl OutlineCache {
    pub fn update(&mut self, text: &str) -> &Outline {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        let key = (text.len(), h.finish());
        if self.key != Some(key) {
            self.outline = common::outline::outline(text);
            self.units = common::compare::units(text);
            self.key = Some(key);
        }
        &self.outline
    }
}

/// The panel's list. `current`: the member the cursor is in. `focus_filter`: put the cursor in the filter field.
pub fn show(ui: &mut egui::Ui, o: &Outline, current: Option<usize>, filter: &mut String, focus_filter: bool) -> Goto {
    let mut goto = None;
    ui.horizontal(|ui| {
        ui.strong(tr("Outline"));
        ui.weak(format!("{}", o.members.len()));
    });
    let r = ui.add(egui::TextEdit::singleline(filter).hint_text(tr("Filter (Ctrl+Shift+O)")).desired_width(f32::INFINITY));
    if focus_filter { r.request_focus(); }
    let f = filter.trim().to_lowercase();
    let shown: Vec<usize> = (0..o.members.len()).filter(|&k| f.is_empty() || o.members[k].name.to_lowercase().contains(&f)).collect();
    // Enter in the filter goes to the first match; the key is taken, so the editor (focused for the jump) does not get it
    if r.lost_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) { goto = shown.first().copied(); }
    ui.separator();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let mut section = usize::MAX;
        for k in shown {
            let m = &o.members[k];
            let s = m.section.unwrap_or(usize::MAX - 1);
            if s != section {
                section = s;
                if let Some(sec) = m.section.and_then(|i| o.sections.get(i)) {
                    ui.add_space(4.);
                    ui.label(RichText::new(format!("{} {}", sec.kind, sec.name)).small().strong());
                }
            }
            ui.horizontal(|ui| {
                ui.add_space(8. + 14. * m.depth as f32);
                // (≡: a cursor's rows)
                let icon = match m.kind { "FUNCTION" => "ƒ", "CURSOR" => "≡", _ => "▶" };
                let label = RichText::new(format!("{icon} {}", m.name)).monospace();
                let label = if m.body || m.section.and_then(|i| o.sections.get(i)).is_none_or(|s| !s.kind.ends_with("BODY")) { label } else { label.italics() };
                let r = ui.selectable_label(current == Some(k), label)
                    .on_hover_text(trf!("{} {}, line {}", tr(match m.kind { "FUNCTION" => "function", "CURSOR" => "cursor", _ => "procedure" }), m.name, m.line)
                        + if m.body { "" } else { tr(" (declaration)") });
                if r.clicked() { goto = Some(k); }
                if let Some(c) = o.counterpart(k) {
                    let other = if o.members[c].body { tr("Go to the body (Ctrl+Shift+B)") } else { tr("Go to the declaration (Ctrl+Shift+B)") };
                    if ui.small_button("⇄").on_hover_text(other).clicked() { goto = Some(c); }
                }
            });
        }
        if o.members.is_empty() { ui.weak(tr("No procedures, functions or cursors")); }
    });
    goto
}
