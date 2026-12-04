//! "Search in source" tab: finds text in the source of the current user's packages, procedures, functions,
//! triggers, types and views, lists the matching lines grouped by object, and opens an object at a line.

use crate::i18n::{tr, trf};
use common::{SearchReq, SearchResp, SourceHit};
use eframe::egui::{self, text::{LayoutJob, TextFormat}, Color32, CursorIcon, RichText, Sense};

pub struct SourceSearch {
    pub query: String,
    pub match_case: bool,
    pub busy: bool,
    result: Option<Result<SearchResp, String>>,
    /// The search that produced `result` (text, match case), for highlighting.
    searched: (String, bool),
    focus: bool,
}

pub enum Action { None, Search(SearchReq), Open(SourceHit) }

impl SourceSearch {
    pub fn new() -> Self {
        Self { query: String::new(), match_case: false, busy: false, result: None, searched: (String::new(), false), focus: true }
    }

    pub fn done(&mut self, r: Result<SearchResp, String>) {
        self.busy = false;
        self.result = Some(r);
    }

    /// Text and match-case setting of the last search (for jumping to it in the opened source).
    pub fn searched(&self) -> (String, bool) { self.searched.clone() }
}

/// A result line: line number, then the text with the matches marked.
fn line_job(ui: &egui::Ui, h: &SourceHit, q: &str, case: bool) -> LayoutJob {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let (plain, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    let mark = TextFormat { background: Color32::from_rgba_unmultiplied(255, 170, 0, 90), ..TextFormat::simple(font.clone(), plain) };
    let mut job = LayoutJob::default();
    job.append(&format!("{:>6}  ", h.line), 0., TextFormat::simple(font.clone(), weak));
    let text = h.text.trim_start();
    let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
    let mut at = 0;
    for (a, b) in crate::app::find_all(text, q, case, false) {
        job.append(&text[byte(at)..byte(a)], 0., TextFormat::simple(font.clone(), plain));
        job.append(&text[byte(a)..byte(b)], 0., mark.clone());
        at = b;
    }
    job.append(&text[byte(at)..], 0., TextFormat::simple(font, plain));
    job
}

/// Draws the tab; returns what the app has to do.
pub fn show(ui: &mut egui::Ui, s: &mut SourceSearch) -> Action {
    let mut action = Action::None;
    let mut go = false;
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut s.query).hint_text(tr("Text to find in views, packages, procedures…")).desired_width(360.));
        if std::mem::take(&mut s.focus) { r.request_focus(); }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { go = true; }
        ui.checkbox(&mut s.match_case, tr("Match case"));
        go |= ui.add_enabled(!s.busy && !s.query.trim().is_empty(), egui::Button::new(tr("Search"))).clicked();
        if s.busy { ui.spinner(); }
    });
    if go && !s.busy && !s.query.trim().is_empty() {
        s.busy = true;
        s.searched = (s.query.clone(), s.match_case);
        action = Action::Search(SearchReq { text: s.query.clone(), match_case: s.match_case });
    }
    match &s.result {
        None => { ui.weak(tr("Searches the source of your packages, package bodies, procedures, functions, triggers, types and views, line by line.")); }
        Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); }
        Some(Ok(r)) => {
            let mut objects: Vec<(&str, &str)> = r.hits.iter().map(|h| (h.kind.as_str(), h.name.as_str())).collect();
            objects.dedup();
            ui.label(trf!(
                "{} line(s) in {} object(s){} — click a line to open it",
                r.hits.len(), objects.len(), if r.truncated { tr(" (first 1000 lines only)") } else { "" }
            ));
            ui.separator();
            let (q, case) = &s.searched;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut last: Option<(&str, &str)> = None;
                for h in &r.hits {
                    if last != Some((h.kind.as_str(), h.name.as_str())) {
                        last = Some((h.kind.as_str(), h.name.as_str()));
                        ui.add_space(4.);
                        let t = ui.add(egui::Label::new(RichText::new(format!("{}  {}", h.kind, h.name)).strong()).sense(Sense::click()));
                        if t.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Open at the first match")).clicked() {
                            action = Action::Open(h.clone());
                        }
                    }
                    let l = ui.add(egui::Label::new(line_job(ui, h, q, *case)).truncate().sense(Sense::click()));
                    if l.on_hover_cursor(CursorIcon::PointingHand).clicked() { action = Action::Open(h.clone()); }
                }
            });
        }
    }
    action
}
