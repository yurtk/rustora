//! A .diff / .patch file (unified format, as `diff -u` and `git diff` write it) in a tab of its own: the text before
//! the changes at the left, after them at the right, scrolled together. Only the lines the file has are shown: a diff
//! holds the changed places with a few lines around them. It is read-only; "Open as text" opens it in an editor.
//!
//! "Compare" of a SQL file uses the same view: the objects' sources in the database at the left, the file's at the right,
//! whole.
//!
//! When the diff's files are the sources of objects the database has (a procedure, package, view, …), the tab also shows
//! each such object whole: its source in the database at the left, with the diff's changes made in it at the right.

use crate::i18n::{tr, trf};
use eframe::egui::{self, pos2, text::{LayoutJob, LayoutSection}, vec2, Align, Align2, Color32, Layout, Rect, RichText, Sense, UiBuilder};
use std::ops::Range;

/// A line on one side.
#[derive(Debug, PartialEq, Clone)]
struct Side {
    /// Its number in the file.
    n: usize,
    text: String,
    changed: bool,
    /// The part that differs from the line across (bytes); empty when there is none, or the lines have little in common.
    mark: Range<usize>,
    /// "\ No newline at end of file"
    no_newline: bool,
}

#[derive(Debug, PartialEq)]
enum Row {
    /// The next file: its names before and after.
    File(String, String),
    /// The start of a hunk (`@@ -1,6 +1,7 @@ …`), or a note on a file without lines (a binary one).
    Hunk(String),
    Line(Option<Side>, Option<Side>),
}

impl Row {
    fn changed(&self) -> bool {
        matches!(self, Row::Line(l, r) if l.as_ref().is_some_and(|s| s.changed) || r.as_ref().is_some_and(|s| s.changed))
    }
}

pub struct DiffView {
    /// The file's text (none of a comparison).
    pub text: String,
    /// A comparison with the database: the editor tab it was made from.
    pub compared: Option<u64>,
    /// Shown as a part of another view (the BLOB viewer), which has the buttons for what can be done with it.
    pub embedded: bool,
    /// A field's value (left) and a file's content, rather than a text before and after a change.
    pub with_file: bool,
    /// The objects the diff changes, whole: in the database, and with the diff's changes (see `patched`).
    pub whole: Option<Box<DiffView>>,
    /// `whole` is shown, rather than the diff's own lines.
    pub show_whole: bool,
    /// Why an object the diff changes is not shown whole (or its changes are in the database already).
    pub whole_note: Option<String>,
    /// The objects have been looked for (once per diff).
    pub whole_asked: bool,
    /// This is a `whole` view: the database's sources at the left, with the diff's changes at the right.
    patched: bool,
    /// Go to the first change once it is shown.
    start: bool,
    rows: Vec<Row>,
    /// Runs of changed rows, for Previous / Next change, and the one gone to last.
    changes: Vec<Range<usize>>,
    current: Option<usize>,
    added: usize,
    removed: usize,
    /// The line counts of a hunk's header do not match its lines: lines may be missing.
    damaged: bool,
    /// Characters of the longest line, and digits of the largest line number.
    longest: usize,
    digits: usize,
    /// Both sides are scrolled to this place.
    offset: egui::Vec2,
    /// Where each side was in the last frame, and the height it shows.
    sides: [egui::Vec2; 2],
    height: f32,
}

pub enum Action {
    None, OpenAsText, Apply,
    /// Compare again, with the sources as they are now.
    Again,
    /// Show the editor compared, at this line (from 1).
    Editor(usize),
}

/// A line of a hunk, for applying it.
#[derive(Debug, PartialEq, Clone)]
pub enum Op { Keep(String), Remove(String), Add(String) }

/// A part of a file's changes, with the lines around them.
#[derive(Debug, Clone)]
pub struct Hunk {
    /// `@@ -45,6 +45,14 @@`
    pub header: String,
    /// Its first line (from 1) before and after the changes.
    pub start: [usize; 2],
    pub ops: Vec<Op>,
}

/// One file's changes, and its names before and after.
pub struct FileDiff { pub old: String, pub new: String, pub hunks: Vec<Hunk> }

/// The file is a diff, by its name.
pub fn is_diff_name(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".diff") || n.ends_with(".patch")
}

