//! "Apply to database…" of a diff tab: the diff's changes are made in the object's source as the database has it now,
//! and the result opens in an editor tab, where it is checked and compiled (F5). Nothing is written to the database
//! here. A change is made only where the lines around it are the same: what others changed meanwhile is kept, or the
//! diff is refused.

use crate::app::{default_button, dialog_button, dialog_closed};
use crate::diff_view::{DiffView, Hunk, Op};
use crate::i18n::{tr, trf};
use common::table::dict_name;
use common::ObjReq;
use eframe::egui::{self, RichText};

/// The object types whose source can be replaced, with the extensions of their files.
const KINDS: &[(&str, &[&str])] = &[
    ("PROCEDURE", &["prc"]), ("FUNCTION", &["fnc"]), ("PACKAGE", &["pks", "spc"]), ("PACKAGE BODY", &["pkb", "bdy"]),
    ("TRIGGER", &["trg"]), ("TYPE", &["tps"]), ("TYPE BODY", &["tpb"]), ("VIEW", &["vw"]),
];

/// A source with the changes made.
#[derive(Debug)]
pub struct Patched {
    /// The database's source, and the new one.
    pub before: String,
    pub text: String,
    /// The first changed line of `text`, from 0.
    pub line: usize,
    /// Hunks applied, and how many of those were found at another line; hunks the source has already.
    pub applied: usize,
    pub moved: usize,
    pub skipped: usize,
}

/// What a `CREATE … kind [BODY] name` line creates (the name as in the dictionary), and the rest of the line.
fn created(line: &str) -> Option<(&'static str, String, String)> {
    fn word(s: &str) -> (&str, &str) { let s = s.trim_start(); s.split_at(s.find(|c: char| !c.is_alphanumeric()).unwrap_or(s.len())) }
    let (w, mut rest) = word(line);
    if !w.eq_ignore_ascii_case("CREATE") { return None; }
    let kind = loop {
        let (w, r) = word(rest);
        rest = r;
        let w = w.to_uppercase();
        if matches!(w.as_str(), "OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE" | "FORCE" | "NO") { continue; }
        break w;
    };
    let body = format!("{kind} BODY");
    let (w, r) = word(rest);
    let kind = if w.eq_ignore_ascii_case("BODY") { rest = r; body } else { kind };
    let kind = KINDS.iter().find(|(k, _)| *k == kind)?.0;
    // [owner .] name
    let mut name = String::new();
    for _ in 0..2 {
        rest = rest.trim_start();
        let end = match rest.strip_prefix('"') {
            Some(r) => r.find('"')? + 2,
            None => rest.find(|c: char| !c.is_alphanumeric() && !"_$#".contains(c)).unwrap_or(rest.len()),
        };
        if end == 0 { return None; }
        name = dict_name(&rest[..end]);
        rest = &rest[end..];
        match rest.trim_start().strip_prefix('.') { Some(r) => rest = r, None => break }
    }
    Some((kind, name, rest.split_whitespace().collect::<Vec<_>>().join(" ")))
}

/// The lines are the same: but for spaces at the end (and `\r`), and in a CREATE line for the owner, the quotes and the
/// words DBMS_METADATA writes there (OR REPLACE, EDITIONABLE).
fn same(a: &str, b: &str) -> bool {
    a.trim_end() == b.trim_end() || created(a).is_some_and(|x| created(b) == Some(x))
}

/// The end of a script file, which the database's source does not have: `/`, `ALTER TRIGGER … ENABLE;`.
fn script_end(line: &str) -> bool {
    let l = line.trim().to_uppercase();
    l == "/" || (l.starts_with("ALTER TRIGGER ") && [" ENABLE", " DISABLE"].iter().any(|e| l.trim_end_matches(';').trim_end().ends_with(e)))
}

enum Place { At(usize), Nowhere, Several }

