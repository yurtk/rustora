//! Debug tab: a test script that calls the debugged unit, the source of the unit the program is in (current line
//! marked, breakpoints toggled in the gutter), stepping buttons and keys, watches, call stack and output.
//! The session itself runs in the backend (`db::debug`).

use crate::i18n::{tr, trf};
use common::debug::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Key, Modifiers, RichText, Sense};
use std::collections::{HashMap, HashSet};

#[derive(PartialEq, Clone, Copy)]
pub enum Phase {
    /// Loading the unit and the test script.
    Loading,
    /// Not running: the script can be edited and started.
    Ready,
    /// Waiting for the program (starting, stepping, running to a breakpoint).
    Running,
    /// Suspended at `state.line`.
    Paused,
}

pub struct DebugTab {
    /// The unit opened for debugging.
    pub unit: Option<Unit>,
    pub script: String,
    /// The script as generated, to tell whether it has been edited.
    generated: String,
    pub compile: bool,
    pub breakpoints: HashSet<Breakpoint>,
    pub watches: Vec<String>,
    new_watch: String,
    pub phase: Phase,
    state: DebugState,
    sources: HashMap<Unit, Vec<String>>,
    /// The source shown: a unit, or None for the test script.
    shown: Option<Unit>,
    output: String,
    error: String,
    scroll_to: Option<usize>,
    /// Counts starts, steps and Stops: an answer for an earlier one (one that came after Stop) is not this one's.
    pub run: u64,
    /// The run Stop gave up waiting for: its answer, when it comes, says where it stopped.
    stopped_run: Option<u64>,
}

pub enum Action { None, Start(DebugStart), Step(DebugStep), Break(DebugBreak), Values(Vec<String>), Stop }

impl DebugTab {
    pub fn new() -> Self {
        Self {
            unit: None, script: String::new(), generated: String::new(), compile: true, breakpoints: HashSet::new(), watches: vec![],
            new_watch: String::new(), phase: Phase::Loading, state: DebugState::default(), sources: HashMap::new(),
            shown: None, output: String::new(), error: String::new(), scroll_to: None, run: 0, stopped_run: None,
        }
    }

    pub fn loaded(&mut self, r: Result<DebugTemplate, String>) {
        self.phase = Phase::Ready;
        match r {
            Ok(t) => {
                self.sources.insert(t.unit.clone(), t.source);
                self.shown = Some(t.unit.clone());
                self.unit = Some(t.unit);
                self.generated = t.script.clone();
                self.script = t.script;
            }
            Err(e) => self.error = e,
        }
    }

    /// The program stopped, ended, or the request failed (the backend then ends the session). `run` is the run the
    /// answer is for.
    pub fn stopped(&mut self, run: u64, r: Result<DebugState, String>) {
        if run != self.run {
            // the answer to a run given up with Stop: only its message is shown, if nothing else ran since
            if self.stopped_run == Some(run) && self.phase == Phase::Ready {
                if let Err(e) = r { self.error = e; }
            }
            return;
        }
        match r {
            Ok(s) if s.finished => {
                self.phase = Phase::Ready;
                self.output = s.output.clone();
                self.error = s.warnings.join("\n");
                self.state = DebugState::default();
                self.shown = self.unit.clone();
            }
            Ok(s) => {
                self.phase = Phase::Paused;
                if let (Some(u), Some(src)) = (&s.unit, &s.source) { self.sources.insert(u.clone(), src.clone()); }
                self.shown = s.unit.clone();
                self.scroll_to = Some(s.line);
                self.error = s.warnings.join("\n");
                self.state = s;
            }
            Err(e) => {
                self.phase = Phase::Ready;
                self.error = e;
                self.state = DebugState::default();
            }
        }
    }

    /// A problem that does not end the session (e.g. a breakpoint that could not be set).
    pub fn warn(&mut self, e: String) { self.error = e; }

    pub fn values(&mut self, r: Result<Vec<(String, String)>, String>) {
        match r { Ok(v) => self.state.values = v, Err(e) => self.error = e }
    }

    /// Another tab started debugging: this tab's session is gone.
    pub fn detached(&mut self) {
        if matches!(self.phase, Phase::Paused | Phase::Running) {
            self.phase = Phase::Ready;
            self.state = DebugState::default();
            self.error = tr("Debugging was started in another tab; this session ended.").into();
        }
    }

    pub fn script_edited(&self) -> bool { self.script != self.generated }

    pub fn active(&self) -> bool { matches!(self.phase, Phase::Paused | Phase::Running) }

    fn step(&mut self, kind: StepKind) -> Action {
        self.run += 1;
        self.phase = Phase::Running;
        self.error.clear();
        Action::Step(DebugStep { kind, watches: self.watches.clone() })
    }
}

