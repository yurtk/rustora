//! What is shown below the editor besides rows: a script's log, a line per statement, and what the statements printed
//! with DBMS_OUTPUT.
use crate::{i18n::tr, trf};
use eframe::egui::{self, vec2, Label, RichText, TextWrapMode};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind {
    /// A statement of a script that ran, or did not.
    Done,
    Failed,
    /// A line printed with DBMS_OUTPUT.
    Output,
    /// A remark of RustOra's own.
    Note,
}

/// What a statement printed with DBMS_OUTPUT; `cut`: it printed more; `error`: why it could not be read.
#[derive(Default)]
pub(crate) struct Printed { pub lines: Vec<String>, pub cut: bool, pub error: Option<String> }

#[derive(Default)]
pub(crate) struct RunLog {
    /// One line of text each: they are drawn at equal heights.
    lines: Vec<(Kind, String)>,
    /// A script's log: its output is indented under the statements.
    script: bool,
    /// The longest line, in characters.
    longest: usize,
}

impl RunLog {
    pub fn is_empty(&self) -> bool { self.lines.is_empty() }
    pub fn clear(&mut self) { *self = Self::default(); }

    fn push(&mut self, kind: Kind, text: &str) {
        for l in text.split('\n') {
            let l = l.trim_end_matches('\r');
            self.longest = self.longest.max(l.chars().count());
            self.lines.push((kind, l.to_string()));
        }
    }

    /// A statement of a script: its line of the log.
    pub fn statement(&mut self, failed: bool, text: &str) {
        self.script = true;
        self.push(if failed { Kind::Failed } else { Kind::Done }, text);
    }

    /// What a statement printed, under its line.
    pub fn output(&mut self, p: &Printed) {
        for l in &p.lines { self.push(Kind::Output, l); }
        if let Some(e) = &p.error { self.push(Kind::Note, &trf!("DBMS_OUTPUT could not be read: {}", e)); }
        if p.cut { self.push(Kind::Note, tr("It printed more: the rest is not shown.")); }
    }

    /// The printed lines, as text.
    pub fn printed(&self) -> String {
        self.lines.iter().filter(|l| l.0 == Kind::Output).map(|l| l.1.as_str()).collect::<Vec<_>>().join("\n")
    }

    fn has_output(&self) -> bool { self.lines.iter().any(|l| l.0 == Kind::Output) }

    /// A script's log is followed to its end, where it goes on; one statement's output is read from its start.
    pub fn follow(&self) -> bool { self.script }

    /// Draws the lines, inside a scroll area: only those in view (a loop can print many thousands).
    pub fn show(&self, ui: &mut egui::Ui) {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let (text_h, char_w) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
        let row = text_h + ui.spacing().item_spacing.y;
        let (top, view) = (ui.cursor().top(), ui.clip_rect());
        let at = |y: f32| (((y - top) / row).floor().max(0.) as usize).min(self.lines.len());
        let (from, to) = (at(view.top()), (at(view.bottom()) + 1).min(self.lines.len()));
        // (as wide as the longest line, or the sideways scrolling would change with the lines in view)
        ui.set_min_width((self.longest + 4) as f32 * char_w);
        ui.add_space(from as f32 * row);
        for (k, (kind, line)) in self.lines.iter().enumerate().take(to).skip(from) {
            let text = if self.script && matches!(kind, Kind::Output | Kind::Note) { format!("    {line}") } else { line.clone() };
            let text = RichText::new(text).monospace();
            let text = match kind {
                Kind::Failed => text.color(ui.visuals().error_fg_color),
                Kind::Note => text.weak(),
                // (what was printed stands out from a script's own lines)
                Kind::Output => text.color(ui.visuals().strong_text_color()),
                Kind::Done => text,
            };
            let r = ui.push_id(k, |ui| {
                ui.set_height(text_h);
                ui.add(Label::new(text).selectable(true).wrap_mode(TextWrapMode::Extend))
            }).inner;
            r.context_menu(|ui| {
                if ui.add_enabled(self.has_output(), egui::Button::new(tr("Copy output"))).clicked() { ui.copy_text(self.printed()); ui.close(); }
            });
        }
        ui.allocate_space(vec2(0., (self.lines.len() - to) as f32 * row));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_output() {
        let mut l = RunLog::default();
        assert!(l.is_empty());
        let p = |lines: &[&str], cut, error: Option<&str>| Printed { lines: lines.iter().map(|l| l.to_string()).collect(), cut, error: error.map(Into::into) };
        l.output(&p(&["one", ""], false, None));
        assert!(!l.follow());
        l.clear();
        // an error of several lines, as ORA-06512 gives, is several lines of the log; only output is copied
        l.output(&p(&["before"], false, None));
        l.statement(true, "2. line 3: ORA-01403\nORA-06512: at line 2");
        l.output(&p(&["more", "longest line of them all, by far it is"], true, Some("ORA-1")));
        assert_eq!(l.lines.iter().filter(|x| x.0 == Kind::Note).count(), 2);
        assert!(l.follow());
        assert_eq!(l.lines.iter().filter(|x| x.0 == Kind::Failed).count(), 2);
        assert_eq!(l.printed(), "before\nmore\nlongest line of them all, by far it is");
        assert!(l.longest >= 38);
    }
}