/// The part of `a` and of `b` between what they have in common at the start and at the end. Empty ones when less than a
/// third is common: such lines were replaced, not edited.
fn differing(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    let start: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(c, _)| c.len_utf8()).sum();
    let end: usize = a[start..].chars().rev().zip(b[start..].chars().rev()).take_while(|(x, y)| x == y).map(|(c, _)| c.len_utf8()).sum();
    // (the indentation says nothing about how alike they are)
    let indent = (a.len() - a.trim_start().len()).min(start);
    if (start + end - indent) * 3 < a.trim_start().len().max(b.trim_start().len()) { return (0..0, 0..0); }
    (start..a.len() - end, start..b.len() - end)
}

/// A hunk header's line ranges: (first line, lines) before and after; a count left out is 1.
fn hunk(line: &str) -> Option<[(usize, usize); 2]> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |s: &str| Some(match s.split_once(',') { Some((a, n)) => (a.parse().ok()?, n.parse().ok()?), None => (s.parse().ok()?, 1) });
    Some([range(old)?, range(new)?])
}

/// How much of two lines is the same, from 0 to 1; 0 for less than a half.
fn alike(a: &str, b: &str) -> f32 {
    if a == b { return 1.; }
    let (x, y) = differing(a, b);
    if x.is_empty() && y.is_empty() { return 0.; }
    let same = a[..x.start].trim_start().len() + a.len() - x.end;
    let share = same as f32 / a.trim_start().len().max(b.trim_start().len()) as f32;
    if share < 0.5 { 0. } else { share }
}

/// The edited lines of a change: the removed and added ones that are the most alike, in order.
fn edited(removed: &[Side], added: &[Side]) -> Vec<(usize, usize)> {
    let (m, n) = (removed.len(), added.len());
    if m * n > 40_000 { return vec![]; } // much was replaced: not worth the time
    let w = n + 1;
    let score: Vec<f32> = removed.iter().flat_map(|a| added.iter().map(|b| alike(&a.text, &b.text))).collect();
    let mut best = vec![0f32; (m + 1) * w]; // for the lines from these on
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            let s = score[i * n + j];
            let pair = if s > 0. { s + best[(i + 1) * w + j + 1] } else { 0. };
            best[i * w + j] = pair.max(best[(i + 1) * w + j]).max(best[i * w + j + 1]);
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < m && j < n {
        let (s, here) = (score[i * n + j], best[i * w + j]);
        if s > 0. && here == s + best[(i + 1) * w + j + 1] { out.push((i, j)); i += 1; j += 1; }
        else if here == best[(i + 1) * w + j] { i += 1 } else { j += 1 }
    }
    out
}

/// The rows of the removed and added lines of one change, next to each other: an edited line next to what it became.
fn flush(rows: &mut Vec<Row>, removed: &mut Vec<Side>, added: &mut Vec<Side>) {
    let mut pairs = edited(removed, added);
    pairs.push((removed.len(), added.len()));
    let (mut l, mut r) = (removed.drain(..), added.drain(..));
    let (mut i, mut j) = (0, 0);
    for (p, q) in pairs {
        // the lines before the edited one, and that one
        for k in 0..(p - i).max(q - j) {
            let mut a = if k < p - i { l.next() } else { None };
            let mut b = if k < q - j { r.next() } else { None };
            if let (Some(a), Some(b)) = (&mut a, &mut b) { (a.mark, b.mark) = differing(&a.text, &b.text); }
            rows.push(Row::Line(a, b));
        }
        if let (Some(mut a), Some(mut b)) = (l.next(), r.next()) {
            (a.mark, b.mark) = differing(&a.text, &b.text);
            rows.push(Row::Line(Some(a), Some(b)));
        }
        (i, j) = (p + 1, q + 1);
    }
}