/// Where the lines are in the source, not before line `from`: at `expected`, or else at the only place there is.
fn find(src: &[&str], lines: &[&str], expected: Option<usize>, from: usize) -> Place {
    // (nothing to recognize the place by)
    if lines.iter().all(|l| l.trim().is_empty()) || src.len() < lines.len() { return Place::Nowhere; }
    let at = |p: usize| p >= from && p + lines.len() <= src.len() && lines.iter().zip(&src[p..]).all(|(a, b)| same(b, a));
    if let Some(p) = expected.filter(|&p| at(p)) { return Place::At(p); }
    let mut all = (from..=src.len() - lines.len()).filter(|&p| at(p));
    match (all.next(), all.next()) { (Some(p), None) => Place::At(p), (None, _) => Place::Nowhere, _ => Place::Several }
}

/// Makes the changes in `source`; or says which of them does not fit, and why.
pub fn apply(source: &str, hunks: &[Hunk]) -> Result<Patched, String> {
    let src: Vec<&str> = source.split('\n').collect();
    let cr = src.iter().filter(|l| l.ends_with('\r')).count() * 2 > src.len();
    let (mut out, mut done): (Vec<String>, usize) = (vec![], 0); // the new lines; the lines of `src` used so far
    let (mut line, mut applied, mut moved, mut skipped) = (None, 0, 0, 0);
    let mut shift = 0; // how far the last hunk was from its line
    for h in hunks {
        let mut ops = &h.ops[..];
        if let Some(k) = ops.iter().position(|o| matches!(o, Op::Keep(l) if script_end(l))) {
            // only when nothing changes after it
            if ops[k..].iter().all(|o| matches!(o, Op::Keep(_))) { ops = &ops[..k]; }
            while matches!(ops.last(), Some(Op::Keep(l)) if l.trim().is_empty()) && ops.len() < h.ops.len() { ops = &ops[..ops.len() - 1]; }
        }
        let old: Vec<&str> = ops.iter().filter_map(|o| match o { Op::Keep(l) | Op::Remove(l) => Some(l.as_str()), Op::Add(_) => None }).collect();
        let new: Vec<&str> = ops.iter().filter_map(|o| match o { Op::Keep(l) | Op::Add(l) => Some(l.as_str()), Op::Remove(_) => None }).collect();
        let expected = (h.start[0] as isize - 1 + shift).try_into().ok();
        let place = find(&src, &old, expected, done);
        let after = find(&src, &new, h.start[1].checked_sub(1), done);
        // the source has this change already; lines added at the end (or start) of a hunk leave the old ones as they were
        if let Place::At(q) = after {
            let inside = matches!(place, Place::At(p) if q <= p && p + old.len() <= q + new.len() && new.len() > old.len());
            if inside || !matches!(place, Place::At(_)) {
                out.extend(src[done..q + new.len()].iter().map(|l| l.to_string()));
                done = q + new.len();
                shift = q as isize + 1 + new.len() as isize - old.len() as isize - h.start[0] as isize;
                skipped += 1;
                continue;
            }
        }
        let p = match place {
            Place::At(p) => p,
            Place::Several => return Err(trf!("The part {} fits in several places: make this change by hand.", h.header)),
            Place::Nowhere if old.iter().all(|l| l.trim().is_empty()) =>
                return Err(trf!("The part {} has no lines around it to find its place by: make this change by hand.", h.header)),
            Place::Nowhere => return Err(conflict(&src, &old, &h.header, done)),
        };
        if Some(p) != h.start[0].checked_sub(1) { moved += 1; }
        shift = p as isize + 1 - h.start[0] as isize;
        out.extend(src[done..p].iter().map(|l| l.to_string()));
        done = p;
        for o in ops {
            match o {
                Op::Keep(_) => { out.push(src[done].to_string()); done += 1; } // as the database has it
                Op::Remove(_) => { line.get_or_insert(out.len()); done += 1; }
                Op::Add(l) => { line.get_or_insert(out.len()); out.push(if cr { format!("{l}\r") } else { l.clone() }); }
            }
        }
        applied += 1;
    }
    out.extend(src[done..].iter().map(|l| l.to_string()));
    Ok(Patched { before: source.to_string(), text: out.join("\n"), line: line.unwrap_or(0), applied, moved, skipped })
}