/// Draws the tab; returns what the app has to do.
pub fn show(ui: &mut egui::Ui, d: &mut DebugTab) -> Action {
    let mut action = Action::None;
    let (ready, paused) = (d.phase == Phase::Ready && d.unit.is_some(), d.phase == Phase::Paused);

    // F9 start / run, F7 step into, F8 step over, Shift+F8 step out
    let keys = ui.input_mut(|i| (
        i.consume_key(Modifiers::NONE, Key::F9),
        i.consume_key(Modifiers::NONE, Key::F7),
        i.consume_key(Modifiers::SHIFT, Key::F8),
        i.consume_key(Modifiers::NONE, Key::F8),
    ));
    let mut start = keys.0 && ready;
    let mut step = None;
    if paused {
        if keys.0 { step = Some(StepKind::Run); }
        if keys.1 { step = Some(StepKind::Into); }
        if keys.2 { step = Some(StepKind::Out); } else if keys.3 { step = Some(StepKind::Over); }
    }

    ui.horizontal(|ui| {
        start |= ui.add_enabled(ready, egui::Button::new(tr("▶ Start"))).on_hover_text(tr("Run the test script under the debugger (F9)")).clicked();
        let b = |ui: &mut egui::Ui, label: &str, tip: &str| ui.add_enabled(paused, egui::Button::new(tr(label))).on_hover_text(tr(tip)).clicked();
        if b(ui, "Step into", "F7") { step = Some(StepKind::Into); }
        if b(ui, "Step over", "F8") { step = Some(StepKind::Over); }
        if b(ui, "Step out", "Shift+F8") { step = Some(StepKind::Out); }
        if b(ui, "Run", "To the next breakpoint or the end (F9)") { step = Some(StepKind::Run); }
        // (while it runs, or waits for the program to reach the debugger, Stop gives up waiting)
        let running = d.phase == Phase::Running;
        if ui.add_enabled(paused || running, egui::Button::new(tr("Stop"))).on_hover_text(tr("Abort the program")).clicked() {
            if paused { step = Some(StepKind::Abort); } else {
                // the window shows the debugging ended at once, whether or not the backend's call comes back
                d.stopped_run = Some(d.run);
                d.run += 1;
                d.phase = Phase::Ready;
                d.state = DebugState::default();
                d.shown = d.unit.clone();
                d.error = tr("Debugging stopped").into();
                action = Action::Stop;
            }
        }
        ui.separator();
        ui.add_enabled(d.phase == Phase::Ready, egui::Checkbox::new(&mut d.compile, tr("Compile with debug information")))
            .on_hover_text(tr("ALTER ... COMPILE DEBUG before starting; without debug information the debugger cannot stop in the unit"));
        if matches!(d.phase, Phase::Running | Phase::Loading) { ui.spinner(); }
    });
    if start {
        d.run += 1;
        d.phase = Phase::Running;
        d.error.clear();
        d.output.clear();
        action = Action::Start(DebugStart {
            script: d.script.clone(),
            compile: d.compile.then(|| d.unit.clone()).flatten(),
            unit: d.unit.clone(),
            breakpoints: d.breakpoints.iter().cloned().collect(),
            watches: d.watches.clone(),
        });
    } else if let Some(k) = step {
        action = d.step(k);
    }

    let status = match d.phase {
        Phase::Loading => tr("Loading…").to_string(),
        Phase::Running => tr("Running…").to_string(),
        Phase::Ready => tr("Not running. Set breakpoints by clicking left of the line numbers, fill in the test script, then Start.").into(),
        Phase::Paused => {
            let at = d.state.unit.as_ref().map_or(tr("test script").to_string(), |u| format!("{} {}.{}", u.kind, u.owner, u.name));
            let why = if d.state.reason.is_empty() { String::new() } else { format!(" ({})", d.state.reason) };
            trf!("Paused in {}, line {}", at, d.state.line) + &why
        }
    };
    ui.label(status);
    if !d.error.is_empty() { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(&d.error)); }
    ui.separator();

    // right: watches, call stack, output
    egui::Panel::right("debug_side").resizable(true).default_size(320.).show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong(tr("Watches"));
            let mut remove = None;
            egui::Grid::new("watches").num_columns(3).striped(true).show(ui, |ui| {
                for (i, w) in d.watches.iter().enumerate() {
                    ui.monospace(w);
                    let v = d.state.values.iter().find(|(n, _)| n == w).map_or("", |(_, v)| v.as_str());
                    ui.add(egui::Label::new(RichText::new(v).monospace()).truncate()).on_hover_text(v);
                    if ui.small_button("✖").clicked() { remove = Some(i); }
                    ui.end_row();
                }
            });
            if let Some(i) = remove { d.watches.remove(i); }
            let r = ui.add(egui::TextEdit::singleline(&mut d.new_watch).hint_text(tr("variable or parameter, Enter to add")).desired_width(f32::INFINITY));
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !d.new_watch.trim().is_empty() {
                d.watches.push(std::mem::take(&mut d.new_watch).trim().to_string());
                if paused { action = Action::Values(d.watches.clone()); }
            }
            ui.add_space(8.);
            ui.strong(tr("Call stack"));
            if d.state.stack.is_empty() { ui.weak("—"); }
            for f in &d.state.stack { ui.monospace(f); }
            ui.add_space(8.);
            ui.strong(tr("Output"));
            if d.output.is_empty() { ui.weak(tr("DBMS_OUTPUT and the result appear when the program ends.")); }
            ui.add(egui::Label::new(RichText::new(&d.output).monospace()));
        });
    });

    // left: test script (editable when not running), then the source being debugged
    egui::CollapsingHeader::new(tr("Test script")).default_open(true).show(ui, |ui| {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let dark = ui.visuals().dark_mode;
        let mut layouter = |ui: &egui::Ui, t: &dyn egui::TextBuffer, _w: f32| {
            ui.fonts_mut(|f| f.layout_job(crate::app::highlight(t.as_str(), font.clone(), dark)))
        };
        egui::ScrollArea::both().id_salt("script").max_height(180.).show(ui, |ui| {
            let r = ui.add_enabled(d.phase == Phase::Ready, egui::TextEdit::multiline(&mut d.script).code_editor()
                .layouter(&mut layouter).desired_width(f32::INFINITY).desired_rows(6));
            crate::app::drag_scroll(ui, &r);
        });
    });
    ui.separator();
    let title = d.shown.as_ref().map_or(tr("Test script").to_string(), |u| format!("{} {}.{}", u.kind, u.owner, u.name));
    ui.strong(title);
    let lines: Vec<String> = match &d.shown {
        Some(u) => d.sources.get(u).cloned().unwrap_or_default(),
        None => d.script.lines().map(String::from).collect(),
    };
    let current = (paused && d.state.unit == d.shown).then_some(d.state.line);
    if let Some(toggle) = source_view(ui, &lines, d.shown.as_ref(), current, &d.breakpoints, d.scroll_to.take()) {
        let on = !d.breakpoints.contains(&toggle);
        if on { d.breakpoints.insert(toggle.clone()); } else { d.breakpoints.remove(&toggle); }
        // while a session runs, breakpoints are set in it right away; otherwise when it starts
        if paused { action = Action::Break(DebugBreak { bp: toggle, on }); }
    }
    action
}