impl DiffView {
    /// Reads a unified diff; None when the text has no changed lines in that format.
    pub fn parse(text: &str) -> Option<Self> {
        // a name ends at a tab: a date may follow
        let name = |s: &str| s.split('\t').next().unwrap_or_default().trim_end().to_string();
        let lines: Vec<&str> = text.lines().collect();
        let (mut rows, mut damaged, mut i) = (vec![], false, 0);
        while i < lines.len() {
            let line = lines[i];
            i += 1;
            if let (Some(old), Some(new)) = (line.strip_prefix("--- "), lines.get(i).and_then(|l| l.strip_prefix("+++ "))) {
                let (mut old, mut new) = (name(old), name(new));
                // git's a/ and b/ are not part of the names
                let (a, b) = (old.strip_prefix("a/").map(str::to_string), new.strip_prefix("b/").map(str::to_string));
                if (a.is_some() || old == "/dev/null") && (b.is_some() || new == "/dev/null") {
                    (old, new) = (a.unwrap_or(old), b.unwrap_or(new));
                }
                rows.push(Row::File(old, new));
                i += 1;
            } else if let Some([(mut old_n, mut old_left), (mut new_n, mut new_left)]) = hunk(line) {
                rows.push(Row::Hunk(line.to_string()));
                // the header's counts say where the hunk ends: a removed SQL comment, `--- text`, looks like a file's name
                let (mut removed, mut added): (Vec<Side>, Vec<Side>) = (vec![], vec![]);
                while old_left > 0 || new_left > 0 {
                    let Some(l) = lines.get(i) else { break };
                    // (some editors strip the space an empty unchanged line has)
                    let (kind, text) = l.chars().next().map_or((' ', ""), |c| (c, &l[c.len_utf8()..]));
                    let side = |n, changed| Side { n, text: text.to_string(), changed, mark: 0..0, no_newline: false };
                    match kind {
                        ' ' if old_left > 0 && new_left > 0 => {
                            flush(&mut rows, &mut removed, &mut added);
                            rows.push(Row::Line(Some(side(old_n, false)), Some(side(new_n, false))));
                            (old_n, new_n, old_left, new_left) = (old_n + 1, new_n + 1, old_left - 1, new_left - 1);
                        }
                        '-' if old_left > 0 => {
                            // removed lines after added ones are another change
                            if !added.is_empty() { flush(&mut rows, &mut removed, &mut added); }
                            removed.push(side(old_n, true));
                            (old_n, old_left) = (old_n + 1, old_left - 1);
                        }
                        '+' if new_left > 0 => {
                            added.push(side(new_n, true));
                            (new_n, new_left) = (new_n + 1, new_left - 1);
                        }
                        '\\' => if let Some(s) = added.last_mut().or(removed.last_mut()) { s.no_newline = true; },
                        _ => break,
                    }
                    i += 1;
                }
                damaged |= old_left > 0 || new_left > 0;
                // the last line's note comes after the counts are used up
                if lines.get(i).is_some_and(|l| l.starts_with('\\')) {
                    if let Some(s) = added.last_mut().or(removed.last_mut()) { s.no_newline = true; }
                    i += 1;
                }
                flush(&mut rows, &mut removed, &mut added);
                // more lines than the header says (`-- ` ends a mailed patch, `---` begins the next file)
                damaged |= lines.get(i).is_some_and(|l| l.starts_with(['+', ' ']) || (l.starts_with('-') && !l.starts_with("--")));
            } else if line.starts_with("Binary files ") {
                rows.push(Row::Hunk(line.to_string()));
            }
        }
        Some(Self::of(text.to_string(), rows, damaged)).filter(|v| !v.changes.is_empty())
    }

    /// The comparison of the editor tab `tab` with the database: each object's name on both sides, and its lines.
    pub fn compared(tab: u64, objects: Vec<(String, String, Vec<common::compare::Row>)>) -> Self {
        let side = |l: common::compare::Line, changed| Side { n: l.n, text: l.text, changed, mark: 0..0, no_newline: false };
        let mut rows = vec![];
        for (left, right, lines) in objects {
            rows.push(Row::File(left, right));
            let (mut removed, mut added) = (vec![], vec![]);
            for l in lines {
                if l.changed {
                    removed.extend(l.left.map(|l| side(l, true)));
                    added.extend(l.right.map(|l| side(l, true)));
                } else {
                    flush(&mut rows, &mut removed, &mut added);
                    rows.push(Row::Line(l.left.map(|l| side(l, false)), l.right.map(|l| side(l, false))));
                }
            }
            flush(&mut rows, &mut removed, &mut added);
        }
        Self { compared: Some(tab), ..Self::of(String::new(), rows, false) }
    }