/// Why a hunk does not fit: the first line that differs where most of its lines are the same.
fn conflict(src: &[&str], old: &[&str], header: &str, from: usize) -> String {
    let alike = |p: usize| old.iter().zip(&src[p..]).filter(|(a, b)| !a.trim().is_empty() && same(b, a)).count();
    let best = (from..src.len()).map(|p| (alike(p), p)).max_by_key(|&(n, p)| (n, std::cmp::Reverse(p))).filter(|b| b.0 > 0);
    let head = trf!("The part {} does not fit: the database has another text there.", header);
    let Some((_, p)) = best else { return head };
    let k = old.iter().enumerate().position(|(k, l)| src.get(p + k).is_none_or(|s| !same(s, l))).unwrap_or(0);
    format!("{head}\n{}\n{}", trf!("The diff expects: {}", old[k].trim()),
        trf!("The database has, on line {}: {}", p + k + 1, src.get(p + k).map_or("", |s| s.trim())))
}

/// A changed file, and the object it is taken for: its type (empty when not known) and name; `whole`: the diff creates
/// or deletes the file.
pub struct Target { pub label: String, pub hunks: Vec<Hunk>, pub kind: &'static str, pub name: String, pub whole: bool }

/// The diff's files, and the objects they are taken for.
pub fn targets(d: &DiffView) -> Vec<Target> {
    d.files().into_iter().map(|f| {
        let whole = f.old == "/dev/null" || f.new == "/dev/null";
        let label = if f.new.is_empty() || f.new == "/dev/null" { f.old } else { f.new };
        let (kind, name) = target(&label, &f.hunks);
        Target { label, hunks: f.hunks, kind, name, whole }
    }).collect()
}

/// The type to ask for an object's source as: DBMS_METADATA gives a PACKAGE or TYPE with its body.
pub fn source_kind(kind: &str) -> &str {
    match kind { "PACKAGE" => "PACKAGE SPEC", "TYPE" => "TYPE SPEC", k => k }
}

/// The object a file holds: from a CREATE line in its changes, else from its name (`02_TR_EMP.trg`). The type is empty
/// when neither tells.
fn target(name: &str, hunks: &[Hunk]) -> (&'static str, String) {
    let lines = hunks.iter().flat_map(|h| &h.ops).filter_map(|o| match o { Op::Keep(l) | Op::Add(l) => Some(l), Op::Remove(_) => None });
    if let Some((kind, name, _)) = lines.filter_map(|l| created(l)).next() { return (kind, name); }
    let file = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let kind = KINDS.iter().find(|(_, e)| e.contains(&ext.to_lowercase().as_str())).map_or("", |k| k.0);
    let stem = stem.trim_end_matches(".orig").trim_end_matches(".new");
    // (a number in front gives the order of scripts; HR.PKG.pks)
    let stem = match stem.split_once(['_', '-']) { Some((n, r)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => r, _ => stem };
    (kind, stem.rsplit('.').next().unwrap_or_default().to_uppercase())
}

/// The dialog.
pub struct ApplyDiff {
    files: Vec<Target>,
    sel: usize,
    /// The schema the object is read from.
    schema: String,
    /// The source of this object is being read (its type and name).
    busy: bool,
    asked: String,
    result: Option<Result<Patched, String>>,
    /// Save the source as it is now to a file first.
    keep: bool,
    /// Why the result was not opened.
    pub error: Option<String>,
}

pub enum Answer { Read(ObjReq), Open, Cancel }

impl ApplyDiff {
    pub fn new(d: &DiffView, schema: String) -> Self {
        Self { files: targets(d), sel: 0, schema, busy: false, asked: String::new(), result: None, keep: true, error: None }
    }

    /// The object's type and name (as in the dictionary).
    pub fn object(&self) -> (&'static str, String) { let f = &self.files[self.sel]; (f.kind, dict_name(&f.name)) }

    pub fn keep(&self) -> bool { self.keep }

    pub fn waits_for(&self, object: &str) -> bool { self.busy && self.asked == object }

    /// The source was read.
    pub fn read(&mut self, r: Result<String, String>) {
        self.busy = false;
        self.result = Some(r.and_then(|s| apply(&s, &self.files[self.sel].hunks)));
    }

    pub fn patched(&self) -> Option<&Patched> { self.result.as_ref()?.as_ref().ok().filter(|p| p.applied > 0) }

    /// The source as it was, as a script that puts it back, and a name for its file.
    pub fn restore_script(&self) -> Option<(String, String)> {
        let (kind, name) = self.object();
        let (unit, state) = common::sql::trigger_state(&self.patched()?.before);
        let ext = KINDS.iter().find(|k| k.0 == kind)?.1[0];
        let state = state.map(|s| format!("{s};\n")).unwrap_or_default();
        Some((crate::files::suggested_name(&name).replace(".sql", &format!(".before.{ext}")), format!("{}\n/\n{state}", unit.trim_end())))
    }
}

/// Draws the dialog.
pub fn show(ctx: &egui::Context, d: &mut ApplyDiff) -> Option<Answer> {
    let mut answer = None;
    let m = egui::Modal::new(egui::Id::unique("apply_diff")).show(ctx, |ui| {
        ui.set_width(560.);
        ui.heading(tr("Apply to database"));
        ui.label(tr("The changes are made in the object's current source, and the result opens in an editor tab. The database changes only when you compile it there."));
        ui.add_space(6.);
        let before = (d.sel, d.object());
        ui.add_enabled_ui(!d.busy, |ui| egui::Grid::new("apply_diff_object").num_columns(2).spacing([16., 6.]).show(ui, |ui| {
            if d.files.len() > 1 {
                ui.label(tr("File"));
                egui::ComboBox::from_id_salt("apply_diff_file").width(380.).selected_text(&d.files[d.sel].label).show_ui(ui, |ui| {
                    for (k, f) in d.files.iter().enumerate() { ui.selectable_value(&mut d.sel, k, &f.label); }
                });
                ui.end_row();
            }
            let f = &mut d.files[d.sel];
            ui.label(tr("Object type"));
            egui::ComboBox::from_id_salt("apply_diff_kind").width(180.).selected_text(if f.kind.is_empty() { tr("(choose)") } else { f.kind }).show_ui(ui, |ui| {
                for (k, _) in KINDS { ui.selectable_value(&mut f.kind, k, *k); }
            });
            ui.end_row();
            ui.label(tr("Name"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(260.));
                ui.weak(trf!("in schema {}", d.schema));
            });
            ui.end_row();
        }));
        // another object: what was found out is not about it
        if before != (d.sel, d.object()) { (d.result, d.error) = (None, None); }
        ui.add_space(6.);
        let whole = d.files[d.sel].whole;
        let (err, warn) = (ui.visuals().error_fg_color, ui.visuals().warn_fg_color);
        match &d.result {
            _ if whole => { ui.colored_label(warn, tr("This diff creates or deletes the whole file: there is no source to change.")); }
            None => {}
            Some(Err(e)) => {
                egui::ScrollArea::vertical().max_height(160.).show(ui, |ui| ui.colored_label(err, crate::i18n::tr_msg(e)));
            }
            Some(Ok(p)) if p.applied == 0 => { ui.label(tr("The database has all these changes already.")); }
            Some(Ok(p)) => {
                ui.label(trf!("All the changes fit: {} part(s) of the diff.", p.applied));
                if p.moved > 0 { ui.label(trf!("{} of them at other lines: the source has changed since, elsewhere.", p.moved)); }
                if p.skipped > 0 { ui.colored_label(warn, trf!("{} more part(s) are in the database already, and were left as they are.", p.skipped)); }
                if common::sql::trigger_state(&p.before).1.is_some_and(|s| s.to_uppercase().ends_with("DISABLE")) {
                    ui.colored_label(warn, tr("The trigger is disabled, and stays so after compiling."));
                }
                ui.checkbox(&mut d.keep, tr("Save the current source to a file first"))
                    .on_hover_text(tr("Compiling commits at once and cannot be rolled back: running this file puts the old source back"));
            }
        }
        if let Some(e) = &d.error { ui.colored_label(err, e); }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if d.patched().is_some() {
                if ui.add_enabled_ui(!d.busy, |ui| default_button(ui, tr("Open in editor"))).inner.clicked() { answer = Some(Answer::Open); }
            } else {
                let f = &d.files[d.sel];
                let ready = !d.busy && !whole && !f.kind.is_empty() && !f.name.trim().is_empty();
                let b = ui.add_enabled_ui(ready, |ui| dialog_button(ui, tr("Check")));
                if b.inner.on_hover_text(tr("Read the object's source, and see whether the changes fit")).clicked() {
                    let (kind, name) = d.object();
                    (d.busy, d.result, d.error) = (true, None, None);
                    let kind = source_kind(kind);
                    d.asked = format!("{kind} {name}");
                    answer = Some(Answer::Read(ObjReq { kind: kind.into(), name }));
                }
            }
            if dialog_button(ui, tr("Cancel")).clicked() { answer = Some(Answer::Cancel); }
            if d.busy { ui.spinner(); }
            ui.add(egui::Label::new(RichText::new(&d.files[d.sel].label).weak()).truncate());
        });
    });
    if m.should_close() && answer.is_none() && !d.busy { answer = Some(Answer::Cancel); } // Esc or a click outside
    if matches!(answer, Some(Answer::Cancel)) { dialog_closed(ctx); }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "--- 02_TR_EMP.orig.trg\n+++ 02_TR_EMP.trg\n@@ -1,4 +1,4 @@\n CREATE OR REPLACE EDITIONABLE TRIGGER \"TR_EMP\"\n after update\n\
-of f_sal\n+of f_bonus,f_sal\n on emp\n@@ -6,3 +6,4 @@\n begin\n  if updating then\n+  log('bonus');\n   log('sal');\n";
    const SRC: &str = "CREATE OR REPLACE EDITIONABLE TRIGGER \"HR\".\"TR_EMP\"\nafter update\nof f_sal\non emp\nfor each row\nbegin\n if updating then\n  log('sal');\n end if;\nend;\n\nALTER TRIGGER \"HR\".\"TR_EMP\" ENABLE";