/// Source lines with a breakpoint gutter (click to toggle; only for stored units) and the current line marked.
/// Returns a breakpoint to toggle.
fn source_view(ui: &mut egui::Ui, lines: &[String], unit: Option<&Unit>, current: Option<usize>,
               bps: &HashSet<Breakpoint>, scroll_to: Option<usize>) -> Option<Breakpoint> {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let dark = ui.visuals().dark_mode;
    let row_h = ui.fonts_mut(|f| f.row_height(&font)) + 2.;
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let num_w = (lines.len().max(1).to_string().len().max(3) as f32 + 1.) * char_w;
    let weak = ui.visuals().weak_text_color();
    let mark = if dark { Color32::from_rgb(90, 80, 20) } else { Color32::from_rgb(255, 240, 160) };
    let mut toggle = None;
    let mut area = egui::ScrollArea::both().id_salt("debug_source").auto_shrink([false, false]);
    if let Some(l) = scroll_to { area = area.vertical_scroll_offset(l.saturating_sub(6) as f32 * row_h); }
    ui.spacing_mut().item_spacing.y = 0.;
    area.show_rows(ui, row_h, lines.len(), |ui, range| {
        for i in range {
            let line = i + 1;
            let galley = ui.fonts_mut(|f| f.layout_job(crate::app::highlight(&lines[i], font.clone(), dark)));
            let width = (24. + num_w + galley.size().x + 8.).max(ui.available_width());
            let (rect, resp) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
            let p = ui.painter_at(rect);
            if current == Some(line) { p.rect_filled(rect, 0., mark); }
            let gutter = egui::Rect::from_min_size(rect.min, vec2(16., row_h));
            let bp = unit.map(|u| Breakpoint { unit: u.clone(), line });
            if bp.as_ref().is_some_and(|b| bps.contains(b)) {
                p.circle_filled(gutter.center(), row_h * 0.3, Color32::from_rgb(220, 50, 50));
            } else if unit.is_some() && resp.hovered() && ui.input(|i| i.pointer.hover_pos()).is_some_and(|h| gutter.contains(h)) {
                p.circle_stroke(gutter.center(), row_h * 0.3, (1., weak));
            }
            if current == Some(line) { p.text(gutter.center(), Align2::CENTER_CENTER, "▶", font.clone(), ui.visuals().strong_text_color()); }
            p.text(pos2(rect.min.x + 16. + num_w, rect.center().y), Align2::RIGHT_CENTER, line, font.clone(), weak);
            p.galley(pos2(rect.min.x + 24. + num_w, rect.center().y - galley.size().y / 2.), galley, ui.visuals().text_color());
            if resp.clicked() && ui.input(|i| i.pointer.interact_pos()).is_some_and(|h| h.x < rect.min.x + 16. + num_w) {
                toggle = bp;
            }
        }
    });
    toggle
}