    /// Objects whole: each one's name, and its lines in the database and with a diff's changes made; it begins at the first
    /// change.
    pub fn patched(objects: Vec<(String, Vec<common::compare::Row>)>) -> Self {
        let v = Self::compared(0, objects.into_iter().map(|(name, rows)| (name.clone(), name, rows)).collect());
        Self { patched: true, start: true, ..Self::of(String::new(), v.rows, false) }
    }

    /// A text before and after its changes, whole, beginning at the first one.
    pub fn texts(before: &str, after: &str) -> Self {
        let mut v = Self::compared(0, vec![(String::new(), String::new(), common::compare::texts(before, after))]);
        // (one text: without a name above it)
        v.rows.remove(0);
        Self { embedded: true, start: true, ..Self::of(String::new(), v.rows, false) }
    }

    /// Where it was scrolled to, for the same comparison made again.
    pub fn keep_place(&mut self, old: &DiffView) { self.offset = old.offset; }

    /// The editor's line at the change gone to, or at the first one.
    fn editor_line(&self) -> usize {
        let from = self.changes.get(self.current.unwrap_or(0)).map_or(0, |c| c.start);
        let line = |r: &Row| match r { Row::Line(_, Some(s)) => Some(s.n), _ => None };
        // (lines only the database has: the one after them, or before)
        self.rows[from..].iter().find_map(line).or_else(|| self.rows[..from].iter().rev().find_map(line)).unwrap_or(1)
    }

    fn of(text: String, rows: Vec<Row>, damaged: bool) -> Self {
        let mut changes: Vec<Range<usize>> = vec![];
        let (mut added, mut removed, mut longest, mut last) = (0, 0, 0, 0);
        for (k, row) in rows.iter().enumerate() {
            let Row::Line(l, r) = row else { continue };
            for s in [l, r].into_iter().flatten() {
                longest = longest.max(s.text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum());
                last = last.max(s.n);
            }
            removed += l.as_ref().is_some_and(|s| s.changed) as usize;
            added += r.as_ref().is_some_and(|s| s.changed) as usize;
            if row.changed() {
                match changes.last_mut().filter(|c| c.end == k) { Some(c) => c.end = k + 1, None => changes.push(k..k + 1) }
            }
        }
        Self { text, compared: None, embedded: false, with_file: false, whole: None, show_whole: false, whole_note: None, whole_asked: false, patched: false, start: false, rows, changes, current: None, added, removed, damaged, longest, digits: last.to_string().len().max(3),
            offset: egui::Vec2::ZERO, sides: [egui::Vec2::ZERO; 2], height: 0. }
    }
}

impl DiffView {
    /// Whether there are no differences.
    pub fn same(&self) -> bool { self.changes.is_empty() }

    pub fn damaged(&self) -> bool { self.damaged }

    /// The changes of each file.
    pub fn files(&self) -> Vec<FileDiff> {
        let mut files: Vec<FileDiff> = vec![];
        for row in &self.rows {
            match row {
                Row::File(old, new) => files.push(FileDiff { old: old.clone(), new: new.clone(), hunks: vec![] }),
                Row::Hunk(text) => if let Some([(a, _), (b, _)]) = hunk(text) {
                    if files.is_empty() { files.push(FileDiff { old: String::new(), new: String::new(), hunks: vec![] }); }
                    let end = text[2..].find("@@").map_or(text.len(), |p| p + 4);
                    files.last_mut().unwrap().hunks.push(Hunk { header: text[..end].to_string(), start: [a, b], ops: vec![] });
                },
                Row::Line(l, r) => {
                    let Some(h) = files.last_mut().and_then(|f| f.hunks.last_mut()) else { continue };
                    match (l, r) {
                        (Some(l), Some(_)) if !l.changed => h.ops.push(Op::Keep(l.text.clone())),
                        _ => {
                            h.ops.extend(l.iter().map(|s| Op::Remove(s.text.clone())));
                            h.ops.extend(r.iter().map(|s| Op::Add(s.text.clone())));
                        }
                    }
                }
            }
        }
        files.retain(|f| !f.hunks.is_empty());
        files
    }
}