    fn hunks(diff: &str) -> Vec<Hunk> { DiffView::parse(diff).unwrap().files().remove(0).hunks }

    #[test]
    fn changes_are_made_and_known() {
        let p = apply(SRC, &hunks(DIFF)).unwrap();
        let want = SRC.replace("of f_sal", "of f_bonus,f_sal").replace("  log('sal')", "  log('bonus');\n  log('sal')");
        assert_eq!((p.text.as_str(), p.line, p.applied, p.moved, p.skipped), (want.as_str(), 2, 2, 0, 0)); // the owner stays
        // once more: nothing to do
        let again = apply(&want, &hunks(DIFF)).unwrap();
        assert_eq!((again.text.as_str(), again.applied, again.skipped), (want.as_str(), 0, 2));
        // one of them is there already
        let part = apply(&SRC.replace("of f_sal", "of f_bonus,f_sal"), &hunks(DIFF)).unwrap();
        assert_eq!((part.text.as_str(), part.applied, part.skipped), (want.as_str(), 1, 1));
    }

    #[test]
    fn other_changes_are_kept() {
        let src = SRC.replace("for each row", "for each row\n-- a colleague's\n-- comment");
        let p = apply(&src, &hunks(DIFF)).unwrap();
        assert_eq!((p.applied, p.moved), (2, 1));
        assert!(p.text.contains("-- a colleague's\n-- comment\nbegin\n if updating then\n  log('bonus');\n  log('sal');"));
        // a changed line around the change
        let e = apply(&SRC.replace("of f_sal", "of f_sal,f_dept"), &hunks(DIFF)).unwrap_err();
        assert!(e.contains("@@ -1,4 +1,4 @@") && e.contains("expects: of f_sal\n") && e.contains("line 3: of f_sal,f_dept"), "{e}");
    }

    #[test]
    fn ambiguous_places_are_refused() {
        let d = "--- a.prc\n+++ b.prc\n@@ -10,2 +10,3 @@\n x;\n+new;\n y;\n";
        assert!(apply("x;\ny;\nz;\nx;\ny;", &hunks(d)).unwrap_err().contains("several places"));
        assert_eq!(apply("z;\nx;\ny;", &hunks(d)).unwrap().text, "z;\nx;\nnew;\ny;");
        // no lines around the change
        assert!(apply("x;\ny;", &hunks("--- a\n+++ b\n@@ -1,0 +2 @@\n+new;\n")).unwrap_err().contains("no lines around"));
    }

    #[test]
    fn changes_at_the_ends() {
        // added at the end: the old lines are still there afterwards, but it is not added twice
        let add = "--- a\n+++ b\n@@ -1,2 +1,3 @@\n x;\n y;\n+z;\n";
        let p = apply("x;\ny;", &hunks(add)).unwrap();
        assert_eq!((p.text.as_str(), apply(&p.text, &hunks(add)).unwrap().applied), ("x;\ny;\nz;", 0));
        // added at the start
        let add = "--- a\n+++ b\n@@ -1,2 +1,3 @@\n+z;\n x;\n y;\n";
        let p = apply("x;\ny;", &hunks(add)).unwrap();
        assert_eq!((p.text.as_str(), apply(&p.text, &hunks(add)).unwrap().applied), ("z;\nx;\ny;", 0));
        // removed at the end: not taken for done because the new lines are there
        let del = "--- a\n+++ b\n@@ -1,3 +1,2 @@\n x;\n y;\n-z;\n";
        let p = apply("x;\ny;\nz;", &hunks(del)).unwrap();
        assert_eq!((p.text.as_str(), p.applied, apply(&p.text, &hunks(del)).unwrap().applied), ("x;\ny;", 1, 0));
        // a script's end is not in the database
        let end = "--- a\n+++ b\n@@ -1,5 +1,6 @@\n begin\n+  a;\n end;\n \n /\n ALTER TRIGGER \"T\" ENABLE;\n";
        assert_eq!(apply("begin\nend;", &hunks(end)).unwrap().text, "begin\n  a;\nend;");
        // the source's own line ends
        assert_eq!(apply("x;\r\ny;\r\nw;\r", &hunks("--- a\n+++ b\n@@ -1,2 +1,3 @@\n x;\n+z;\n y;\n")).unwrap().text, "x;\r\nz;\r\ny;\r\nw;\r");
    }