/// Puts a background under a range (bytes) of the text.
fn mark(job: &mut LayoutJob, range: &Range<usize>, color: Color32) {
    if range.is_empty() { return; }
    let sections = std::mem::take(&mut job.sections);
    for s in sections {
        let (from, to) = (s.byte_range.start.0, s.byte_range.end.0);
        let (a, b) = (range.start.clamp(from, to), range.end.clamp(from, to));
        for (k, part) in [from..a, a..b, b..to].into_iter().enumerate() {
            if part.is_empty() { continue; }
            let mut format = s.format.clone();
            if k == 1 { format.background = color; }
            let leading_space = if part.start == from { s.leading_space } else { 0. };
            job.sections.push(LayoutSection { leading_space, wrap_indent: 0., byte_range: part.start.into()..part.end.into(), format });
        }
    }
}

/// Draws the tab; returns what the app has to do.
pub fn show(ui: &mut egui::Ui, v: &mut DiffView, path: Option<&str>, connected: bool) -> Action {
    let mut action = Action::None;
    let mut go = None;
    ui.horizontal(|ui| {
        if v.embedded {
        } else if v.compared.is_some() {
            if ui.add_enabled(connected, egui::Button::new(tr("Compare again"))).on_disabled_hover_text(tr("Not connected"))
                .on_hover_text(tr("Read the database's source again, and compare it with the editor's text as it is now")).clicked() {
                action = Action::Again;
            }
            if ui.button(tr("Show in editor")).on_hover_text(tr("Go to the text compared, at this change")).clicked() { action = Action::Editor(v.editor_line()); }
        } else {
            if ui.button(tr("Open as text")).on_hover_text(tr("Open the diff file itself in an editor tab")).clicked() { action = Action::OpenAsText; }
            let why = if v.damaged { tr("The diff looks incomplete: it cannot be applied") } else { tr("Not connected") };
            if ui.add_enabled(connected && !v.damaged, egui::Button::new(tr("Apply to database…"))).on_disabled_hover_text(why)
                .on_hover_text(tr("Make these changes in the object's current source, and open it in an editor tab to check and compile")).clicked() {
                action = Action::Apply;
            }
            if v.whole.is_some() {
                ui.separator();
                ui.selectable_value(&mut v.show_whole, true, tr("Whole object"))
                    .on_hover_text(tr("The object's source in the database, and with the diff's changes made in it, whole"));
                ui.selectable_value(&mut v.show_whole, false, tr("Diff")).on_hover_text(tr("Only the lines the diff file has"));
            }
            if let Some(n) = &v.whole_note { ui.colored_label(ui.visuals().warn_fg_color, "⚠").on_hover_text(n); }
        }
        if !v.embedded { ui.separator(); }
        let v = if v.show_whole && v.whole.is_some() { v.whole.as_deref_mut().unwrap() } else { &mut *v };
        if v.changes.is_empty() {
            ui.label(tr("No differences"));
            return;
        }
        let last = v.changes.len() - 1;
        if ui.add_enabled(v.current.is_some_and(|c| c > 0), egui::Button::new(tr("Previous change"))).clicked() { go = v.current.map(|c| c - 1); }
        if ui.add_enabled(v.current.is_none_or(|c| c < last), egui::Button::new(tr("Next change"))).clicked() { go = Some(v.current.map_or(0, |c| c + 1)); }
        match v.current {
            Some(c) => ui.label(trf!("{} of {}", c + 1, v.changes.len())),
            None => ui.label(trf!("{} change(s)", v.changes.len())),
        };
        ui.separator();
        let (red, green) = if ui.visuals().dark_mode { (Color32::from_rgb(240, 120, 120), Color32::from_rgb(110, 200, 110)) }
            else { (Color32::from_rgb(180, 30, 30), Color32::from_rgb(20, 120, 40)) };
        ui.colored_label(red, format!("-{}", v.removed));
        ui.colored_label(green, format!("+{}", v.added));
        if v.damaged {
            ui.colored_label(ui.visuals().warn_fg_color, tr("Incomplete?")).on_hover_text(
                tr("The line counts in the file do not match its lines: it was cut short or edited, and lines may be missing here"));
        }
        if let Some(p) = path { ui.add(egui::Label::new(RichText::new(p).weak()).truncate()); }
    });
    let v = if v.show_whole && v.whole.is_some() { v.whole.as_deref_mut().unwrap() } else { v };
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let (row_h, char_w) = ui.fonts_mut(|f| (f.row_height(&font).ceil(), f.glyph_width(&font, '0')));
    // (once the height is known)
    if v.height > 0. && std::mem::take(&mut v.start) && !v.changes.is_empty() { go = Some(0); }
    if v.start { ui.ctx().request_repaint(); }
    if let Some(c) = go {
        v.current = Some(c);
        // a few lines above it stay in view (not past the end: egui would spring back from there)
        let end = (v.rows.len() as f32 * row_h - v.height).max(0.);
        v.offset = vec2(0., (v.changes[c].start.saturating_sub(4) as f32 * row_h).min(end));
    }
    let gutter = (v.digits + 2) as f32 * char_w;
    let content = gutter + (v.longest + 3) as f32 * char_w;
    let dark = ui.visuals().dark_mode;
    let rgb = Color32::from_rgb;
    // (line, differing part) for each side
    let colors = if dark { [(rgb(70, 30, 32), rgb(130, 45, 48)), (rgb(26, 60, 34), rgb(36, 112, 54))] }
        else { [(rgb(255, 232, 232), rgb(255, 180, 180)), (rgb(226, 248, 228), rgb(160, 226, 168))] };
    let (weak, strong, faint) = (ui.visuals().weak_text_color(), ui.visuals().strong_text_color(), ui.visuals().faint_bg_color);
    let band = ui.visuals().widgets.noninteractive.bg_fill;
    let accent = ui.visuals().selection.bg_fill;
    let current = v.current.map(|c| v.changes[c].clone()).unwrap_or_default();
    ui.columns(2, |cols| for (side, ui) in cols.iter_mut().enumerate() {
        ui.strong(match (v.compared.is_some(), side) {
            _ if v.with_file => if side == 0 { tr("In the field") } else { tr("In the file") },
            _ if v.patched => if side == 0 { tr("In the database") } else { tr("With the diff's changes") },
            (false, 0) => tr("Before"),
            (false, _) => tr("After"),
            (true, 0) => tr("In the database"),
            (true, _) => tr("In the editor"),
        });
        ui.spacing_mut().item_spacing.y = 0.;
        ui.spacing_mut().scroll.floating = false; // the bar does not cover the last row
        let mut area = egui::ScrollArea::both().id_salt(("diff", side, v.patched)).auto_shrink([false, false]);
        // (set only when it is elsewhere: setting it every frame would interfere with egui's own scrolling)
        if v.sides[side] != v.offset { area = area.scroll_offset(v.offset); }
        let out = area.show_rows(ui, row_h, v.rows.len(), |ui, range| for k in range {
            let (rect, _) = ui.allocate_exact_size(vec2(content.max(ui.available_width()), row_h), Sense::hover());
            let p = ui.painter().clone();
            // names and hunk headers stay in view when scrolled sideways
            let left = ui.clip_rect().left().max(rect.left()) + 4.;
            match &v.rows[k] {
                Row::File(old, new) => {
                    p.rect_filled(rect, 0., band);
                    p.text(pos2(left, rect.center().y), Align2::LEFT_CENTER, if side == 0 { old } else { new }, font.clone(), strong);
                }
                Row::Hunk(text) => {
                    p.rect_filled(rect, 0., faint);
                    if side == 0 { p.text(pos2(left, rect.center().y), Align2::LEFT_CENTER, text, font.clone(), weak); }
                }
                Row::Line(l, r) => {
                    let Some(s) = (if side == 0 { l } else { r }) else {
                        p.rect_filled(rect, 0., faint); // nothing on this side
                        continue;
                    };
                    let (line, part) = colors[side];
                    if s.changed { p.rect_filled(rect, 0., line); }
                    if current.contains(&k) { p.rect_filled(Rect::from_min_size(rect.min, vec2(3., row_h)), 0., accent); }
                    p.text(pos2(rect.left() + gutter - char_w, rect.center().y), Align2::RIGHT_CENTER, s.n, font.clone(), weak);
                    let mut job = crate::app::highlight(&s.text, font.clone(), dark);
                    mark(&mut job, &s.mark, part);
                    let text = Rect::from_min_max(pos2(rect.left() + gutter, rect.top()), rect.max);
                    let mut ui = ui.new_child(UiBuilder::new().id_salt(("line", k)).max_rect(text).layout(Layout::left_to_right(Align::Center)));
                    ui.add(egui::Label::new(job).extend().selectable(true));
                    if s.no_newline { ui.add(egui::Label::new(RichText::new("\\ No newline at end of file").weak()).extend().selectable(false)); }
                }
            }
        });
        // the right side follows the left one at once, and the left one the right one on the next frame
        v.sides[side] = out.state.clamped_offset();
        v.height = out.inner_rect.height();
        if v.sides[side] != v.offset {
            v.offset = v.sides[side];
            if side == 1 { ui.ctx().request_repaint(); }
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRIGGER: &str = "--- 02_TR_EMP.orig.trg\n+++ 02_TR_EMP.trg\n@@ -1,4 +1,4 @@\n CREATE OR REPLACE TRIGGER TR_EMP\n after update\n\
-of f_sal,f_dept\n+of f_bonus,f_sal,f_dept\n on emp\n@@ -45,2 +45,5 @@\n  if updating then\n+if updating('f_bonus') then\n+   null;\n+end if;\n end if;\n";

    fn lines(v: &DiffView) -> Vec<(Option<(usize, &str)>, Option<(usize, &str)>)> {
        v.rows.iter().filter_map(|r| match r {
            Row::Line(l, r) => Some((l.as_ref().map(|s| (s.n, s.text.as_str())), r.as_ref().map(|s| (s.n, s.text.as_str())))),
            _ => None,
        }).collect()
    }

    #[test]
    fn sides_are_paired() {
        let v = DiffView::parse(TRIGGER).unwrap();
        assert_eq!(v.rows[0], Row::File("02_TR_EMP.orig.trg".into(), "02_TR_EMP.trg".into()));
        let l = lines(&v);
        assert_eq!(l[2], (Some((3, "of f_sal,f_dept")), Some((3, "of f_bonus,f_sal,f_dept"))));
        assert_eq!(l[3], (Some((4, "on emp")), Some((4, "on emp"))));
        assert_eq!(l[4], (Some((45, " if updating then")), Some((45, " if updating then"))));
        assert_eq!(l[5], (None, Some((46, "if updating('f_bonus') then"))));
        assert_eq!(l[8], (Some((46, "end if;")), Some((49, "end if;"))));
        assert_eq!((v.removed, v.added, v.changes.len(), v.damaged), (1, 4, 2, false));
    }

    #[test]
    fn objects_whole() {
        let db = "create procedure p is\nbegin\n  a;\n  b;\nend;";
        let v = DiffView::patched(vec![("PROCEDURE P".into(), common::compare::texts(db, &db.replace("  b;", "  b2;\n  c;")))]);
        assert!(v.patched && v.start && v.compared.is_none());
        assert_eq!(v.rows[0], Row::File("PROCEDURE P".into(), "PROCEDURE P".into()));
        // whole: the lines around the change too
        let l = lines(&v);
        assert_eq!(l.len(), 6);
        assert_eq!(l[0], (Some((1, "create procedure p is")), Some((1, "create procedure p is"))));
        assert_eq!(l[3], (Some((4, "  b;")), Some((4, "  b2;"))));
        assert_eq!(l[4], (None, Some((5, "  c;"))));
        assert_eq!((v.removed, v.added, v.changes.len()), (1, 2, 1));
    }

    #[test]
    fn differing_parts() {
        let (a, b) = ("of f_sal,f_dept", "of f_bonus,f_sal,f_dept");
        let (x, y) = differing(a, b);
        assert_eq!((&a[x], &b[y]), ("", "bonus,f_"));
        assert_eq!(differing("    return 1;", "    v_total := nvl(x, 0)"), (0..0, 0..0)); // only the indentation in common
        let (a, b) = ("ціна := 1;", "ціни := 1;");
        let (x, y) = differing(a, b);
        assert_eq!((&a[x], &b[y]), ("а", "и"));
        assert_eq!(differing("aa", "aaa"), (2..2, 2..3)); // the common parts do not overlap
    }

    #[test]
    fn removed_sql_comments_are_not_file_names() {
        let v = DiffView::parse("--- a.sql\n+++ b.sql\n@@ -1,3 +1,3 @@\n begin\n--- old comment\n+++ new\n end;\n").unwrap();
        assert_eq!(lines(&v)[1], (Some((2, "-- old comment")), Some((2, "++ new"))));
        assert_eq!(v.rows.iter().filter(|r| matches!(r, Row::File(..))).count(), 1);
        assert!(!v.damaged);
    }

    #[test]
    fn git_diffs() {
        let v = DiffView::parse("diff --git a/x.sql b/x.sql\nindex 1..2 100644\n--- a/x.sql\n+++ b/x.sql\n@@ -1 +1 @@ proc\n-a\n\\ No newline at end of file\n\
+b\n\\ No newline at end of file\ndiff --git a/n.sql b/n.sql\nnew file mode 100644\n--- /dev/null\n+++ b/n.sql\n@@ -0,0 +1,2 @@\n+one\n+two\n-- \n2.43.0\n").unwrap();
        let files: Vec<_> = v.rows.iter().filter(|r| matches!(r, Row::File(..))).collect();
        assert_eq!(files, [&Row::File("x.sql".into(), "x.sql".into()), &Row::File("/dev/null".into(), "n.sql".into())]);
        assert!(matches!(&v.rows[2], Row::Line(Some(l), Some(r)) if l.no_newline && r.no_newline));
        assert_eq!((v.removed, v.added, v.damaged), (1, 3, false));
    }

    #[test]
    fn damaged_and_other_files() {
        assert!(DiffView::parse("--- a\n+++ b\n@@ -1,3 +1,3 @@\n x\n-y\n").unwrap().damaged); // cut short
        assert!(DiffView::parse("--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n+z\n").unwrap().damaged); // a line too many
        // an empty unchanged line without its space
        assert!(!DiffView::parse("--- a\n+++ b\n@@ -1,3 +1,3 @@\n x\n\n-y\n+z\n").unwrap().damaged);
        for text in ["", "select 1 from dual", "3c3\n< a\n---\n> b\n", "@@ -x +1 @@\n+a\n"] { assert!(DiffView::parse(text).is_none(), "{text}"); }
        assert!(is_diff_name("A.DIFF") && is_diff_name("x.patch") && !is_diff_name("diff.sql"));
    }

    #[test]
    fn edited_lines_are_next_to_each_other() {
        let v = DiffView::parse("@@ -1,2 +1,4 @@\n-  update emp set pay = pay * 1.1;\n-old;\n+  if a then\n+  end if;\n+  update emp set pay = pay * 1.2;\n+new_one(x);\n").unwrap();
        let n: Vec<_> = lines(&v).into_iter().map(|(l, r)| (l.map(|l| l.0), r.map(|r| r.0))).collect();
        assert_eq!(n, [(None, Some(1)), (None, Some(2)), (Some(1), Some(3)), (Some(2), Some(4))]);
        assert_eq!((v.removed, v.added, v.changes.len()), (2, 4, 1));
    }

    #[test]
    fn compared_with_the_database() {
        let view = |db: &str, text: &str| DiffView::compared(7, vec![("PROCEDURE P".into(), "p.prc".into(), common::compare::compare(db, text, 5))]);
        let mut v = view("CREATE PROCEDURE \"P\" is\nbegin\n  a := 1;\n  b;\n  c;\nend;", "create procedure p is\nbegin\n  a := 2;\n  c;\nend;");
        let l = lines(&v);
        assert_eq!(l[2], (Some((3, "  a := 1;")), Some((7, "  a := 2;"))));
        assert_eq!(l[3], (Some((4, "  b;")), None));
        assert_eq!((v.removed, v.added, v.changes.len(), v.editor_line()), (2, 1, 1, 7));
        egui::__run_test_ui(|ui| { show(ui, &mut v, None, true); });
        // the same texts: nothing to go to, and shown all the same
        let mut v = view("CREATE PROCEDURE \"P\" is\nbegin null; end;", "create procedure p is\nbegin null; end;");
        assert_eq!((v.changes.len(), v.rows.len()), (0, 3));
        egui::__run_test_ui(|ui| { show(ui, &mut v, None, true); });
    }

    #[test]
    fn draws() {
        let mut v = DiffView::parse(TRIGGER).unwrap();
        for c in [None, Some(0), Some(1)] {
            v.current = c;
            egui::__run_test_ui(|ui| { show(ui, &mut v, Some("/tmp/x.diff"), c.is_some()); });
        }
    }
}