    #[test]
    fn objects_of_files() {
        assert_eq!(created("create or replace package body hr.pkg as"), Some(("PACKAGE BODY", "PKG".into(), "as".into())));
        assert_eq!(created("CREATE OR REPLACE FORCE EDITIONABLE VIEW \"HR\".\"Emp V\" (\"A\")"), Some(("VIEW", "Emp V".into(), "(\"A\")".into())));
        assert!(created("CREATE TABLE t (a number)").is_none() && created("created_by := 1").is_none() && created("CREATE").is_none());
        assert_eq!(target("02_TR_EMP.trg", &hunks(DIFF)), ("TRIGGER", "TR_EMP".into()));
        assert_eq!(target("src/03_SP_CALC.prc", &[]), ("PROCEDURE", "SP_CALC".into()));
        assert_eq!(target("HR.Pkg.PKB", &[]), ("PACKAGE BODY", "PKG".into()));
        assert_eq!(target("04_doc.txt", &[]), ("", "DOC".into()));
    }

    #[test]
    fn restore_and_drawing() {
        let mut d = ApplyDiff::new(&DiffView::parse(DIFF).unwrap(), "HR".into());
        assert_eq!(d.object(), ("TRIGGER", "TR_EMP".into()));
        let draw = |d: &mut ApplyDiff| egui::__run_test_ctx(|ctx| { show(ctx, d); });
        draw(&mut d);
        d.read(Err("ORA-31603".into()));
        draw(&mut d);
        assert!(d.patched().is_none());
        d.read(Ok(SRC.into()));
        draw(&mut d);
        let (name, script) = d.restore_script().unwrap();
        assert_eq!(name, "TR_EMP.before.trg");
        assert!(script.ends_with("end;\n/\nALTER TRIGGER \"HR\".\"TR_EMP\" ENABLE;\n"), "{script}");
    }
}
