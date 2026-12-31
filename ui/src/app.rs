use crate::i18n::{tr, trf};
use common::*;
use common::blocks::Block;
use common::regional::{ColKind, Regional};
use eframe::egui::{
    self, pos2, text::{CCursor, LayoutJob, TextFormat}, text_edit::TextEditState, text_selection::CCursorRange, vec2,
    Align, Align2, Color32, FontId, Key, Layout, Modifiers, Order, RichText, Sense,
};
use egui_extras::{Column, TableBuilder};
use crate::backend::Backend;
use crate::{complete, files, secrets};
use crate::debugger::{self, DebugTab};
use crate::diff_view::{self, DiffView};
use crate::source_search::{self, SourceSearch};
use crate::table_editor::{self, TableEditor};
use crate::table_view::{self, TableView};
use crate::job_view::{self, JobView};
use crate::outline_panel;
use common::table::{dict_name, TableDef};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

/// Object kinds the browser offers "Debug…" for.
const DEBUGGABLE: &[&str] = &["PROCEDURE", "FUNCTION", "PACKAGE", "PACKAGE BODY", "TRIGGER", "TYPE"];

/// Object kinds of the browser. JOB, PROGRAM and SCHEDULE are Scheduler objects.
const KINDS: &[&str] = &["TABLE", "VIEW", "MATERIALIZED VIEW", "PROCEDURE", "FUNCTION", "PACKAGE", "PACKAGE BODY", "TRIGGER", "SEQUENCE", "SYNONYM",
    "DATABASE LINK", "INDEX", "TYPE", "JAVA SOURCE", "JAVA CLASS", "JAVA RESOURCE",
    "JOB", "PROGRAM", "SCHEDULE"];

/// The database's objects, which are no user's: the browser's other list (🗄), for occasional use.
const DB_KINDS: &[&str] = &["PUBLIC SYNONYM", "PUBLIC DATABASE LINK", "RECYCLE BIN", "TABLESPACE", "USER"];

enum Msg {
    Connected(Result<(), String>),
    /// The session's language and territory right after connecting (the database's default).
    NlsDefault(Result<RunOut, String>),
    /// ALTER SESSION SET NLS_LANGUAGE / NLS_TERRITORY ran: the values sent, the outcome.
    NlsApplied((String, String), Result<RunOut, String>),
    Objects(Result<Vec<ObjItem>, String>),
    /// An object (its type and name) was compiled again.
    Recompiled(String, String, Result<Recompiled, String>),
    Source(String, String, Result<SourceResp, String>),
    /// The current source of the object a diff is applied to, and the answer to saving it to a file.
    DiffSource(String, Result<SourceResp, String>),
    DiffSourceSaved(Result<Option<files::SavedFile>, String>),
    /// A source to compare a file with: the comparison it is for, and which of its objects.
    CompareSource(u64, usize, Result<SourceResp, String>),
    /// The source of an object a diff tab changes (the read's id, which of its objects).
    WholeSource(u64, usize, Result<SourceResp, String>),
    Run(u64, Result<RunOut, String>),
    /// Commit (true) or rollback ended; whether a transaction is still open; close the app afterwards.
    TxEnded(bool, Result<bool, String>, bool),
    /// The transaction was committed (true) or rolled back before logging out.
    TxEndedLogout(bool, Result<bool, String>),
    Columns(String, Result<Vec<String>, String>),
    /// Tab id, the edits that were sent, whether rows were added or deleted, and the outcome.
    Saved(u64, Vec<((usize, usize), Option<String>)>, bool, Result<String, String>),
    Fetched(u64, Result<FetchResp, String>),
    TableLoaded(u64, Result<TableDef, String>),
    Searched(u64, Result<SearchResp, String>),
    Declared(Result<Declaration, String>),
    /// A job's details query ran (tab, outcome); its SQL (DDL) was read.
    JobDetails(u64, Result<RunOut, String>),
    JobDdl(u64, Result<SourceResp, String>),
    /// A job was created or changed, or a command ran on it: tab, what was done, outcome.
    JobDone(u64, String, Result<RunOut, String>),
    TableViewColumns(u64, Result<TableDef, String>),
    TableViewDdl(u64, Result<SourceResp, String>),
    TableViewTriggers(u64, Result<Vec<common::table::TriggerInfo>, String>),
    TriggerSwitched(u64, Result<String, String>),
    TableViewDetails(u64, Result<Vec<(String, String)>, String>),
    /// A table or view (true) has been dropped, or not.
    TableDropped(String, bool, Result<String, String>),
    /// A sequence's changes have run: its tab, its name afterwards (as in the dictionary), and the result.
    SeqAltered(u64, String, Result<String, String>),
    /// A materialized view's changes have run: its tab, and the result.
    MviewAltered(u64, Result<String, String>),
    /// A database link has been tried: its name, and the result.
    LinkTested(String, Result<RunOut, String>),
    /// An object restored from the recycle bin or purged (its tab, whether purged, its original name).
    Recycled(u64, bool, String, Result<String, String>),
    /// A statement of a script has run: the tab, and its result.
    ScriptStep(u64, Result<RunOut, String>),
    /// A view's edited SQL was run: tab, the SQL, the outcome.
    ViewApplied(u64, String, Result<RunOut, String>),
    /// The comments in a view's SQL were set after it: tab, the SQL, the view's outcome, the comments'.
    ViewCommented(u64, String, Result<RunOut, String>, Result<String, String>),
    /// A view's comments were changed in the Edit comments dialog: its tab, and the result.
    CommentsSet(u64, Result<String, String>),
    /// The edited view was created under a temporary name to check it (tab, the SQL, the temporary view, outcome).
    ViewChecked(u64, String, String, Result<RunOut, String>),
    /// The temporary view was dropped: now the view itself is replaced (tab, the SQL).
    ViewCheckDropped(u64, String),
    FileOpened(Result<Option<files::OpenedFile>, String>),
    /// Tab id, the text that was written, outcome.
    FileSaved(u64, String, Result<Option<files::SavedFile>, String>),
    /// What a look at the tabs' files on disk found (tab id, finding; desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    DiskChecked(Vec<(u64, files::DiskCheck)>),
    /// A part of the BLOB the viewer shows (result tab, row, column).
    Lob(u64, usize, usize, Result<LobChunk, String>),
    /// The BLOB viewer's edited text has been written (result tab, row, column).
    LobWritten(u64, usize, usize, Result<LobWritten, String>),
    /// The BLOB viewer's Save to file is done.
    BlobSaved(Result<Option<files::SavedFile>, String>),
    /// A file opened in the BLOB viewer (a diff for its text, or the new content): its name and bytes, for the cell of
    /// the tab.
    BlobFile((u64, usize, usize), crate::blob_view::Ask, Result<Option<(String, Vec<u8>)>, String>),
    DebugTemplate(u64, Result<common::debug::DebugTemplate, String>),
    /// Tab id, the debug tab's run the answer is for, the answer.
    DebugStopped(u64, u64, Result<common::debug::DebugState, String>),
    DebugValues(u64, Result<Vec<(String, String)>, String>),
    DebugBreak(u64, Result<(), String>),
    /// Tab id, dictionary name of the table after the change, outcome.
    Applied(u64, String, Result<String, String>),
    Tablespaces(Result<RunOut, String>),
    /// The user's tables and views, for completion after FROM / JOIN / ...
    Names(Result<RunOut, String>),
}

/// Column names per normalized table name; None while the lookup is in flight.
type ColCache = HashMap<String, Option<Vec<String>>>;

/// What is remembered between runs. The password is deliberately never stored.
#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    user: String,
    connect_string: String,
    #[serde(default)]
    privilege: String,
    #[serde(default)]
    theme: egui::ThemePreference,
    #[serde(default = "default_page_size")]
    page_size: usize,
    #[serde(default = "default_autocommit")]
    autocommit: bool,
    /// Keep the password in the system credential store (see `secrets`); the password itself is never saved here.
    #[serde(default)]
    save_password: bool,
    /// The interface language ("en", "uk", …; see `i18n`).
    #[serde(default)]
    lang: String,
    /// The BLOB viewer's encoding for texts that are not UTF-8 ("Windows-1251"; empty: chosen from the text).
    #[serde(default)]
    blob_encoding: String,
}

fn default_autocommit() -> bool { true }

/// A tab as remembered for the next login (see `Session`).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
enum SavedTab {
    /// A SQL editor or an object's source: the text as typed, and what it opened with, so unsaved edits stay marked.
    Sql { title: String, sql: String, saved_sql: String, is_object: bool, file_name: Option<String>, file_path: Option<String>, crlf: bool },
    /// A table's or view's Columns / Data / SQL tab: its section and the Data filter.
    Object { name: String, view: bool, #[serde(default)] sequence: bool, #[serde(default)] synonym: bool, #[serde(default)] link: bool, #[serde(default)] java: Option<String>,
        #[serde(default)] mview: bool,
        /// One of the database's objects (its type, from DB_KINDS).
        #[serde(default)] database: Option<String>,
        section: table_view::Section, filter: String,
        #[serde(default)] order: Option<(usize, bool)> },
    /// The structure editor of an existing table, opened again with the table's current structure.
    TableEditor { name: String },
    /// "Search in source", as saved by earlier versions (without its text).
    Search,
    /// "Search in source": the text searched for, and Match case.
    SearchText { query: String, match_case: bool },
    /// A Scheduler job's tab.
    Job { name: String, section: job_view::Section },
    /// A diff file: its text, as the file may be gone by then.
    Diff { title: String, text: String, file_path: Option<String>, crlf: bool },
}

/// The tabs open when a login's session ended, opened again on its next login (user and connect string). Results,
/// unsaved grid changes, unapplied table structure changes, debug tabs and new-table editors are not kept.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
struct Session { tabs: Vec<SavedTab>, active: usize }

/// The login a session is remembered for.
fn session_key(l: &ConnectReq) -> String { format!("{}@{}", l.user.trim().to_uppercase(), l.connect_string.trim()) }

/// Rows a query returns at first, and per "Fetch next", unless changed in Settings.
pub(crate) const DEFAULT_PAGE_SIZE: usize = 500;
fn default_page_size() -> usize { DEFAULT_PAGE_SIZE }

/// Set (in egui's temporary data) when a result's Stop button is clicked; the app then interrupts the statement.
const STOP_REQUEST: &str = "stop_request";
/// Set by the editor when Ctrl+Enter asks to run the statement at the cursor.
const RUN_AT_CURSOR: &str = "run_at_cursor";

/// "Fetch all" stops at this many rows in the grid.
pub(crate) const FETCH_ALL_CAP: usize = 100_000;

/// Status line of a query result.
/// Where the frame's regional formats are kept for the grid's cells.
fn regional_id() -> egui::Id { egui::Id::unique("rustora_regional") }

/// The regional formats the grid shows values in.
fn regional(ctx: &egui::Context) -> std::sync::Arc<Regional> {
    ctx.data(|d| d.get_temp::<std::sync::Arc<Regional>>(regional_id())).unwrap_or_default()
}

fn rows_status(rows: usize, more: bool, edit: Option<&EditInfo>) -> String {
    let mut s = trf!("{} row(s)", rows);
    if more { s += tr(", more available"); }
    if let Some(e) = edit {
        let key: Vec<&str> = e.key.iter().map(|k| k.1.as_str()).collect();
        s += &trf!(" · editable, rows identified by {}", key.join(", "));
    }
    s
}

/// Puts an error message on a status line, and keeps it as the line's error: the line is shown as an error while it
/// starts with it (" · took 0.2 s" may follow), and as a plain message once another message replaces it.
fn set_error(status: &mut String, error: &mut Option<String>, msg: String) {
    *error = Some(msg.clone());
    *status = msg;
}

fn is_error(status: &str, error: &Option<String>) -> bool {
    error.as_deref().is_some_and(|e| !e.is_empty() && status.starts_with(e))
}

/// A status line: an error in the error color on a tinted background, so that it stands out.
fn status_label(ui: &mut egui::Ui, text: &str, error: bool) {
    if !error { ui.label(text); return; }
    let c = ui.visuals().error_fg_color;
    egui::Frame::new().fill(c.gamma_multiply(0.15)).corner_radius(3.).inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| ui.label(RichText::new(text).color(c)));
}

/// A button of a dialog that asks before losing work: large enough to read and hit easily.
pub(crate) fn dialog_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).size(15.)).min_size(vec2(120., 32.)))
}

/// Where a dialog's default button notes that it has taken the focus.
fn default_focus_id() -> egui::Id { egui::Id::unique("dialog_default_focused") }

/// A dialog's default button: the safe choice, in the selection's colors, and focused when the dialog opens, so
/// that Enter (or Space) presses it. Call `dialog_closed` when the dialog closes.
pub(crate) fn default_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let sel = ui.visuals().selection;
    let r = ui.add(egui::Button::new(RichText::new(text).size(15.).strong().color(sel.stroke.color))
        .fill(sel.bg_fill).min_size(vec2(120., 32.)));
    if !ui.data(|d| d.get_temp::<bool>(default_focus_id()).unwrap_or(false)) {
        r.request_focus();
        ui.data_mut(|d| d.insert_temp(default_focus_id(), true));
    }
    r
}

/// A dialog with a default button has closed: the next one focuses its own.
pub(crate) fn dialog_closed(ctx: &egui::Context) { ctx.data_mut(|d| d.remove::<bool>(default_focus_id())); }

/// The schema a login works in: the user, or with a proxy login (`proxy[schema]`) the schema in brackets; upper-cased
/// unless it is in double quotes.
fn schema_of(user: &str) -> String {
    let u = user.split_once('[').map_or(user, |(_, s)| s.trim_end_matches(']')).trim();
    if u.len() >= 2 && u.starts_with('"') && u.ends_with('"') { u[1..u.len() - 1].to_string() } else { u.to_uppercase() }
}

/// The database has this object of a text, in the login's schema (`sources`: that schema's objects).
/// The objects of this schema (`sources`: type and name) a diff's files change, and the changes to each: the one a
/// file's CREATE line or name tells, of the type its extension tells, or else the only object of the schema with that
/// name (`a/db/calc_bonus.sql`). Files the diff creates or deletes whole are left out.
fn diff_objects(d: &DiffView, sources: &BTreeSet<(String, String)>) -> Vec<(&'static str, String, Vec<diff_view::Hunk>)> {
    crate::diff_apply::targets(d).into_iter().filter(|t| !t.whole).filter_map(|t| {
        let name = dict_name(&t.name);
        let kind = if !t.kind.is_empty() { t.kind } else {
            let mut kinds = common::compare::KINDS.iter().filter(|k| sources.contains(&(k.to_string(), name.clone())));
            match (kinds.next(), kinds.next()) { (Some(k), None) => k, _ => return None }
        };
        sources.contains(&(kind.to_string(), name.clone())).then_some((kind, name, t.hunks))
    }).collect()
}

/// The objects a diff changes, whole (type, name, its changes, its source in the database or why it could not be
/// read): the view of each source with the changes made, and a note on the ones not shown, or whose changes the database
/// has already.
fn whole_view(objects: Vec<DiffObject<Result<String, String>>>) -> (Option<DiffView>, Option<String>) {
    let (mut shown, mut notes) = (vec![], vec![]);
    for (kind, name, hunks, source) in objects {
        let object = format!("{kind} {name}");
        match source.and_then(|db| crate::diff_apply::apply(&db, &hunks).map(|p| (db, p))) {
            Ok((db, p)) => {
                if p.applied == 0 { notes.push(trf!("{}: the database has these changes already", object)); }
                shown.push((object, common::compare::texts(&db, &p.text)));
            }
            Err(e) => notes.push(format!("{object}: {}", crate::i18n::tr_msg(&e))),
        }
    }
    ((!shown.is_empty()).then(|| DiffView::patched(shown)), (!notes.is_empty()).then(|| notes.join("\n")))
}

fn in_database(sources: &BTreeSet<(String, String)>, schema: &str, u: &common::compare::Unit) -> bool {
    u.owner.as_deref().is_none_or(|o| o == schema) && sources.contains(&(u.kind.to_string(), u.name.clone()))
}

/// A query's run time: "0.42 s", "12.3 s", "2 min 05 s".
fn duration(secs: f64) -> String {
    if secs < 10. { trf!("{} s", format!("{secs:.2}")) }
    else if secs < 60. { trf!("{} s", format!("{secs:.1}")) }
    else { let s = secs.round() as u64; trf!("{} min {} s", s / 60, format!("{:02}", s % 60)) }
}

/// A file being compared with the database, until the sources of its objects are read: where each is in the text (its
/// first line), its text, and its source in the database (empty: it is not there).
struct Compare { id: u64, tab: u64, file: String, objects: Vec<(common::compare::Unit, usize, String, Option<String>)> }

/// The sources of the objects a diff tab changes, being read to show them whole (see `DiffView::whole`): each one's type
/// and name, the diff's changes to it, and its source once read.
struct WholeRead { id: u64, tab: u64, objects: Vec<DiffObject<Option<Result<String, String>>>> }

/// An object a diff changes: its type and name, the diff's changes to it, and its source (or what is known of it).
type DiffObject<S> = (&'static str, String, Vec<diff_view::Hunk>, S);

struct Tab {
    id: u64, title: String, sql: String, is_object: bool, result: Option<RunResp>, status: String, ac: Completion,
    /// The error `status` shows, while it starts with it (see `set_error`).
    status_error: Option<String>,
    /// The text the editor opened with (or last compiled or saved), to tell whether SQL has been typed since.
    saved_sql: String,
    /// The file this tab was opened from or saved to: its name, its path (unknown in the browser), and its line ends.
    file_name: Option<String>,
    file_path: Option<String>,
    crlf: bool,
    /// The file as this tab last saw it on disk (desktop), to notice another program changing it.
    disk: Disk,
    /// Not shown yet in this run (see `forget_old_editor`).
    fresh: bool,
    /// Changed result cells, by (row, column), not yet saved.
    edits: HashMap<(usize, usize), Option<String>>,
    /// Grid rows added and not saved yet (their values are in `edits`), and rows marked for deletion.
    new_rows: BTreeSet<usize>,
    deleted_rows: BTreeSet<usize>,
    /// The first result columns are not shown or copied: a table's Data section selects its ROWID this way, to edit.
    hidden_cols: usize,
    /// Scroll the grid to this row on the next frame.
    scroll_row: Option<usize>,
    /// The result's filter bar: a WHERE condition; and the text last run, as a new query starts unfiltered.
    filter: String,
    /// The result's sorting from its column menu: (result column, descending); also cleared by a new query.
    order: Option<(usize, bool)>,
    /// Put the cursor at the end of the filter bar on the next frame.
    focus_filter: bool,
    /// The filter and sorting were restored with the session and not run yet: when Oracle refuses them, the rows are
    /// read again without them, so the tab is not left empty.
    restored_shape: bool,
    /// Changes of this grid were saved in the transaction that is open: a rollback takes them back.
    saved_in_tx: bool,
    /// They were rolled back, and the grid still shows them: its query runs again as soon as that loses nothing.
    stale: bool,
    /// Why the restored filter and sorting were removed, put before the status of the rows read without them.
    shape_note: Option<String>,
    last_run_sql: String,
    cell: Option<CellEdit>,
    saving: bool,
    /// Reading more rows of the query.
    fetching: bool,
    /// When the running statement or fetch started (egui time, seconds), for the time shown while it runs.
    run_started: Option<f64>,
    /// Stop was clicked: the running statement or fetch is to be interrupted.
    stop: bool,
    /// A query has returned rows here: the results panel has its own height in this tab, half the window at first.
    grid_shown: bool,
    /// The result is shown as one row at a time, its columns listed with their values (DBeaver's record mode).
    record_view: bool,
    /// Selected result cells, and whether a drag is extending them.
    sel: Option<CellRange>,
    selecting: bool,
    /// Set for a table structure editor tab (instead of a SQL editor).
    table: Option<TableEditor>,
    /// Set for the "Search in source" tab.
    search: Option<SourceSearch>,
    /// A diff file, shown before / after.
    diff: Option<DiffView>,
    /// Set for a table's Columns / Data / SQL tab; `sql` holds its Data query.
    table_view: Option<TableView>,
    /// Set for a Scheduler job's tab; `sql` holds its Run log query.
    job: Option<JobView>,
    /// Set for a debug tab.
    debug: Option<DebugTab>,
    find: Find,
    /// The Outline panel: shown or hidden by the user (None: shown for database objects with several procedures), its
    /// filter, and the outline of the text.
    outline_shown: Option<bool>,
    outline_filter: String,
    outline: outline_panel::OutlineCache,
    /// Put the cursor in the outline's filter on the next frame.
    outline_focus: bool,
    /// A script being run (Shift+F5 with several statements).
    script: Option<Script>,
    /// The last script's log, or what the last statement printed with DBMS_OUTPUT.
    log: crate::run_log::RunLog,
    /// The statement a SQL tab's result is of, for running it again (a filter, a save, a rollback): the text may have
    /// been changed since.
    run_text: Option<String>,
    /// Where the source of the PL/SQL unit being created starts in the text (line and column from 0), to put its
    /// compile errors on the editor's lines; None when the statement run creates none.
    unit_at: Option<(usize, usize)>,
    /// The errors and warnings of the last compile, marked in the editor and listed under it.
    compile_errors: Vec<ErrorMark>,
}

/// A compile error or warning, at its place in the editor's text (line and column from 0, the column in chars).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ErrorMark {
    line: usize,
    col: usize,
    text: String,
    warning: bool,
}

impl ErrorMark {
    /// `e` (placed in the unit's source) in a text where that source starts at `unit_at`.
    fn new(e: &common::CompileError, unit_at: (usize, usize)) -> Self {
        let line = e.line.max(1) - 1;
        // (the unit's first line starts where its keyword is; its other lines are the text's lines as they are)
        let col = if line == 0 { unit_at.1 } else { 0 } + e.position.max(1) - 1;
        Self { line: unit_at.0 + line, col, text: e.text.clone(), warning: e.warning }
    }

    /// The char range it marks in `text` (whose `line_starts` are given): the word at its place, or one character (the
    /// line's text when the place is past its end).
    fn range(&self, text: &str, starts: &[(usize, usize)]) -> (usize, usize) {
        let Some(&(b, start)) = starts.get(self.line) else { return (0, 0) };
        let line: Vec<char> = text[b..].split('\n').next().unwrap_or("").chars().collect();
        if self.col >= line.len() {
            let lead = line.iter().take_while(|c| c.is_whitespace()).count();
            return (start + lead.min(line.len()), start + line.len().max(lead + 1));
        }
        let word = |c: &char| c.is_alphanumeric() || "_$#".contains(*c);
        let end = if word(&line[self.col]) { self.col + line[self.col..].iter().take_while(|c| word(c)).count() } else { self.col + 1 };
        (start + self.col, start + end)
    }
}

/// Where each line of `text` starts: its byte and char index.
fn line_starts(text: &str) -> Vec<(usize, usize)> {
    let mut v = vec![(0, 0)];
    v.extend(text.char_indices().enumerate().filter(|(_, (_, c))| *c == '\n').map(|(k, (b, _))| (b + 1, k + 1)));
    v
}

/// The status of a compile: its errors (and warnings) counted.
fn compile_status(errors: &[ErrorMark]) -> (String, bool) {
    let n = errors.iter().filter(|e| !e.warning).count();
    let w = errors.len() - n;
    match (n, w) {
        (0, 0) => (tr("Compiled successfully").to_string(), false),
        (0, w) => (trf!("Compiled with warnings: {}", w), false),
        (n, 0) => (trf!("Compiled with errors: {}", n), true),
        (n, w) => (trf!("Compiled with errors: {}, warnings: {}", n, w), true),
    }
}

/// A statement of a script: its text, the line it starts on, and where the source of the PL/SQL unit it creates starts.
type ScriptStmt = (String, usize, Option<(usize, usize)>);

/// Restoring or purging an object of the recycle bin, asked first: its tab, the statement, whether it purges, and the
/// object's original name.
#[derive(Clone)]
struct RecycleAsk {
    tab: u64,
    sql: String,
    purge: bool,
    what: String,
    busy: bool,
    error: Option<String>,
}

/// Asks before purging an object of the recycle bin (which cannot be undone), or before restoring one would commit an
/// open transaction (`open_tx`). Returns true to go on, false to cancel.
fn recycle_dialog(ctx: &egui::Context, a: &RecycleAsk, open_tx: bool) -> Option<bool> {
    let mut answer = None;
    let m = egui::Modal::new(egui::Id::unique("recycle_ask")).show(ctx, |ui| {
        ui.set_width(440.);
        ui.heading(tr(if a.purge { "Purge from the recycle bin" } else { "Restore from the recycle bin" }));
        ui.label(if a.purge { trf!("{} is removed for good: it cannot be restored then.", a.what) }
            else { trf!("Table {} comes back under its original name.", a.what) });
        ui.add(egui::Label::new(RichText::new(&a.sql).monospace()).selectable(true));
        if open_tx {
            ui.colored_label(ui.visuals().warn_fg_color, tr("This commits your open transaction, as all DDL does."));
        }
        if let Some(e) = &a.error { ui.colored_label(ui.visuals().error_fg_color, e); }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            let go = tr(if a.purge { "Purge" } else { "Restore" });
            if ui.add_enabled_ui(!a.busy, |ui| dialog_button(ui, go)).inner.clicked() { answer = Some(true); }
            // the safe choice is the default: Enter cancels
            if default_button(ui, tr("Cancel")).clicked() { answer = Some(false); }
            if a.busy { ui.spinner(); }
        });
    });
    if m.should_close() && answer.is_none() && !a.busy { answer = Some(false); } // Esc or a click outside
    if answer == Some(false) { dialog_closed(ctx); }
    answer
}

/// Asks before recompiling an object (`what`: its type and name) commits the open transaction. Returns true to go on,
/// false to cancel.
fn recompile_dialog(ctx: &egui::Context, what: &str) -> Option<bool> {
    let mut answer = None;
    let m = egui::Modal::new(egui::Id::unique("recompile_ask")).show(ctx, |ui| {
        ui.set_width(440.);
        ui.heading(trf!("Recompile {}", what));
        ui.colored_label(ui.visuals().warn_fg_color, tr("This commits your open transaction, as all DDL does."));
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if dialog_button(ui, tr("Recompile")).clicked() { answer = Some(true); }
            // the safe choice is the default: Enter cancels
            if default_button(ui, tr("Cancel")).clicked() { answer = Some(false); }
        });
    });
    if m.should_close() && answer.is_none() { answer = Some(false); } // Esc or a click outside
    if answer.is_some() { dialog_closed(ctx); }
    answer
}

/// A script being run, one statement after another.
struct Script {
    stmts: Vec<ScriptStmt>,
    /// The one running.
    next: usize,
    /// When the script started (egui time, seconds).
    started: f64,
    /// A statement changed the database's objects: names and columns are read again at the end.
    ddl: bool,
}

/// A tab's file on disk, as last seen (see `Tab::disk_checked`).
#[derive(Default)]
struct Disk {
    /// Its modification time and size when last looked at; None: not looked at yet (or it was gone, or saved since).
    stamp: Option<files::Stamp>,
    /// The text it had when this tab read or wrote it last (None: not known, as in a tab restored with the session).
    text: Option<String>,
    /// It was not there at the last look (said once, not at every look).
    gone: bool,
    /// What the bar above the editor says, until answered.
    notice: Option<DiskNotice>,
}

/// A change on disk the editor does not have.
#[derive(Clone, PartialEq, Debug)]
enum DiskNotice {
    /// Another text was written: it, and its line ends.
    Changed(String, bool),
    /// Something was written that is not UTF-8 text: why.
    Unreadable(String),
    Gone,
}

/// How often the files of the open tabs are looked at (desktop).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const DISK_CHECK: f64 = 2.;

impl Tab {
    /// Takes in what a look at the tab's file found: a change the editor does not have is put in `disk.notice`; a file
    /// that now holds what the editor has counts as saved.
    fn disk_checked(&mut self, c: files::DiskCheck) {
        match c {
            files::DiskCheck::Same => {}
            files::DiskCheck::Gone => {
                self.disk.stamp = None;
                if !std::mem::replace(&mut self.disk.gone, true) { self.disk.notice = Some(DiskNotice::Gone); }
            }
            files::DiskCheck::Changed(stamp, Err(e)) => {
                (self.disk.stamp, self.disk.gone) = (Some(stamp), false);
                self.disk.notice = Some(DiskNotice::Unreadable(e));
            }
            files::DiskCheck::Changed(stamp, Ok((text, crlf))) => {
                (self.disk.stamp, self.disk.gone) = (Some(stamp), false);
                // what the file held before: for a tab restored with the session, the text it last opened or saved with
                // (an object's tab: the text the database has, which is not the file's)
                let before = self.disk.text.clone().or_else(|| (!self.is_object).then(|| self.saved_sql.clone()));
                if text == self.sql {
                    if !self.is_object { self.saved_sql = text.clone(); }
                    (self.disk.text, self.crlf, self.disk.notice) = (Some(text), crlf, None);
                } else if before.is_none() || before.as_deref() == Some(text.as_str()) {
                    (self.disk.text, self.disk.notice) = (Some(text), None);
                } else {
                    self.disk.notice = Some(DiskNotice::Changed(text, crlf));
                }
            }
        }
    }

    /// "Keep mine" for a changed file: the editor keeps its text, which now differs from the file's (unsaved).
    fn keep_mine(&mut self) {
        if let Some(DiskNotice::Changed(text, _)) = self.disk.notice.take() {
            if !self.is_object { self.saved_sql = text.clone(); }
            self.disk.text = Some(text);
        }
    }

    /// Marks the errors of the object whose source this is, and goes to the first.
    fn mark_errors(&mut self, errors: &[CompileError]) {
        let at = common::sql::created_unit(&self.sql).map(|u| common::sql::line_col(&self.sql, u.at)).unwrap_or_default();
        self.compile_errors = errors.iter().map(|e| ErrorMark::new(e, at)).collect();
        let (m, bad) = compile_status(&self.compile_errors);
        if bad { set_error(&mut self.status, &mut self.status_error, m); } else { self.status = m; }
        if let Some(e) = self.compile_errors.iter().find(|e| !e.warning) { self.find.select = Some(e.range(&self.sql, &line_starts(&self.sql))); }
    }

    fn new(id: u64, title: String, sql: String, is_object: bool) -> Self {
        Self {
            id, title, saved_sql: sql.clone(), file_name: None, file_path: None, crlf: cfg!(windows), disk: Disk::default(), fresh: true, sql, is_object, result: None, status: String::new(), status_error: None, ac: Completion::default(),
            edits: HashMap::new(), new_rows: BTreeSet::new(), deleted_rows: BTreeSet::new(), hidden_cols: 0, scroll_row: None,
            filter: String::new(), order: None, focus_filter: false, restored_shape: false, saved_in_tx: false, stale: false, shape_note: None, last_run_sql: String::new(), cell: None, saving: false, fetching: false, run_started: None, stop: false, grid_shown: false, record_view: false, sel: None, selecting: false, table: None, search: None, diff: None, table_view: None, job: None, debug: None, find: Find::default(),
            outline_shown: None, outline_filter: String::new(), outline: Default::default(), outline_focus: false,
            script: None, log: Default::default(), run_text: None, unit_at: None, compile_errors: vec![],
        }
    }

    /// The grid has changes not saved yet, or a cell being edited.
    fn grid_edited(&self) -> bool { self.cell.is_some() || !self.edits.is_empty() || !self.new_rows.is_empty() || !self.deleted_rows.is_empty() }

    /// This tab is a SQL (or object source) editor, not a special tab.
    fn is_sql_editor(&self) -> bool {
        self.table.is_none() && self.search.is_none() && self.diff.is_none() && self.debug.is_none() && self.table_view.is_none() && self.job.is_none()
    }

    /// The tab shows its result grid in a section of its own (a table's Data, a job's Run log), not in the results panel.
    fn grid_in_section(&self) -> bool { self.table_view.is_some() || self.job.is_some() }

    /// The tab's grid is on screen: in the results panel, or in the section being shown.
    fn grid_visible(&self) -> bool {
        self.table_view.as_ref().is_none_or(|v| v.section == table_view::Section::Data)
            && self.job.as_ref().is_none_or(|j| j.section == job_view::Section::Log)
    }

    /// The editor's text differs from what it opened with or was last saved as. Emptying a tab with no file loses nothing.
    fn sql_changed(&self) -> bool {
        let text = self.sql.trim();
        text != self.saved_sql.trim() && (!text.is_empty() || self.file_name.is_some())
    }

    /// What would be lost by closing this tab.
    fn unsaved(&self) -> Vec<String> {
        let mut v = vec![];
        if let Some(ed) = &self.table {
            if ed.unsaved() { v.push(tr("unapplied table changes").to_string()); }
        } else if let Some(d) = &self.debug {
            if d.script_edited() { v.push(tr("an edited test script").to_string()); }
            if d.active() { v.push(tr("a running debug session").to_string()); }
        } else if let Some(j) = &self.job {
            if j.edited() { v.push(tr(if j.is_new() { "a job not created yet" } else { "unapplied job changes" }).to_string()); }
        } else if let Some(tv) = &self.table_view {
            if tv.edited() { v.push(tr("an edited view definition").to_string()); }
            let n = change_count(&self.edits, &self.new_rows, &self.deleted_rows);
            if n > 0 { v.push(trf!("{} unsaved grid change(s)", n)); }
        } else if self.search.is_none() {
            if self.sql_changed() { v.push(tr("typed SQL").to_string()); }
            let n = change_count(&self.edits, &self.new_rows, &self.deleted_rows);
            if n > 0 { v.push(trf!("{} unsaved grid change(s)", n)); }
        }
        v
    }
}

/// Remembers a place to come back to (at most 100).
fn push_back(back: &mut Vec<(u64, (usize, usize))>, place: (u64, (usize, usize))) {
    if back.last() != Some(&place) { back.push(place); }
    if back.len() > 100 { back.remove(0); }
}

/// Find / replace bar of a SQL editor (Ctrl+F find, Ctrl+H replace).
#[derive(Default)]
struct Find {
    open: bool,
    replace_open: bool,
    query: String,
    replacement: String,
    match_case: bool,
    /// Not inside longer words: ID is not found in EMP_ID.
    whole_word: bool,
    /// Focus (and select) the search field on the next frame.
    focus: bool,
    /// Result of the last Replace all.
    note: String,
    /// The match found last (char range). Kept here because the editor drops its selection while unfocused.
    current: Option<(usize, usize)>,
    /// Selection to give back to the editor once it has the focus again.
    reselect: Option<(usize, usize)>,
    /// Select the match nearest to this 1-based line (opening a "Search in source" hit).
    goto_line: Option<usize>,
    /// Select this char range and scroll to it, without opening the bar (the outline's jumps).
    select: Option<(usize, usize)>,
    /// The editor scrolls the selection to near its top (set with `select`).
    scroll_top: bool,
}

impl Find {
    /// Opens the bar on `query` and selects the match nearest to `line`.
    fn jump(&mut self, query: String, match_case: bool, line: usize) {
        *self = Find { open: true, query, match_case, whole_word: false, goto_line: Some(line), ..std::mem::take(self) };
        self.current = None;
    }
}

/// Char ranges of the non-overlapping occurrences of `q` in `text` (ignoring case unless `match_case`). `whole_word`:
/// only those that are not a part of a longer name, as Oracle's names go (`_`, `$` and `#` belong to them).
pub(crate) fn find_all(text: &str, q: &str, match_case: bool, whole_word: bool) -> Vec<(usize, usize)> {
    let fold = |c: char| if match_case { c } else { c.to_lowercase().next().unwrap_or(c) };
    let t: Vec<char> = text.chars().map(fold).collect();
    let p: Vec<char> = q.chars().map(fold).collect();
    let (mut v, mut i) = (vec![], 0);
    if p.is_empty() { return v; }
    let in_word = |c: char| c.is_alphanumeric() || "_$#".contains(c);
    // (an end of `q` that is no word, as the dot of `emp.`, can have anything next to it)
    let inside = |k: usize| k > 0 && k < t.len() && in_word(t[k - 1]) && in_word(t[k]);
    while i + p.len() <= t.len() {
        if t[i..i + p.len()] == p[..] && !(whole_word && (inside(i) || inside(i + p.len()))) { v.push((i, i + p.len())); i += p.len(); } else { i += 1; }
    }
    v
}

/// The find / replace bar above the editor. Changes the text (Replace) and the editor selection (the found match).
/// Returns the char index to scroll the editor to.
fn find_bar(ui: &mut egui::Ui, id: egui::Id, text: &mut String, f: &mut Find) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
    if let Some((a, b)) = f.reselect.filter(|_| ctx.memory(|m| m.has_focus(id))) {
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
        st.clone().store(&ctx, id);
        f.reselect = None;
    }
    let sel = st.cursor.char_range().map(|r| {
        let (a, b) = (r.primary.index.0, r.secondary.index.0);
        (a.min(b), a.max(b))
    });
    // the found match is forgotten once the cursor is moved in the editor (unfocused, the editor's selection
    // collapses to the match's end)
    if let (Some(c), Some(s)) = (f.current, sel) {
        if s != c && s != (c.1, c.1) { f.current = None; }
    }
    // shortcuts (Ctrl+Shift+F is Format, so Ctrl+F only without Shift)
    let (mut go, mut open) = (0i32, None::<bool>);
    ctx.input_mut(|i| {
        if !i.modifiers.shift {
            if i.consume_key(Modifiers::COMMAND, Key::F) { open = Some(false); }
            if i.consume_key(Modifiers::COMMAND, Key::H) { open = Some(true); }
        }
        if f.open {
            if i.consume_key(Modifiers::SHIFT, Key::F3) { go = -1; } else if i.consume_key(Modifiers::NONE, Key::F3) { go = 1; }
        }
    });
    if let Some(replace) = open {
        f.open = true;
        f.replace_open |= replace;
        f.focus = true;
        // a one-line selection becomes the search text
        if let Some((a, b)) = sel.filter(|(a, b)| a < b) {
            let t: String = text.chars().skip(a).take(b - a).collect();
            if !t.contains('\n') { f.query = t; }
        }
    }
    if let Some((a, b)) = f.select.take() {
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
        st.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        f.scroll_top = true;
        return Some(a);
    }
    if !f.open { return None; }

    let (qid, rid) = (id.with("find_query"), id.with("find_replace"));
    let (mut close, mut replace_one, mut replace_all) = (false, false, false);
    let matches = find_all(text, &f.query, f.match_case, f.whole_word);
    let current = f.current.and_then(|c| matches.iter().position(|m| *m == c));
    if current.is_none() { f.current = None; }
    ui.horizontal(|ui| {
        let q = ui.add(egui::TextEdit::singleline(&mut f.query).id(qid).hint_text(tr("Find")).desired_width(220.));
        if std::mem::take(&mut f.focus) {
            q.request_focus();
            let mut qs = TextEditState::load(&ctx, qid).unwrap_or_default();
            qs.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(f.query.chars().count()))));
            qs.store(&ctx, qid);
        }
        if q.changed() { go = 2; } // search as you type, from the start of the selection
        if q.lost_focus() {
            ui.input(|i| {
                if i.key_pressed(Key::Enter) { go = if i.modifiers.shift { -1 } else { 1 }; }
                if i.key_pressed(Key::Escape) { close = true; }
            });
            if go != 0 { q.request_focus(); }
        }
        if f.query.is_empty() {
            ui.weak("");
        } else if matches.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, tr("No results"));
        } else {
            ui.label(match current { Some(k) => trf!("{} of {}", k + 1, matches.len()), None => trf!("{} found", matches.len()) });
        }
        if ui.small_button("⬆").on_hover_text(tr("Previous (Shift+Enter, Shift+F3)")).clicked() { go = -1; }
        if ui.small_button("⬇").on_hover_text(tr("Next (Enter, F3)")).clicked() { go = 1; }
        if ui.selectable_label(f.match_case, "Aa").on_hover_text(tr("Match case")).clicked() { f.match_case = !f.match_case; go = 2; }
        if ui.selectable_label(f.whole_word, RichText::new("ab").underline()).on_hover_text(tr("Whole words only")).clicked() { f.whole_word = !f.whole_word; go = 2; }
        if ui.selectable_label(f.replace_open, tr("Replace…")).on_hover_text("Ctrl+H").clicked() { f.replace_open = !f.replace_open; }
        if ui.small_button("✖").on_hover_text(tr("Close (Esc)")).clicked() { close = true; }
    });
    if f.replace_open {
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut f.replacement).id(rid).hint_text(tr("Replace with")).desired_width(220.));
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) { replace_one = true; r.request_focus(); }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) { close = true; }
            if ui.add_enabled(!matches.is_empty(), egui::Button::new(tr("Replace"))).on_hover_text(tr("Replace this match and find the next")).clicked() {
                replace_one = true;
            }
            if ui.add_enabled(!matches.is_empty(), egui::Button::new(tr("Replace all"))).clicked() { replace_all = true; }
            ui.weak(&f.note);
        });
    }
    if close {
        f.open = false;
        f.reselect = f.current.take();
        ctx.memory_mut(|m| m.request_focus(id));
        return None;
    }

    let mut cursor = f.current.or(sel);
    if replace_all {
        for &(a, b) in matches.iter().rev() { text.replace_range(byte_at(text, a)..byte_at(text, b), &f.replacement); }
        f.note = trf!("{} replaced", matches.len());
        cursor = None;
        f.current = None;
        st.cursor.set_char_range(None);
        st.clone().store(&ctx, id);
    } else if replace_one {
        // replace the selected match (if the selection is one), then find the next
        if let Some((a, b)) = current.map(|k| matches[k]) {
            text.replace_range(byte_at(text, a)..byte_at(text, b), &f.replacement);
            let end = a + f.replacement.chars().count();
            cursor = Some((end, end));
            f.current = None;
        }
        f.note.clear();
        go = 1;
    }
    if let Some(line) = f.goto_line.take() {
        // the match on the nearest line (DDL from DBMS_METADATA can be a few header lines off the stored source)
        let mut line_starts = vec![0];
        line_starts.extend(text.chars().enumerate().filter(|(_, c)| *c == '\n').map(|(i, _)| i + 1));
        let line_of = |c: usize| line_starts.partition_point(|&s| s <= c);
        let target = *matches.iter().min_by_key(|m| line_of(m.0).abs_diff(line))?;
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(target.0), CCursor::new(target.1))));
        st.store(&ctx, id);
        f.current = Some(target);
        return Some(target.0);
    }
    if go == 0 { return None; }
    let matches = find_all(text, &f.query, f.match_case, f.whole_word);
    let (a, b) = cursor.unwrap_or((0, 0));
    let target = match go {
        2 => matches.iter().find(|m| m.0 >= a).or(matches.first()),
        1 => matches.iter().find(|m| m.0 >= b && (m.0, m.1) != (a, b)).or(matches.first()),
        _ => matches.iter().rev().find(|m| m.1 <= a && (m.0, m.1) != (a, b)).or(matches.last()),
    }.copied()?;
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(target.0), CCursor::new(target.1))));
    st.store(&ctx, id);
    f.current = Some(target);
    Some(target.0)
}

/// The result cell being edited.
struct CellEdit { row: usize, col: usize, text: String, focus: bool }

/// Column-name completion popup of one editor.
#[derive(Default)]
struct Completion {
    active: bool,
    /// Char index where the word being completed starts.
    start: usize,
    /// (text to insert, table it comes from)
    items: Vec<(String, String)>,
    sel: usize,
    scroll: bool,
    /// Item clicked with the mouse, applied on the next frame.
    pick: Option<usize>,
    /// Opened with Ctrl+Space (not by typing): functions are offered for any word.
    manual: bool,
}

pub struct App {
    backend: Backend,
    connected: bool,
    login: ConnectReq,
    kind: usize,
    /// The browser lists the database's objects (DB_KINDS, `db_kind`) instead of the user's (KINDS, `kind`).
    db_list: bool,
    db_kind: usize,
    filter: String,
    objects: Vec<ObjItem>,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    status: String,
    /// The error `status` shows, while it starts with it (see `set_error`).
    status_error: Option<String>,
    cols: ColCache,
    /// Source search hits being opened: (kind, name) -> (text, match case, line).
    jumps: HashMap<(String, String), (String, bool, usize)>,
    /// The user's tables and views (name, "table" / "view"), offered when typing a table name.
    names: Vec<(String, String)>,
    /// The schema's objects whose source a file can be compared with: their types and names.
    sources: BTreeSet<(String, String)>,
    compare: Option<Compare>,
    /// Diff tabs' objects being read (see `read_whole`).
    whole_reads: Vec<WholeRead>,
    /// For the table editor's tablespace drop-down.
    tablespaces: Vec<String>,
    theme: egui::ThemePreference,
    inbox: Arc<Mutex<Vec<Msg>>>,
    /// Put the cursor in the password field on the first frame (user and connect string are remembered).
    focus_password: bool,
    /// Rows a query returns at first, and per "Fetch next".
    page_size: usize,
    /// Transaction mode: commit after every statement and grid save, or only on Commit.
    autocommit: bool,
    /// The session has uncommitted changes or locks.
    open_tx: bool,
    /// Places left by "Open declaration" and the outline's jumps (tab, selected char range), newest last, for Back.
    back: Vec<(u64, (usize, usize))>,
    /// Where an "Open declaration" being looked up in the database was asked from.
    decl_from: Option<(u64, (usize, usize))>,
    /// A commit / rollback is running.
    tx_busy: bool,
    /// Asking whether to commit before the window closes; then closing is allowed.
    close_prompt: bool,
    close_ok: bool,
    /// The About window.
    about: crate::about::About,
    /// The Settings window, the regional formats of the data grid and the system's locale they may follow.
    settings: crate::settings::Settings,
    regional: Regional,
    locale: Option<String>,
    /// The session's own language and territory, and the ones it has now (None until known).
    nls_default: Option<(String, String)>,
    nls_applied: Option<(String, String)>,
    /// They are being set after connecting. Tables' and views' tabs wait for it, so that their rows are read with
    /// the territory's formats too (the dates a view turns into text, say), also in tabs opened again on login.
    nls_pending: bool,
    /// "Save password" checkbox (desktop).
    save_password: bool,
    /// The tab whose closing waits for the user's answer.
    close_ask: Option<u64>,
    /// A native file dialog is open (one at a time).
    file_dialog: bool,
    /// The BLOB viewer, when open.
    blob: Option<crate::blob_view::BlobView>,
    /// The BLOB viewer's encoding for texts that are not UTF-8 (an encoding's name; empty: chosen from the text).
    blob_encoding: String,
    /// Remembered sessions by login (`session_key`), and the login the open tabs belong to.
    sessions: HashMap<String, Session>,
    session_owner: Option<String>,
    /// The Drop dialog of a table, from the object browser's menu.
    drop_table: Option<crate::drop_table::DropTable>,
    /// "Apply to database…" of a diff tab.
    diff_apply: Option<crate::diff_apply::ApplyDiff>,
    /// Bind variables' values entered this session, and the dialog asking for them before a run.
    bind_values: crate::bind_dialog::Remembered,
    bind_ask: Option<crate::bind_dialog::BindAsk>,
    /// The Edit sequence dialog, and the tab of the sequence.
    seq_edit: Option<(u64, crate::seq_dialog::SeqEdit)>,
    /// The Edit materialized view dialog, and the tab of the materialized view.
    mview_edit: Option<(u64, crate::mview_dialog::MviewEdit)>,
    /// A view's comments being edited in a dialog, from its tab (id).
    comments_edit: Option<(u64, crate::comments_dialog::CommentsEdit)>,
    /// New bind values to write to disk at once (otherwise the app's state is saved only every 30 s and on exit).
    bind_values_changed: bool,
    /// Restore or purge of a recycle bin object, waiting for an answer (see `recycle_dialog`).
    recycle_ask: Option<RecycleAsk>,
    /// Recompiling an object (type, name) waits for an answer, as it would commit the open transaction.
    recompile_ask: Option<(String, String)>,
    /// The object being compiled again, shown above the browser's list with a Stop button.
    recompiling: Option<String>,
    /// The errors of an object just compiled again (type, name), for its source when it is read.
    recompile_errors: Option<(String, String, Vec<CompileError>)>,
    /// Log out was clicked with a transaction open: commit or roll back first?
    logout_ask: bool,
    /// The editor shown in the last frame (a SQL tab's or a view's SQL): one shown anew takes the focus.
    editor_shown: Option<egui::Id>,
    /// Its cursor's line and column (from 1), for the status bar.
    cursor_pos: Option<(usize, usize)>,
    /// The session's tabs are to be written to disk now (after a logout).
    session_dirty: bool,
    /// The folders "Open…" and "Save as…" start in, as last written to disk.
    dirs_saved: (String, String),
    /// The texts of the "Search in source" tabs as last written to disk (with the session).
    searches_saved: Vec<(String, bool)>,
    /// When the tabs' files were last looked at (egui time), and whether that look is still going on (desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    disk_looked: f64,
    disk_looking: bool,
}

/// The editor's file commands.
#[derive(Clone, Copy, PartialEq)]
enum FileCmd { Open, Save, SaveAs }

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (mut login, mut theme, mut page_size, mut autocommit) = (ConnectReq::default(), egui::ThemePreference::default(), default_page_size(), true);
        let (mut save_password, mut blob_encoding) = (false, String::new());
        if let Some(s) = cc.storage.and_then(|st| eframe::get_value::<Saved>(st, "login")) {
            login.user = s.user;
            login.connect_string = s.connect_string;
            login.privilege = s.privilege;
            theme = s.theme;
            page_size = s.page_size;
            autocommit = s.autocommit;
            crate::i18n::set(crate::i18n::Lang::from_code(&s.lang));
            blob_encoding = s.blob_encoding;
            save_password = s.save_password && secrets::AVAILABLE;
            if save_password {
                if let Some(pw) = secrets::load(&login.user, &login.connect_string) { login.password = pw; }
            }
        }
        cc.egui_ctx.set_theme(theme);
        files::set_open_dir(cc.storage.and_then(|st| eframe::get_value(st, "open_dir")).unwrap_or_default());
        files::set_save_dir(cc.storage.and_then(|st| eframe::get_value(st, "save_dir")).unwrap_or_default());
        let sessions = cc.storage.and_then(|st| eframe::get_value::<HashMap<String, Session>>(st, "sessions")).unwrap_or_default();
        // bind variables' values, kept across runs of the app
        // (values saved by an earlier version, without types, are taken as text)
        let bind_values = cc.storage.and_then(|st| eframe::get_value(st, "bind_values")
            .or_else(|| eframe::get_value(st, "bind_values").map(crate::bind_dialog::upgrade))).unwrap_or_default();
        // "From the system" formats follow the system's current locale
        let locale = crate::settings::system_locale();
        let regional = cc.storage.and_then(|st| eframe::get_value::<Regional>(st, "regional")).unwrap_or_default()
            .resolved(locale.as_deref());
        Self {
            backend: Backend::default(), connected: false, login, kind: 0, db_list: false, db_kind: 0, filter: String::new(),
            objects: vec![], active: 0, next_id: 1, status: tr("Not connected").into(), status_error: None, cols: ColCache::new(), jumps: HashMap::new(), names: vec![], sources: BTreeSet::new(), compare: None, whole_reads: vec![], tablespaces: vec![], theme, inbox: Default::default(), focus_password: true, page_size, autocommit,
            open_tx: false, back: vec![], decl_from: None, tx_busy: false, close_prompt: false, close_ok: false, about: Default::default(), settings: Default::default(), regional, locale, nls_default: None, nls_applied: None, nls_pending: false, save_password, close_ask: None, file_dialog: false, blob: None, blob_encoding,
            sessions, session_owner: None, drop_table: None, diff_apply: None, bind_values, bind_ask: None, bind_values_changed: false, searches_saved: vec![], disk_looked: 0., disk_looking: false, logout_ask: false, editor_shown: None, cursor_pos: None, session_dirty: false, dirs_saved: (files::open_dir(), files::save_dir()), recycle_ask: None, recompile_ask: None, recompiling: None, recompile_errors: None, seq_edit: None, mview_edit: None, comments_edit: None,
            tabs: vec![Tab::new(0, "SQL 1".into(), "select * from dual".into(), false)],
        }
    }

    /// Wrap a handler so a finished background call posts a message and wakes the UI.
    fn cb<T>(&self, ctx: &egui::Context, f: impl FnOnce(T) -> Msg + Send + 'static) -> impl FnOnce(T) + Send + 'static {
        let (inbox, ctx) = (self.inbox.clone(), ctx.clone());
        move |v| { inbox.lock().unwrap().push(f(v)); ctx.request_repaint(); }
    }

    /// (Re)loads the table and view names for completion, and the names of the objects with a source.
    fn load_names(&self, ctx: &egui::Context) {
        let sql = format!("SELECT object_name, object_type FROM user_objects WHERE object_type IN ('TABLE', '{}') ORDER BY object_name",
            common::compare::KINDS.join("', '"));
        self.backend.run(sql, 100_000, None, true, Default::default(), self.cb(ctx, Msg::Names));
    }

    /// Runs a recycle bin object's restore or purge.
    fn recycle(&mut self, ctx: &egui::Context, a: RecycleAsk) {
        let RecycleAsk { tab, sql, purge, what, .. } = a;
        self.status = tr(if purge { "Purging…" } else { "Restoring…" }).into();
        self.backend.exec(vec![sql], self.cb(ctx, move |r| Msg::Recycled(tab, purge, what, r)));
    }

    /// Ends the connection. The tabs stay, and are kept for this login (logging in as another user puts them away and
    /// opens that user's); a password that is not to be saved is forgotten.
    fn logout(&mut self) {
        if let Some(owner) = &self.session_owner { self.sessions.insert(owner.clone(), self.session()); }
        self.session_dirty = true;
        self.blob = None;
        self.backend.disconnect();
        self.connected = false;
        self.open_tx = false;
        self.objects.clear();
        self.names.clear();
        self.sources.clear();
        self.compare = None;
        (self.recompiling, self.recompile_ask, self.recompile_errors) = (None, None, None);
        self.whole_reads.clear();
        self.cols.clear();
        self.tablespaces.clear();
        if !self.save_password { self.login.password.clear(); }
        self.focus_password = true;
        self.status = tr("Logged out").into();
        self.status_error = None;
    }

    /// Every DISK_CHECK seconds, looks at the files of the SQL tabs on a worker thread, to notice other programs
    /// changing them (see `Tab::disk_checked`).
    #[cfg(not(target_arch = "wasm32"))]
    fn look_at_files(&mut self, ctx: &egui::Context) {
        let files: Vec<_> = self.tabs.iter().filter(|t| t.is_sql_editor())
            .filter_map(|t| Some((t.id, t.file_path.clone()?, t.disk.stamp))).collect();
        if files.is_empty() { return; }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(DISK_CHECK));
        let now = ctx.input(|i| i.time);
        if self.disk_looking || now - self.disk_looked < DISK_CHECK { return; }
        (self.disk_looked, self.disk_looking) = (now, true);
        files::check(files, self.cb(ctx, Msg::DiskChecked));
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs[i].debug.as_ref().is_some_and(|d| d.active()) { self.backend.debug_stop(); }
        self.close_cursor(self.tabs[i].id);
        self.tabs.remove(i);
        if self.tabs.is_empty() { self.add_tab(format!("SQL {}", self.next_id + 1), String::new(), false); }
        if i < self.active { self.active -= 1; }
        self.active = self.active.min(self.tabs.len() - 1);
    }

    /// The open tabs, to remember for the owner's next login.
    fn session(&self) -> Session {
        let mut s = Session::default();
        for (i, t) in self.tabs.iter().enumerate() {
            let saved = if let Some(v) = t.table_view.as_ref().filter(|v| v.is_new()) {
                // a view not created yet: its SQL, in a SQL tab
                let sql = v.sql_text().unwrap_or_default();
                Some(SavedTab::Sql { title: t.title.clone(), sql, saved_sql: String::new(), is_object: false, file_name: None, file_path: None, crlf: false })
            } else if let Some(v) = &t.table_view {
                Some(SavedTab::Object { name: v.name.clone(), view: v.view, sequence: v.seq, synonym: v.syn, link: v.link, java: v.java.map(str::to_string), mview: v.mview,
                    database: v.db.map(str::to_string), section: v.section, filter: t.filter.clone(), order: t.order })
            } else if let Some(ed) = &t.table {
                // a table being loaded is known by its title only
                let name = ed.orig.as_ref().map(|o| dict_name(&o.name))
                    .or_else(|| t.title.strip_prefix("Table: ").filter(|n| *n != "(new)").map(str::to_string));
                name.map(|name| SavedTab::TableEditor { name })
            } else if let Some(f) = &t.search {
                Some(SavedTab::SearchText { query: f.query.clone(), match_case: f.match_case })
            } else if let Some(j) = &t.job {
                j.name.clone().map(|name| SavedTab::Job { name, section: j.section })
            } else if t.diff.as_ref().is_some_and(|d| d.compared.is_some()) {
                None // made again from its file
            } else if let Some(d) = &t.diff {
                Some(SavedTab::Diff { title: t.title.clone(), text: d.text.clone(), file_path: t.file_path.clone(), crlf: t.crlf })
            } else if t.debug.is_some() {
                None
            } else {
                Some(SavedTab::Sql { title: t.title.clone(), sql: t.sql.clone(), saved_sql: t.saved_sql.clone(), is_object: t.is_object,
                    file_name: t.file_name.clone(), file_path: t.file_path.clone(), crlf: t.crlf })
            };
            if let Some(saved) = saved {
                if i == self.active { s.active = s.tabs.len(); }
                s.tabs.push(saved);
            }
        }
        s
    }

    /// On a login: the open tabs are remembered for the login they belonged to, and the new login's remembered tabs
    /// are opened. On the first login after start, tabs with typed SQL and diffs stay open too. Logging in again as the same
    /// user keeps the tabs as they are.
    fn switch_session(&mut self, ctx: &egui::Context) {
        let key = session_key(&self.login);
        if self.session_owner.as_deref() == Some(key.as_str()) { return; }
        let first = match self.session_owner.take() {
            Some(old) => { let s = self.session(); self.sessions.insert(old, s); false }
            None => true,
        };
        let Some(s) = self.sessions.get(&key).cloned().filter(|s| !s.tabs.is_empty() || !first) else {
            self.session_owner = Some(key);
            return;
        };
        // the tabs that go: their cursors and debug sessions end
        let keep: Vec<bool> = self.tabs.iter().map(|t| first && (t.diff.as_ref().is_some_and(|d| d.compared.is_none()) || t.search.is_none() && t.unsaved().iter().any(|u| u == tr("typed SQL")))).collect();
        let mut i = 0;
        self.tabs.retain(|t| {
            let k = keep[i];
            i += 1;
            if !k {
                if t.debug.as_ref().is_some_and(|d| d.active()) { self.backend.debug_stop(); }
                if self.blob.as_ref().is_some_and(|b| b.cursor == t.id) { self.blob = None; }
                self.backend.close(t.id);
            }
            k
        });
        let kept = self.tabs.len();
        self.restore_session(ctx, &s);
        if self.tabs.is_empty() { self.add_tab(format!("SQL {}", self.next_id + 1), String::new(), false); }
        self.active = (kept + s.active).min(self.tabs.len() - 1);
        self.session_owner = Some(key);
    }

    /// Opens a remembered session's tabs after the open ones.
    fn restore_session(&mut self, ctx: &egui::Context, s: &Session) {
        for saved in &s.tabs {
            match saved.clone() {
                SavedTab::Sql { title, sql, saved_sql, is_object, file_name, file_path, crlf } => {
                    self.add_tab(title, sql, is_object);
                    let t = self.tabs.last_mut().unwrap();
                    (t.saved_sql, t.file_name, t.file_path, t.crlf) = (saved_sql, file_name, file_path, crlf);
                }
                SavedTab::Object { name, view, sequence, synonym, link, java, mview, database, section, filter, order } => {
                    let java = java.as_deref().and_then(|k| ["JAVA CLASS", "JAVA RESOURCE"].into_iter().find(|j| *j == k));
                    let db = database.as_deref().and_then(|k| DB_KINDS.iter().copied().find(|d| *d == k));
                    if let Some(k) = db { self.open_database_object(name, k) }
                    else if let Some(k) = java { self.open_java(name, k) }
                    else if sequence { self.open_sequence(name) } else if synonym { self.open_synonym(name) } else if link { self.open_link(name) } else if mview { self.open_mview(name) } else { self.open_table_view(name, view) }
                    let t = &mut self.tabs[self.active];
                    if let Some(v) = &mut t.table_view { v.section = section; }
                    t.restored_shape = !filter.trim().is_empty() || order.is_some();
                    (t.filter, t.order) = (filter, order);
                }
                SavedTab::TableEditor { name } => self.open_table_editor(ctx, Some(name)),
                SavedTab::Search | SavedTab::SearchText { .. } => {
                    self.add_tab(tr("Search in source").into(), String::new(), false);
                    let mut f = SourceSearch::new();
                    if let SavedTab::SearchText { query, match_case } = saved { (f.query, f.match_case) = (query.clone(), *match_case); }
                    self.tabs.last_mut().unwrap().search = Some(f);
                }
                SavedTab::Job { name, section } => {
                    self.open_job(Some(name));
                    if let Some(j) = &mut self.tabs[self.active].job { j.section = section; }
                }
                SavedTab::Diff { title, text, file_path, crlf } => if let Some(d) = DiffView::parse(&text) {
                    self.add_tab(title, String::new(), false);
                    let t = self.tabs.last_mut().unwrap();
                    (t.diff, t.file_path, t.crlf) = (Some(d), file_path, crlf);
                },
            }
        }
    }

    /// Reads the database's sources of the objects a tab's text creates, to compare them (see `compared`).
    fn start_compare(&mut self, ctx: &egui::Context, tab: u64) {
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else {
            self.status = tr("The editor compared here is closed").into();
            return;
        };
        let schema = schema_of(&self.login.user);
        let objects: Vec<_> = common::compare::units(&t.sql).into_iter().map(|u| {
            let there = in_database(&self.sources, &schema, &u);
            let (line, text) = (t.sql[..u.at.start].matches('\n').count() + 1, t.sql[u.at.clone()].to_string());
            (u, line, text, if there { None } else { Some(String::new()) })
        }).collect();
        if objects.iter().all(|o| o.3.is_some()) {
            self.status = tr("The database has none of the objects of this text").into();
            return;
        }
        self.next_id += 1;
        let id = self.next_id;
        for (k, (u, ..)) in objects.iter().enumerate().filter(|(_, o)| o.3.is_none()) {
            // (DBMS_METADATA gives a PACKAGE or TYPE with its body)
            let kind = match u.kind { "PACKAGE" => "PACKAGE SPEC", "TYPE" => "TYPE SPEC", k => k };
            self.backend.source(ObjReq { kind: kind.into(), name: u.name.clone() }, self.cb(ctx, move |r| Msg::CompareSource(id, k, r)));
        }
        self.compare = Some(Compare { id, tab, file: t.file_name.clone().unwrap_or_else(|| t.title.clone()), objects });
        self.status = tr("Reading the source in the database…").into();
        self.status_error = None;
    }

    /// Reads the sources of the objects the diff in tab `i` changes, once, to show each of them whole with the diff's
    /// changes made (see `show_whole`). An object is the one a file's CREATE line or name tells (`HR.CALC_BONUS.prc`,
    /// `a/db/calc_bonus.sql`), and only one this schema has; nothing happens until the names of its objects are known.
    fn read_whole(&mut self, ctx: &egui::Context, i: usize) {
        if !self.connected || self.sources.is_empty() { return; }
        let Some(d) = self.tabs.get_mut(i).and_then(|t| t.diff.as_mut()).filter(|d| d.compared.is_none() && !d.whole_asked) else { return };
        d.whole_asked = true;
        let objects: Vec<_> = diff_objects(d, &self.sources).into_iter().map(|(kind, name, hunks)| (kind, name, hunks, None)).collect();
        if objects.is_empty() { return; }
        self.next_id += 1;
        let (id, tab) = (self.next_id, self.tabs[i].id);
        for (k, (kind, name, _, _)) in objects.iter().enumerate() {
            let req = ObjReq { kind: crate::diff_apply::source_kind(kind).into(), name: name.clone() };
            self.backend.source(req, self.cb(ctx, move |r| Msg::WholeSource(id, k, r)));
        }
        self.whole_reads.push(WholeRead { id, tab, objects });
    }

    /// The sources a diff tab's objects were read: its diff's changes are made in them, and the tab shows them whole.
    fn show_whole(&mut self) {
        let Some(k) = self.whole_reads.iter().position(|w| w.objects.iter().all(|o| o.3.is_some())) else { return };
        let w = self.whole_reads.remove(k);
        let (whole, note) = whole_view(w.objects.into_iter().map(|(kind, name, hunks, src)| (kind, name, hunks, src.unwrap())).collect());
        // (the tab may have been closed, or given another diff, meanwhile)
        let Some(d) = self.tabs.iter_mut().find(|t| t.id == w.tab).and_then(|t| t.diff.as_mut()).filter(|d| d.whole_asked && d.whole.is_none()) else { return };
        d.whole_note = note;
        if let Some(v) = whole { (d.whole, d.show_whole) = (Some(Box::new(v)), true); }
    }

    /// The sources are read: shows them next to the text's, in the tab of its last comparison or in a new one.
    fn show_compared(&mut self) {
        let Some(c) = self.compare.take_if(|c| c.objects.iter().all(|o| o.3.is_some())) else { return };
        let objects = c.objects.iter().map(|(u, line, text, db)| {
            let db = db.as_deref().unwrap_or_default();
            let name = format!("{} {}", u.kind, u.name);
            let left = if db.is_empty() { trf!("{}: not in the database", name) } else { name };
            (left, c.file.clone(), common::compare::compare(db, text, *line))
        }).collect();
        let mut d = DiffView::compared(c.tab, objects);
        match self.tabs.iter().position(|t| t.diff.as_ref().is_some_and(|d| d.compared == Some(c.tab))) {
            Some(i) => {
                if let Some(old) = &self.tabs[i].diff { d.keep_place(old); }
                self.active = i;
            }
            None => self.add_tab(trf!("Compare: {}", c.file), String::new(), false),
        }
        self.tabs[self.active].diff = Some(d);
        self.status = trf!("{} compared with the database", c.file);
    }

    /// Opens the source a diff was applied to in the object's editor tab, not compiled yet, at the first change.
    fn open_patched(&mut self, ctx: &egui::Context) {
        let Some(d) = self.diff_apply.take() else { return };
        dialog_closed(ctx);
        let Some(p) = d.patched() else { return };
        let (kind, name) = d.object();
        let title = format!("{kind}: {name}");
        match self.tabs.iter().position(|t| t.title == title && t.is_sql_editor()) {
            Some(i) => self.active = i,
            None => self.add_tab(title, String::new(), true),
        }
        let t = &mut self.tabs[self.active];
        (t.sql, t.saved_sql, t.is_object) = (p.text.clone(), p.before.clone(), true);
        t.compile_errors.clear();
        t.status = tr("Changed by the diff and not compiled yet: check it, then press F5").into();
        let starts = line_starts(&t.sql);
        let at = starts[p.line.min(starts.len() - 1)].1; // (lines removed at the end: there is none after them)
        t.find.select = Some((at, at));
    }

    /// Opens the structure editor of a table (its dictionary name), or of a new table.
    /// Sets the session's language and territory to the ones in the settings (the database's own where empty), when
    /// they differ from what it has.
    fn apply_nls(&mut self, ctx: &egui::Context) {
        let (Some(default), true) = (self.nls_default.clone(), self.connected) else { return };
        let pick = |v: &str, d: String| { let v = v.trim().to_uppercase(); if v.is_empty() { d } else { v } };
        let target = (pick(&self.regional.nls_language, default.0), pick(&self.regional.nls_territory, default.1));
        if self.nls_applied.as_ref() == Some(&target) {
            self.nls_pending = false; // (the database's own are the ones wanted)
            return;
        }
        if ![&target.0, &target.1].iter().all(|n| common::regional::valid_nls_name(n)) {
            set_error(&mut self.status, &mut self.status_error,
                trf!("Language and territory not set: \"{}\" / \"{}\" are not valid names", target.0, target.1));
            self.nls_applied = Some(target);
            self.nls_pending = false;
            return;
        }
        let sql = format!("ALTER SESSION SET NLS_LANGUAGE = {} NLS_TERRITORY = {}",
            common::sql::literal(&target.0), common::sql::literal(&target.1));
        self.backend.run(sql, 1, None, self.autocommit, Default::default(), self.cb(ctx, move |r| Msg::NlsApplied(target, r)));
    }

    /// Runs a view's edited SQL (CREATE OR REPLACE VIEW …) for the tab `id`.
    fn apply_view(&mut self, ctx: &egui::Context, id: u64, sent: String) {
        let sql = common::sql::split_comments(&sent).0.to_string();
        self.backend.run(sql, self.page_size, None, self.autocommit, Default::default(), self.cb(ctx, move |r| Msg::ViewApplied(id, sent, r)));
    }

    /// A view's SQL `sent` has been run (`r`), and then the statements for its comments (`comments`: why they failed).
    fn view_applied(&mut self, ctx: &egui::Context, id: u64, sent: String, r: Result<RunOut, String>, comments: Option<String>) {
        let shown = |e: String| if common::is_cancelled(&e) { tr("Cancelled").to_string() } else { e };
        let r = r.map_err(shown).map(|o| {
            self.open_tx = o.open_tx;
            match o.resp { RunResp::Message(m) => m, _ => "Done".to_string() }
        });
        let created = r.is_ok();
        if created {
            self.cols.clear(); // the view's columns may have changed
            self.load_names(ctx);
            self.refresh(ctx); // a new view; and what uses a changed one may be invalid now, or valid again
        }
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) else { return };
        let name = common::sql::view_name(&sent).map(|(_, n)| n);
        let Some(v) = t.table_view.as_mut() else { return };
        let new = v.is_new();
        match comments {
            Some(e) => v.comments_failed(&sent, trf!("The view is applied, but not all of its comments: {}", shown(e))),
            None => v.apply_done(sent, r),
        }
        // a new view: the tab is now the view's, with all its sections
        if let (true, true, Some(name)) = (new, created, name) {
            v.created(name.clone());
            t.sql = format!("select * from {}", common::table::display_name(&name));
            t.saved_sql = t.sql.clone();
            self.status = trf!("View {} created", common::table::display_name(&name));
            t.title = name;
        }
    }

    fn open_table_editor(&mut self, ctx: &egui::Context, name: Option<String>) {
        let title = name.as_deref().map_or("Table: (new)".to_string(), |n| format!("Table: {n}"));
        self.add_tab(title, String::new(), false);
        let t = self.tabs.last_mut().unwrap();
        t.table = Some(match &name { Some(_) => TableEditor::loading(), None => TableEditor::new_table() });
        if let Some(n) = name {
            let id = t.id;
            self.backend.table(n, self.cb(ctx, move |r| Msg::TableLoaded(id, r)));
        }
    }

    /// Runs tab `i`'s statement.
    /// Opens the BLOB viewer on a cell asked for in the grid, shows it, and reads the BLOB's parts and saves it.
    fn blob_viewer(&mut self, ctx: &egui::Context) {
        if let Some((r, c)) = ctx.data_mut(|d| d.remove_temp::<(usize, usize)>(egui::Id::unique(BLOB_REQUEST))) {
            if let Some(Tab { id, result: Some(RunResp::Rows { columns, rows, edit, types, .. }), edits, new_rows, .. }) = self.tabs.get(self.active) {
                // where an edited text is written: the table's column, in the row with this key
                let target = match edit {
                    _ if new_rows.contains(&r) => Err("Save the new row first"),
                    None => Err("To edit, select the ROWID or a unique key of a single table"),
                    Some(e) => match e.cols.get(c).cloned().flatten() {
                        None => Err("Not a column of the table"),
                        Some(col) => Ok((e.table.clone(), col, e.key.iter().map(|(i, k)| (k.clone(), rows[r][*i].clone())).collect())),
                    },
                };
                let enc = crate::blob_view::Encoding::from_name(&self.blob_encoding);
                if types.get(c) == Some(&ColKind::Clob) {
                    // a CLOB's text is in the grid (with an unsaved edit of the cell, that)
                    let text = edits.get(&(r, c)).unwrap_or(&rows[r][c]).clone();
                    self.blob = Some(crate::blob_view::BlobView::new_text(*id, r, c, columns[c].clone(), text, target).with_default(enc));
                } else if let Some(size) = rows.get(r).and_then(|row| row.get(c)).map(|s| s.as_ref().and_then(|s| s.parse().ok())) {
                    self.blob = Some(crate::blob_view::BlobView::new(*id, r, c, columns[c].clone(), size, target, enc));
                }
            }
        }
        let Some(v) = self.blob.as_mut() else { return };
        v.show(ctx);
        if v.closed { self.blob = None; return; }
        let (read, save, write) = (v.next_read(), v.take_save(), v.take_write(self.autocommit));
        let (cell, ask) = ((v.cursor, v.row, v.col), v.take_ask().filter(|_| !self.file_dialog));
        if let Some(e) = v.take_default() {
            self.blob_encoding = e.name().to_string();
            self.status = trf!("BLOB texts that are not UTF-8 now open as {}", e.name());
        }
        if let Some(req) = write {
            let (id, row, col) = (req.cursor, req.row, req.col);
            self.backend.lob_write(req, self.cb(ctx, move |r| Msg::LobWritten(id, row, col, r)));
        }
        if let Some(req) = read {
            let (id, row, col) = (req.cursor, req.row, req.col);
            self.backend.lob(req, self.cb(ctx, move |r| Msg::Lob(id, row, col, r)));
        }
        if let Some(ask) = ask {
            self.file_dialog = cfg!(not(target_arch = "wasm32"));
            files::open_bytes(ask == crate::blob_view::Ask::Content, common::LOB_WRITE_MAX, self.cb(ctx, move |r| Msg::BlobFile(cell, ask, r)));
        }
        if let Some((name, bytes)) = save { files::save_bytes(name, bytes, self.cb(ctx, Msg::BlobSaved)); }
    }

    /// Closes a result tab's cursor, and the BLOB viewer showing one of its cells.
    fn close_cursor(&mut self, id: u64) {
        if self.blob.as_ref().is_some_and(|b| b.cursor == id) { self.blob = None; }
        self.backend.close(id);
    }

    fn run_tab(&mut self, ctx: &egui::Context, i: usize) {
        // the new result replaces the cursor and the BLOBs it kept
        if self.blob.as_ref().is_some_and(|b| b.cursor == self.tabs[i].id) { self.blob = None; }
        let t = &mut self.tabs[i];
        t.status = tr("Running…").into();
        t.stale = false;
        // what it prints with DBMS_OUTPUT is shown in the results panel of a SQL tab
        let output = t.is_sql_editor() && !t.is_object;
        t.fetching = false;
        t.run_started = Some(ctx.input(|i| i.time));
        // the sort column by its position in the wrapping query (SELECT * keeps the result's columns)
        let order = t.order.map_or(String::new(), |(c, desc)| format!("{} {}", c + 1, if desc { "DESC" } else { "ASC" }));
        let (id, sql, filter) = (t.id, t.run_text.clone().unwrap_or_else(|| t.sql.clone()), t.filter.clone());
        // bind variables get the values entered for them (asked before the run), NULL when there are none
        let binds = crate::bind_dialog::binds(common::sql::bind_names(&sql), &self.bind_values, &self.regional);
        let req = RunReq { sql, binds, page: self.page_size, cursor: Some(id), autocommit: self.autocommit, filter, order, output };
        self.backend.run_req(req, self.cb(ctx, move |r| Msg::Run(id, r)));
    }

    /// Runs an editor tab's statement: Run (F5, Ctrl+Enter) the one at the cursor, Run script (Shift+F5, `script`) all
    /// of them, one after another. Text with one statement runs as it is either way. First asks for the values of bind
    /// variables, if there are any.
    fn start_run(&mut self, ctx: &egui::Context, i: usize, script: bool, asked: bool) {
        let t = &self.tabs[i];
        // (a database object's source is compiled whole: a package body's procedures are no statements of a script)
        let parts = if t.is_object { vec![] } else { common::sql::split_script(&t.sql) };
        let script = script && parts.len() > 1;
        // (a single statement after SQL*Plus's SET SERVEROUTPUT ON, which is not one, is run alone too)
        let one = (!script && (parts.len() > 1 || parts.first().is_some_and(|r| common::sql::sets_serveroutput(&t.sql[..r.start])))).then(|| {
            let cursor = TextEditState::load(ctx, egui::Id::unique(("editor", t.id))).and_then(|s| s.cursor.char_range())
                .map_or(0, |r| byte_at(&t.sql, r.primary.index.0));
            common::sql::statement_at(&t.sql, cursor).map(|r| (r.start, t.sql[r].to_string()))
        }).flatten();
        let texts: Vec<&str> = match &one {
            Some((_, s)) => vec![s.as_str()],
            None if script => parts.iter().map(|r| &t.sql[r.clone()]).collect(),
            None => vec![t.sql.as_str()],
        };
        let mut names: Vec<String> = vec![];
        for n in texts.iter().flat_map(|s| common::sql::bind_names(s)) {
            if !names.iter().any(|m| m.eq_ignore_ascii_case(&n)) { names.push(n); }
        }
        if !asked && !names.is_empty() {
            self.bind_ask = Some(crate::bind_dialog::BindAsk::new(t.id, names, &self.bind_values, script));
            return;
        }
        if script {
            // (a unit's compile errors are put on the lines of the text: where its source starts there)
            let stmts = parts.iter().map(|r| {
                let unit = common::sql::created_unit(&t.sql[r.clone()]).map(|u| common::sql::line_col(&t.sql, r.start + u.at));
                (t.sql[r.clone()].to_string(), t.sql[..r.start].matches('\n').count() + 1, unit)
            }).collect();
            let t = &mut self.tabs[i];
            t.compile_errors.clear();
            t.script = Some(Script { stmts, next: 0, started: ctx.input(|i| i.time), ddl: false });
            t.log.clear();
            t.result = None;
            t.status_error = None;
            t.run_text = None;
            t.grid_shown = true;
            self.script_step(ctx, i);
            return;
        }
        // a different query starts without the previous one's filter
        let t = &mut self.tabs[i];
        let at = one.as_ref().map_or(0, |o| o.0);
        let run = one.map_or_else(|| t.sql.clone(), |o| o.1);
        t.run_text = Some(run.clone());
        t.unit_at = common::sql::created_unit(&run).map(|u| common::sql::line_col(&t.sql, at + u.at));
        t.compile_errors.clear();
        if run != t.last_run_sql { t.filter.clear(); t.order = None; }
        t.last_run_sql = run;
        t.log.clear();
        self.run_tab(ctx, i);
    }

    /// A statement's result, apart from what it printed with DBMS_OUTPUT: one that failed after printing is an error like
    /// any other.
    fn ran(&mut self, r: Result<RunOut, String>) -> (Result<RunResp, String>, crate::run_log::Printed) {
        match r {
            Ok(o) => {
                self.open_tx = o.open_tx;
                (match o.resp { RunResp::Failed(e) => Err(e), resp => Ok(resp) }, crate::run_log::Printed { lines: o.output, cut: o.output_cut, error: o.output_error })
            }
            Err(e) => (Err(e), Default::default()),
        }
    }

    /// The transaction (or a part of it) was rolled back: the grids whose changes were saved in it show what is no longer
    /// in the database.
    fn rolled_back(&mut self) {
        for t in self.tabs.iter_mut().filter(|t| t.saved_in_tx) {
            t.stale = true;
            if t.grid_edited() {
                let m = tr("Rolled back: this grid still shows the values saved before. It is read again once you save or revert your changes.");
                set_error(&mut t.status, &mut t.status_error, m.into());
            }
        }
    }

    /// Runs the queries of the grids that show rolled back changes again (see `rolled_back`), but not over changes that
    /// are not saved yet.
    fn reload_stale(&mut self, ctx: &egui::Context) {
        // (nothing saved can be rolled back any more)
        if !self.open_tx { for t in &mut self.tabs { t.saved_in_tx = false; } }
        // (a script goes on first: its next statements may change the data again)
        if !self.connected || self.tabs.iter().any(|t| t.script.is_some()) { return; }
        for i in 0..self.tabs.len() {
            let t = &mut self.tabs[i];
            if !t.stale { continue; }
            if !matches!(t.result, Some(RunResp::Rows { .. })) && t.run_started.is_none() { t.stale = false; continue; }
            let viewer = self.blob.as_ref().is_some_and(|b| b.cursor == t.id && b.edited());
            if t.grid_edited() || t.saving || t.run_started.is_some() || viewer { continue; }
            self.run_tab(ctx, i);
        }
    }

    /// Runs the next statement of tab `i`'s script.
    fn script_step(&mut self, ctx: &egui::Context, i: usize) {
        let page = self.page_size;
        let t = &mut self.tabs[i];
        let Some(s) = &t.script else { return };
        let (sql, n) = (s.stmts[s.next].0.clone(), s.stmts.len());
        t.status = trf!("Running statement {} of {}…", s.next + 1, n);
        t.run_started = Some(ctx.input(|i| i.time));
        let id = t.id;
        let binds = crate::bind_dialog::binds(common::sql::bind_names(&sql), &self.bind_values, &self.regional);
        let req = RunReq { sql, binds, page, cursor: None, autocommit: self.autocommit, filter: String::new(), order: String::new(), output: true };
        self.backend.run_req(req, self.cb(ctx, move |r| Msg::ScriptStep(id, r)));
    }

    /// Opens a table's or view's Columns / Data / SQL tab, or shows it if it is open already.
    fn open_table_view(&mut self, name: String, view: bool) {
        if let Some(i) = self.tabs.iter().position(|t| t.table_view.as_ref().is_some_and(|v| v.name == name)) {
            self.active = i;
            return;
        }
        let shown = common::table::display_name(&name);
        // a table's ROWID makes the rows editable; the grid hides it, and the alias keeps the Filter bar's wrapped
        // query valid. A view's rows are only read.
        let sql = if view { format!("select * from {shown}") } else { format!("select t.rowid as rustora_rowid, t.* from {shown} t") };
        self.add_tab(name.clone(), sql, false);
        let t = self.tabs.last_mut().unwrap();
        t.hidden_cols = if view { 0 } else { 1 };
        t.table_view = Some(TableView::new(name, view));
    }

    /// Opens a materialized view's tab (Columns, Data, Details, SQL), or shows it if it is open already.
    fn open_mview(&mut self, name: String) {
        if let Some(i) = self.tabs.iter().position(|t| t.table_view.as_ref().is_some_and(|v| v.mview && v.name == name)) {
            self.active = i;
            return;
        }
        let sql = format!("select * from {}", common::table::display_name(&name));
        self.add_tab(name.clone(), sql, false);
        self.tabs.last_mut().unwrap().table_view = Some(TableView::mview(name));
    }

    /// Opens a Java class's or resource's (`kind`) Details / SQL tab, or shows it if it is open already.
    fn open_java(&mut self, name: String, kind: &'static str) {
        if let Some(i) = self.tabs.iter().position(|t| t.table_view.as_ref().is_some_and(|v| v.java == Some(kind) && v.name == name)) {
            self.active = i;
            return;
        }
        self.add_tab(name.clone(), String::new(), false);
        self.tabs.last_mut().unwrap().table_view = Some(TableView::java(name, kind));
    }

    /// Opens a database link's Details / SQL tab, or shows it if it is open already.
    fn open_link(&mut self, name: String) {
        if let Some(i) = self.tabs.iter().position(|t| t.table_view.as_ref().is_some_and(|v| v.link && v.name == name)) {
            self.active = i;
            return;
        }
        self.add_tab(name.clone(), String::new(), false);
        self.tabs.last_mut().unwrap().table_view = Some(TableView::link(name));
    }

    /// Opens the Details / SQL tab of one of the database's objects (`kind` from DB_KINDS), or shows it if it is open
    /// already. A recycle bin entry (`ORIGINAL · TYPE · BIN$…`) is titled with its original name.
    fn open_database_object(&mut self, name: String, kind: &'static str) {
        if let Some(i) = self.tabs.iter().position(|t| t.table_view.as_ref().is_some_and(|v| v.db == Some(kind) && v.name == name)) {
            self.active = i;
            return;
        }
        let title = if kind == "RECYCLE BIN" { format!("{} ({})", name.split(" · ").next().unwrap_or(&name), tr("dropped")) } else { name.clone() };
        self.add_tab(title, String::new(), false);
        self.tabs.last_mut().unwrap().table_view = Some(TableView::database(name, kind));
    }

    /// Opens a synonym's Details / SQL tab, or shows it if it is open already.
    fn open_synonym(&mut self, name: String) {
        if let Some(i) = self.tabs.iter().position(|t| t.table_view.as_ref().is_some_and(|v| v.syn && v.name == name)) {
            self.active = i;
            return;
        }
        self.add_tab(name.clone(), String::new(), false);
        self.tabs.last_mut().unwrap().table_view = Some(TableView::synonym(name));
    }

    /// Opens a sequence's Details / SQL tab, or shows it if it is open already.
    fn open_sequence(&mut self, name: String) {
        if let Some(i) = self.tabs.iter().position(|t| t.table_view.as_ref().is_some_and(|v| v.seq && v.name == name)) {
            self.active = i;
            return;
        }
        self.add_tab(name.clone(), String::new(), false);
        self.tabs.last_mut().unwrap().table_view = Some(TableView::sequence(name));
    }

    /// Opens a Scheduler job's tab (its dictionary name), or shows it if it is open already; None: a new job.
    fn open_job(&mut self, name: Option<String>) {
        if let Some(i) = name.as_ref().and_then(|n| self.tabs.iter().position(|t| t.job.as_ref().is_some_and(|j| j.name.as_ref() == Some(n)))) {
            self.active = i;
            return;
        }
        let v = JobView::new(name.clone());
        let sql = name.as_deref().map_or(String::new(), |n| common::scheduler::log_sql(n, true));
        self.add_tab(v.title(), sql, false);
        self.tabs.last_mut().unwrap().job = Some(v);
    }

    /// Loads the section a job's tab is showing.
    fn load_job(&mut self, ctx: &egui::Context, i: usize) {
        if !self.connected { return; }
        let id = self.tabs[i].id;
        let Some(v) = self.tabs[i].job.as_mut() else { return };
        let Some(name) = v.name.clone() else { return };
        v.loading();
        match v.section {
            job_view::Section::Details => self.backend.run(common::scheduler::details_sql(&name), 1, None, self.autocommit,
                Default::default(), self.cb(ctx, move |r| Msg::JobDetails(id, r))),
            job_view::Section::Sql => self.backend.source(ObjReq { kind: "JOB".into(), name }, self.cb(ctx, move |r| Msg::JobDdl(id, r))),
            job_view::Section::Log => {
                // the query without ERRORS / OUTPUT stays once the database has refused them
                let t = &mut self.tabs[i];
                if t.sql != common::scheduler::log_sql(&name, false) { t.sql = common::scheduler::log_sql(&name, true); }
                self.run_tab(ctx, i);
            }
        }
    }

    /// Runs a job's PL/SQL (create, change, command) for the tab `id`.
    fn job_call(&mut self, ctx: &egui::Context, id: u64, what: &str, sql: String) {
        let what = what.to_string();
        self.backend.run(sql, 1, None, self.autocommit, Default::default(), self.cb(ctx, move |r| Msg::JobDone(id, what, r)));
    }

    /// Loads the section a table's tab is showing.
    fn load_table_view(&mut self, ctx: &egui::Context, i: usize) {
        // (asked for again on the next frame: the section is not marked as loading)
        if !self.connected || self.nls_pending { return; }
        let id = self.tabs[i].id;
        let Some(v) = self.tabs[i].table_view.as_mut().filter(|v| !v.is_new()) else { return };
        v.loading();
        let (section, name, kind) = (v.section, v.name.clone(), v.kind());
        match section {
            table_view::Section::Columns => self.backend.table(name, self.cb(ctx, move |r| Msg::TableViewColumns(id, r))),
            table_view::Section::Sql => {
                let req = ObjReq { kind: kind.into(), name };
                self.backend.source(req, self.cb(ctx, move |r| Msg::TableViewDdl(id, r)));
            }
            table_view::Section::Triggers => self.backend.triggers(name, self.cb(ctx, move |r| Msg::TableViewTriggers(id, r))),
            table_view::Section::Details => {
                let req = ObjReq { kind: kind.into(), name };
                self.backend.details(req, self.cb(ctx, move |r| Msg::TableViewDetails(id, r)));
            }
            table_view::Section::Data => self.run_tab(ctx, i),
        }
    }

    fn debug_tab(&mut self, id: u64) -> Option<&mut DebugTab> {
        self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.debug.as_mut())
    }

    fn add_tab(&mut self, title: String, sql: String, is_object: bool) {
        self.tabs.push(Tab::new(self.next_id, title, sql, is_object));
        self.next_id += 1;
        self.active = self.tabs.len() - 1;
    }

    /// The type of the objects the browser lists.
    fn kind_name(&self) -> &'static str { if self.db_list { DB_KINDS[self.db_kind] } else { KINDS[self.kind] } }

    /// Compiles an object again; asks first when that would commit an open transaction.
    fn recompile(&mut self, ctx: &egui::Context, kind: String, name: String, asked: bool) {
        if self.recompiling.is_some() { return; }
        if self.open_tx && !asked { self.recompile_ask = Some((kind, name)); return; }
        self.recompiling = Some(format!("{kind} {name}"));
        let b = ObjReq { kind: kind.clone(), name: name.clone() };
        self.backend.recompile(b, self.cb(ctx, move |r| Msg::Recompiled(kind, name, r)));
    }

    /// An object was compiled again: it is valid now; or its source opens with the errors marked (a view's or another
    /// object's, which have no place in a source, are told in the status bar).
    fn recompiled(&mut self, ctx: &egui::Context, kind: String, name: String, r: Result<Recompiled, String>) {
        if self.recompiling.take().is_none() { return; } // (logged out meanwhile)
        self.open_tx = false; // DDL commits, even when it fails
        self.refresh(ctx); // (what uses it may have changed too)
        let what = format!("{kind} {name}");
        let r = match r {
            Ok(r) => r,
            Err(e) if common::is_cancelled(&e) => { self.status = tr("Cancelled").into(); return; }
            Err(e) => { set_error(&mut self.status, &mut self.status_error, format!("{what}: {}", crate::i18n::tr_msg(&e))); return; }
        };
        // the object's source, if it is open; with changes of its own, the errors would be marked in other places
        let title = format!("{kind}: {name}");
        let tab = self.tabs.iter().position(|t| t.title == title && t.is_sql_editor() && t.is_object);
        if !r.invalid {
            self.status = trf!("{} compiled: it is valid now", what);
            if let Some(i) = tab { self.tabs[i].compile_errors.clear(); }
            return;
        }
        let in_source = !r.errors.is_empty() && kind != "VIEW" && common::compare::KINDS.contains(&kind.as_str());
        let m = match r.errors.iter().find(|e| !e.warning) {
            Some(e) if !in_source => trf!("{} is still invalid: {}", what, e.text),
            _ => trf!("{} is still invalid", what),
        };
        set_error(&mut self.status, &mut self.status_error, m);
        if !in_source { return; }
        match tab {
            Some(i) => {
                self.active = i;
                if !self.tabs[i].sql_changed() { self.tabs[i].mark_errors(&r.errors); }
            }
            None => {
                self.recompile_errors = Some((kind.clone(), name.clone(), r.errors));
                let b = ObjReq { kind: kind.clone(), name: name.clone() };
                self.backend.source(b, self.cb(ctx, move |r| Msg::Source(kind, name, r)));
            }
        }
    }

    fn refresh(&self, ctx: &egui::Context) {
        let b = ObjReq { kind: self.kind_name().into(), name: String::new() };
        self.backend.objects(b, self.cb(ctx, Msg::Objects));
    }

    fn handle(&mut self, ctx: &egui::Context, m: Msg) {
        match m {
            Msg::Connected(Ok(())) => {
                self.connected = true;
                self.open_tx = false;
                self.status = tr("Connected").into();
                // a working password is saved (or a saved one forgotten) only once it has been accepted
                let l = &self.login;
                if self.save_password {
                    if let Err(e) = secrets::store(&l.user, &l.connect_string, &l.password) {
                        set_error(&mut self.status, &mut self.status_error, trf!("Connected; the password could not be saved: {}", e));
                    }
                } else if secrets::AVAILABLE {
                    secrets::forget(&l.user, &l.connect_string);
                }
                self.cols.clear();
                // the language and territory from the settings, once the database's own are known
                (self.nls_default, self.nls_applied, self.nls_pending) = (None, None, true);
                self.backend.run("SELECT (SELECT value FROM nls_session_parameters WHERE parameter = 'NLS_LANGUAGE'), \
                    (SELECT value FROM nls_session_parameters WHERE parameter = 'NLS_TERRITORY') FROM dual".into(),
                    1, None, self.autocommit, Default::default(), self.cb(ctx, Msg::NlsDefault));
                self.switch_session(ctx);
                self.refresh(ctx);
                self.backend.run("SELECT tablespace_name FROM user_tablespaces ORDER BY 1".into(), 10_000, None, true, Default::default(), self.cb(ctx, Msg::Tablespaces));
                self.load_names(ctx);
            }
            // A failed lookup is cached as "no columns" so it is not retried on every keystroke.
            Msg::Columns(table, r) => { self.cols.insert(table, Some(r.unwrap_or_default())); }
            Msg::Objects(Ok(v)) => self.objects = v,
            Msg::Source(kind, name, Ok(r)) => {
                let jump = self.jumps.remove(&(kind.clone(), name.clone()));
                self.add_tab(format!("{kind}: {name}"), r.text, true);
                if let Some((.., errors)) = self.recompile_errors.take_if(|(k, n, _)| *k == kind && *n == name) {
                    self.tabs.last_mut().unwrap().mark_errors(&errors);
                }
                if let Some((q, case, line)) = jump { self.tabs.last_mut().unwrap().find.jump(q, case, line); }
            }
            // (not the answer to a dialog cancelled meanwhile)
            Msg::DiffSource(name, r) => if let Some(d) = self.diff_apply.as_mut().filter(|d| d.waits_for(&name)) { d.read(r.map(|s| s.text)); },
            // (not for a comparison started before the last one)
            Msg::CompareSource(id, k, r) => if let Some(c) = self.compare.as_mut().filter(|c| c.id == id) {
                match r {
                    Ok(s) => { c.objects[k].3 = Some(s.text); self.show_compared(); }
                    Err(e) => {
                        let u = &c.objects[k].0;
                        let e = format!("{} {}: {}", u.kind, u.name, crate::i18n::tr_msg(&e));
                        self.compare = None;
                        set_error(&mut self.status, &mut self.status_error, e);
                    }
                }
            },
            Msg::WholeSource(id, k, r) => if let Some(w) = self.whole_reads.iter_mut().find(|w| w.id == id) {
                w.objects[k].3 = Some(r.map(|s| s.text));
                self.show_whole();
            },
            Msg::DiffSourceSaved(r) => {
                self.file_dialog = false;
                match r {
                    Ok(Some(f)) => {
                        self.open_patched(ctx);
                        self.status = trf!("Saved {}", f.path.as_deref().unwrap_or(&f.name));
                    }
                    Ok(None) => {} // the file dialog was cancelled: back in this one
                    Err(e) => if let Some(d) = self.diff_apply.as_mut() { d.error = Some(crate::i18n::tr_msg(&e)); },
                }
            }
            Msg::DebugTemplate(id, r) => if let Some(d) = self.debug_tab(id) { d.loaded(r) },
            Msg::DebugStopped(id, run, r) => if let Some(d) = self.debug_tab(id) { d.stopped(run, r) },
            Msg::DebugValues(id, r) => if let Some(d) = self.debug_tab(id) { d.values(r) },
            Msg::DebugBreak(id, r) => if let (Some(d), Err(e)) = (self.debug_tab(id), r) { d.warn(e) },
            Msg::FileOpened(r) => {
                self.file_dialog = false; // (the folder it was in is written to disk at the end of the frame)
                match r {
                    Ok(Some(f)) => {
                        // a diff is shown before / after (as text when it has no changes in the unified format)
                        let diff = if diff_view::is_diff_name(&f.name) { DiffView::parse(&f.text) } else { None };
                        // a file already open in a tab is shown there, with any edits it has; a diff as it is now
                        let open = f.path.as_ref().and_then(|p| self.tabs.iter().position(|t| t.file_path.as_ref() == Some(p) && t.diff.is_some() == diff.is_some()));
                        match open {
                            Some(i) => {
                                self.active = i;
                                if diff.is_some() {
                                    (self.tabs[i].diff, self.tabs[i].crlf) = (diff, f.crlf);
                                    self.read_whole(ctx, i);
                                }
                            }
                            None if diff.is_some() => {
                                self.add_tab(f.name.clone(), String::new(), false);
                                let t = self.tabs.last_mut().unwrap();
                                (t.diff, t.file_path, t.crlf) = (diff, f.path, f.crlf);
                                self.read_whole(ctx, self.active);
                            }
                            None => {
                                self.add_tab(f.name.clone(), f.text, false);
                                let t = self.tabs.last_mut().unwrap();
                                t.disk.text = Some(t.sql.clone());
                                t.file_name = Some(f.name.clone());
                                t.file_path = f.path;
                                t.crlf = f.crlf;
                            }
                        }
                        self.status = trf!("Opened {}", f.name);
                    }
                    Ok(None) => {}
                    Err(e) => set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e)),
                }
            }
            Msg::Lob(cursor, row, col, r) => {
                if let Some(v) = self.blob.as_mut().filter(|v| (v.cursor, v.row, v.col) == (cursor, row, col)) { v.chunk(r); }
            }
            Msg::LobWritten(cursor, row, col, r) => {
                let ok = r.as_ref().ok().copied();
                if let Err(e) = &r { set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(e)); }
                let mut text = None;
                if let Some(v) = self.blob.as_mut().filter(|v| (v.cursor, v.row, v.col) == (cursor, row, col)) {
                    v.written(r);
                    text = v.clob_text();
                }
                if let Some(w) = ok {
                    self.open_tx = w.open_tx;
                    // the grid shows the new size of a BLOB, the new text of a CLOB (which replaces an unsaved edit)
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == cursor) {
                        if let Some(RunResp::Rows { rows, types, .. }) = t.result.as_mut() {
                            let clob = types.get(col) == Some(&ColKind::Clob);
                            let value = if clob { text } else { Some(w.size.to_string()) };
                            if let (Some(cell), Some(v)) = (rows.get_mut(row).and_then(|r| r.get_mut(col)), value) {
                                *cell = Some(v);
                                t.edits.remove(&(row, col));
                                t.saved_in_tx = w.open_tx;
                            }
                        }
                    }
                }
            }
            Msg::BlobFile(cell, ask, r) => {
                self.file_dialog = false;
                if let Some(v) = self.blob.as_mut().filter(|v| (v.cursor, v.row, v.col) == cell) {
                    match r {
                        Ok(Some((name, bytes))) => match ask {
                            crate::blob_view::Ask::Diff => v.diff_opened(name, bytes),
                            crate::blob_view::Ask::Content => v.file_opened(name, bytes),
                        },
                        Ok(None) => {}
                        Err(e) => v.failed(e),
                    }
                }
            }
            Msg::BlobSaved(r) => match r {
                Ok(Some(f)) => self.status = trf!("Saved {}", f.path.as_deref().unwrap_or(&f.name)),
                Ok(None) => {}
                Err(e) => set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e)),
            },
            Msg::FileSaved(id, text, r) => {
                self.file_dialog = false;
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    match r {
                        Ok(Some(f)) => {
                            t.saved_sql = text; // text typed while saving still counts as unsaved
                            // an object's tab keeps its title: it still is that object, and compiles as one
                            if !t.is_object { t.title = f.name.clone(); }
                            t.status = trf!("Saved {}", f.path.as_deref().unwrap_or(&f.name));
                            t.file_name = Some(f.name);
                            t.file_path = f.path;
                            // (the next look takes the file's new time and size: it holds this text)
                            t.disk = Disk { text: Some(t.saved_sql.clone()), ..Disk::default() };
                        }
                        Ok(None) => {}
                        Err(e) => set_error(&mut t.status, &mut t.status_error, crate::i18n::tr_msg(&e)),
                    }
                }
            }
            Msg::DiskChecked(found) => {
                self.disk_looking = false;
                for (id, c) in found {
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) { t.disk_checked(c); }
                }
            }
            Msg::JobDetails(id, r) => {
                let r = r.map(|o| { self.open_tx = o.open_tx; match o.resp { RunResp::Rows { rows, .. } => rows.into_iter().next(), _ => None } });
                if let Some(v) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.job.as_mut()) { v.details_loaded(r); }
            }
            Msg::JobDdl(id, r) => if let Some(v) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.job.as_mut()) {
                v.ddl_loaded(r.map(|s| s.text));
            },
            Msg::JobDone(id, what, r) => {
                let r = r.map_err(|e| if common::is_cancelled(&e) { tr("Cancelled").to_string() } else { e }).map(|o| {
                    self.open_tx = o.open_tx;
                    match o.resp { RunResp::Message(m) => m, _ => "Done".to_string() }
                });
                let ok = r.is_ok();
                let i = self.tabs.iter().position(|t| t.id == id);
                if let (Some(i), true) = (i, ok && what == common::scheduler::Command::Drop.label()) {
                    // a dropped job's tab goes
                    self.status = trf!("Job {} dropped", self.tabs[i].job.as_ref().and_then(|j| j.name.clone()).unwrap_or_default());
                    self.close_tab(i);
                } else if let Some((i, v)) = i.and_then(|i| Some((i, self.tabs[i].job.as_mut()?))) {
                    v.done(&what, r);
                    if ok {
                        let (title, name) = (v.title(), v.name.clone());
                        let t = &mut self.tabs[i];
                        t.title = title;
                        if let Some(n) = name { t.sql = common::scheduler::log_sql(&n, true); t.saved_sql = t.sql.clone(); }
                    }
                }
                if ok && self.kind_name() == "JOB" { self.refresh(ctx); }
            }
            Msg::TableViewColumns(id, r) => if let Some(v) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.table_view.as_mut()) {
                v.columns_loaded(r);
            },
            Msg::TableViewDdl(id, r) => if let Some(v) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.table_view.as_mut()) {
                v.ddl_loaded(r.map(|s| common::sql::with_comments(&s.text, &s.comments)));
            },
            Msg::TableViewDetails(id, r) => if let Some(v) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.table_view.as_mut()) {
                v.details_loaded(r.map_err(|e| crate::i18n::tr_msg(&e)));
            },
            Msg::TableViewTriggers(id, r) => if let Some(v) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.table_view.as_mut()) {
                v.triggers_loaded(r);
            },
            // the triggers are loaded again, with the new status
            Msg::TriggerSwitched(id, r) => if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                if let Some(v) = self.tabs[i].table_view.as_mut() { v.switch_done(r.map_err(|e| crate::i18n::tr_msg(&e))); }
                if self.tabs[i].table_view.as_ref().is_some_and(|v| v.section == table_view::Section::Triggers) {
                    self.load_table_view(ctx, i);
                }
            },
            Msg::ViewChecked(id, sent, name, r) => match r {
                Ok(_) => self.backend.run(format!("DROP VIEW {name}"), 1, None, self.autocommit, Default::default(),
                    self.cb(ctx, move |_| Msg::ViewCheckDropped(id, sent))),
                Err(e) => {
                    let e = if common::is_cancelled(&e) { tr("Cancelled").to_string() } else { trf!("Not applied, the view would have errors: {}", e) };
                    if let Some(v) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.table_view.as_mut()) {
                        v.apply_done(sent, Err(e));
                    }
                }
            },
            Msg::ViewCheckDropped(id, sent) => self.apply_view(ctx, id, sent),
            Msg::ViewApplied(id, sent, r) => {
                // its comments are set after it
                let v = self.tabs.iter().find(|t| t.id == id).and_then(|t| t.table_view.as_ref());
                let comments = v.filter(|_| r.is_ok()).map(|v| v.comment_statements(&sent)).unwrap_or_default();
                if comments.is_empty() {
                    self.view_applied(ctx, id, sent, r, None);
                } else {
                    self.backend.exec(comments, self.cb(ctx, move |c| Msg::ViewCommented(id, sent, r, c)));
                }
            }
            Msg::ViewCommented(id, sent, r, c) => self.view_applied(ctx, id, sent, r, c.err()),
            Msg::CommentsSet(id, r) => {
                self.open_tx = false; // DDL commits
                // (when one failed, those before it are set; the section shown is read again by itself)
                let view = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.table_view.as_mut()).map(|v| { v.commented(); v.name.clone() });
                match r {
                    Ok(_) => {
                        self.comments_edit = None;
                        dialog_closed(ctx);
                        if let Some(name) = view { self.status = trf!("Comments of view {} changed", common::table::display_name(&name)); }
                    }
                    Err(e) => if let Some((_, d)) = self.comments_edit.as_mut() {
                        d.busy = false;
                        d.error = Some(crate::i18n::tr_msg(&e).to_string());
                    },
                }
            }
            // your own tables and views open in their Columns / Data / SQL tab, as from the object browser
            Msg::Declared(Ok(d)) if d.own && (d.kind == "TABLE" || d.kind == "VIEW") => {
                if let Some(b) = self.decl_from.take() { push_back(&mut self.back, b); }
                self.status = trf!("Opened {} {}", d.kind, d.name);
                self.open_table_view(d.name, d.kind == "VIEW");
            }
            Msg::Declared(Ok(d)) => {
                if let Some(b) = self.decl_from.take() { push_back(&mut self.back, b); }
                let title = if d.own { format!("{}: {}", d.kind, d.name) } else { format!("{}: {}.{}", d.kind, d.owner, d.name) };
                self.status = trf!("Opened {} {}", d.kind, format!("{}.{}", d.owner, d.name));
                match self.tabs.iter().position(|t| t.title == title && t.is_sql_editor()) {
                    Some(i) => self.active = i,
                    // other users' objects open as plain SQL tabs: F5 must not try to compile them as the current user's
                    None => self.add_tab(title, d.text, d.own),
                }
                if let Some(m) = d.member { self.tabs[self.active].find.jump(m, false, 1); }
            }
            Msg::Declared(Err(e)) => set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e)),
            Msg::Searched(id, r) => if let Some(s) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.search.as_mut()) {
                s.done(r);
            },
            Msg::Run(id, r) => {
                let (r, output) = self.ran(r);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.log.clear();
                    t.log.output(&output);
                    if r.is_ok() && t.run_text.as_deref().is_some_and(common::sql::is_rollback) { self.rolled_back(); }
                }
                // some tables have no ROWID (external tables): when Oracle refuses it (a lost connection is no reason),
                // their Data section reads them without it, read-only
                let refused = matches!(&r, Err(e) if e.contains("ORA-") && !common::is_cancelled(e));
                // a filter or sorting restored with the session, refused: the rows again without them (once)
                let restored = self.tabs.iter_mut().position(|t| t.id == id)
                    .filter(|&i| std::mem::take(&mut self.tabs[i].restored_shape) && refused);
                let no_rowid = self.tabs.iter().position(|t| t.id == id)
                    .filter(|&i| { let t = &self.tabs[i]; refused && t.hidden_cols > 0 && t.filter.trim().is_empty() && t.order.is_none() });
                // a job's run log on a database without its ERRORS / OUTPUT columns: read again without them
                let log_retry = self.tabs.iter().position(|t| t.id == id).and_then(|i| {
                    let (t, e) = (&self.tabs[i], r.as_ref().err()?);
                    let name = t.job.as_ref()?.name.as_ref()?;
                    Some((i, common::scheduler::log_fallback(&t.sql, name, e)?))
                });
                let (now, mut ddl) = (ctx.input(|i| i.time), false);
                if let (Some(i), Err(e)) = (restored, &r) {
                    let started = self.tabs[i].run_started;
                    let t = &mut self.tabs[i];
                    let what = if t.filter.trim().is_empty() { String::new() } else { format!(" (WHERE {})", t.filter.trim()) };
                    t.shape_note = Some(trf!("The saved filter and sorting failed and were removed{}: {}", what, crate::i18n::tr_msg(e)));
                    t.filter.clear();
                    t.order = None;
                    self.run_tab(ctx, i);
                    self.tabs[i].run_started = started;
                } else if let Some((i, sql)) = log_retry {
                    let started = self.tabs[i].run_started;
                    let t = &mut self.tabs[i];
                    (t.sql, t.saved_sql) = (sql.clone(), sql);
                    self.run_tab(ctx, i);
                    self.tabs[i].run_started = started;
                } else if let Some(i) = no_rowid {
                    let started = self.tabs[i].run_started; // the time shown counts both runs
                    let t = &mut self.tabs[i];
                    t.hidden_cols = 0;
                    if let Some(v) = &t.table_view { t.sql = format!("select * from {}", common::table::display_name(&v.name)); }
                    t.saved_sql = t.sql.clone();
                    self.run_tab(ctx, i);
                    self.tabs[i].run_started = started;
                } else if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    let took = t.run_started.take().map(|s| now - s);
                    t.stop = false;
                    let r = r.map_err(|e| if common::is_cancelled(&e) { tr("Cancelled").to_string() } else { e });
                    t.edits.clear();
                    t.new_rows.clear();
                    t.deleted_rows.clear();
                    t.scroll_row = None;
                    t.cell = None;
                    t.sel = None;
                    t.selecting = false;
                    match r {
                        Ok(RunResp::Message(m)) => {
                            t.status = m;
                            t.result = None;
                            ddl = true;
                        }
                        Ok(RunResp::Compiled(errors)) => {
                            // (a unit created with compilation errors: the statement ran, the code did not compile)
                            let at = t.unit_at.unwrap_or_default();
                            t.compile_errors = errors.iter().map(|e| ErrorMark::new(e, at)).collect();
                            let (m, bad) = compile_status(&t.compile_errors);
                            if bad { set_error(&mut t.status, &mut t.status_error, m); } else { t.status = m; }
                            t.result = None;
                            if t.is_object { t.saved_sql = t.sql.clone(); } // compiled: the database has this text
                            ddl = true;
                        }
                        Ok(rows @ RunResp::Rows { .. }) => {
                            if let RunResp::Rows { rows: r, edit, more, .. } = &rows { t.status = rows_status(r.len(), *more, edit.as_ref()); }
                            if let Some(n) = t.shape_note.take() { t.status = format!("{n} · {}", t.status); }
                            t.result = Some(rows);
                            t.grid_shown = true;
                        }
                        Ok(RunResp::Failed(e)) | Err(e) => { t.shape_note = None; set_error(&mut t.status, &mut t.status_error, crate::i18n::tr_msg(&e)); t.result = None; }
                    }
                    if let Some(s) = took { t.status += &trf!(" · took {}", duration(s)); }
                }
                if ddl {
                    self.cols.clear(); // DDL may have changed table columns, or tables
                    self.load_names(ctx);
                    self.refresh(ctx); // and objects may have come or gone
                }
            }
            Msg::SeqAltered(id, name, r) => {
                self.open_tx = false; // DDL commits
                match r {
                    Ok(_) => {
                        self.seq_edit = None;
                        crate::app::dialog_closed(ctx);
                        self.status = trf!("Sequence {} changed", common::table::display_name(&name));
                        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                            let t = &mut self.tabs[i];
                            if let Some(v) = t.table_view.as_mut() { v.altered(name.clone()); }
                            t.title = name;
                            self.load_table_view(ctx, i);
                        }
                        if self.kind_name() == "SEQUENCE" { self.refresh(ctx); }
                    }
                    Err(e) => if let Some((_, d)) = self.seq_edit.as_mut() {
                        d.busy = false;
                        d.error = Some(crate::i18n::tr_msg(&e).to_string());
                    },
                }
            }
            Msg::MviewAltered(id, r) => {
                self.open_tx = false; // DDL commits
                match r {
                    Ok(_) => {
                        self.refresh(ctx); // (it may be invalid now, or valid again)
                        self.mview_edit = None;
                        crate::app::dialog_closed(ctx);
                        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                            let name = self.tabs[i].table_view.as_ref().map(|v| v.name.clone()).unwrap_or_default();
                            self.status = trf!("Materialized view {} changed", common::table::display_name(&name));
                            if let Some(v) = self.tabs[i].table_view.as_mut() { v.altered(name); }
                            self.load_table_view(ctx, i);
                        }
                    }
                    Err(e) => if let Some((_, d)) = self.mview_edit.as_mut() {
                        d.busy = false;
                        d.error = Some(crate::i18n::tr_msg(&e).to_string());
                    },
                }
            }
            Msg::Recycled(id, purge, what, r) => {
                self.open_tx = false; // DDL commits, even when it fails
                match r {
                    Ok(_) => {
                        if self.recycle_ask.take().is_some() { dialog_closed(ctx); }
                        // the entry is gone from the recycle bin: so is its tab
                        if let Some(i) = self.tabs.iter().position(|t| t.id == id) { self.close_tab(i); }
                        self.status = if purge { trf!("{} purged from the recycle bin", what) } else { trf!("Table {} restored", what) };
                        self.cols.clear();
                        self.load_names(ctx);
                        self.refresh(ctx);
                    }
                    Err(e) => match self.recycle_ask.as_mut() {
                        Some(a) => { a.busy = false; a.error = Some(crate::i18n::tr_msg(&e).to_string()); }
                        None => set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e).to_string()),
                    },
                }
            }
            Msg::LinkTested(name, r) => match r {
                Ok(o) => {
                    self.open_tx = o.open_tx;
                    self.status = trf!("Database link {} works", name);
                }
                Err(e) => set_error(&mut self.status, &mut self.status_error, trf!("Database link {} does not work: {}", name, crate::i18n::tr_msg(&e))),
            },
            Msg::ScriptStep(id, r) => {
                let now = ctx.input(|i| i.time);
                let (r, output) = self.ran(r);
                let r = r.map_err(|e| if common::is_cancelled(&e) { tr("Cancelled").to_string() } else { crate::i18n::tr_msg(&e).to_string() });
                let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
                if r.is_ok() && self.tabs[i].script.as_ref().is_some_and(|s| common::sql::is_rollback(&s.stmts[s.next].0)) { self.rolled_back(); }
                let t = &mut self.tabs[i];
                let Some(s) = t.script.as_mut() else { return };
                let took = t.run_started.take().map_or(0., |a| now - a);
                let (sql, line, unit) = &s.stmts[s.next];
                // the statement's first line, shortened
                let head: String = sql.lines().next().unwrap_or("").chars().take(70).collect();
                let head = if head.chars().count() < sql.trim_end().chars().count() { format!("{head}…") } else { head };
                let n = s.stmts.len();
                let failed = r.is_err();
                // a unit that did not compile: marked in the log, and its errors in the editor; the script goes on
                let mut bad = false;
                let what = match r {
                    Ok(RunResp::Message(m)) => { s.ddl = true; m }
                    Ok(RunResp::Compiled(errors)) => {
                        s.ddl = true;
                        let at = unit.unwrap_or((line - 1, 0));
                        let marks: Vec<ErrorMark> = errors.iter().map(|e| ErrorMark::new(e, at)).collect();
                        let m;
                        (m, bad) = compile_status(&marks);
                        t.compile_errors.extend(marks);
                        m
                    }
                    Ok(RunResp::Rows { rows, more, .. }) =>
                        if more { trf!("{}+ rows (only a count here: Run shows a query's rows)", rows.len()) } else { trf!("{} row(s)", rows.len()) },
                    Ok(RunResp::Failed(e)) | Err(e) => e,
                };
                t.log.statement(failed || bad, &trf!("{}. line {}: {} — {} ({})", s.next + 1, line, head, what, duration(took)));
                t.log.output(&output);
                s.next += 1;
                let stop = std::mem::take(&mut t.stop);
                let total = duration(now - s.started);
                if failed || stop || s.next == n {
                    let (done, ddl) = (s.next - usize::from(failed), s.ddl);
                    t.script = None;
                    if failed {
                        set_error(&mut t.status, &mut t.status_error, trf!("Script stopped at statement {} of {}: {} ran", done + 1, n, done));
                    } else if stop {
                        t.status = trf!("Script stopped after statement {} of {}", done, n);
                    } else {
                        t.status = trf!("Script done: {} statements", n);
                    }
                    t.status += &trf!(" · took {}", total);
                    if ddl {
                        self.cols.clear(); // DDL may have changed tables or their columns
                        self.load_names(ctx);
                        self.refresh(ctx); // and objects may have come or gone
                    }
                } else {
                    self.script_step(ctx, i);
                }
            }
            Msg::Fetched(id, r) => if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                t.fetching = false;
                let took = t.run_started.take().map(|s| ctx.input(|i| i.time) - s);
                t.stop = false;
                let r = r.map_err(|e| if common::is_cancelled(&e) { tr("Fetch cancelled").to_string() } else { e });
                match (r, &mut t.result) {
                    (Ok(f), Some(RunResp::Rows { rows, more, edit, .. })) => {
                        rows.extend(f.rows);
                        *more = f.more;
                        t.status = rows_status(rows.len(), *more, edit.as_ref());
                        if *more && rows.len() >= FETCH_ALL_CAP { t.status += &trf!(" (Fetch all stops at {})", FETCH_ALL_CAP); }
                    }
                    (Err(e), Some(RunResp::Rows { more, .. })) => { *more = false; set_error(&mut t.status, &mut t.status_error, crate::i18n::tr_msg(&e)); }
                    _ => {}
                }
                if let Some(s) = took { t.status += &trf!(" · fetch took {}", duration(s)); }
            },
            Msg::Saved(id, sent, structural, r) => if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                let t = &mut self.tabs[i];
                t.saving = false;
                match r {
                    Ok(m) => {
                        if !self.autocommit { (self.open_tx, t.saved_in_tx) = (true, true); }
                        if structural {
                            // rows came and went: the query shows the table as it now is (and new rows' keys)
                            self.status = m;
                            self.run_tab(ctx, i);
                        } else {
                            if let Some(RunResp::Rows { rows, .. }) = &mut t.result {
                                for ((r, c), v) in sent {
                                    // a cell changed again while saving keeps its newer edit
                                    if t.edits.get(&(r, c)) == Some(&v) { t.edits.remove(&(r, c)); }
                                    rows[r][c] = v;
                                }
                            }
                            t.status = m;
                        }
                    }
                    Err(e) => set_error(&mut t.status, &mut t.status_error, crate::i18n::tr_msg(&e)),
                }
            },
            Msg::TxEndedLogout(commit, r) => {
                self.tx_busy = false;
                match r {
                    Ok(_) => {
                        self.logout();
                        self.status = tr(if commit { "Committed and logged out" } else { "Rolled back and logged out" }).into();
                    }
                    Err(e) => set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e)),
                }
            }
            Msg::TxEnded(commit, r, close) => {
                self.tx_busy = false;
                match r {
                    Ok(open) => {
                        self.open_tx = open;
                        self.status = tr(if commit { "Committed" } else { "Rolled back" }).into();
                        if !commit && !close { self.rolled_back(); }
                        if close {
                            self.close_ok = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    Err(e) => set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e)),
                }
            }
            Msg::Names(r) => if let Ok(RunOut { resp: RunResp::Rows { rows, .. }, .. }) = r {
                (self.names, self.sources) = (vec![], BTreeSet::new());
                for r in rows {
                    let [Some(n), Some(k)] = r.as_slice() else { continue };
                    if matches!(k.as_str(), "TABLE" | "VIEW") { self.names.push((n.clone(), k.to_lowercase())); }
                    if k != "TABLE" { self.sources.insert((k.clone(), n.clone())); }
                }
                // diff tabs opened before (or restored with the session) can show their objects now
                for i in 0..self.tabs.len() { self.read_whole(ctx, i); }
            },
            Msg::Tablespaces(r) => if let Ok(RunOut { resp: RunResp::Rows { rows, .. }, .. }) = r {
                self.tablespaces = rows.into_iter().filter_map(|r| r.into_iter().next().flatten()).collect();
            },
            Msg::TableLoaded(id, r) => if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                if let Some(ed) = &mut t.table {
                    match r {
                        Ok(def) => { t.title = format!("Table: {}", def.name); ed.loaded(def); t.status.clear(); }
                        Err(e) => { ed.busy = false; set_error(&mut t.status, &mut t.status_error, crate::i18n::tr_msg(&e)); }
                    }
                }
            },
            Msg::TableDropped(name, view, r) => {
                self.open_tx = false; // DDL commits, even when it fails
                match r {
                    Ok(_) => {
                        self.drop_table = None;
                        crate::app::dialog_closed(ctx);
                        let name = common::table::display_name(&name);
                        self.status = if view { trf!("View {} dropped", name) } else { trf!("Table {} dropped", name) };
                        self.cols.clear();
                        self.load_names(ctx);
                        self.refresh(ctx);
                    }
                    Err(e) => if let Some(d) = self.drop_table.as_mut() {
                        d.busy = false;
                        d.error = Some(crate::i18n::tr_msg(&e).to_string());
                    },
                }
            }
            Msg::Applied(id, name, r) => {
                let r = r.map_err(|e| if common::is_cancelled(&e) { tr("Cancelled").to_string() } else { e });
                self.cols.clear(); // column names may have changed
                self.load_names(ctx);
                self.open_tx = false; // DDL commits
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    match r {
                        Ok(m) => {
                            t.status = m;
                            self.backend.table(name, self.cb(ctx, move |r| Msg::TableLoaded(id, r)));
                        }
                        Err(e) => {
                            if let Some(ed) = &mut t.table { ed.busy = false; }
                            let msg = if e.starts_with("statement ") && !e.starts_with("statement 1 ") {
                                format!("{e}\n{}", tr("The statements before it were applied (DDL commits at once); Reload shows the current structure."))
                            } else {
                                e
                            };
                            set_error(&mut t.status, &mut t.status_error, msg);
                        }
                    }
                }
                // (a dropped table goes to the recycle bin; and what uses a changed one may be invalid now, or valid again)
                self.refresh(ctx);
            }
            Msg::NlsDefault(r) => match r {
                Ok(RunOut { resp: RunResp::Rows { rows, .. }, .. }) => {
                    let v = |i: usize| rows.first().and_then(|r| r.get(i).cloned().flatten()).unwrap_or_default();
                    let d = (v(0), v(1));
                    self.nls_applied = Some(d.clone());
                    self.nls_default = Some(d);
                    self.apply_nls(ctx);
                }
                Ok(_) => self.nls_pending = false,
                Err(e) => {
                    self.nls_pending = false;
                    set_error(&mut self.status, &mut self.status_error, trf!("Language and territory not read: {}", e));
                }
            },
            Msg::NlsApplied(target, r) => {
                match r {
                    Ok(_) => self.status = trf!("Session language {} / territory {}", target.0, target.1),
                    Err(e) => set_error(&mut self.status, &mut self.status_error, trf!("Language and territory not set: {}", e)),
                }
                // not tried again until the settings change
                self.nls_applied = Some(target);
                self.nls_pending = false;
            }
            Msg::Recompiled(kind, name, r) => self.recompiled(ctx, kind, name, r),
            Msg::Source(kind, name, Err(e)) => {
                self.recompile_errors.take_if(|(k, n, _)| *k == kind && *n == name);
                set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e));
            }
            Msg::Connected(Err(e)) | Msg::Objects(Err(e)) => set_error(&mut self.status, &mut self.status_error, crate::i18n::tr_msg(&e)),
        }
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let s = Saved {
            user: self.login.user.clone(), connect_string: self.login.connect_string.clone(), privilege: self.login.privilege.clone(),
            theme: self.theme, page_size: self.page_size,
            autocommit: self.autocommit,
            save_password: self.save_password,
            lang: crate::i18n::current().code().to_string(),
            blob_encoding: self.blob_encoding.clone(),
        };
        eframe::set_value(storage, "login", &s);
        if let Some(owner) = &self.session_owner { self.sessions.insert(owner.clone(), self.session()); }
        eframe::set_value(storage, "sessions", &self.sessions);
        eframe::set_value(storage, "regional", &self.regional);
        eframe::set_value(storage, "bind_values", &self.bind_values);
        eframe::set_value(storage, "open_dir", &files::open_dir());
        eframe::set_value(storage, "save_dir", &files::save_dir());
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let msgs = std::mem::take(&mut *self.inbox.lock().unwrap());
        for m in msgs { self.handle(ctx, m); }
        self.reload_stale(ctx);
        // Tab switches the active result between its grid and record views, when a cell is selected and no text field
        // has the focus. It is taken here, before any widget: egui would move the focus to the next one.
        if let Some(t) = self.tabs.get_mut(self.active)
            .filter(|t| t.sel.is_some() && t.cell.is_none() && matches!(t.result, Some(RunResp::Rows { .. })))
            .filter(|t| t.grid_visible()) {
            if ctx.memory(|m| m.focused().is_none()) && !ctx.input(|i| i.modifiers.shift)
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                t.record_view = !t.record_view;
                // back in the grid, the row of the cursor, which may have changed in the record view
                if !t.record_view { t.scroll_row = t.sel.map(|s| s.cursor.0); }
            }
        }

        let (mut do_connect, mut do_refresh, mut open) = (false, false, None::<String>);
        let mut query = None::<String>; // a table or view to SELECT * FROM in a new tab
        let mut open_table = None::<(String, bool)>;
        let mut new_view = false;
        let mut open_seq = None::<String>;
        let mut open_mview = None::<String>;
        let mut open_syn = None::<String>;
        let mut open_link = None::<String>;
        let mut open_java = None::<(String, &'static str)>;
        let mut open_db = None::<(String, &'static str)>; // one of the database's objects (DB_KINDS), and its type
        let mut open_job = None::<Option<String>>; // a Scheduler job to open (None: a new one) // a table or view (true) to open its Columns / Data / SQL tab
        // Some(Some(name)): edit that table; Some(None): new table
        let mut edit_table = None::<Option<String>>;
        let mut drop_table = None::<(String, bool)>; // a table or view (true) to open the Drop dialog for
        let mut table_action = table_editor::Action::None;
        let (mut open_search, mut search_action) = (false, source_search::Action::None);
        let (mut debug, mut debug_action) = (None::<String>, debugger::Action::None);
        // Commit (F10) / rollback (Shift+F10) of an open transaction
        let mut end_tx = None::<bool>;
        if self.connected && self.open_tx && !self.tx_busy {
            ctx.input_mut(|i| {
                if i.consume_key(Modifiers::SHIFT, Key::F10) { end_tx = Some(false); }
                else if i.consume_key(Modifiers::NONE, Key::F10) { end_tx = Some(true); }
            });
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            // (tr_msg: also a message from before the language was changed)
            let (status, error) = (crate::i18n::tr_msg(&self.status).to_string(), is_error(&self.status, &self.status_error));
            ui.horizontal(|ui| {
                // a long message gives way to what is at the right end (cut short, whole in its tooltip)
                egui::Sides::new().shrink_left().truncate().show(ui, |ui| status_label(ui, &status, error), |ui| {
                    // Theme: follow the system, light or dark.
                    if ui.button(tr("About")).on_hover_text(tr("Version and licence")).clicked() { self.about.open = true; }
                    if ui.button(tr("Settings")).on_hover_text(tr("Interface language, rows to fetch and regional formats of the data grid")).clicked() { self.settings.open = true; }
                    ui.separator();
                    egui::global_theme_preference_buttons(ui);
                    ui.separator();
                    egui::ComboBox::from_id_salt("tx_mode")
                        .selected_text(tr(if self.autocommit { "Auto-commit" } else { "Manual commit" }))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.autocommit, true, tr("Auto-commit"))
                                .on_hover_text(tr("Commit after every statement and grid save"));
                            ui.selectable_value(&mut self.autocommit, false, tr("Manual commit"))
                                .on_hover_text(tr("Changes stay uncommitted until Commit (F10) or Rollback (Shift+F10)"));
                        });
                    if self.open_tx {
                        let on = self.connected && !self.tx_busy;
                        if ui.add_enabled(on, egui::Button::new(tr("Rollback"))).on_hover_text("Shift+F10").clicked() { end_tx = Some(false); }
                        if ui.add_enabled(on, egui::Button::new(tr("Commit"))).on_hover_text("F10").clicked() { end_tx = Some(true); }
                        ui.colored_label(ui.visuals().warn_fg_color, tr("● Transaction open"))
                            .on_hover_text(tr("Uncommitted changes or row locks in this session"));
                    }
                    if let Some((line, col)) = self.cursor_pos {
                        ui.separator();
                        ui.label(trf!("Line {}, column {}", line, col)).on_hover_text(tr("The cursor's place in the text"));
                    }
                });
            });
        });
        if let Some(commit) = end_tx {
            self.tx_busy = true;
            self.backend.end_tx(commit, self.cb(ctx, move |r| Msg::TxEnded(commit, r, false)));
        }
        // closing the window asks first when tabs hold unsaved work or a transaction is open (desktop)
        let tx_open = self.connected && self.open_tx;
        if ctx.input(|i| i.viewport().close_requested()) && !self.close_ok && (tx_open || self.tabs.iter().any(|t| !t.unsaved().is_empty())) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_prompt = true;
            self.close_ask = None;
        }
        if self.close_prompt {
            enum Answer { Cancel, Close, EndTx(bool) }
            let mut answer = None;
            let tabs = unsaved_summary(&self.tabs);
            let m = egui::Modal::new(egui::Id::unique("close_window")).show(ctx, |ui| {
                ui.heading(tr("Close RustOra?"));
                if !tabs.is_empty() {
                    ui.label(tr("Closing will lose the unsaved work in these tabs:"));
                    for line in &tabs { ui.label(format!("  •  {line}")); }
                }
                if tx_open {
                    if !tabs.is_empty() { ui.add_space(4.); }
                    ui.label(tr("The session has uncommitted changes. Commit them before closing?"));
                }
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if tx_open {
                        if dialog_button(ui, tr("Commit and close")).clicked() { answer = Some(Answer::EndTx(true)); }
                        if dialog_button(ui, tr("Roll back and close")).clicked() { answer = Some(Answer::EndTx(false)); }
                    } else if dialog_button(ui, tr("Close")).clicked() {
                        answer = Some(Answer::Close);
                    }
                    // the safe choice is the default: Enter keeps RustOra open
                    if default_button(ui, tr("Cancel")).clicked() { answer = Some(Answer::Cancel); }
                });
            });
            if m.should_close() && answer.is_none() { answer = Some(Answer::Cancel); } // Esc or a click outside
            if answer.is_some() { dialog_closed(ctx); }
            match answer {
                Some(Answer::EndTx(commit)) => {
                    self.close_prompt = false;
                    self.tx_busy = true;
                    self.backend.end_tx(commit, self.cb(ctx, move |r| Msg::TxEnded(commit, r, true)));
                }
                Some(Answer::Close) => {
                    self.close_prompt = false;
                    self.close_ok = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Some(Answer::Cancel) => self.close_prompt = false,
                None => {}
            }
        }
        self.theme = ctx.options(|o| o.theme_preference);
        self.about.show(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.look_at_files(ctx);
        let was_open = self.settings.open;
        self.settings.show(ctx, &mut self.regional, &mut self.page_size, &mut self.blob_encoding, self.locale.as_deref());
        if was_open && !self.settings.open { self.apply_nls(ctx); }
        // the grid's cells read the formats from here
        ctx.data_mut(|d| d.insert_temp(regional_id(), std::sync::Arc::new(self.regional.clone())));

        let mut logout = false;
        let mut password = None;
        let mut recompile = None::<String>;
        egui::Panel::left("browser").default_size(260.).show(ui, |ui| {
            if self.connected {
                // who is connected, and Log out at the right
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        logout = ui.add_enabled(!self.tx_busy, egui::Button::new(tr("Log out")).small())
                            .on_hover_text(tr("Close the connection; the tabs are kept for your next login")).clicked();
                        ui.add(egui::Label::new(RichText::new(session_key(&self.login)).weak()).truncate());
                    });
                });
                ui.separator();
            }
            if !self.connected {
                ui.label(RichText::new(tr("Connect")).strong());
                ui.label(tr("User")); ui.text_edit_singleline(&mut self.login.user);
                // Enter in the password or connect string field connects, like the button.
                let enter = |r: egui::Response| r.lost_focus() && r.ctx.input(|i| i.key_pressed(Key::Enter));
                ui.label(tr("Password"));
                let pw = ui.add(egui::TextEdit::singleline(&mut self.login.password).password(true));
                if std::mem::take(&mut self.focus_password) { password = Some(pw.id); }
                let pw = enter(pw);
                ui.label(tr("Connect string (host:port/service)"));
                let cs = enter(ui.text_edit_singleline(&mut self.login.connect_string));
                ui.label(tr("Connect as"));
                let p = &mut self.login.privilege;
                egui::ComboBox::from_id_salt("privilege").selected_text(if p.is_empty() { tr("Normal") } else { p.as_str() }).show_ui(ui, |ui| {
                    ui.selectable_value(p, String::new(), tr("Normal"));
                    ui.selectable_value(p, "SYSDBA".to_string(), "SYSDBA");
                    ui.selectable_value(p, "SYSOPER".to_string(), "SYSOPER");
                });
                if secrets::AVAILABLE {
                    ui.checkbox(&mut self.save_password, tr("Save password"))
                        .on_hover_text(tr("Keep the password in the system credential store (not in the settings file)"));
                }
                ui.add_space(4.);
                do_connect = ui.button(tr("Connect")).clicked() || pw || cs;
            } else {
                ui.label(RichText::new(tr(if self.db_list { "Database objects" } else { "Object browser" })).strong());
                ui.horizontal(|ui| {
                    let (list, at) = if self.db_list { (DB_KINDS, &mut self.db_kind) } else { (KINDS, &mut self.kind) };
                    egui::ComboBox::from_id_salt("kind").height(400.).selected_text(list[*at]).show_ui(ui, |ui| {
                        for (i, k) in list.iter().enumerate() {
                            if ui.selectable_value(at, i, *k).clicked() { do_refresh = true; }
                        }
                    });
                    // objects created, changed or dropped elsewhere (another tool or session) show up on a refresh;
                    // at the right end of the row (⟳ is in egui's built-in icon font)
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("⟳").on_hover_text(tr("Refresh: read the list from the database again")).clicked() {
                            do_refresh = true;
                        }
                        // the database's objects, for occasional use: a dim icon without a frame (framed while on)
                        let icon = RichText::new("🗄").small();
                        let icon = if self.db_list { icon } else { icon.weak() };
                        let tip = tr(if self.db_list { "Back to the objects of your schema" }
                            else { "The database's objects: public synonyms and database links, recycle bin, tablespaces, users" });
                        if ui.add(egui::Button::selectable(self.db_list, icon)).on_hover_text(tip).clicked() {
                            self.db_list = !self.db_list;
                            self.objects.clear();
                            do_refresh = true;
                        }
                    });
                });
                // the ✖ clears the filter (shown only when there is text); the field takes the rest of the row
                let row = vec2(ui.available_width(), ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                    let clear = !self.filter.is_empty() && ui.small_button("✖").on_hover_text(tr("Clear the filter")).clicked();
                    // a fixed id: the ✖ appearing before it must not change its id (that would drop the focus)
                    let r = ui.add(egui::TextEdit::singleline(&mut self.filter).id_salt("browser_filter").hint_text(tr("Filter"))
                        .desired_width(ui.available_width()));
                    if clear {
                        self.filter.clear();
                        r.request_focus();
                    }
                });
                ui.separator();
                // (any case: Java names, and quoted ones, are in mixed case)
                let f = self.filter.to_uppercase();
                let tables = self.kind_name() == "TABLE";
                // tables and views open in a Columns / Data / SQL tab on double-click
                let views = self.kind_name() == "VIEW";
                // materialized views too, read-only, with their refresh details
                let mviews = self.kind_name() == "MATERIALIZED VIEW";
                let queryable = tables || views || mviews;
                // jobs open in their Details / Run log / SQL tab
                let jobs = self.kind_name() == "JOB";
                // sequences and synonyms open in their Details / SQL tab
                let sequences = self.kind_name() == "SEQUENCE";
                let synonyms = self.kind_name() == "SYNONYM";
                let links = self.kind_name() == "DATABASE LINK";
                // Java classes and resources open in a Details / SQL tab (a Java source opens as source, like PL/SQL)
                let java = ["JAVA CLASS", "JAVA RESOURCE"].into_iter().find(|k| *k == self.kind_name());
                // the database's objects too
                let db = self.db_list.then(|| DB_KINDS[self.db_kind]);
                ui.horizontal(|ui| {
                    if ui.button(tr("Search in source…")).on_hover_text(tr("Find text in views, packages, procedures, functions…")).clicked() {
                        open_search = true;
                    }
                    if tables && ui.button(tr("New table…")).clicked() { edit_table = Some(None); }
                    if views && ui.button(tr("New view…")).clicked() { new_view = true; }
                    if jobs && ui.button(tr("New job…")).clicked() { open_job = Some(None); }
                });
                if let Some(what) = &self.recompiling {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if ui.button(tr("Stop")).clicked() { self.backend.cancel(); }
                        ui.add(egui::Label::new(trf!("Compiling {}…", what)).truncate());
                    });
                }
                // the list fills the panel's width, each name a row across it (clicked and highlighted anywhere on it)
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                        for ObjItem { name: n, invalid } in self.objects.iter().filter(|o| o.name.to_uppercase().contains(&f)) {
                            let hint = tr(if queryable { "Double-click to open: columns, data, SQL" }
                                else if jobs { "Double-click to open: details, run log, SQL" }
                                else if sequences || synonyms || links || java.is_some() || db.is_some() { "Double-click to open: details, SQL" }
                                else { "Double-click to open" });
                            let r = if *invalid {
                                // a materialized view's status is INVALID after any change of its tables' rows: no error
                                let (color, why) = if mviews {
                                    (ui.visuals().warn_fg_color, tr("Invalid: its tables have changed since it was last refreshed or compiled. Its data can still be read."))
                                } else {
                                    (ui.visuals().error_fg_color, tr("Invalid: it has errors, or something it uses has changed since it was compiled (Oracle then compiles it again when it is next used)."))
                                };
                                ui.selectable_label(false, RichText::new(format!("{n} ⚠")).color(color)).on_hover_text(format!("{why}\n{hint}"))
                            } else {
                                ui.selectable_label(false, n).on_hover_text(hint)
                            };
                            if r.double_clicked() {
                                if let Some(k) = db { open_db = Some((n.clone(), k)) }
                                else if sequences { open_seq = Some(n.clone()) }
                                else if synonyms { open_syn = Some(n.clone()) }
                            else if links { open_link = Some(n.clone()) }
                            else if let Some(k) = java { open_java = Some((n.clone(), k)) }
                                else if mviews { open_mview = Some(n.clone()) }
                                else if queryable { open_table = Some((n.clone(), views)) }
                                else if jobs { open_job = Some(Some(n.clone())) } else { open = Some(n.clone()) }
                            }
                            r.context_menu(|ui| {
                                if queryable && ui.button(tr("Open")).clicked() {
                                    if mviews { open_mview = Some(n.clone()) } else { open_table = Some((n.clone(), views)) }
                                    ui.close();
                                }
                                if sequences && ui.button(tr("Open")).clicked() { open_seq = Some(n.clone()); ui.close(); }
                                if synonyms && ui.button(tr("Open")).clicked() { open_syn = Some(n.clone()); ui.close(); }
                            if links && ui.button(tr("Open")).clicked() { open_link = Some(n.clone()); ui.close(); }
                            if let Some(k) = db.filter(|_| ui.button(tr("Open")).clicked()) { open_db = Some((n.clone(), k)); ui.close(); }
                            if let Some(k) = java.filter(|_| ui.button(tr("Open")).clicked()) { open_java = Some((n.clone(), k)); ui.close(); }
                                if jobs {
                                    if ui.button(tr("Open")).clicked() { open_job = Some(Some(n.clone())); ui.close(); }
                                    if ui.button(tr("New job…")).clicked() { open_job = Some(None); ui.close(); }
                                }
                                if queryable && ui.button(tr("Query data")).clicked() { query = Some(n.clone()); ui.close(); }
                                if tables {
                                    if ui.button(tr("Edit table…")).clicked() { edit_table = Some(Some(n.clone())); ui.close(); }
                                    if ui.button(tr("New table…")).clicked() { edit_table = Some(None); ui.close(); }
                                }
                                if views && ui.button(tr("New view…")).clicked() { new_view = true; ui.close(); }
                                if tables || views {
                                    let tip = tr(if views { "Drop the view (DROP VIEW)" } else { "Drop the table (DROP TABLE)" });
                                    if ui.button(tr("Drop…")).on_hover_text(tip).clicked() { drop_table = Some((n.clone(), views)); ui.close(); }
                                }
                                // (the database's objects show their DDL in their tab's SQL section)
                                if *invalid && common::sql::recompile(self.kind_name(), "", "").is_some()
                                    && ui.add_enabled(self.recompiling.is_none(), egui::Button::new(tr("Recompile")))
                                        .on_hover_text(tr("Compile it again; if it has errors, its source opens with them marked")).clicked() {
                                    recompile = Some(n.clone());
                                    ui.close();
                                }
                                if db.is_none() && ui.button(tr("View DDL")).clicked() { open = Some(n.clone()); ui.close(); }
                                if DEBUGGABLE.contains(&self.kind_name()) && ui.button(tr("Debug…")).clicked() { debug = Some(n.clone()); ui.close(); }
                            });
                        }
                    });
                });
            }
        });

        if logout {
            if self.open_tx { self.logout_ask = true; } else { self.logout(); }
        }
        if self.logout_ask {
            let mut answer = None::<Option<bool>>; // Some(commit), None: cancel
            let m = egui::Modal::new(egui::Id::unique("logout_ask")).show(ctx, |ui| {
                ui.heading(tr("Log out?"));
                ui.label(tr("The session has uncommitted changes. Commit them before logging out?"));
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if dialog_button(ui, tr("Commit and log out")).clicked() { answer = Some(Some(true)); }
                    if dialog_button(ui, tr("Roll back and log out")).clicked() { answer = Some(Some(false)); }
                    // the safe choice is the default: Enter stays connected
                    if default_button(ui, tr("Cancel")).clicked() { answer = Some(None); }
                });
            });
            if m.should_close() && answer.is_none() { answer = Some(None); } // Esc or a click outside
            if let Some(a) = answer {
                dialog_closed(ctx);
                self.logout_ask = false;
                if let Some(commit) = a {
                    self.tx_busy = true;
                    self.backend.end_tx(commit, self.cb(ctx, move |r| Msg::TxEndedLogout(commit, r)));
                }
            }
        }
        let mut close = None::<usize>;
        // F5 runs the statement at the cursor, Shift+F5 the whole text as a script
        let (f5, shift) = ctx.input(|i| (i.key_pressed(egui::Key::F5), i.modifiers.shift));
        let (mut run, mut run_script, mut sel, mut new_tab) = (f5 && !shift, f5 && shift, None, false);
        let mut move_tab = None::<(u64, usize)>; // a tab dragged to a new place: its id and its new index
        let mut want_cols = vec![];
        // a name to open the definition of, and the place to come back to
        let mut declaration = None::<(String, Option<(u64, (usize, usize))>)>;
        let mut go_back = false; // Alt+Left, Back
        // Ctrl+O, Ctrl+S, Ctrl+Shift+S (the more specific shortcut first: extra Shift is ignored otherwise)
        let mut file_cmd = None::<FileCmd>;
        let (mut compare, mut to_editor) = (None::<u64>, None::<(u64, usize)>); // a tab to compare; one to show, at a line
        let mut diff_text = None::<usize>; // "Open as text" of a diff
        let mut outline_key = false; // Ctrl+Shift+O: the outline's filter
        if !self.close_prompt && self.close_ask.is_none() {
            ctx.input_mut(|i| {
                if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) { file_cmd = Some(FileCmd::SaveAs); }
                else if i.consume_key(Modifiers::COMMAND, Key::S) { file_cmd = Some(FileCmd::Save); }
                else if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::O) { outline_key = true; }
                else if i.consume_key(Modifiers::ALT, Key::ArrowLeft) { go_back = true; }
                else if i.consume_key(Modifiers::COMMAND, Key::O) { file_cmd = Some(FileCmd::Open); }
            });
        }

        // Results: bottom panel with a draggable divider (drag the line between editor and results).
        let (mut save, mut fetch, mut fetch_tab) = (false, None::<usize>, None::<u64>);
        let mut rerun_tab = None::<u64>; // the filter bar applied or cleared a filter
        // (a table's tab shows its grid as its Data section instead)
        let mut view_action = None::<(usize, table_view::Action)>;
        let mut job_action = None::<(usize, job_view::Action)>;
        if self.tabs.get(self.active).is_none_or(|t| !t.grid_in_section() && t.diff.is_none()) {
            // Each tab has its own results panel, which keeps the height it is dragged to: a small one until a query
            // returns rows there, then one half the window high. A database object's source (procedure, function,
            // package, a DDL to run) never shows rows: it has only the status line, for the compile result (and its errors).
            let half = ui.ctx().content_rect().height() / 2.;
            let bar = ui.spacing().interact_size.y + 8.;
            let panel = match self.tabs.get(self.active) {
                Some(t) if t.is_object && t.compile_errors.is_empty() =>
                    egui::Panel::bottom(egui::Id::unique(("status", t.id))).resizable(false).exact_size(bar),
                // (and the list of its compile errors, when it has some)
                Some(t) if t.is_object => egui::Panel::bottom(egui::Id::unique(("compile_errors", t.id))).default_size(160.)
                    .resizable(true).min_size(60.),
                Some(t) if t.grid_shown => egui::Panel::bottom(egui::Id::unique(("results", t.id))).default_size(half)
                    .resizable(true).min_size(60.),
                Some(t) => egui::Panel::bottom(egui::Id::unique(("results_small", t.id))).default_size(240.).resizable(true).min_size(60.),
                None => egui::Panel::bottom("results").default_size(240.).resizable(true).min_size(60.),
            };
            panel.show(ui, |ui| {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    let rerun;
                    (save, fetch, rerun) = result_grid(ui, t, &mut self.page_size);
                    if fetch.is_some() { fetch_tab = Some(t.id); }
                    if rerun { rerun_tab = Some(t.id); }
                }
                // the panel takes its height from its contents: a grid of a few rows (or a message) would shrink it.
                // Its own rect is kept instead, exactly (allocating the space left would add item spacing, and so
                // grow the panel a little every frame).
                ui.expand_to_include_rect(ui.max_rect());
            });
        }

        // the editor drawn this frame (a SQL tab's or a view's SQL)
        let mut editor_now: Option<egui::Id> = None;
        let mut cursor_now = None;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                // a tab dragged to another place: a line marks where it goes, and it moves there when let go
                let (mut rects, mut dragged) = (Vec::with_capacity(self.tabs.len()), None::<(usize, bool)>);
                for (i, t) in self.tabs.iter().enumerate() {
                    let changed = t.sql_changed() || t.job.as_ref().is_some_and(|j| j.edited());
                    let title = if changed { format!("{} *", shown_title(&t.title)) } else { shown_title(&t.title) };
                    let running = (t.script.is_some() || t.run_started.is_some()).then_some(t.run_started);
                    let (r, close_clicked) = tab_label(ui, &title, i == self.active, running.is_some());
                    let r = match running {
                        Some(Some(s)) => r.on_hover_text(trf!("Running for {}", run_time((ui.input(|i| i.time) - s).max(0.)))),
                        Some(None) => r.on_hover_text(tr("Running…")),
                        None => r,
                    };
                    if close_clicked { close = Some(i); } else if r.clicked() || r.drag_started() { sel = Some(i); }
                    if r.middle_clicked() { close = Some(i); }
                    if r.dragged() || r.drag_stopped() { dragged = Some((i, r.drag_stopped())); }
                    rects.push(r.rect);
                    r.context_menu(|ui| {
                        if ui.button(tr("Close")).clicked() { close = Some(i); ui.close(); }
                    });
                }
                let p = ui.input(|i| i.pointer.latest_pos());
                if let (Some((from, dropped)), Some(p)) = (dragged, p) {
                    let (near, after) = drop_slot(&rects, p);
                    let slot = near + usize::from(after);
                    let moves = slot != from && slot != from + 1;
                    if dropped {
                        if moves { move_tab = Some((self.tabs[from].id, if slot > from { slot - 1 } else { slot })); }
                    } else {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        if moves {
                            // halfway to the next tab, on the side of the nearest tab the pointer is on
                            let (r, gap) = (rects[near], ui.spacing().item_spacing.x / 2.);
                            let x = if after { r.right() + gap } else { r.left() - gap };
                            ui.painter().vline(x, r.y_range(), egui::Stroke::new(2., ui.visuals().selection.stroke.color));
                        }
                    }
                }
                new_tab = ui.button("+").clicked();
                // (here and not above an editor: there may be none open)
                if ui.button(tr("Open…")).on_hover_text(tr("Open a SQL or diff file in a new tab (Ctrl+O)")).clicked() { file_cmd = Some(FileCmd::Open); }
            });
            ui.separator();
            let active = self.active;
            if let Some(t) = self.tabs.get_mut(active) {
                if std::mem::take(&mut t.fresh) { forget_old_editor(ui.ctx(), t.id); }
            }
            if let Some(t) = self.tabs.get_mut(active).filter(|t| t.table_view.is_some()) {
                let id = t.id;
                ui.push_id(("table_view", id), |ui| {
                    let v = t.table_view.as_mut().unwrap();
                    view_action = Some((active, table_view::header(ui, v)));
                    if v.section == table_view::Section::Data {
                        let rerun;
                        (save, fetch, rerun) = result_grid(ui, t, &mut self.page_size);
                        if fetch.is_some() { fetch_tab = Some(id); }
                        if rerun { rerun_tab = Some(id); }
                    } else {
                        // a view's SQL in the SQL editor: line numbers, completion, find / replace, formatter, ...
                        let (ac, find, cols, names, editor_shown) = (&mut t.ac, &mut t.find, &self.cols, &self.names, self.editor_shown);
                        let a = table_view::body(ui, v, |ui, text| {
                            let d;
                            // shown again (its tab or SQL section chosen): the focus, with the cursor where it was left
                            let eid = egui::Id::unique(("view_editor", id));
                            let reveal = editor_shown != Some(eid);
                            if reveal { ui.memory_mut(|m| m.request_focus(eid)); }
                            editor_now = Some(eid);
                            (want_cols, d, _) = editor(ui, text, eid, ac, cols, names, find, false, &[], reveal);
                            cursor_now = cursor_line_col(ui.ctx(), eid, text);
                            declaration = d.map(|(n, _)| (n, None));
                        });
                        if !matches!(a, table_view::Action::None) { view_action = Some((active, a)); }
                    }
                });
            } else if let Some(t) = self.tabs.get_mut(active).filter(|t| t.job.is_some()) {
                let id = t.id;
                let tx_open = self.connected && self.open_tx;
                ui.push_id(("job", id), |ui| {
                    let v = t.job.as_mut().unwrap();
                    let mut a = job_view::header(ui, v, tx_open);
                    if v.section == job_view::Section::Log {
                        let rerun;
                        (save, fetch, rerun) = result_grid(ui, t, &mut self.page_size);
                        if fetch.is_some() { fetch_tab = Some(id); }
                        if rerun { rerun_tab = Some(id); }
                    } else if let b @ job_view::Action::Apply(_) = job_view::body(ui, v) {
                        a = b;
                    }
                    job_action = Some((active, a));
                });
            } else if let Some((id, d)) = self.tabs.get_mut(self.active).and_then(|t| Some((t.id, t.debug.as_mut()?))) {
                debug_action = ui.push_id(("debug", id), |ui| debugger::show(ui, d)).inner;
            } else if let Some(s) = self.tabs.get_mut(self.active).and_then(|t| t.search.as_mut()) {
                search_action = source_search::show(ui, s);
            } else if let Some(t) = self.tabs.get_mut(active).filter(|t| t.diff.is_some()) {
                let path = t.file_path.as_deref();
                let d = t.diff.as_mut().unwrap();
                match ui.push_id(("diff", t.id), |ui| diff_view::show(ui, d, path, self.connected)).inner {
                    diff_view::Action::Apply =>
                        self.diff_apply = Some(crate::diff_apply::ApplyDiff::new(d, schema_of(&self.login.user))),
                    diff_view::Action::OpenAsText => diff_text = Some(active),
                    diff_view::Action::Again => compare = d.compared,
                    diff_view::Action::Editor(line) => to_editor = d.compared.map(|t| (t, line)),
                    diff_view::Action::None => {}
                }
            } else if let Some((id, ed)) = self.tabs.get_mut(self.active).and_then(|t| Some((t.id, t.table.as_mut()?))) {
                table_action = ui.push_id(("table", id), |ui| table_editor::show(ui, ed, &self.tablespaces)).inner;
            } else if let Some(t) = self.tabs.get_mut(self.active) {
                ui.horizontal(|ui| {
                    let tip = tr(if t.is_object { "Compile the object's source" } else { "Run the statement at the cursor (also Ctrl+Enter)" });
                    if ui.button(tr(if t.is_object { "Compile (F5)" } else { "Run (F5)" })).on_hover_text(tip).clicked() { run = true; }
                    if !t.is_object && ui.button(tr("Run script (Shift+F5)"))
                        .on_hover_text(tr("Run all the statements, one after another, with a log; stops at the first error")).clicked() {
                        run_script = true;
                    }
                    ui.separator();
                    let save_tip = match &t.file_path {
                        Some(p) => trf!("Save to {} (Ctrl+S)", p),
                        None => tr("Save to a file (Ctrl+S)").to_string(),
                    };
                    if ui.button(tr("Save")).on_hover_text(save_tip).clicked() { file_cmd = Some(FileCmd::Save); }
                    if ui.button(tr("Save as…")).on_hover_text(tr("Save to another file (Ctrl+Shift+S)")).clicked() { file_cmd = Some(FileCmd::SaveAs); }
                    t.outline.update(&t.sql);
                    let o = &t.outline.outline;
                    // a file with the source of an object the database has
                    if self.connected && t.file_name.is_some() {
                        let schema = schema_of(&self.login.user);
                        if t.outline.units.iter().any(|u| in_database(&self.sources, &schema, u)) && ui.button(tr("Compare"))
                            .on_hover_text(tr("Show the source the database has and this text next to each other")).clicked() {
                            compare = Some(t.id);
                        }
                    }
                    if let Some(name) = t.file_path.as_ref().or(t.file_name.as_ref()) { ui.weak(name); }
                    if !self.back.is_empty() {
                        ui.separator();
                        if ui.button(tr("◀ Back")).on_hover_text(tr("Return to where you were before the last \"Open declaration\" or outline jump (Alt+Left)"))
                            .clicked() { go_back = true; }
                    }
                    if !o.members.is_empty() {
                        ui.separator();
                        let mut on = t.outline_shown.unwrap_or(t.is_object && o.members.len() > 1);
                        if ui.toggle_value(&mut on, tr("Outline")).on_hover_text(tr("Procedures, functions and cursors, to jump to (Ctrl+Shift+O)")).changed() {
                            t.outline_shown = Some(on);
                        }
                    }
                });
                let eid = egui::Id::unique(("editor", t.id));
                disk_notice(ui, t, eid);
                // the outline of the procedures and functions, and the one the cursor is in
                let o = t.outline.update(&t.sql);
                let cursor = TextEditState::load(ui.ctx(), eid).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0);
                let current = cursor.and_then(|c| o.at(c));
                let has_members = !o.members.is_empty();
                let shown = has_members && t.outline_shown.unwrap_or(t.is_object && o.members.len() > 1);
                // Ctrl+Shift+O: the outline's filter; Ctrl+Shift+B: the member's declaration / body
                let (focus, mut swap) = (std::mem::take(&mut t.outline_focus) || (outline_key && has_members), false);
                if has_members {
                    ctx.input_mut(|i| if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::B) { swap = true; });
                }
                if focus && !shown { t.outline_shown = Some(true); t.outline_focus = true; }
                let mut goto = swap.then(|| current.and_then(|k| o.counterpart(k))).flatten();
                if shown {
                    let o = &t.outline.outline;
                    let g = egui::Panel::right(egui::Id::unique(("outline", t.id))).resizable(true).default_size(230.).min_size(120.)
                        .show(ui, |ui| outline_panel::show(ui, o, current, &mut t.outline_filter, focus)).inner;
                    goto = goto.or(g);
                }
                if let Some(m) = goto.and_then(|k| t.outline.outline.members.get(k)) {
                    // the place left, for Back
                    if let Some(c) = cursor { push_back(&mut self.back, (t.id, (c, c))); }
                    t.find.select = Some(m.at);
                }
                // a tab just chosen: its editor takes the focus, with the cursor where it was left, scrolled into view
                let reveal = self.editor_shown != Some(eid);
                editor_now = Some(eid);
                if reveal { ctx.memory_mut(|m| m.request_focus(eid)); }
                let (d, back);
                (want_cols, d, back) = editor(ui, &mut t.sql, eid, &mut t.ac, &self.cols, &self.names, &mut t.find, !self.back.is_empty(),
                    &t.compile_errors, reveal);
                cursor_now = cursor_line_col(ctx, eid, &t.sql);
                go_back |= back;
                // a name declared in this text (a cursor, variable, local procedure…) is gone to here; others are looked
                // up in the database
                if let Some((name, at)) = d {
                    let first = name.split('.').next().unwrap_or(&name).to_string();
                    match common::outline::local_declaration(&t.sql, at, &first) {
                        Some(range) => {
                            push_back(&mut self.back, (t.id, (at, at)));
                            t.find.select = Some(range);
                            self.status = trf!("{}: declared on line {}", first, t.sql.chars().take(range.0).filter(|&c| c == '\n').count() + 1);
                        }
                        None => declaration = Some((name, Some((t.id, (at, at))))),
                    }
                }
            }
        });
        // no editor shown this frame: the next one shown is chosen anew, and takes the focus
        self.editor_shown = editor_now;
        // (only now: when the app opens, its first tab's editor is shown anew, and has just taken the focus)
        if let Some(id) = password {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.request_repaint();
        }
        // (the status bar is drawn before the editor: again, with the new place)
        if self.cursor_pos != cursor_now {
            self.cursor_pos = cursor_now;
            ctx.request_repaint();
        }

        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(STOP_REQUEST))).is_some() { self.backend.cancel(); }
        self.blob_viewer(ctx);
        if let Some(i) = rerun_tab.and_then(|id| self.tabs.iter().position(|t| t.id == id)).filter(|_| self.connected) {
            self.run_tab(ctx, i);
        }
        // F5 reloads the section a table's tab is showing, or applies a view's edited SQL
        if run && self.tabs.get(self.active).is_some_and(|t| t.table_view.is_some()) {
            run = false;
            let v = self.tabs[self.active].table_view.as_mut().unwrap();
            let action = if v.section == table_view::Section::Sql && v.edited() {
                v.apply().map_or(table_view::Action::None, table_view::Action::Apply)
            } else {
                table_view::Action::Load
            };
            view_action = Some((self.active, action));
        }
        // in a job's tab F5 creates or changes the job when its form has changes, and reloads the section otherwise
        if run && self.tabs.get(self.active).is_some_and(|t| t.job.is_some()) {
            run = false;
            let v = self.tabs[self.active].job.as_mut().unwrap();
            let action = if v.section == job_view::Section::Details && (v.edited() || v.is_new()) {
                v.apply().map_or(job_view::Action::None, job_view::Action::Apply)
            } else {
                job_view::Action::Load
            };
            job_action = Some((self.active, action));
        }
        match job_action {
            Some((i, job_view::Action::Load)) => self.load_job(ctx, i),
            Some((i, job_view::Action::Apply(sql))) => {
                let id = self.tabs[i].id;
                let what = if self.tabs[i].job.as_ref().is_some_and(|j| j.is_new()) { "Create" } else { "Apply" };
                if self.connected {
                    self.job_call(ctx, id, what, sql);
                } else if let Some(v) = self.tabs[i].job.as_mut() {
                    v.done(what, Err(tr("Not connected").into()));
                }
            }
            Some((i, job_view::Action::Command(c))) if self.connected => {
                let id = self.tabs[i].id;
                if let Some(v) = self.tabs[i].job.as_mut() {
                    let name = v.name.clone().unwrap_or_default();
                    v.command_started();
                    self.job_call(ctx, id, c.label(), common::scheduler::command_sql(c, &name));
                }
            }
            Some((_, job_view::Action::Stop)) => self.backend.cancel(),
            _ => {}
        }
        match view_action {
            Some((i, table_view::Action::Load)) => self.load_table_view(ctx, i),
            Some((i, table_view::Action::Edit)) => edit_table = self.tabs[i].table_view.as_ref().map(|v| Some(v.name.clone())),
            Some((i, table_view::Action::Apply(sql))) if self.connected => {
                let id = self.tabs[i].id;
                // first created without FORCE under another name: a query with errors is refused there, and the view
                // keeps working; a statement that is not CREATE VIEW is run as it is
                let tmp = format!("RUSTORA_CHK_{:08X}", ((ctx.input(|i| i.time) * 1e6) as u64 ^ id.rotate_left(32)) & 0xFFFF_FFFF);
                match common::sql::view_check(common::sql::split_comments(&sql).0, &tmp) {
                    Some((check, name)) => self.backend.run(check, 1, None, self.autocommit, Default::default(),
                        self.cb(ctx, move |r| Msg::ViewChecked(id, sql, name, r))),
                    None => self.apply_view(ctx, id, sql),
                }
            }
            Some((i, table_view::Action::Apply(sql))) => {
                if let Some(v) = self.tabs[i].table_view.as_mut() { v.apply_done(sql, Err(tr("Not connected").into())); }
            }
            Some((_, table_view::Action::Stop)) => self.backend.cancel(),
            Some((i, table_view::Action::EditSeq(details))) => {
                if let Some(v) = &self.tabs[i].table_view {
                    let def = common::table::SeqDef::from_details(&v.name, &details);
                    self.seq_edit = Some((self.tabs[i].id, crate::seq_dialog::SeqEdit::new(schema_of(&self.login.user), def)));
                }
            }
            Some((i, table_view::Action::LoadDetails)) if self.connected => {
                let id = self.tabs[i].id;
                if let Some(v) = self.tabs[i].table_view.as_ref() {
                    let req = ObjReq { kind: v.kind().into(), name: v.name.clone() };
                    self.backend.details(req, self.cb(ctx, move |r| Msg::TableViewDetails(id, r)));
                }
            }
            Some((i, table_view::Action::EditComments(view))) => {
                let e = crate::comments_dialog::CommentsEdit::new(schema_of(&self.login.user), *view);
                self.comments_edit = Some((self.tabs[i].id, e));
            }
            // restoring runs at once (unless it would commit an open transaction); purging asks first
            Some((i, table_view::Action::Recycle { sql, purge, what })) if self.connected => {
                let ask = RecycleAsk { tab: self.tabs[i].id, sql, purge, what, busy: false, error: None };
                if purge || self.open_tx { self.recycle_ask = Some(ask); } else { self.recycle(ctx, ask); }
            }
            Some((_, table_view::Action::TestLink(name))) if self.connected => {
                self.status = trf!("Testing database link {}…", name);
                let n = name.clone();
                self.backend.run(format!("SELECT 1 FROM dual@{name}"), 1, None, self.autocommit, Default::default(),
                    self.cb(ctx, move |r| Msg::LinkTested(n, r)));
            }
            // the declaration of the synonym's name is the object it stands for (synonyms are followed)
            Some((_, table_view::Action::OpenTarget(name))) if self.connected => {
                let n = common::table::display_name(&name);
                self.decl_from = None; // (not from an editor: nothing to go back to)
                self.status = trf!("Looking up {}…", n);
                self.backend.declaration(n, self.cb(ctx, Msg::Declared));
            }
            Some((i, table_view::Action::EditMview(details))) => {
                if let Some(v) = &self.tabs[i].table_view {
                    let e = crate::mview_dialog::MviewEdit::new(schema_of(&self.login.user), &v.name, &details);
                    self.mview_edit = Some((self.tabs[i].id, e));
                }
            }
            Some((i, table_view::Action::Switch(sql))) => {
                let id = self.tabs[i].id;
                if self.connected {
                    self.backend.exec(vec![sql], self.cb(ctx, move |r| Msg::TriggerSwitched(id, r)));
                } else if let Some(v) = self.tabs[i].table_view.as_mut() {
                    v.switch_done(Err(tr("Not connected").into()));
                }
            }
            // as from the object browser: an editor tab where F5 compiles it
            Some((_, table_view::Action::OpenTrigger(name))) => {
                let title = format!("TRIGGER: {name}");
                match self.tabs.iter().position(|t| t.title == title && t.is_sql_editor()) {
                    Some(i) => sel = Some(i),
                    None if self.connected => {
                        let b = ObjReq { kind: "TRIGGER".into(), name: name.clone() };
                        self.backend.source(b, self.cb(ctx, move |r| Msg::Source("TRIGGER".into(), name, r)));
                    }
                    None => self.status = tr("Not connected").into(),
                }
            }
            _ => {}
        }
        if let Some(i) = sel { self.active = i; }
        if let Some(from) = move_tab.filter(|_| close.is_none()).and_then(|(id, _)| self.tabs.iter().position(|t| t.id == id)) {
            let active = self.tabs[self.active].id;
            let t = self.tabs.remove(from);
            self.tabs.insert(move_tab.unwrap().1.min(self.tabs.len()), t);
            self.active = self.tabs.iter().position(|t| t.id == active).unwrap_or(0);
        }
        // Back: the last place left that is still open (closed tabs are skipped)
        if go_back {
            while let Some((id, range)) = self.back.pop() {
                let Some(i) = self.tabs.iter().position(|t| t.id == id && t.is_sql_editor()) else { continue };
                self.active = i;
                let len = self.tabs[i].sql.chars().count();
                self.tabs[i].find.select = Some((range.0.min(len), range.1.min(len)));
                break;
            }
        }
        if new_tab {
            self.add_tab(format!("SQL {}", self.next_id + 1), String::new(), false);
        }
        // closing a tab with unsaved work asks first
        if let Some(i) = close {
            if self.tabs[i].unsaved().is_empty() { self.close_tab(i); } else { self.close_ask = Some(self.tabs[i].id); }
        }
        if let Some(i) = self.close_ask.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            let (title, what) = (shown_title(&self.tabs[i].title), self.tabs[i].unsaved().join(tr(" and ")));
            let mut answer = None::<bool>;
            let m = egui::Modal::new(egui::Id::unique("close_tab")).show(ctx, |ui| {
                ui.heading(trf!("Close \"{}\"?", title));
                ui.label(trf!("Closing this tab will lose {}.", what));
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if dialog_button(ui, tr("Close tab")).clicked() { answer = Some(true); }
                    // the safe choice is the default: Enter keeps the tab
                    if default_button(ui, tr("Cancel")).clicked() { answer = Some(false); }
                });
            });
            if m.should_close() && answer.is_none() { answer = Some(false); } // Esc or a click outside
            if answer.is_some() { dialog_closed(ctx); }
            if let Some(yes) = answer {
                self.close_ask = None;
                if yes { self.close_tab(i); }
            }
        }
        if let Some((name, view)) = drop_table {
            self.drop_table = Some(crate::drop_table::DropTable::new(schema_of(&self.login.user), name, view));
        }
        if let Some((tab, e)) = self.seq_edit.as_mut() {
            match crate::seq_dialog::show(ctx, e) {
                Some(crate::seq_dialog::Answer::Apply(stmts)) if self.connected => {
                    e.busy = true;
                    e.error = None;
                    let (id, name) = (*tab, common::table::dict_name(&e.def.name));
                    self.backend.exec(stmts, self.cb(ctx, move |r| Msg::SeqAltered(id, name, r)));
                }
                Some(crate::seq_dialog::Answer::Apply(_)) => e.error = Some(tr("Not connected").into()),
                Some(crate::seq_dialog::Answer::Cancel) => self.seq_edit = None,
                None => {}
            }
        }
        if let Some((tab, e)) = self.mview_edit.as_mut() {
            match crate::mview_dialog::show(ctx, e) {
                Some(crate::mview_dialog::Answer::Apply(stmts)) if self.connected => {
                    e.busy = true;
                    e.error = None;
                    let id = *tab;
                    self.backend.exec(stmts, self.cb(ctx, move |r| Msg::MviewAltered(id, r)));
                }
                Some(crate::mview_dialog::Answer::Apply(_)) => e.error = Some(tr("Not connected").into()),
                Some(crate::mview_dialog::Answer::Cancel) => self.mview_edit = None,
                None => {}
            }
        }
        if let Some((tab, e)) = self.comments_edit.as_mut() {
            match crate::comments_dialog::show(ctx, e) {
                Some(crate::comments_dialog::Answer::Apply(stmts)) if self.connected => {
                    e.busy = true;
                    e.error = None;
                    let id = *tab;
                    self.backend.exec(stmts, self.cb(ctx, move |r| Msg::CommentsSet(id, r)));
                }
                Some(crate::comments_dialog::Answer::Apply(_)) => e.error = Some(tr("Not connected").into()),
                Some(crate::comments_dialog::Answer::Cancel) => self.comments_edit = None,
                None => {}
            }
        }
        if let Some((kind, name)) = self.recompile_ask.clone() {
            if let Some(go) = recompile_dialog(ctx, &format!("{kind} {name}")) {
                self.recompile_ask = None;
                if go && self.connected { self.recompile(ctx, kind, name, true); }
            }
        }
        if let Some(a) = self.recycle_ask.as_mut() {
            match recycle_dialog(ctx, a, self.open_tx) {
                Some(true) if self.connected => {
                    a.busy = true;
                    a.error = None;
                    let a = a.clone();
                    self.recycle(ctx, a);
                }
                Some(true) => a.error = Some(tr("Not connected").into()),
                Some(false) => self.recycle_ask = None,
                None => {}
            }
        }
        if let Some(d) = self.diff_apply.as_mut() {
            // (it stays, without answering, while the old source is being saved)
            match crate::diff_apply::show(ctx, d).filter(|_| !self.file_dialog) {
                Some(crate::diff_apply::Answer::Read(req)) => {
                    let object = format!("{} {}", req.kind, req.name);
                    self.backend.source(req, self.cb(ctx, move |r| Msg::DiffSource(object, r)));
                }
                Some(crate::diff_apply::Answer::Open) => {
                    let (kind, name) = d.object();
                    let title = format!("{kind}: {name}");
                    if self.tabs.iter().any(|t| t.title == title && t.is_sql_editor() && t.sql_changed()) {
                        d.error = Some(trf!("The tab {} has changes of its own: compile them, or close it first.", title));
                    } else if let Some((name, text)) = d.restore_script().filter(|_| d.keep()) {
                        d.error = None;
                        self.file_dialog = cfg!(not(target_arch = "wasm32"));
                        files::save(None, name, text, cfg!(windows), self.cb(ctx, Msg::DiffSourceSaved));
                    } else {
                        self.open_patched(ctx);
                    }
                }
                Some(crate::diff_apply::Answer::Cancel) => self.diff_apply = None,
                None => {}
            }
        }
        if let Some(d) = self.drop_table.as_mut() {
            match crate::drop_table::show(ctx, d, self.connected && self.open_tx) {
                Some(crate::drop_table::Answer::Drop(sql)) if self.connected => {
                    d.busy = true;
                    d.error = None;
                    let (name, view) = (d.name.clone(), d.view);
                    self.backend.exec(vec![sql], self.cb(ctx, move |r| Msg::TableDropped(name, view, r)));
                }
                Some(crate::drop_table::Answer::Drop(_)) => d.error = Some(tr("Not connected").into()),
                Some(crate::drop_table::Answer::Cancel) => self.drop_table = None,
                None => {}
            }
        }
        if self.connected {
            for table in want_cols {
                if self.cols.contains_key(&table) { continue; }
                self.cols.insert(table.clone(), None);
                self.backend.columns(table.clone(), self.cb(ctx, move |r| Msg::Columns(table, r)));
            }
        }
        if do_connect { self.backend.connect(self.login.clone(), self.cb(ctx, Msg::Connected)); }
        if do_refresh { self.refresh(ctx); }
        if let Some(name) = open {
            let kind = self.kind_name().to_string();
            let b = ObjReq { kind: kind.clone(), name: name.clone() };
            self.backend.source(b, self.cb(ctx, move |r| Msg::Source(kind, name, r)));
        }
        if let Some(name) = recompile { self.recompile(ctx, self.kind_name().to_string(), name, false); }
        if let Some(id) = compare { self.start_compare(ctx, id); }
        if let Some((id, line)) = to_editor {
            match self.tabs.iter().position(|t| t.id == id) {
                Some(i) => {
                    self.active = i;
                    let t = &mut self.tabs[i];
                    let starts = line_starts(&t.sql);
                    let at = starts[(line - 1).min(starts.len() - 1)].1;
                    t.find.select = Some((at, at));
                }
                None => self.status = tr("The editor compared here is closed").into(),
            }
        }
        if let Some(t) = diff_text.and_then(|i| self.tabs.get(i)) {
            let (title, path) = (t.title.clone(), t.file_path.clone());
            let text = t.diff.as_ref().map(|d| d.text.clone()).unwrap_or_default();
            match path.as_ref().and_then(|p| self.tabs.iter().position(|t| t.file_path.as_ref() == Some(p) && t.diff.is_none())) {
                Some(i) => self.active = i,
                None => {
                    let crlf = t.crlf;
                    self.add_tab(title.clone(), text, false);
                    let t = self.tabs.last_mut().unwrap();
                    (t.file_name, t.file_path, t.crlf) = (Some(title), path, crlf);
                    t.disk.text = Some(t.sql.clone());
                }
            }
        }
        // one native dialog at a time; the browser's picker may never report being cancelled, so it is not tracked
        if let Some(cmd) = file_cmd.filter(|_| !self.file_dialog) {
            let tab = self.tabs.get(self.active).filter(|t| t.is_sql_editor());
            match (cmd, tab) {
                (FileCmd::Open, _) => {
                    self.file_dialog = cfg!(not(target_arch = "wasm32"));
                    files::open(self.cb(ctx, Msg::FileOpened));
                }
                (_, Some(t)) => {
                    let path = if cmd == FileCmd::SaveAs { None } else { t.file_path.clone() };
                    let name = t.file_name.clone().unwrap_or_else(|| files::suggested_name(&t.title));
                    let (id, text, crlf) = (t.id, t.sql.clone(), t.crlf);
                    self.file_dialog = cfg!(not(target_arch = "wasm32")) && path.is_none();
                    let written = text.clone();
                    files::save(path, name, text, crlf, self.cb(ctx, move |r| Msg::FileSaved(id, written, r)));
                }
                _ => {} // nothing to save in a table editor, search or debug tab
            }
        }
        if let Some((name, from)) = declaration.filter(|_| self.connected) {
            self.decl_from = from;
            self.status = trf!("Looking up {}…", name);
            self.backend.declaration(name, self.cb(ctx, Msg::Declared));
        }
        if let Some((name, view)) = open_table { self.open_table_view(name, view); }
        if let Some(name) = open_seq { self.open_sequence(name); }
        if let Some(name) = open_mview { self.open_mview(name); }
        if let Some(name) = open_syn { self.open_synonym(name); }
        if let Some(name) = open_link { self.open_link(name); }
        if let Some((name, kind)) = open_java { self.open_java(name, kind); }
        if let Some((name, kind)) = open_db { self.open_database_object(name, kind); }
        if new_view {
            self.add_tab("View: (new)".into(), String::new(), false);
            self.tabs.last_mut().unwrap().table_view = Some(TableView::new_view());
        }
        if let Some(name) = open_job { self.open_job(name); }
        if let Some(name) = query {
            self.add_tab(name.clone(), format!("select * from {}", common::table::display_name(&name)), false);
            run = true;
        }
        if let (Some(rows), Some(id)) = (fetch, fetch_tab) {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) { t.fetching = true; t.run_started = Some(ctx.input(|i| i.time)); }
            self.backend.fetch(FetchReq { cursor: id, rows }, self.cb(ctx, move |r| Msg::Fetched(id, r)));
        }
        if save && self.connected {
            let t = &mut self.tabs[self.active];
            if let Some(RunResp::Rows { rows, edit: Some(e), .. }) = &t.result {
                let (req, sent) = build_save(e, rows, &t.edits, &t.new_rows, &t.deleted_rows, self.autocommit);
                let structural = !req.inserts.is_empty() || !req.deletes.is_empty();
                let id = t.id;
                t.saving = true;
                t.status = tr("Saving…").into();
                self.backend.save(req, self.cb(ctx, move |r| Msg::Saved(id, sent, structural, r)));
            }
        }
        if let Some(name) = debug {
            let kind = self.kind_name().to_string();
            self.add_tab(format!("Debug: {name}"), String::new(), false);
            let t = self.tabs.last_mut().unwrap();
            t.debug = Some(DebugTab::new());
            let id = t.id;
            self.backend.debug_template(ObjReq { kind, name }, self.cb(ctx, move |r| Msg::DebugTemplate(id, r)));
        }
        if let Some(t) = self.tabs.get(self.active).filter(|t| t.debug.is_some()) {
            let id = t.id;
            let run = t.debug.as_ref().map_or(0, |d| d.run);
            match std::mem::replace(&mut debug_action, debugger::Action::None) {
                debugger::Action::Start(r) => {
                    // one debug session per connection: starting here ends the one in any other tab
                    for o in self.tabs.iter_mut().filter(|o| o.id != id) { if let Some(d) = &mut o.debug { d.detached(); } }
                    self.backend.debug_start(r, self.cb(ctx, move |r| Msg::DebugStopped(id, run, r)));
                }
                debugger::Action::Step(r) => self.backend.debug_step(r, self.cb(ctx, move |r| Msg::DebugStopped(id, run, r))),
                debugger::Action::Break(r) => self.backend.debug_break(r, self.cb(ctx, move |r| Msg::DebugBreak(id, r))),
                debugger::Action::Values(names) => self.backend.debug_values(names, self.cb(ctx, move |r| Msg::DebugValues(id, r))),
                // the running call then ends with "Debugging stopped while …", shown if it comes
                debugger::Action::Stop => self.backend.debug_stop(),
                debugger::Action::None => {}
            }
        }
        if open_search {
            match self.tabs.iter().position(|t| t.search.is_some()) {
                Some(i) => self.active = i,
                None => {
                    self.add_tab(tr("Search in source").into(), String::new(), false);
                    self.tabs.last_mut().unwrap().search = Some(SourceSearch::new());
                }
            }
        }
        match std::mem::replace(&mut search_action, source_search::Action::None) {
            source_search::Action::Search(req) => {
                let id = self.tabs[self.active].id;
                self.backend.search(req, self.cb(ctx, move |r| Msg::Searched(id, r)));
            }
            source_search::Action::Open(hit) => {
                let (q, case) = self.tabs[self.active].search.as_ref().map(|s| s.searched()).unwrap_or_default();
                let title = format!("{}: {}", hit.kind, hit.name);
                // an object already open is shown and jumped in; otherwise its source is loaded first
                if let Some(i) = self.tabs.iter().position(|t| t.title == title && t.table.is_none() && t.search.is_none()) {
                    self.active = i;
                    self.tabs[i].find.jump(q, case, hit.line);
                } else {
                    self.jumps.insert((hit.kind.clone(), hit.name.clone()), (q, case, hit.line));
                    let (kind, name) = (hit.kind, hit.name);
                    let b = ObjReq { kind: kind.clone(), name: name.clone() };
                    self.backend.source(b, self.cb(ctx, move |r| Msg::Source(kind, name, r)));
                }
            }
            source_search::Action::None => {}
        }
        if let Some(name) = edit_table { self.open_table_editor(ctx, name); }
        if let Some(t) = self.tabs.get_mut(self.active) {
            if let Some(ed) = &mut t.table {
                let id = t.id;
                match std::mem::replace(&mut table_action, table_editor::Action::None) {
                    table_editor::Action::Apply(stmts) => {
                        ed.busy = true;
                        t.status = tr("Applying…").into();
                        let name = dict_name(&ed.def.name);
                        self.backend.exec(stmts, self.cb(ctx, move |r| Msg::Applied(id, name, r)));
                    }
                    table_editor::Action::Reload => if let Some(o) = &ed.orig {
                        ed.busy = true;
                        self.backend.table(dict_name(&o.name), self.cb(ctx, move |r| Msg::TableLoaded(id, r)));
                    },
                    table_editor::Action::Stop => self.backend.cancel(),
                    table_editor::Action::None => {}
                }
            }
        }
        let run = run && self.tabs.get(self.active).is_some_and(|t| t.is_sql_editor());
        // Ctrl+Enter in the editor runs the statement at the cursor, as F5 does
        let run = run || ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(RUN_AT_CURSOR))).is_some();
        let busy = self.tabs.get(self.active).is_some_and(|t| t.script.is_some() || t.run_started.is_some());
        let editor = self.tabs.get(self.active).is_some_and(|t| t.is_sql_editor());
        if (run || run_script) && editor && self.connected && self.bind_ask.is_none() && !busy {
            self.start_run(ctx, self.active, run_script, false);
        }
        if let Some(a) = self.bind_ask.as_mut() {
            match crate::bind_dialog::show(ctx, a, &self.regional) {
                Some(true) => {
                    a.remember(&mut self.bind_values);
                    self.bind_values_changed = true;
                    let tab = a.tab;
                    let script = a.script;
                    self.bind_ask = None;
                    if let Some(i) = self.tabs.iter().position(|t| t.id == tab).filter(|_| self.connected) { self.start_run(ctx, i, script, true); }
                }
                Some(false) => self.bind_ask = None,
                None => {}
            }
        }
        // written at once, so that they survive a crash or power loss too
        if std::mem::take(&mut self.bind_values_changed) {
            if let Some(st) = frame.storage_mut() {
                eframe::set_value(st, "bind_values", &self.bind_values);
                st.flush();
            }
        }
        // the folders of "Open…" and "Save as…", once one changes
        let dirs = (files::open_dir(), files::save_dir());
        if dirs != self.dirs_saved {
            if let Some(st) = frame.storage_mut() {
                eframe::set_value(st, "open_dir", &dirs.0);
                eframe::set_value(st, "save_dir", &dirs.1);
                st.flush();
            }
            self.dirs_saved = dirs;
        }
        // the texts typed in "Search in source" tabs too: the session is written once one changes
        let searches: Vec<(String, bool)> = self.tabs.iter().filter_map(|t| t.search.as_ref()).map(|f| (f.query.clone(), f.match_case)).collect();
        if searches != self.searches_saved || std::mem::take(&mut self.session_dirty) {
            if let (Some(st), Some(owner)) = (frame.storage_mut(), self.session_owner.clone()) {
                self.sessions.insert(owner, self.session());
                eframe::set_value(st, "sessions", &self.sessions);
                st.flush();
            }
            self.searches_saved = searches;
        }
    }
}

pub(crate) const KW: &[&str] = &[
    "SELECT","FROM","WHERE","AND","OR","NOT","IN","IS","NULL","LIKE","BETWEEN","EXISTS","AS","ON","JOIN","INNER","LEFT","RIGHT",
    "FULL","OUTER","CROSS","GROUP","BY","ORDER","HAVING","UNION","ALL","INTERSECT","MINUS","DISTINCT","INSERT","INTO","VALUES",
    "UPDATE","SET","DELETE","MERGE","USING","WHEN","MATCHED","CREATE","OR","REPLACE","ALTER","DROP","TRUNCATE","TABLE","VIEW",
    "INDEX","SEQUENCE","TRIGGER","PROCEDURE","FUNCTION","PACKAGE","BODY","TYPE","SYNONYM","GRANT","REVOKE","COMMIT","ROLLBACK",
    "SAVEPOINT","CONSTRAINT","PRIMARY","KEY","FOREIGN","REFERENCES","UNIQUE","CHECK","DEFAULT","WITH","CASE","THEN","ELSE","ELSIF",
    "END","BEGIN","DECLARE","IF","LOOP","WHILE","FOR","EXIT","CONTINUE","RETURN","RETURNS","IS","CURSOR","OPEN","FETCH","CLOSE",
    "EXCEPTION","RAISE","PRAGMA","OUT","INOUT","ROWTYPE","BULK","COLLECT","FORALL","EXECUTE","IMMEDIATE","ROWNUM","ROWID","DUAL",
    "VARCHAR2","NUMBER","DATE","TIMESTAMP","CLOB","BLOB","BOOLEAN","INTEGER","CHAR","ASC","DESC","FOR","LIMIT","OFFSET","ROWS","ONLY",
    "OF","EACH","ROW","BEFORE","AFTER","INSTEAD","OTHERS","PRIOR","CONNECT","START","NATURAL","PARTITION","OVER","WITHIN","FIRST",
    "LAST","NEXT","NULLS","RECORD","CONSTANT","NOCOPY","SIBLINGS","FOUND","NOTFOUND","ROWCOUNT","ISOPEN","TRUE","FALSE",
    "LATERAL","COMMENT","COLUMN",
];

/// Whether "Open declaration" is offered for a name: not for an SQL keyword (`SELECT`, `NUMBER`, `DUAL`, …) or a
/// built-in SQL function (`COUNT`, `ROUND`, `SYSDATE`, …).
fn declarable(name: &str) -> bool {
    let n = name.to_uppercase();
    !KW.contains(&n.as_str()) && !complete::FUNCTIONS.iter().any(|(f, _)| *f == n)
}

/// Whether the word `w` (in capitals) is a call of a built-in SQL function, followed by `rest`: a name from
/// completion's list with `(` after it, or one used without brackets (SYSDATE, USER, …). A member (`t.count`) is not.
fn builtin_call(w: &str, after_dot: bool, rest: &str) -> bool {
    static NAMES: std::sync::OnceLock<HashMap<&str, bool>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| complete::FUNCTIONS.iter().map(|(n, args)| (*n, args.is_empty())).collect());
    !after_dot && names.get(w).is_some_and(|&bare| bare || rest.trim_start().starts_with('('))
}

/// What a piece of the editor's text is, for its colour.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Class { Plain, Keyword, Str, Comment, Number, Function, /** A column's alias in a SELECT list. */ Alias }

/// Small SQL / PL-SQL tokenizer: the pieces of the text and their classes. Words, quoted names, strings, numbers and
/// comments are one piece each; any other character (space, bracket, comma…) is a piece of its own.
pub(crate) fn classify(text: &str) -> Vec<(std::ops::Range<usize>, Class)> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let (s, c) = (i, b[i]);
        let class = if c == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' { i += 1; }
            Class::Comment
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) { i += 1; }
            i = (i + 2).min(b.len());
            Class::Comment
        } else if c == b'\'' {
            i += 1;
            while i < b.len() {
                if b[i] == b'\'' {
                    if b.get(i + 1) == Some(&b'\'') { i += 2; continue; }
                    i += 1;
                    break;
                }
                i += 1;
            }
            Class::Str
        } else if c == b'"' {
            // a quoted name, whatever words it has
            i += 1;
            while i < b.len() && b[i] != b'"' && b[i] != b'\n' { i += 1; }
            if b.get(i) == Some(&b'"') { i += 1; }
            Class::Plain
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') { i += 1; }
            Class::Number
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b"_$#".contains(&b[i])) { i += 1; }
            let w = text[s..i].to_uppercase();
            if KW.contains(&w.as_str()) { Class::Keyword }
            else if builtin_call(&w, s > 0 && b[s - 1] == b'.', &text[i..]) { Class::Function }
            else { Class::Plain }
        } else {
            i += text[i..].chars().next().unwrap().len_utf8();
            Class::Plain
        };
        out.push((s..i, class));
    }
    mark_aliases(text, &mut out);
    out
}

/// Marks the columns' aliases in the SELECT lists: the name after AS, or a name right after a column's expression
/// (`count(*) cnt`, `e.sal salary`, `'x' "Text"`). A list runs from SELECT to its FROM, INTO or BULK (COLLECT INTO),
/// at the same bracket depth; subqueries in brackets have lists of their own.
fn mark_aliases(text: &str, pieces: &mut [(std::ops::Range<usize>, Class)]) {
    type Pieces = [(std::ops::Range<usize>, Class)];
    let t = |k: usize, p: &Pieces| -> &str { &text[p[k].0.clone()] };
    let is_kw = |k: usize, p: &Pieces, w: &str| p[k].1 == Class::Keyword && t(k, p).eq_ignore_ascii_case(w);
    // a name that is not a keyword: a word, or a quoted name
    let is_name = |k: usize, p: &Pieces| p[k].1 == Class::Plain && t(k, p).starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '"');
    // the last piece of a column's expression (the alias comes after it)
    let ends_expr = |k: usize, p: &Pieces| match p[k].1 {
        Class::Plain => is_name(k, p) || t(k, p) == ")",
        Class::Str | Class::Number | Class::Function => true,
        Class::Keyword => ["END", "NULL", "ROWNUM", "ROWID", "TRUE", "FALSE"].iter().any(|w| t(k, p).eq_ignore_ascii_case(w)),
        _ => false,
    };
    // one column of a list: its pieces at the list's depth (a bracketed part shows as its brackets)
    let finish = |item: &[usize], p: &mut Pieces| {
        let [.., before, last] = item else { return };
        let (before, last) = (*before, *last);
        let named_as = is_kw(before, p, "AS") && (is_name(last, p) || p[last].1 == Class::Keyword);
        if named_as || is_name(last, p) && ends_expr(before, p) { p[last].1 = Class::Alias; }
    };
    let mut depth = 0i32;
    // the lists being read: the depth of their SELECT, and the pieces of the current column
    let mut lists: Vec<(i32, Vec<usize>)> = vec![];
    for k in 0..pieces.len() {
        if pieces[k].1 == Class::Comment || text[pieces[k].0.clone()].trim().is_empty() { continue; }
        let piece = t(k, pieces);
        let in_list = lists.last().is_some_and(|(d, _)| *d == depth);
        if piece == "(" {
            if in_list { lists.last_mut().unwrap().1.push(k); }
            depth += 1;
        } else if piece == ")" {
            depth -= 1;
            // a list inside the brackets ends with them
            while lists.last().is_some_and(|(d, _)| *d > depth) {
                let (_, item) = lists.pop().unwrap();
                finish(&item, pieces);
            }
            if let Some((d, item)) = lists.last_mut() { if *d == depth { item.push(k); } }
        } else if is_kw(k, pieces, "SELECT") {
            lists.push((depth, vec![]));
        } else if in_list {
            let ends_list = piece == ";" || ["FROM", "INTO", "BULK"].iter().any(|w| is_kw(k, pieces, w));
            if piece == "," || ends_list {
                let item = std::mem::take(&mut lists.last_mut().unwrap().1);
                finish(&item, pieces);
                if ends_list { lists.pop(); }
            } else {
                lists.last_mut().unwrap().1.push(k);
            }
        }
    }
    // (a statement still being typed)
    for (_, item) in lists { finish(&item, pieces); }
}

/// The editor's text, coloured (no wrapping, so line numbers stay aligned).
pub(crate) fn highlight(text: &str, font: FontId, dark: bool) -> LayoutJob {
    let rgb = Color32::from_rgb;
    let (kw, st, cm, nu, pl, fu, al) = if dark {
        (rgb(86, 156, 214), rgb(206, 145, 120), rgb(106, 153, 85), rgb(181, 206, 168), rgb(212, 212, 212), rgb(255, 198, 60), rgb(78, 201, 176))
    } else {
        (rgb(0, 0, 200), rgb(163, 21, 21), rgb(0, 128, 0), rgb(9, 134, 88), rgb(30, 30, 30), rgb(150, 0, 190), rgb(0, 112, 140))
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    for (range, class) in classify(text) {
        let color = match class {
            Class::Plain => pl, Class::Keyword => kw, Class::Str => st, Class::Comment => cm, Class::Number => nu,
            Class::Function => fu, Class::Alias => al,
        };
        job.append(&text[range], 0.0, TextFormat::simple(font.clone(), color));
    }
    // an empty text still has a line of the font's height: without a section it has none, and the cursor and the
    // line number are drawn at its top, half outside the editor
    if text.is_empty() { job.append("", 0.0, TextFormat::simple(font, pl)); }
    job
}

/// The pending changes of a result: edited rows' cells, added rows with values, and rows to delete. A row added and then
/// marked for deletion cancels out, and an added row left empty is nothing to save.
fn change_count(edits: &HashMap<(usize, usize), Option<String>>, new_rows: &BTreeSet<usize>, deleted: &BTreeSet<usize>) -> usize {
    let cells = edits.keys().filter(|(r, _)| !new_rows.contains(r) && !deleted.contains(r)).count();
    let added = new_rows.iter().filter(|r| !deleted.contains(r) && edits.keys().any(|(er, _)| er == *r)).count();
    cells + added + deleted.iter().filter(|r| !new_rows.contains(r)).count()
}

/// The request that saves a result's pending changes, and the edits it applies to existing rows.
fn build_save(e: &EditInfo, rows: &[Vec<Option<String>>], edits: &HashMap<(usize, usize), Option<String>>,
              new_rows: &BTreeSet<usize>, deleted: &BTreeSet<usize>, autocommit: bool) -> (SaveReq, Vec<((usize, usize), Option<String>)>) {
    let key_of = |r: usize| e.key.iter().map(|k| rows[r][k.0].clone()).collect::<Vec<_>>();
    let mut by_row: BTreeMap<usize, Vec<(usize, Option<String>)>> = BTreeMap::new();
    for (&(r, c), v) in edits { by_row.entry(r).or_default().push((c, v.clone())); }
    // the columns of a row's edits, in column order
    let set_of = |cells: &[(usize, Option<String>)]| {
        let mut cells = cells.to_vec();
        cells.sort_by_key(|x| x.0);
        cells.into_iter().filter_map(|(c, v)| Some((e.cols[c].clone()?, v))).collect::<Vec<_>>()
    };
    let (mut updates, mut inserts, mut sent) = (vec![], vec![], vec![]);
    for (r, cells) in &by_row {
        if deleted.contains(r) { continue; }
        if new_rows.contains(r) {
            inserts.push(set_of(cells));
        } else {
            updates.push(RowEdit { key: key_of(*r), set: set_of(cells) });
            sent.extend(cells.iter().map(|(c, v)| ((*r, *c), v.clone())));
        }
    }
    let deletes = deleted.iter().filter(|r| !new_rows.contains(r)).map(|r| key_of(*r)).collect();
    let req = SaveReq {
        table: e.table.clone(), key_cols: e.key.iter().map(|k| k.1.clone()).collect(), rows: updates, deletes, inserts, autocommit,
    };
    (req, sent)
}

/// One line per tab with unsaved work (at most 10, then a count of the rest), for the close-window question.
fn unsaved_summary(tabs: &[Tab]) -> Vec<String> {
    const MAX: usize = 10;
    let all: Vec<String> = tabs.iter()
        .filter_map(|t| { let u = t.unsaved(); (!u.is_empty()).then(|| format!("{}: {}", shown_title(&t.title), u.join(", "))) })
        .collect();
    if all.len() <= MAX { return all; }
    let rest = all.len() - MAX;
    let mut v: Vec<String> = all.into_iter().take(MAX).collect();
    v.push(trf!("and {} more", rest));
    v
}

/// A statement running this long (seconds) shows its time in the warning color.
const LONG_RUN: f64 = 10.;

/// The time a statement has run: tenths of a second for the first minute, then minutes and seconds (and hours).
fn run_time(secs: f64) -> String {
    if secs < 60. { return format!("{secs:.1} s"); }
    let s = secs as u64;
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

/// Where a tab dragged to `p` goes, among the tabs drawn at `rects`: next to the tab nearest to it, and whether after
/// it (`p` is past its middle) or before. (The tabs wrap into rows; the nearest tab is on the row under the pointer.)
fn drop_slot(rects: &[egui::Rect], p: egui::Pos2) -> (usize, bool) {
    // (the row first, then along it)
    let away = |v: f32, r: egui::Rangef| (r.min - v).max(v - r.max).max(0.);
    let off = |r: &egui::Rect| (away(p.y, r.y_range()), away(p.x, r.x_range()));
    let Some((i, r)) = rects.iter().enumerate().min_by(|a, b| off(a.1).partial_cmp(&off(b.1)).unwrap_or(std::cmp::Ordering::Equal)) else { return (0, false) };
    (i, p.x >= r.center().x)
}

/// A tab's title in the interface language. Titles are kept in English ("Table: EMP", "Debug: P", "Job: (new)"): the
/// saved session reads the table's name back from them.
fn shown_title(title: &str) -> String {
    match title {
        "Table: (new)" => tr("Table: (new)").to_string(),
        "View: (new)" => tr("View: (new)").to_string(),
        "Job: (new)" => tr("Job: (new)").to_string(),
        _ => if let Some(n) = title.strip_prefix("Table: ") { trf!("Table: {}", n) }
            else if let Some(n) = title.strip_prefix("Debug: ") { trf!("Debug: {}", n) }
            else if let Some(n) = title.strip_prefix("Job: ") { trf!("Job: {}", n) }
            else { title.to_string() },
    }
}

/// A tab of the main tab bar: one control, styled like a selectable label, with a small "x" inside its right edge.
/// Returns its response and whether the click was on the "x" (rather than on the tab itself). The tab can be dragged.
/// A tab whose statement is `running` has a spinner before its title.
fn tab_label(ui: &mut egui::Ui, title: &str, selected: bool, running: bool) -> (egui::Response, bool) {
    const X: f32 = 8.; // size of the cross
    const SPIN: f32 = 12.; // size of the spinner
    let pad = ui.spacing().button_padding;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(title.to_string(), font, ui.visuals().text_color());
    let spin = if running { SPIN + 5. } else { 0. };
    let size = vec2(pad.x + spin + galley.size().x + 6. + X + pad.x, (galley.size().y + 2. * pad.y).max(ui.spacing().interact_size.y));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    // the "x" answers in the whole right end of the tab, which is easier to hit than the cross itself
    let zone = egui::Rect::from_min_max(pos2(rect.right() - pad.x - X - 3., rect.top()), rect.right_bottom());
    let over = |p: Option<egui::Pos2>| p.is_some_and(|p| zone.contains(p));
    let over_x = resp.hovered() && over(ui.input(|i| i.pointer.hover_pos()));
    let close_clicked = resp.clicked() && over(resp.interact_pointer_pos());
    let v = ui.style().interact_selectable(&resp, selected);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected || resp.hovered() {
            p.rect(rect, v.corner_radius, v.weak_bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
        }
        if running {
            let at = egui::Rect::from_center_size(pos2(rect.left() + pad.x + SPIN / 2., rect.center().y), vec2(SPIN, SPIN));
            egui::Spinner::new().size(SPIN).color(ui.visuals().warn_fg_color).paint_at(ui, at);
        }
        p.galley_with_override_text_color(pos2(rect.left() + pad.x + spin, rect.center().y - galley.size().y / 2.), galley, v.text_color());
        let c = pos2(rect.right() - pad.x - X / 2., rect.center().y);
        if over_x { p.circle_filled(c, X * 0.85, ui.visuals().widgets.active.weak_bg_fill); }
        // faint until the pointer is on the tab, so that a row of tabs stays calm
        let color = if over_x || resp.hovered() || selected { v.text_color() } else { ui.visuals().weak_text_color() };
        let (d, stroke) = (X / 2. - 1., egui::Stroke::new(1.2, color));
        p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
        p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
    }
    let resp = if over_x { resp.on_hover_text(tr("Close tab")) } else { resp };
    (resp, close_clicked)
}

/// Records a cell value; setting it back to the value from the database drops the edit.
fn set_cell(edits: &mut HashMap<(usize, usize), Option<String>>, rows: &[Vec<Option<String>>], r: usize, c: usize, v: Option<String>) {
    if rows[r][c] == v { edits.remove(&(r, c)); } else { edits.insert((r, c), v); }
}

/// What the grid's right-click menu copies to the clipboard.
enum CopyWhat { Selection { headers: bool, csv: bool }, Row(usize), All, Line }

/// A rectangle of result cells, (row, column): from where the selection started to where it extends.
#[derive(Clone, Copy, PartialEq, Debug)]
struct CellRange { anchor: (usize, usize), cursor: (usize, usize) }

impl CellRange {
    fn cell(r: usize, c: usize) -> Self { Self { anchor: (r, c), cursor: (r, c) } }
    fn rows(&self) -> std::ops::RangeInclusive<usize> { self.anchor.0.min(self.cursor.0)..=self.anchor.0.max(self.cursor.0) }
    fn cols(&self) -> std::ops::RangeInclusive<usize> { self.anchor.1.min(self.cursor.1)..=self.anchor.1.max(self.cursor.1) }
    fn contains(&self, r: usize, c: usize) -> bool { self.rows().contains(&r) && self.cols().contains(&c) }
    fn count(&self) -> usize { self.rows().count() * self.cols().count() }
}

/// Keyboard moves of the grid's cell cursor.
#[derive(Clone, Copy, Debug)]
enum GridMove { Up, Down, Left, Right, Home, End, Top, Bottom, PageUp, PageDown }

/// The selection after a keyboard move in a grid of `rows` rows and the shown columns `cols`, moving `page` rows
/// on PageUp / PageDown. Shift (`extend`) keeps the selection's start, so the range grows or shrinks; otherwise the
/// selection is the one cell moved to.
fn grid_move(s: CellRange, m: GridMove, extend: bool, rows: usize, cols: std::ops::Range<usize>, page: usize) -> CellRange {
    let (r, c) = s.cursor;
    let (last_r, last_c) = (rows.saturating_sub(1), cols.end.saturating_sub(1));
    let to = match m {
        GridMove::Up => (r.saturating_sub(1), c),
        GridMove::Down => ((r + 1).min(last_r), c),
        GridMove::Left => (r, c.saturating_sub(1).max(cols.start)),
        GridMove::Right => (r, (c + 1).min(last_c)),
        GridMove::Home => (r, cols.start),
        GridMove::End => (r, last_c),
        GridMove::Top => (0, if extend { c } else { cols.start }),
        GridMove::Bottom => (last_r, if extend { c } else { last_c }),
        GridMove::PageUp => (r.saturating_sub(page), c),
        GridMove::PageDown => ((r + page).min(last_r), c),
    };
    if extend { CellRange { anchor: s.anchor, cursor: to } } else { CellRange::cell(to.0, to.1) }
}

/// A tab-separated field: quoted, as spreadsheets expect, when it holds a tab, line break or quote.
fn tsv_field(v: &str) -> String {
    if v.contains(['\t', '\n', '\r', '"']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() }
}

/// The text of selected cells: tab-separated lines that paste as a block into spreadsheets (optionally with the
/// column names first), or CSV. A single cell without headers is its plain value. NULL is empty.
fn selection_text<'a>(columns: &[String], s: CellRange, headers: bool, as_csv: bool, value: impl Fn(usize, usize) -> Option<&'a str>) -> String {
    let (rows, cols) = (s.rows(), s.cols());
    let names = &columns[cols.clone()];
    if as_csv {
        return csv(names, rows.map(|r| cols.clone().map(|c| value(r, c)).collect()));
    }
    if s.count() == 1 && !headers { return value(*rows.start(), *cols.start()).unwrap_or("").to_string(); }
    let mut lines: Vec<String> = vec![];
    if headers { lines.push(names.iter().map(|n| tsv_field(n)).collect::<Vec<_>>().join("\t")); }
    for r in rows {
        lines.push(cols.clone().map(|c| tsv_field(value(r, c).unwrap_or(""))).collect::<Vec<_>>().join("\t"));
    }
    lines.join("\n")
}

/// The right-click menu items that copy the selection.
fn copy_selection_items(ui: &mut egui::Ui, count: usize, copy: &mut Option<CopyWhat>) {
    let label = if count == 1 { tr("Copy value").to_string() } else { trf!("Copy {} cells", count) };
    let key = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::C));
    if ui.add(egui::Button::new(label).shortcut_text(key)).clicked() { *copy = Some(CopyWhat::Selection { headers: false, csv: false }); ui.close(); }
    if ui.button(tr("Copy with column names")).clicked() { *copy = Some(CopyWhat::Selection { headers: true, csv: false }); ui.close(); }
    if ui.button(tr("Copy selection as CSV")).clicked() { *copy = Some(CopyWhat::Selection { headers: true, csv: true }); ui.close(); }
    if count > 1 && ui.button(tr("Copy as one comma-separated line"))
        .on_hover_text(tr("The values one after another, as stored (e.g. 10, 20, 30); NULLs are left out")).clicked() {
        *copy = Some(CopyWhat::Line);
        ui.close();
    }
}

/// The selected values on one line, separated by commas (row by row), as stored; NULLs are left out.
fn line_text<'a>(s: CellRange, value: impl Fn(usize, usize) -> Option<&'a str>) -> String {
    s.rows().flat_map(|r| s.cols().map(move |c| (r, c))).filter_map(|(r, c)| value(r, c)).collect::<Vec<_>>().join(", ")
}

/// A CSV field: quoted when it holds a comma, quote, line break or edge spaces (quotes doubled); NULL is empty.
fn csv_field(v: Option<&str>) -> String {
    let v = v.unwrap_or("");
    if v.contains([',', '"', '\n', '\r']) || v.starts_with(' ') || v.ends_with(' ') {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// CSV text with a header line, one line per row.
fn csv<'a>(columns: &[String], rows: impl IntoIterator<Item = Vec<Option<&'a str>>>) -> String {
    let mut out = columns.iter().map(|c| csv_field(Some(c))).collect::<Vec<_>>().join(",");
    for r in rows {
        out.push('\n');
        out += &r.into_iter().map(csv_field).collect::<Vec<_>>().join(",");
    }
    out.push('\n');
    out
}

/// A result cell: its value (NULL in italics, an unsaved value in `changed`, a row to delete struck through), or the
/// text field while it is edited (Enter or clicking elsewhere keeps the value, Esc cancels, empty is NULL). Returns
/// whether it is being edited.
#[allow(clippy::too_many_arguments)]
fn cell_content(ui: &mut egui::Ui, cell: &mut Option<CellEdit>, edits: &mut HashMap<(usize, usize), Option<String>>,
    rows: &[Vec<Option<String>>], (r, c): (usize, usize), kind: ColKind, new_row: bool, deleted: bool,
    (value_color, changed): (Color32, Color32)) -> bool {
    if let Some(ce) = cell.as_mut().filter(|ce| (ce.row, ce.col) == (r, c)) {
        // numbers and dates are edited in the regional format, and stored again in the grid's own form (text in that
        // form is taken as it is)
        let reg = regional(ui.ctx());
        if ce.focus { ce.text = reg.edit_text(&ce.text, kind); }
        let dated = matches!(kind, ColKind::Date | ColKind::Timestamp);
        // a date's calendar (the button at the right, or Alt+Down), open while it is kept here
        let cal_id = egui::Id::unique(("rustora_calendar", r, c));
        let mut cal = if dated { ui.data(|d| d.get_temp::<Option<crate::calendar::Calendar>>(cal_id)).flatten() } else { None };
        let (resp, button) = ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let button = dated.then(|| calendar_button(ui));
            let resp = ui.add(egui::TextEdit::singleline(&mut ce.text).text_color(value_color).desired_width(f32::INFINITY).margin(vec2(2., 0.)));
            (resp, button)
        }).inner;
        let commit = |ce: &CellEdit, edits: &mut HashMap<(usize, usize), Option<String>>| {
            let v = (!ce.text.is_empty()).then(|| reg.parse(&ce.text, kind).unwrap_or_else(|| ce.text.clone()));
            set_cell(edits, rows, r, c, v);
        };
        let current = |ce: &CellEdit| reg.parse(&ce.text, kind).unwrap_or_else(|| ce.text.clone());
        let alt_down = dated && resp.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowDown));
        if button.as_ref().is_some_and(|b| b.clicked()) || alt_down {
            cal = match cal { Some(_) => None, None => Some(crate::calendar::Calendar::new(Some(&current(ce)))) };
        }
        let on_button = button.as_ref().is_some_and(|b| b.hovered());
        let mut done = false;
        if let Some(calendar) = cal.as_mut() {
            let sunday_first = reg.date.trim_start().get(..2).is_some_and(|p| p.eq_ignore_ascii_case("MM"));
            let shown = egui::Area::new(cal_id).order(egui::Order::Foreground).fixed_pos(resp.rect.left_bottom() + vec2(0., 2.))
                .constrain(true).show(ui.ctx(), |ui| egui::Frame::popup(ui.style()).show(ui, |ui| calendar.show(ui, sunday_first)).inner);
            let (close_key, pressed, pointer) = ui.input(|i| (i.key_pressed(Key::Escape), i.pointer.any_pressed(), i.pointer.interact_pos()));
            if let Some(v) = shown.inner {
                ce.text = reg.edit_text(&v, kind);
                cal = None;
            } else if close_key {
                cal = None;
            } else if pressed && pointer.is_some_and(|p| !shown.response.rect.contains(p) && !resp.rect.contains(p) && !on_button) {
                // a click elsewhere ends the edit, as it does without the calendar
                commit(ce, edits);
                done = true;
            }
        }
        if dated {
            let keep = if done { None } else { cal.clone() };
            ui.data_mut(|d| d.insert_temp(cal_id, keep));
        }
        if std::mem::take(&mut ce.focus) { resp.request_focus(); }
        else if done {
            *cell = None;
        } else if resp.lost_focus() && cal.is_none() && !on_button {
            if !ui.input(|i| i.key_pressed(Key::Escape)) { commit(ce, edits); }
            *cell = None;
        } else if cal.is_none() && !resp.has_focus() {
            // back from the calendar: on typing
            resp.request_focus();
        }
        return true;
    }
    let v = edits.get(&(r, c)).unwrap_or(&rows[r][c]);
    let mut txt = match v {
        Some(s) if kind == ColKind::Blob => RichText::new(blob_label(s)).italics().color(value_color),
        Some(s) => RichText::new(regional(ui.ctx()).show(s, kind)).color(value_color),
        None => RichText::new("NULL").italics().weak(),
    };
    if edits.contains_key(&(r, c)) || new_row { txt = txt.color(changed); }
    if deleted { txt = txt.strikethrough().color(ui.visuals().error_fg_color); }
    ui.add(egui::Label::new(txt).truncate().selectable(false));
    false
}

/// Set (in egui's temporary data) when a BLOB cell is to be viewed: its row and column in the active tab's result.
const BLOB_REQUEST: &str = "blob_request";

/// Opens a BLOB or CLOB cell in the BLOB viewer's window.
fn view_blob(ctx: &egui::Context, r: usize, c: usize) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(BLOB_REQUEST), (r, c)));
}

/// A BLOB cell (its size in bytes) as the grid shows it.
/// The small button of a date cell's editor that opens its calendar: a drawn calendar page.
fn calendar_button(ui: &mut egui::Ui) -> egui::Response {
    let resp = ui.add(egui::Button::new("").min_size(vec2(18., 16.))).on_hover_text(tr("Pick a date (Alt+Down)"));
    let color = if resp.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
    let page = egui::Rect::from_center_size(resp.rect.center(), vec2(10., 9.));
    let p = ui.painter();
    p.rect_stroke(page, 1., egui::Stroke::new(1., color), egui::StrokeKind::Inside);
    p.rect_filled(egui::Rect::from_min_max(page.min, egui::pos2(page.max.x, page.min.y + 3.)), 1., color);
    for (x, y) in [(3., 5.5), (5., 5.5), (7., 5.5), (3., 7.5), (5., 7.5)] {
        p.rect_filled(egui::Rect::from_center_size(page.min + vec2(x, y), vec2(1.2, 1.2)), 0., color);
    }
    resp
}

fn blob_label(size: &str) -> String {
    size.parse().map_or_else(|_| "BLOB".to_string(), |n| format!("BLOB · {}", crate::blob_view::size_text(n)))
}

/// A value as the grid shows it (for tab-separated copies too).
fn shown_value<'a>(reg: &Regional, raw: &'a str, kind: ColKind) -> std::borrow::Cow<'a, str> {
    if kind == ColKind::Blob { std::borrow::Cow::Owned(blob_label(raw)) } else { reg.show(raw, kind) }
}

/// A result cell's right-click menu: View BLOB for a BLOB, Edit, Set NULL and Revert when it can be edited, then the
/// copy items.
#[allow(clippy::too_many_arguments)]
fn cell_menu(resp: &egui::Response, cell: &mut Option<CellEdit>, edits: &mut HashMap<(usize, usize), Option<String>>,
    rows: &[Vec<Option<String>>], (r, c): (usize, usize), kind: ColKind, can_edit: bool, count: usize, copy: &mut Option<CopyWhat>) {
    // (a CLOB's text can hold line breaks and be long: double-click opens it in a window, Edit in the cell)
    let present = edits.get(&(r, c)).unwrap_or(&rows[r][c]).is_some();
    // (a NULL BLOB opens too: a file can be put there)
    if (kind == ColKind::Blob || kind == ColKind::Clob && present) && resp.double_clicked() { view_blob(&resp.ctx, r, c); }
    resp.context_menu(|ui| {
        if kind == ColKind::Blob {
            if ui.button(tr("View BLOB…")).on_hover_text(tr("Show the value as hex, text or an image, save it to a file, or put a file in its place (double-click)")).clicked() {
                view_blob(ui.ctx(), r, c);
                ui.close();
            }
            ui.separator();
        }
        if kind == ColKind::Clob {
            if ui.button(tr("Open in text editor…")).on_hover_text(tr("Read and edit the whole text in a window (double-click)")).clicked() {
                view_blob(ui.ctx(), r, c);
                ui.close();
            }
            ui.separator();
        }
        if can_edit {
            if ui.button(tr("Edit")).clicked() {
                let text = edits.get(&(r, c)).unwrap_or(&rows[r][c]).clone().unwrap_or_default();
                *cell = Some(CellEdit { row: r, col: c, text, focus: true });
                ui.close();
            }
            if ui.button(tr("Set NULL")).clicked() { set_cell(edits, rows, r, c, None); ui.close(); }
            if ui.add_enabled(edits.contains_key(&(r, c)), egui::Button::new(tr("Revert"))).clicked() {
                edits.remove(&(r, c));
                ui.close();
            }
            ui.separator();
        }
        copy_selection_items(ui, count, copy);
        ui.separator();
        if ui.button(tr("Copy row as CSV")).clicked() { *copy = Some(CopyWhat::Row(r)); ui.close(); }
        if ui.button(tr("Copy all as CSV")).clicked() { *copy = Some(CopyWhat::All); ui.close(); }
    });
}

/// The parts of a result the record view shows and changes.
struct RecordGrid<'a> {
    columns: &'a [String],
    types: &'a [ColKind],
    rows: &'a [Vec<Option<String>>],
    edit: &'a Option<EditInfo>,
    first_col: usize,
    edits: &'a mut HashMap<(usize, usize), Option<String>>,
    new_rows: &'a BTreeSet<usize>,
    deleted_rows: &'a BTreeSet<usize>,
    cell: &'a mut Option<CellEdit>,
    sel: &'a mut Option<CellRange>,
    saving: bool,
}

/// The record view (DBeaver's record mode): the row of the cell cursor as a list of its columns and values, with
/// buttons to go to the first / previous / next / last row. Its cells are selected (Shift+click: a range of columns),
/// edited and copied as in the grid. `cursor`: a cell the keyboard moved to, scrolled into view.
fn record_grid(ui: &mut egui::Ui, g: RecordGrid, cursor: Option<(usize, usize)>, (value_color, changed, header_bg): (Color32, Color32, Color32),
    copy: &mut Option<CopyWhat>) {
    let RecordGrid { columns, types, rows, edit, first_col, edits, new_rows, deleted_rows, cell, sel, saving } = g;
    let kind = |c: usize| types.get(c).copied().unwrap_or_default();
    if rows.is_empty() { ui.weak(tr("No rows")); return; }
    // (a BLOB cell holds the value's size: it is changed in the BLOB viewer)
    let editable = |c: usize| !saving && kind(c) != ColKind::Blob && edit.as_ref().is_some_and(|e| e.cols[c].is_some());
    let is_key = |c: usize| edit.as_ref().is_some_and(|e| e.key.iter().any(|k| k.0 == c));
    let (r, col) = sel.map_or((0, first_col), |s| (s.cursor.0.min(rows.len() - 1), s.cursor.1));
    let last = rows.len() - 1;
    let mut go = None;
    ui.horizontal(|ui| {
        if ui.add_enabled(r > 0, egui::Button::new("«")).on_hover_text(tr("First row (Ctrl+Home)")).clicked() { go = Some(0); }
        if ui.add_enabled(r > 0, egui::Button::new("‹")).on_hover_text(tr("Previous row (← or PageUp)")).clicked() { go = Some(r - 1); }
        let mut label = trf!("Row {} of {}", r + 1, rows.len());
        if new_rows.contains(&r) { label += tr(" · new"); }
        if deleted_rows.contains(&r) { label += tr(" · to be deleted"); }
        ui.label(label);
        if ui.add_enabled(r < last, egui::Button::new("›")).on_hover_text(tr("Next row (→ or PageDown)")).clicked() { go = Some(r + 1); }
        if ui.add_enabled(r < last, egui::Button::new("»")).on_hover_text(tr("Last row (Ctrl+End)")).clicked() { go = Some(last); }
    });
    let r = match go {
        Some(to) => {
            // going to another row keeps a cell being edited, as clicking elsewhere does
            if let Some(ce) = cell.take() { set_cell(edits, rows, ce.row, ce.col, (!ce.text.is_empty()).then_some(ce.text)); }
            *sel = Some(CellRange::cell(to, col));
            to
        }
        None => r,
    };
    let (shift, primary_pressed) = ui.input(|i| (i.modifiers.shift, i.pointer.primary_pressed()));
    let dark = ui.visuals().dark_mode;
    ui.visuals_mut().faint_bg_color = if dark { Color32::from_gray(38) } else { Color32::from_gray(234) };
    // keyboard moves jump straight to the field, without the scrolling animation
    if cursor.is_some() { ui.style_mut().scroll_animation = egui::style::ScrollAnimation::none(); }
    let mut tb = TableBuilder::new(ui).id_salt("record_view").striped(true).resizable(true).sense(Sense::click()).min_scrolled_height(0.)
        .column(Column::initial(220.).at_least(60.).clip(true))
        .column(Column::remainder().at_least(120.).clip(true));
    if let Some((_, c)) = cursor { tb = tb.scroll_to_row(c - first_col, None); }
    tb.header(20., |mut h| {
        for name in ["Column", "Value"] {
            h.col(|ui| {
                ui.painter().rect_filled(ui.max_rect().expand2(vec2(4., 0.)), 0., header_bg);
                ui.add(egui::Label::new(RichText::new(tr(name)).strong().color(value_color)).selectable(false));
            });
        }
    })
    .body(|body| body.rows(18., columns.len() - first_col, |mut row| {
        let c = first_col + row.index();
        let in_edit = cell.as_ref().is_some_and(|ce| (ce.row, ce.col) == (r, c));
        row.set_selected(!in_edit && sel.is_some_and(|s| s.contains(r, c)));
        let (_, mut name) = row.col(|ui| {
            ui.add(egui::Label::new(RichText::new(&columns[c]).strong()).truncate().selectable(false));
        });
        if is_key(c) { name = name.on_hover_text(tr("Identifies the row")); }
        else if edit.is_some() && !editable(c) { name = name.on_hover_text(tr("Not editable")); }
        let mut editing = false;
        let (_, value) = row.col(|ui| {
            editing = cell_content(ui, cell, edits, rows, (r, c), kind(c), new_rows.contains(&r), deleted_rows.contains(&r), (value_color, changed));
        });
        if editing { return; }
        for resp in [&name, &value] {
            // press: select this field (Shift: the fields from the selection's start)
            if primary_pressed && resp.is_pointer_button_down_on() {
                *sel = Some(match *sel {
                    Some(s) if shift && s.anchor.0 == r => CellRange { anchor: s.anchor, cursor: (r, c) },
                    _ => CellRange::cell(r, c),
                });
                resp.ctx.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f); });
            }
            if resp.secondary_clicked() && !sel.is_some_and(|s| s.contains(r, c)) { *sel = Some(CellRange::cell(r, c)); }
        }
        let can_edit = editable(c) && !deleted_rows.contains(&r);
        // (a CLOB with a value opens in a window instead)
        let null = edits.get(&(r, c)).unwrap_or(&rows[r][c]).is_none();
        if can_edit && (kind(c) != ColKind::Clob || null) && (name.double_clicked() || value.double_clicked()) {
            let text = edits.get(&(r, c)).unwrap_or(&rows[r][c]).clone().unwrap_or_default();
            *cell = Some(CellEdit { row: r, col: c, text, focus: true });
        }
        let count = sel.map_or(1, |s| s.count());
        for resp in [&name, &value] { cell_menu(resp, cell, edits, rows, (r, c), kind(c), can_edit, count, copy); }
    }));
}

/// A change a column menu makes to how a result is queried.
enum Shape {
    /// Sort by a result column (descending?), or keep the query's own order.
    Sort(Option<(usize, bool)>),
    /// Add a condition to the filter (AND).
    Filter(String),
    NoFilter,
    /// Put a column name in the filter bar, to type a condition after it.
    Type(String),
}

/// A column header's menu items for sorting and filtering. `value`: the selected cell of the column, if one is
/// (its stored value; None inside for NULL): the filter items keep or leave out the rows with that value.
#[allow(clippy::too_many_arguments)]
fn column_menu(ui: &mut egui::Ui, name: &str, c: usize, kind: ColKind, order: Option<(usize, bool)>, value: Option<Option<&str>>,
    filtered: bool, shape: &mut Option<Shape>) {
    let sorted = order.filter(|o| o.0 == c).map(|o| o.1);
    for (label, desc) in [("Sort ascending", false), ("Sort descending", true)] {
        if ui.add(egui::Button::new(tr(label)).selected(sorted == Some(desc))).clicked() { *shape = Some(Shape::Sort(Some((c, desc)))); ui.close(); }
    }
    if order.is_some() && ui.button(tr("Remove sorting")).clicked() { *shape = Some(Shape::Sort(None)); ui.close(); }
    ui.separator();
    let col = common::sql::quote_column(name);
    let conds = match value {
        Some(Some(v)) => {
            let v = common::sql::typed_literal(v, kind);
            [format!("{col} = {v}"), format!("{col} <> {v}")]
        }
        _ => [format!("{col} IS NULL"), format!("{col} IS NOT NULL")],
    };
    for cond in conds {
        // a long value is cut in the menu, not in the filter
        let shown: String = if cond.chars().count() > 60 { cond.chars().take(57).chain("…".chars()).collect() } else { cond.clone() };
        if ui.button(trf!("Filter: {}", shown)).clicked() { *shape = Some(Shape::Filter(cond)); ui.close(); }
    }
    if value.is_none() { ui.weak(tr("Select a cell of the column to filter by its value")); }
    if ui.button(tr("Filter by this column…")).on_hover_text(tr("Type a condition for the column in the filter bar")).clicked() {
        *shape = Some(Shape::Type(col.clone()));
        ui.close();
    }
    if filtered && ui.button(tr("Remove filter")).clicked() { *shape = Some(Shape::NoFilter); ui.close(); }
    ui.separator();
}

/// Status line, Save / Revert buttons and the result grid. When the result is editable, cells of table columns are
/// edited with a double-click or their right-click menu (Enter or clicking elsewhere keeps the value, Esc cancels,
/// an empty value is NULL). Changed values are drawn in another color until saved. Cells are selected by clicking,
/// dragging, Shift+click or a column name (Ctrl+A all, Esc none). Ctrl+C and the right-click menu copy the selection;
/// the menu also copies a row or the whole result as CSV (unsaved changes as shown). A filter bar reruns the query with a
/// WHERE condition. Add row and Delete rows are pending changes, like edits, until Save. Returns whether Save was clicked,
/// how many more rows to fetch, and whether to rerun the query.
fn result_grid(ui: &mut egui::Ui, t: &mut Tab, page_size: &mut usize) -> (bool, Option<usize>, bool) {
    let Tab { result, status, status_error, edits, new_rows, deleted_rows, hidden_cols, scroll_row, filter, order, focus_filter, cell, saving, fetching, run_started, stop, record_view, sel, selecting, log, compile_errors, sql, find, .. } = t;
    let (mut save, mut fetch, mut rerun) = (false, None, false);
    let pending = change_count(edits, new_rows, deleted_rows);
    // The bar: Record and the status at the left, the actions after them, the selection's size and the page size at
    // the right end. When it is narrow the status gives way (cut short, whole in its tooltip): nothing overlaps.
    let has_rows = matches!(result, Some(RunResp::Rows { .. }));
    let selected = sel.filter(|s| s.count() > 1).map(|s| (s.rows().count(), s.cols().count()));
    let page = *page_size;
    let mut record_clicked = false;
    ui.horizontal(|ui| {
        // (Record first, outside the part that gives way)
        if has_rows {
            record_clicked = ui.toggle_value(record_view, tr("Record"))
                .on_hover_text(tr("Show one row at a time, as a list of columns and values (Tab)")).clicked();
            ui.separator();
        }
        egui::Sides::new().shrink_left().truncate().show(ui, |ui| {
            egui::Sides::new().shrink_left().truncate().show(ui, |ui| {
                status_label(ui, status, is_error(status, status_error));
            }, |ui| {
                // (right to left: the last one first)
                match result {
                    Some(RunResp::Rows { columns, rows, edit: Some(e), .. }) => {
                        let n = pending;
                        let any = n > 0 || !new_rows.is_empty() || !edits.is_empty();
                        if ui.add_enabled(any && !*saving, egui::Button::new(tr("Revert"))).on_hover_text(tr("Discard all changes")).clicked() {
                            for r in new_rows.iter().rev() { rows.remove(*r); }
                            new_rows.clear();
                            deleted_rows.clear();
                            edits.clear();
                            *cell = None;
                            *sel = None;
                        }
                        if ui.add_enabled(n > 0 && !*saving, egui::Button::new(trf!("Save ({})", n))).on_hover_text(tr("Write the changes to the table")).clicked() {
                            save = true;
                        }
                        ui.separator();
                        // the rows the selection touches: marked for deletion, or unmarked if they all were
                        let picked: Vec<usize> = sel.map_or(vec![], |s| s.rows().collect());
                        let label = if picked.is_empty() { tr("Delete rows").to_string() }
                            else if picked.iter().all(|r| deleted_rows.contains(r)) { trf!("Undelete ({})", picked.len()) }
                            else { trf!("Delete rows ({})", picked.len()) };
                        if ui.add_enabled(!*saving && !picked.is_empty(), egui::Button::new(label))
                            .on_hover_text(tr("Mark the selected rows for deletion; Save deletes them")).clicked() {
                            if picked.iter().all(|r| deleted_rows.contains(r)) {
                                for r in &picked { deleted_rows.remove(r); }
                            } else {
                                deleted_rows.extend(picked.iter().copied());
                            }
                            *cell = None;
                        }
                        if ui.add_enabled(!*saving, egui::Button::new(tr("Add row"))).on_hover_text(tr("Add a row at the end; Save inserts it")).clicked() {
                            let r = rows.len();
                            rows.push(vec![None; columns.len()]);
                            new_rows.insert(r);
                            *sel = Some(CellRange::cell(r, *hidden_cols));
                            *scroll_row = Some(r);
                            let first = e.cols.iter().position(Option::is_some).unwrap_or(0);
                            *cell = Some(CellEdit { row: r, col: first, text: String::new(), focus: true });
                        }
                    }
                    Some(RunResp::Rows { .. }) => {
                        ui.weak(tr("read-only")).on_hover_text(tr("To edit, select the ROWID or a unique key of a single table"));
                    }
                    _ => {}
                }
                if let Some(RunResp::Rows { rows, more: true, .. }) = result {
                    let on = !*fetching;
                    if *fetching { ui.spinner(); }
                    let rest = FETCH_ALL_CAP.saturating_sub(rows.len());
                    if ui.add_enabled(on && rest > 0, egui::Button::new(tr("Fetch all")))
                        .on_hover_text(trf!("Fetch the remaining rows, up to {} in the grid", FETCH_ALL_CAP)).clicked() {
                        fetch = Some(rest);
                    }
                    if ui.add_enabled(on, egui::Button::new(trf!("Fetch next {}", page))).clicked() { fetch = Some(page); }
                }
                // the time since the statement (or fetch) started, counting while it runs
                if let Some(s) = *run_started {
                    if ui.add_enabled(!*stop, egui::Button::new(tr("Stop"))).on_hover_text(tr("Interrupt the running statement")).clicked() {
                        *stop = true; // shown as clicked until the statement ends
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(STOP_REQUEST), true));
                    }
                    // bold, with a spinner, and in the warning color once it runs long, so it is seen from afar
                    let secs = (ui.input(|i| i.time) - s).max(0.);
                    let color = if secs >= LONG_RUN { ui.visuals().warn_fg_color } else { ui.visuals().strong_text_color() };
                    ui.label(RichText::new(run_time(secs)).strong().monospace().color(color))
                        .on_hover_text(tr("Time since the statement started"));
                    ui.add(egui::Spinner::new().color(color));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
            });
        }, |ui| {
            // rows a query returns at first and per "Fetch next"
            ui.add(egui::DragValue::new(page_size).range(10..=FETCH_ALL_CAP).speed(10))
                .on_hover_text(tr("Rows a query returns at first, and per \"Fetch next\""));
            ui.weak(tr("Page size"));
            if let Some((r, c)) = selected { ui.weak(trf!("{} × {} selected", r, c)); }
        });
    });
    // back in the grid, the row of the cursor, which may have changed in the record view
    if record_clicked && !*record_view { *scroll_row = sel.map(|s| s.cursor.0); }
    // Filter bar: a WHERE condition on the query's result, also shown after a condition failed so it can be corrected.
    if matches!(result, Some(RunResp::Rows { .. })) || !filter.trim().is_empty() {
        let row = vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            let clear = !filter.is_empty() && ui.small_button("✖").on_hover_text(tr("Remove the filter")).clicked();
            let applied = ui.button(tr("Apply")).on_hover_text(tr("Run the query with this condition (Enter)")).clicked();
            // a fixed id: the ✖ appearing before it must not change its id (that would drop the focus)
            let fid = ui.make_persistent_id("result_filter");
            // completion of the result's column names: (open, selected item). Its keys are taken before the field sees
            // them: Up / Down choose, Enter / Tab insert, Escape closes
            let ac_id = fid.with("completion");
            let (mut ac_open, mut ac_sel) = ui.data(|d| d.get_temp::<(bool, usize)>(ac_id)).unwrap_or_default();
            let focused = ui.memory(|m| m.has_focus(fid));
            let columns: &[String] = match result {
                Some(RunResp::Rows { columns, .. }) => columns.get(*hidden_cols..).unwrap_or_default(),
                _ => &[],
            };
            let cursor_at = |ui: &egui::Ui| -> Option<usize> {
                TextEditState::load(ui.ctx(), fid).and_then(|s| s.cursor.char_range()).map(|c| c.primary.index.into())
            };
            let mut matches = match cursor_at(ui) { Some(c) if ac_open && focused => filter_completions(filter, c, columns), _ => None };
            let mut accept = None;
            if let Some((_, items)) = &matches {
                ui.input_mut(|i| {
                    if i.consume_key(Modifiers::NONE, Key::ArrowDown) { ac_sel = (ac_sel + 1) % items.len(); }
                    if i.consume_key(Modifiers::NONE, Key::ArrowUp) { ac_sel = (ac_sel + items.len() - 1) % items.len(); }
                    if i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab) { accept = Some(ac_sel); }
                    if i.consume_key(Modifiers::NONE, Key::Escape) { ac_open = false; }
                });
            }
            let out = egui::TextEdit::singleline(&mut *filter).id(fid)
                .hint_text(tr("WHERE condition, e.g. SAL > 1000 AND ENAME LIKE 'S%'")).desired_width(ui.available_width() - 40.).show(ui);
            let r = out.response;
            // the list opens under the text cursor (within the field, which may be scrolled)
            let list_x = |at: usize| (out.galley_pos.x + out.galley.pos_from_cursor(CCursor::new(at)).left())
                .min(r.rect.right() - 40.).max(r.rect.left()); // (not `clamp`: it panics when the field is narrower than 40)
            if r.changed() {
                // typing opens the list when the word before the cursor starts a column's name
                matches = cursor_at(ui).and_then(|c| filter_completions(filter, c, columns));
                (ac_open, ac_sel) = (matches.is_some(), 0);
            }
            if !ac_open || !r.has_focus() { matches = None; }
            if let Some((_, items)) = matches.as_ref().filter(|_| accept.is_none()) {
                ac_sel = ac_sel.min(items.len() - 1);
                egui::Area::new(fid.with("completion_list")).order(Order::Foreground).fixed_pos(pos2(list_x(cursor_at(ui).unwrap_or(0)), r.rect.bottom() + 2.))
                    .show(ui.ctx(), |ui| egui::Frame::popup(ui.style()).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                            for (k, item) in items.iter().enumerate() {
                                let l = ui.add(egui::Button::selectable(k == ac_sel, RichText::new(item).monospace()));
                                if k == ac_sel { l.scroll_to_me(None); }
                                if l.clicked() { accept = Some(k); }
                            }
                        });
                    }));
            }
            if let (Some(k), Some((start, items))) = (accept, &matches) {
                let chars: Vec<char> = filter.chars().collect();
                let end = cursor_at(ui).unwrap_or(*start).min(chars.len());
                // the rest of the word after the cursor is replaced too
                let end = end + chars[end..].iter().take_while(|c| is_ident_char(**c)).count();
                let item = &items[k];
                *filter = chars[..*start].iter().copied().chain(item.chars()).chain(chars[end..].iter().copied()).collect();
                let mut st = TextEditState::load(ui.ctx(), fid).unwrap_or_default();
                st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(start + item.chars().count()))));
                st.store(ui.ctx(), fid);
                r.request_focus();
                ac_open = false;
            }
            ui.data_mut(|d| d.insert_temp(ac_id, (ac_open, ac_sel)));
            // "Filter by this column…" put the column's name there: the condition is typed after it
            if std::mem::take(focus_filter) {
                r.request_focus();
                let mut st = egui::text_edit::TextEditState::load(ui.ctx(), r.id).unwrap_or_default();
                st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(filter.chars().count()))));
                st.store(ui.ctx(), r.id);
            }
            ui.label(tr("Filter"));
            let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if entered { r.request_focus(); }
            if clear || applied || entered {
                if pending > 0 {
                    *status = tr("Save or revert your changes before filtering").into();
                } else {
                    if clear { filter.clear(); }
                    rerun = true;
                }
            }
        });
    }
    if result.is_none() && (!log.is_empty() || !compile_errors.is_empty()) {
        // the last compile's errors and warnings, a click goes to one's place in the editor; and a script's log, a line
        // per statement, the failed one in the error color, with what the statements printed
        let (err, warn) = (ui.visuals().error_fg_color, ui.visuals().warn_fg_color);
        egui::ScrollArea::both().auto_shrink([false, false]).stick_to_bottom(compile_errors.is_empty() && log.follow()).show(ui, |ui| {
            let mut starts = None;
            for e in compile_errors.iter() {
                let text = RichText::new(trf!("Line {}, column {}: {}", e.line + 1, e.col + 1, e.text)).monospace()
                    .color(if e.warning { warn } else { err });
                let r = ui.add(egui::Label::new(text).sense(Sense::click()).wrap_mode(egui::TextWrapMode::Extend))
                    .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Go to this place in the editor"));
                if r.clicked() { find.select = Some(e.range(sql, starts.get_or_insert_with(|| line_starts(sql)))); }
            }
            if !compile_errors.is_empty() && !log.is_empty() { ui.separator(); }
            log.show(ui);
        });
        return (save, fetch, rerun);
    }
    // a query whose functions print: their output under its rows
    if has_rows && !log.is_empty() {
        egui::Panel::bottom("query_output").resizable(true).default_size(120.).min_size(60.).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(tr("Output"));
                if ui.button(tr("Copy output")).clicked() { ui.copy_text(log.printed()); }
            });
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| log.show(ui));
        });
    }
    let Some(RunResp::Rows { columns, rows, edit, types, .. }) = result else { return (save, fetch, rerun) };
    let kind = |c: usize| types.get(c).copied().unwrap_or_default();
    let first_col = *hidden_cols; // cells keep their result column numbers; the ones before this are not shown
    // the record view shows the row of the cell cursor, the first row when nothing is selected
    if *record_view && sel.is_none() && !rows.is_empty() { *sel = Some(CellRange::cell(0, first_col)); }
    let changed = ui.visuals().warn_fg_color;
    // (a BLOB cell holds the value's size: it is changed in the BLOB viewer)
    let editable = |c: usize| !*saving && kind(c) != ColKind::Blob && edit.as_ref().is_some_and(|e| e.cols[c].is_some());
    let is_key = |c: usize| edit.as_ref().is_some_and(|e| e.key.iter().any(|k| k.0 == c));
    let mut copy = None::<CopyWhat>;
    let mut shape = None::<Shape>;
    let (shift, primary_pressed, primary_down, pointer) =
        ui.input(|i| (i.modifiers.shift, i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.latest_pos()));
    // The grid takes keyboard shortcuts from no text field: pressing in it ends the focus of the editor or a cell edit.
    let drop_focus = |ctx: &egui::Context| ctx.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f); });
    // stronger contrast than egui's defaults: values in the strongest text color, clearly visible stripes and a
    // shaded header
    let dark = ui.visuals().dark_mode;
    let value_color = ui.visuals().strong_text_color();
    let header_bg = if dark { Color32::from_gray(52) } else { Color32::from_gray(218) };
    // Keyboard navigation, when no text field has the focus: arrows move the cell cursor (Shift extends the
    // selection), Home / End go to the row's first / last column, Ctrl+Home / Ctrl+End to the first / last cell,
    // PageUp / PageDown a screenful of rows; Enter or F2 edits the cell. The moved-to cell is scrolled into view.
    // In the record view Up / Down go through the columns, and Left / Right or PageUp / PageDown to the previous /
    // next row. (Tab switches between the views, in `App::ui`.)
    let was_editing = cell.is_some();
    let nav_scroll = ui.scope_id().with("grid_nav_scroll");
    let mut reveal = false;
    if let Some(s) = sel.filter(|_| !was_editing && !rows.is_empty() && ui.ctx().memory(|m| m.focused()).is_none()) {
        let page = (((ui.available_height() - 20.) / 18.) as usize).saturating_sub(1).max(1);
        let mut moves = vec![];
        let mut edit_key = false;
        let record = *record_view;
        // every press in order: several can arrive in one frame (key repeat, a slow frame)
        ui.input_mut(|i| i.events.retain(|e| {
            let egui::Event::Key { key, pressed: true, modifiers: m, .. } = e else { return true };
            if m.alt { return true; }
            let g = match (key, m.command) {
                // the record view lists a row's columns downwards
                (Key::ArrowUp, false) if record => GridMove::Left,
                (Key::ArrowDown, false) if record => GridMove::Right,
                (Key::ArrowLeft | Key::PageUp, false) if record => GridMove::Up,
                (Key::ArrowRight | Key::PageDown, false) if record => GridMove::Down,
                (Key::ArrowUp, false) => GridMove::Up,
                (Key::ArrowDown, false) => GridMove::Down,
                (Key::ArrowLeft, false) => GridMove::Left,
                (Key::ArrowRight, false) => GridMove::Right,
                (Key::PageUp, false) => GridMove::PageUp,
                (Key::PageDown, false) => GridMove::PageDown,
                (Key::Home, false) => GridMove::Home,
                (Key::End, false) => GridMove::End,
                (Key::Home, true) => GridMove::Top,
                (Key::End, true) => GridMove::Bottom,
                (Key::Enter | Key::F2, false) if !m.shift => { edit_key = true; return false; }
                _ => return true,
            };
            moves.push((g, m.shift));
            false
        }));
        if !moves.is_empty() {
            let range = first_col..columns.len();
            *sel = Some(moves.into_iter().fold(s, |s, (g, ext)| grid_move(s, g, ext, rows.len(), range.clone(), page)));
            reveal = true;
        }
        let (r, c) = s.cursor;
        if edit_key && editable(c) && !deleted_rows.contains(&r) {
            let text = edits.get(&(r, c)).unwrap_or(&rows[r][c]).clone().unwrap_or_default();
            *cell = Some(CellEdit { row: r, col: c, text, focus: true });
        }
    }
    let cursor = sel.map(|s| s.cursor).filter(|_| reveal);
    if *record_view {
        record_grid(ui, RecordGrid { columns, types, rows, edit, first_col, edits, new_rows, deleted_rows, cell, sel, saving: *saving },
            cursor, (value_color, changed, header_bg), &mut copy);
    } else {
        // The cursor's cell is scrolled to by setting the offsets at once, from the last steady frame's offset, view
        // size and column edges. The offset stays within the content: beyond it egui springs back, which slides the grid.
        let (hscroll, vscroll) = (nav_scroll.with("columns"), nav_scroll.with("rows"));
        let mut area = egui::ScrollArea::horizontal();
        if let (Some((_, c)), Some((off, w, content, edges))) = (cursor, ui.data(|d| d.get_temp::<(f32, f32, f32, Vec<(f32, f32)>)>(hscroll))) {
            if let Some(&(a, b)) = edges.get(c - first_col) {
                let to = if a < off { a } else if b > off + w { (b - w).min(a) } else { off };
                let to = to.clamp(0., (content - w).max(0.));
                if to != off { area = area.horizontal_scroll_offset(to); }
                // keys held down move again before a steady frame: they go on from here
                ui.data_mut(|d| d.insert_temp(hscroll, (to, w, content, edges)));
            }
        }
        let mut edges = vec![];
        // the horizontal scroll bar gets a strip of its own below the rows: a floating one (egui's default) is drawn
        // over the last row. The rows' vertical bar inside stays floating.
        let scroll_style = ui.spacing().scroll;
        ui.spacing_mut().scroll.floating = false;
        let out = area.show(ui, |ui| {
            ui.spacing_mut().scroll = scroll_style;
            let origin = ui.max_rect().min.x;
            ui.visuals_mut().faint_bg_color = if dark { Color32::from_gray(38) } else { Color32::from_gray(234) };
            // Cells sense clicks over their whole area, so the menus open anywhere in a cell, not only on its text;
            // and drags, which select a range of cells.
            // keyboard moves jump straight to the cell, without the scrolling animation
            if cursor.is_some() { ui.style_mut().scroll_animation = egui::style::ScrollAnimation::none(); }
            let (rh, vprev) = (18. + ui.spacing().item_spacing.y, ui.data(|d| d.get_temp::<(f32, f32)>(vscroll)));
            let (mut vnext, mut dragged_to) = (None, None);
            let mut tb = TableBuilder::new(ui).striped(true).resizable(true).sense(Sense::click_and_drag())
                // (as low as the place it has: the output of a query's functions may be under it)
                .min_scrolled_height(0.);
            if let Some(r) = scroll_row.take() { tb = tb.scroll_to_row(r, Some(Align::Center)); }
            else if let Some((r, _)) = cursor {
                // the row scrolled into view from the last frame's offset and height; scroll_to_row would scroll the
                // columns too, against the offset set above
                match vprev {
                    Some((off, h)) => {
                        let (top, bottom) = (r as f32 * rh, (r + 1) as f32 * rh);
                        let to = if top < off { top } else if bottom > off + h { bottom - h } else { off };
                        let to = to.clamp(0., (rows.len() as f32 * rh - h).max(0.));
                        if to != off { tb = tb.vertical_scroll_offset(to); }
                        vnext = Some((to, h));
                    }
                    None => tb = tb.scroll_to_row(r, None),
                }
            }
            for _ in first_col..columns.len() { tb = tb.column(Column::initial(120.).clip(true)); }
            let body = tb.header(20., |mut h| {
                for (c, name) in columns.iter().enumerate().skip(first_col) {
                    let arrow = match *order { Some((o, desc)) if o == c => if desc { " ↓" } else { " ↑" }, _ => "" };
                    let (_, mut r) = h.col(|ui| {
                        ui.painter().rect_filled(ui.max_rect().expand2(vec2(4., 0.)), 0., header_bg);
                        ui.add(egui::Label::new(RichText::new(format!("{name}{arrow}")).strong().color(value_color)).selectable(false));
                    });
                    edges.push((r.rect.min.x - origin, r.rect.max.x - origin));
                    if is_key(c) { r = r.on_hover_text(tr("Identifies the row")); }
                    else if edit.is_some() && !editable(c) { r = r.on_hover_text(tr("Not editable")); }
                    // a column name selects its column (Shift: up to it from the selection's start)
                    let last = rows.len().saturating_sub(1);
                    if r.clicked() && !rows.is_empty() {
                        let from = if shift { sel.map_or(c, |s| s.anchor.1) } else { c };
                        *sel = Some(CellRange { anchor: (0, from), cursor: (last, c) });
                        drop_focus(&r.ctx);
                    }
                    // a right-click selects the column, unless one of its cells is selected: the menu filters by its value
                    let one = sel.filter(|s| s.count() == 1 && s.cursor.1 == c).map(|s| s.cursor.0);
                    if r.secondary_clicked() && !rows.is_empty() && one.is_none() && !sel.is_some_and(|s| s.contains(0, c) && s.contains(last, c)) {
                        *sel = Some(CellRange { anchor: (0, c), cursor: (last, c) });
                    }
                    let count = sel.map_or(0, |s| s.count());
                    r.context_menu(|ui| {
                        column_menu(ui, name, c, kind(c), *order, one.map(|r| rows[r][c].as_deref()), !filter.trim().is_empty(), &mut shape);
                        if count > 0 { copy_selection_items(ui, count, &mut copy); ui.separator(); }
                        if ui.button(tr("Copy all as CSV")).clicked() { copy = Some(CopyWhat::All); ui.close(); }
                    });
                }
            })
            .body(|body| body.rows(18., rows.len(), |mut row| {
                let r = row.index();
                for c in first_col..columns.len() {
                    let mut editing = false;
                    let in_edit = cell.as_ref().is_some_and(|ce| (ce.row, ce.col) == (r, c));
                    row.set_selected(!in_edit && sel.is_some_and(|s| s.contains(r, c)));
                    let mut slot = egui::Rect::NOTHING;
                    let (_, resp) = row.col(|ui| {
                        // the cell's own place in this frame, up to halfway to its neighbours (the response's rect
                        // can reach into the next row, and is the last frame's)
                        slot = ui.max_rect().expand2(0.5 * ui.spacing().item_spacing);
                        editing = cell_content(ui, cell, edits, rows, (r, c), kind(c), new_rows.contains(&r), deleted_rows.contains(&r), (value_color, changed));
                    });
                    // press: start a selection here (Shift: extend the current one); drag: extend it to the cell under the pointer
                    if primary_pressed && !editing && resp.is_pointer_button_down_on() {
                        *sel = Some(match *sel {
                            Some(s) if shift => CellRange { anchor: s.anchor, cursor: (r, c) },
                            _ => CellRange::cell(r, c),
                        });
                        *selecting = true;
                        drop_focus(&resp.ctx);
                        resp.ctx.request_repaint();
                    } else if *selecting && dragged_to.is_none() && pointer.is_some_and(|p| slot.contains(p)) {
                        // (taken after the whole grid is drawn, so every cell is drawn with the same selection)
                        dragged_to = Some((r, c));
                        if sel.is_some_and(|s| s.cursor != (r, c)) {
                            resp.scroll_to_me(None); // reveals the next row when dragging at the edge of the view
                        }
                    }
                    if editing { continue; }
                    // right-click outside the selection selects that cell, as the menu's copy items act on the selection
                    if resp.secondary_clicked() && !sel.is_some_and(|s| s.contains(r, c)) { *sel = Some(CellRange::cell(r, c)); }
                    let count = sel.map_or(1, |s| s.count());
                    let can_edit = editable(c) && !deleted_rows.contains(&r);
                    // (a CLOB with a value opens in a window instead)
                    let null = edits.get(&(r, c)).unwrap_or(&rows[r][c]).is_none();
                    if can_edit && (kind(c) != ColKind::Clob || null) && resp.double_clicked() {
                        let text = edits.get(&(r, c)).unwrap_or(&rows[r][c]).clone().unwrap_or_default();
                        *cell = Some(CellEdit { row: r, col: c, text, focus: true });
                    }
                    cell_menu(&resp, cell, edits, rows, (r, c), kind(c), can_edit, count, &mut copy);
                }
            }));
            // a drag extends the selection to the cell under the pointer, drawn in the next frame
            if let (Some(to), Some(s)) = (dragged_to, sel.as_mut()) {
                if s.cursor != to {
                    s.cursor = to;
                    ui.ctx().request_repaint();
                }
            }
            let v = vnext.unwrap_or((body.state.clamped_offset().y, body.inner_rect.height()));
            if cursor.is_none() || vnext.is_some() { ui.data_mut(|d| d.insert_temp(vscroll, v)); }
        });
        ui.spacing_mut().scroll = scroll_style;
        // (in the frame of a jump the columns are not yet where the new offset puts them)
        if cursor.is_none() {
            ui.data_mut(|d| d.insert_temp(hscroll, (out.state.clamped_offset().x, out.inner_rect.width(), out.content_size.x, edges)));
        }
    }
    // a column menu's sorting or filter reruns the query
    if let Some(sh) = shape {
        if change_count(edits, new_rows, deleted_rows) > 0 {
            *status = tr("Save or revert your changes before sorting or filtering").into();
        } else {
            let and = |f: &str, cond: &str| if f.trim().is_empty() { cond.to_string() } else { format!("({}) AND {cond}", f.trim()) };
            match sh {
                Shape::Sort(o) => { *order = o; rerun = true; }
                Shape::Filter(cond) => { *filter = and(filter, &cond); rerun = true; }
                Shape::NoFilter => { filter.clear(); rerun = true; }
                Shape::Type(col) => { *filter = and(filter, &format!("{col} ")); *focus_filter = true; }
            }
        }
    }
    // a drag ends after the button is up; a whole quick drag can arrive in the frame of the press, so that frame is
    // followed by one more, which still extends the selection to the pointer
    if !primary_down && !primary_pressed { *selecting = false; }
    // keys act on the selection when no text field has the focus: Ctrl+C, Ctrl+A, Esc (not the Esc that just
    // cancelled a cell edit, nor one for a dialog, whose button has lost the focus to it already)
    if sel.is_some() && !was_editing && cell.is_none() && ui.ctx().memory(|m| m.focused().is_none() && m.top_modal_layer().is_none()) {
        // platforms report Ctrl+C as a copy event, a key press or both
        if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)) || (i.modifiers.command && i.key_pressed(Key::C))) {
            copy = Some(CopyWhat::Selection { headers: false, csv: false });
        }
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                *sel = Some(CellRange { anchor: (0, first_col), cursor: (rows.len() - 1, columns.len() - 1) });
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) { *sel = None; }
        });
    }
    let shown = |r: usize| (first_col..columns.len()).map(|c| edits.get(&(r, c)).unwrap_or(&rows[r][c]).as_deref()).collect::<Vec<_>>();
    match copy {
        Some(CopyWhat::Selection { headers, csv }) => if let Some(s) = *sel {
            let value = |r: usize, c: usize| edits.get(&(r, c)).unwrap_or(&rows[r][c]).as_deref();
            // tab-separated text (for spreadsheets) has the values as shown, in the regional formats; CSV as stored
            let reg = regional(ui.ctx());
            let shown: HashMap<(usize, usize), String> = if csv { HashMap::new() } else {
                s.rows().flat_map(|r| s.cols().map(move |c| (r, c)))
                    .filter_map(|(r, c)| match shown_value(&reg, value(r, c)?, kind(c)) {
                        std::borrow::Cow::Owned(v) => Some(((r, c), v)),
                        std::borrow::Cow::Borrowed(_) => None,
                    }).collect()
            };
            let value = |r: usize, c: usize| shown.get(&(r, c)).map(String::as_str).or_else(|| value(r, c));
            ui.ctx().copy_text(selection_text(columns, s, headers, csv, value));
        },
        Some(CopyWhat::Line) => if let Some(s) = *sel {
            ui.ctx().copy_text(line_text(s, |r, c| edits.get(&(r, c)).unwrap_or(&rows[r][c]).as_deref()));
        },
        Some(CopyWhat::Row(r)) => ui.ctx().copy_text(csv(&columns[first_col..], [shown(r)])),
        Some(CopyWhat::All) => ui.ctx().copy_text(csv(&columns[first_col..], (0..rows.len()).map(shown))),
        None => {}
    }
    (save, fetch, rerun)
}

/// A clipboard that cannot be read is not worth an error box: Ctrl+V still works.
fn log_clipboard_error(e: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("paste: {e}");
    #[cfg(target_arch = "wasm32")]
    let _ = e;
}

/// Byte offset of char index `ci` in `text`.
fn byte_at(text: &str, ci: usize) -> usize { text.char_indices().nth(ci).map_or(text.len(), |(b, _)| b) }

/// Makes the text as it is a step of its own for Ctrl+Z, before it is changed here and not by the TextEdit (which would
/// join the change with what was typed before it).
fn undo_step(st: &mut TextEditState, text: &str) {
    let mut u = st.undoer();
    u.add_undo(&(st.cursor.char_range().unwrap_or_default(), text.to_string()));
    st.set_undoer(u);
}

/// Formats the selection, or the whole text when nothing is selected, and selects what was formatted.
fn format_text(ctx: &egui::Context, id: egui::Id, text: &mut String) {
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    let sel = st.cursor.char_range().filter(|r| !r.is_empty());
    let (a, b) = sel.map_or((0, text.chars().count()), |r| {
        let (x, y) = (r.primary.index.0, r.secondary.index.0);
        (x.min(y), x.max(y))
    });
    let (ba, bb) = (byte_at(text, a), byte_at(text, b));
    let new = crate::format::format(&text[ba..bb]);
    let n = new.chars().count();
    undo_step(&mut st, text);
    text.replace_range(ba..bb, &new);
    st.cursor.set_char_range(Some(if sel.is_some() {
        CCursorRange::two(CCursor::new(a), CCursor::new(a + n))
    } else {
        CCursorRange::one(CCursor::new(st.cursor.char_range().map_or(0, |r| r.primary.index.0).min(n)))
    }));
    st.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    ctx.request_repaint();
}

/// PageUp / PageDown (Shift: extending the selection) for a text field, taken before it sees them (egui's TextEdit
/// does not move by pages): the pages to move (negative: up; several presses can arrive in one frame) and whether
/// Shift is held. Call it only while the field has the focus.
pub(crate) fn page_keys(i: &mut egui::InputState) -> (i32, bool) {
    let mut out = (0, false);
    i.events.retain(|e| match e {
        egui::Event::Key { key: k @ (Key::PageUp | Key::PageDown), pressed, modifiers: m, .. }
            if !m.ctrl && !m.alt && !m.command => {
            if *pressed { out = (out.0 + if *k == Key::PageUp { -1 } else { 1 }, m.shift); }
            false
        }
        _ => true,
    });
    out
}

/// Moves a text field's cursor a page (`view_h` high, less a line) up or down, and scrolls it into view.
pub(crate) fn page_cursor(ui: &egui::Ui, id: egui::Id, o: &egui::text_edit::TextEditOutput, (page, shift): (i32, bool), view_h: f32, row_h: f32) {
    if page == 0 { return; }
    let mut st = o.state.clone();
    let Some(r) = st.cursor.char_range() else { return };
    let cur = o.galley.pos_from_cursor(r.primary);
    // (the column to keep, as with Up / Down: the cursor may be on a shorter line)
    let x = r.h_pos.unwrap_or(cur.center().x);
    let step = ((view_h / row_h) as i32 - 1).max(1) as f32;
    let y = (cur.center().y + page as f32 * step * row_h).clamp(0., o.galley.rect.height());
    let new = o.galley.cursor_from_pos(vec2(x, y));
    let sec = if shift { r.secondary } else { new };
    st.cursor.set_char_range(Some(CCursorRange { h_pos: Some(x), ..CCursorRange::two(sec, new) }));
    st.store(ui.ctx(), id);
    let rect = o.galley.pos_from_cursor(new).translate(o.galley_pos.to_vec2());
    ui.scroll_to_rect(rect, None);
}

/// How fast (points a second) a text scrolls while its selection is dragged `past` points beyond its edge (negative:
/// before the start): the further, the faster.
fn drag_speed(past: f32, row_h: f32) -> f32 {
    if past == 0. { 0. } else { past.signum() * (past.abs() * 12.).clamp(row_h * 6., row_h * 250.) }
}

/// Scrolls the scroll area a text field is in while a selection is dragged past its edge, or the mouse wheel is turned
/// there: egui takes the selection to the pointer, but leaves the text where it is. Called in the scroll area.
pub(crate) fn drag_scroll(ui: &egui::Ui, field: &egui::Response) {
    if !ui.ctx().is_being_dragged(field.id) { return; }
    let Some(p) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let (view, all) = (ui.clip_rect(), field.rect);
    let past = p - view.clamp(p);
    if past == egui::Vec2::ZERO { return; } // (over the text the wheel works as always)
    let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
    let (dt, wheel) = ui.input(|i| (i.stable_dt.min(0.1), i.smooth_scroll_delta()));
    let by = vec2(drag_speed(past.x, row_h), drag_speed(past.y, row_h)) * dt - wheel;
    // (not further than the text goes)
    let by = vec2(
        by.x.clamp((all.left() - view.left()).min(0.), (all.right() - view.right()).max(0.)),
        by.y.clamp((all.top() - view.top()).min(0.), (all.bottom() - view.bottom()).max(0.)),
    );
    if by == egui::Vec2::ZERO { return; }
    ui.scroll_with_delta_animation(-by, egui::style::ScrollAnimation::none());
    ui.ctx().request_repaint(); // also while the pointer is held still
}

/// The line and column (from 1, in characters) of char index `at`.
fn char_line_col(text: &str, at: usize) -> (usize, usize) {
    text.chars().take(at).fold((1, 1), |(line, col), c| if c == '\n' { (line + 1, 1) } else { (line, col + 1) })
}

/// Where the cursor of the editor `id` is in its text.
fn cursor_line_col(ctx: &egui::Context, id: egui::Id, text: &str) -> Option<(usize, usize)> {
    let r = TextEditState::load(ctx, id)?.cursor.char_range()?;
    let (line, col) = char_line_col(text, r.primary.index.0);
    let past = ctx.data(|d| d.get_temp::<Caret>(id.with("caret"))).map_or(0, |c| c.past);
    Some((line, col + past))
}

/// Where an editor shows its cursor. Up and Down keep it in its column on a line that is too short for it (egui
/// remembers the column, but shows the cursor at the line's end): it is then `past` columns after the end.
#[derive(Clone, Copy, PartialEq)]
struct Caret {
    /// In the text's layout.
    rect: egui::Rect,
    past: usize,
    /// When it came there: it blinks from then on.
    since: f64,
}

/// Where the column is kept is known once the TextEdit has handled Up or Down. Keys that depend on it and came in the
/// same frame (a quick typist, a slow frame) wait for the next one.
fn keys_after_rows(ctx: &egui::Context, id: egui::Id) {
    let key = id.with("later_keys");
    let waited = ctx.data_mut(|d| d.remove_temp::<Vec<egui::Event>>(key)).unwrap_or_default();
    let later = ctx.input_mut(|i| {
        i.events.splice(0..0, waited);
        let at = split_after_rows(&i.events)?;
        let (later, now) = i.events.drain(..).enumerate().partition::<Vec<_>, _>(|(k, e)| *k >= at
            && matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Ime(_)));
        i.events = now.into_iter().map(|e| e.1).collect();
        Some(later.into_iter().map(|e| e.1).collect::<Vec<_>>())
    });
    if let Some(later) = later {
        ctx.data_mut(|d| d.insert_temp(key, later));
        ctx.request_repaint();
    }
}

/// The first of the events that has to wait for an Up or Down before it.
fn split_after_rows(events: &[egui::Event]) -> Option<usize> {
    let pressed = |e: &egui::Event, keys: &[Key]| matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. } if modifiers.is_none() && keys.contains(key));
    let row = events.iter().position(|e| pressed(e, &[Key::ArrowUp, Key::ArrowDown]))?;
    let next = events[row..].iter().position(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(_))
        || pressed(e, &[Key::ArrowLeft, Key::ArrowRight, Key::Backspace, Key::Tab]))?;
    Some(row + next)
}

/// The keys for a cursor past the end of its line, before the TextEdit (which has it at the end) sees them. Left and
/// Backspace go back towards the end, Right further away. Typing and pasting fill the gap with spaces first.
fn past_end_keys(ctx: &egui::Context, id: egui::Id, text: &mut String, char_w: f32) {
    let Some(caret) = ctx.data(|d| d.get_temp::<Caret>(id.with("caret"))).filter(|c| c.past > 0) else { return };
    let Some(mut st) = TextEditState::load(ctx, id) else { return };
    let Some(r) = st.cursor.char_range().filter(|r| r.is_empty() && r.h_pos.is_some()) else { return };
    let at = byte_at(text, r.primary.index.0);
    let (first, last) = (!text[..at].contains('\n'), !text[at..].contains('\n'));
    let (mut past, mut typed) = (caret.past, false);
    ctx.input_mut(|i| i.events.retain(|e| {
        if typed || past == 0 { return true; }
        match e {
            egui::Event::Text(t) | egui::Event::Paste(t) | egui::Event::Ime(egui::ImeEvent::Commit(t) | egui::ImeEvent::Preedit { text: t, .. }) =>
                typed = !matches!(t.as_str(), "" | "\n" | "\r"),
            egui::Event::Key { key, pressed: true, modifiers, .. } if modifiers.is_none() => match key {
                Key::ArrowLeft | Key::Backspace => { past -= 1; return false; }
                Key::ArrowRight => { past += 1; return false; }
                // (the TextEdit would go to the beginning or the end of the text)
                Key::ArrowUp if first => return false,
                Key::ArrowDown if last => return false,
                Key::Tab => typed = true,
                _ => {}
            },
            _ => {}
        }
        true
    }));
    if typed {
        text.insert_str(at, &" ".repeat(past));
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(r.primary.index.0 + past))));
    } else if past != caret.past {
        let end = caret.rect.center().x - caret.past as f32 * char_w;
        st.cursor.set_char_range(Some(CCursorRange { h_pos: (past > 0).then_some(end + past as f32 * char_w), ..r }));
    } else {
        return;
    }
    st.store(ctx, id);
}

/// Shows the cursor of an editor (its TextEdit's own is hidden) and keeps it in view past the end of a line.
fn paint_caret(ui: &egui::Ui, id: egui::Id, o: &egui::text_edit::TextEditOutput, text: &str, char_w: f32, stroke: egui::Stroke) {
    let key = id.with("caret");
    let Some(r) = o.state.cursor.char_range() else { return ui.data_mut(|d| d.remove::<Caret>(key)) };
    let mut rect = o.galley.pos_from_cursor(r.primary).expand(1.5);
    let mut past = 0;
    if let Some(x) = r.h_pos.filter(|_| r.is_empty()) {
        // (within a line, the place nearest to the column is as good as it gets)
        if text[byte_at(text, r.primary.index.0)..].chars().next().is_none_or(|c| c == '\n') {
            past = ((x - rect.center().x) / char_w).round().max(0.) as usize;
            rect = rect.translate(vec2(past as f32 * char_w, 0.));
        }
    }
    let now = ui.input(|i| i.time);
    let old = ui.data(|d| d.get_temp::<Caret>(key));
    let moved = old.is_none_or(|c| c.rect != rect) || o.response.changed();
    let caret = Caret { rect, past, since: if moved { now } else { old.map_or(now, |c| c.since) } };
    ui.data_mut(|d| d.insert_temp(key, caret));
    if !o.response.has_focus() { return; }
    let shown = rect.translate(o.galley_pos.to_vec2());
    if moved && past > 0 { ui.scroll_to_rect(shown, None); }
    if ui.input(|i| i.focused) {
        let mut look = ui.visuals().text_cursor;
        look.stroke = stroke;
        // (as egui does it)
        let (on, all) = (look.on_duration as f64, (look.on_duration + look.off_duration) as f64);
        let t = (now - caret.since) % all;
        if !look.blink || t < on { ui.painter().line_segment([shown.center_top(), shown.center_bottom()], look.stroke); }
        if look.blink { ui.ctx().request_repaint_after_secs((if t < on { on - t } else { all - t }) as f32); }
    }
}

/// Tab indents the selection `a..b` (chars): it has a whole line, or a part of more than one. A part of one line is
/// replaced, as by any other key.
fn indents(text: &str, a: usize, b: usize) -> bool {
    let (x, y) = (byte_at(text, a), byte_at(text, b));
    let start = text[..x].rfind('\n').map_or(0, |n| n + 1);
    let end = text[y..].find('\n').map_or(text.len(), |n| y + n);
    a < b && (text[x..y].contains('\n') || (text[start..x].trim().is_empty() && text[y..end].trim().is_empty()))
}

/// Indents the lines of `a..b` (chars) by a level of the formatter's, or takes one away (`back`). Returns where `a` and
/// `b` are then. The line a selection of whole lines ends at the start of is not one of them.
fn shift_lines(text: &mut String, a: usize, b: usize, back: bool) -> (usize, usize) {
    let (x, y) = (byte_at(text, a), byte_at(text, b));
    let start = text[..x].rfind('\n').map_or(0, |n| n + 1);
    let last = if y > x && text[..y].ends_with('\n') { y - 1 } else { y };
    let end = text[last..].find('\n').map_or(text.len(), |n| last + n);
    let lines = text[start..end].to_string();
    // (as the block is indented: with tabs when it has them)
    let unit = if lines.lines().any(|l| l.starts_with('\t')) { "\t".to_string() } else { " ".repeat(crate::format::IND) };
    let (mut new, mut at) = (String::new(), text[..start].chars().count());
    let (mut na, mut nb) = (a, b);
    for (k, l) in lines.split('\n').enumerate() {
        if k > 0 { new.push('\n'); }
        if back {
            let cut = if l.starts_with('\t') { 1 } else { l.bytes().take(crate::format::IND).take_while(|c| *c == b' ').count() };
            new += &l[cut..];
            // (a place in what goes is then at the line's start)
            na -= cut.min(a.saturating_sub(at));
            nb -= cut.min(b.saturating_sub(at));
        } else if !l.trim().is_empty() {
            new += &unit;
            new += l;
            // a selection from the start of a line has the new indentation in it
            if a > at { na += unit.len(); }
            if b > at { nb += unit.len(); }
        } else {
            new += l;
        }
        at += l.chars().count() + 1;
    }
    text.replace_range(start..end, &new);
    (na, nb)
}

/// Comments the lines of `a..b` (chars) out with `--`, or takes the `--` away when all of them are commented out
/// already. The marks line up at the least indentation of the lines; blank lines are left alone (a blank line alone
/// is commented). The line a selection of whole lines ends at the start of is not one of them. Returns where `a` and
/// `b` are then.
fn toggle_comment(text: &mut String, a: usize, b: usize) -> (usize, usize) {
    let (x, y) = (byte_at(text, a), byte_at(text, b));
    let start = text[..x].rfind('\n').map_or(0, |n| n + 1);
    let last = if y > x && text[..y].ends_with('\n') { y - 1 } else { y };
    let end = text[last..].find('\n').map_or(text.len(), |n| last + n);
    let lines: Vec<String> = text[start..end].split('\n').map(str::to_string).collect();
    let filled = |l: &str| !l.trim().is_empty();
    let lead = |l: &str| l.chars().take_while(|c| c.is_whitespace()).count();
    let blank = !lines.iter().any(|l| filled(l));
    let off = !blank && lines.iter().filter(|l| filled(l)).all(|l| l.trim_start().starts_with("--"));
    let ind = lines.iter().filter(|l| filled(l)).map(|l| lead(l)).min().unwrap_or(0);
    let byte = |l: &str, c: usize| l.char_indices().nth(c).map_or(l.len(), |(i, _)| i);
    let (mut new, mut at) = (String::new(), text[..start].chars().count());
    let (mut na, mut nb) = (a, b);
    for (k, l) in lines.iter().enumerate() {
        if k > 0 { new.push('\n'); }
        if off && filled(l) {
            // the mark and a space after it
            let (c, i) = (lead(l), byte(l, lead(l)));
            let cut = if l[i + 2..].starts_with(' ') { 3 } else { 2 };
            new += &l[..i];
            new += &l[i + cut..];
            na -= cut.min(a.saturating_sub(at + c));
            nb -= cut.min(b.saturating_sub(at + c));
        } else if !off && (blank || filled(l)) {
            let i = byte(l, ind);
            new += &l[..i];
            new += "-- ";
            new += &l[i..];
            // (a cursor at the mark's place goes after it; a selection from there has it in it)
            if a > at + ind || a == b && a == at + ind { na += 3; }
            if b > at + ind || a == b && b == at + ind { nb += 3; }
        } else {
            new += l;
        }
        at += l.chars().count() + 1;
    }
    text.replace_range(start..end, &new);
    (na, nb)
}

/// Comments the lines of the selection `r` (or the cursor's line) out or back in, as one undo step, and keeps them
/// selected: Ctrl+/ and the editor's menu.
/// Tab ids start from 1 again in every run, and egui keeps the editors' states (cursor, undo) on disk with them: a tab
/// shown for the first time drops what an earlier run's tab with its id left, so its text starts at the first line
/// (that tab's cursor would be past the end of a shorter text, which puts it at the end).
fn forget_old_editor(ctx: &egui::Context, tab: u64) {
    ctx.data_mut(|d| for name in ["editor", "view_editor"] { d.remove::<TextEditState>(egui::Id::unique((name, tab))); });
}

/// The bar above the editor when its file has changed on disk (or is gone): Reload / Keep mine, or OK.
fn disk_notice(ui: &mut egui::Ui, t: &mut Tab, eid: egui::Id) {
    let Some(n) = t.disk.notice.clone() else { return };
    let warn = ui.visuals().warn_fg_color;
    ui.horizontal(|ui| {
        match n {
            DiskNotice::Changed(text, crlf) => {
                ui.colored_label(warn, tr("The file has changed on disk."));
                if ui.button(tr("Reload")).on_hover_text(tr("Show the file as it is now (Ctrl+Z brings the editor's text back)")).clicked() {
                    reload(ui.ctx(), eid, t, text, crlf);
                }
                if ui.button(tr("Keep mine")).on_hover_text(tr("Keep the editor's text; Save writes it over the file")).clicked() {
                    t.keep_mine();
                }
            }
            DiskNotice::Unreadable(e) => {
                ui.colored_label(warn, tr("The file has changed on disk and is not UTF-8 text now; the editor keeps its text."))
                    .on_hover_text(crate::i18n::tr_msg(&e));
                if ui.button(tr("OK")).clicked() { t.disk.notice = None; }
            }
            DiskNotice::Gone => {
                ui.colored_label(warn, tr("The file is no longer on disk (deleted, moved or renamed); Save writes it again."));
                if ui.button(tr("OK")).clicked() { t.disk.notice = None; }
            }
        }
    });
}

/// "Reload": the editor gets the file's new text, as one undo step (the cursor stays where it was, as far as the new
/// text goes), and the tab counts as saved.
fn reload(ctx: &egui::Context, eid: egui::Id, t: &mut Tab, text: String, crlf: bool) {
    let mut st = TextEditState::load(ctx, eid).unwrap_or_default();
    undo_step(&mut st, &t.sql);
    let n = text.chars().count();
    let at = st.cursor.char_range().map_or(0, |r| r.primary.index.0.min(n));
    st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    st.store(ctx, eid);
    if !t.is_object { t.saved_sql = text.clone(); }
    (t.sql, t.crlf, t.disk.text, t.disk.notice) = (text.clone(), crlf, Some(text), None);
}

fn comment_lines(ctx: &egui::Context, id: egui::Id, text: &mut String, r: CCursorRange) {
    let (p, q) = (r.primary.index.0, r.secondary.index.0);
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    undo_step(&mut st, text);
    let (a, b) = toggle_comment(text, p.min(q), p.max(q));
    // (the cursor stays at the same end of the selection)
    let (from, to) = if p < q { (b, a) } else { (a, b) };
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
    st.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    ctx.request_repaint();
}

/// The PL/SQL blocks of an editor's text, looked for again when it has changed.
fn code_blocks(ctx: &egui::Context, id: egui::Id, text: &str) -> Arc<Vec<Block>> {
    let (key, hash) = (id.with("blocks"), egui::util::hash(text));
    if let Some((h, b)) = ctx.data(|d| d.get_temp::<(u64, Arc<Vec<Block>>)>(key)) { if h == hash { return b; } }
    let b = Arc::new(common::blocks::blocks(text));
    ctx.data_mut(|d| d.insert_temp(key, (hash, b.clone())));
    b
}

/// Moves the cursor to the beginning (`up`) or the end of the block that `from` is in, or of the one around it when it
/// is there already; the editor then scrolls to it.
fn go_to_block(ctx: &egui::Context, id: egui::Id, text: &str, from: usize, up: bool) {
    let b = code_blocks(ctx, id, text);
    let Some(c) = (if up { common::blocks::beginning(&b, from) } else { common::blocks::end(&b, from) }) else { return };
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
    st.store(ctx, id);
    ctx.data_mut(|d| d.insert_temp(id.with("went"), c));
    ctx.memory_mut(|m| m.request_focus(id));
    ctx.request_repaint();
}

/// Code editor: syntax highlighting, sticky line-number gutter, scrolling in both directions,
/// working PageUp/PageDown (Shift extends the selection), column-name completion for the tables in the
/// FROM clause (pops up while typing, Ctrl+Space forces it; Up/Down, Enter/Tab, Esc), a right-click menu
/// with the SQL / PL-SQL formatter (Ctrl+Shift+F), and a find / replace bar (Ctrl+F, Ctrl+H, F3 / Shift+F3).
/// Returns the tables whose columns are needed but not in `cols`.
/// Returns the tables whose columns completion needs, the name to open the declaration of (with the char index it
/// was clicked at), and whether "Back" was chosen in the menu (`can_back`: there is somewhere to go back to).
#[allow(clippy::too_many_arguments)]
fn editor(ui: &mut egui::Ui, text: &mut String, id: egui::Id, ac: &mut Completion, cols: &ColCache, names: &[(String, String)], find: &mut Find,
    can_back: bool, errors: &[ErrorMark], reveal: bool) -> (Vec<String>, Option<(String, usize)>, bool) {
    let mut declaration = None;
    let mut back = false;
    let ctx = ui.ctx().clone();
    let scroll_to = find_bar(ui, id, text, find);
    // matches to mark in the text, and the selected one
    let marks = if find.open { find_all(text, &find.query, find.match_case, find.whole_word) } else { vec![] };
    let selected = find.current;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let dark = ui.visuals().dark_mode;
    let weak = ui.visuals().weak_text_color();
    let size = ui.available_size();
    let lines = text.split('\n').count();
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let row_h = ui.fonts_mut(|f| f.row_height(&font));
    let gw = lines.to_string().len().max(3) as f32 * char_w + 14.;

    // Take PageUp/PageDown before the TextEdit sees them.
    let (mut page, mut shift) = (0i32, false);
    // Completion keys too, while the popup is showing.
    let (mut trigger, mut accept, mut fmt) = (false, ac.pick.take(), false);
    // The TextEdit moves the cursor on a right-click too; the selection is saved on the press and put back
    // after the TextEdit until the button is released, so "Format selection" sees it.
    let rsel = id.with("right_click_selection");
    // the selection the right-click menu acts on (Cut / Copy / Paste), kept while the menu is open
    let msel = id.with("menu_selection");
    if ctx.input(|i| i.pointer.secondary_pressed()) {
        if let Some(r) = TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()) {
            ctx.data_mut(|d| { d.insert_temp(rsel, r); d.insert_temp(msel, r); });
        }
    }
    // text from the menu's Paste, which arrives once the clipboard has been read: it replaces the selection
    let paste_id = id.with("paste");
    if let Some((t, r)) = ctx.data_mut(|d| d.remove_temp::<(String, CCursorRange)>(paste_id)) {
        let (a, b) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
        text.replace_range(byte_at(text, a)..byte_at(text, b), &t);
        let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(a + t.chars().count()))));
        st.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }
    let mut run_here = false;
    let mut to_block = None;
    if ctx.memory(|m| m.has_focus(id)) {
        keys_after_rows(&ctx, id);
        let n = if ac.active { ac.items.len() } else { 0 };
        let range = TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range());
        let (a, b) = range.map_or((0, 0), |r| (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0)));
        let (mut tabs, mut back_tabs, mut comment) = (0, 0, false);
        ctx.input_mut(|i| {
            comment = i.consume_key(Modifiers::COMMAND, Key::Slash);
            (page, shift) = page_keys(i);
            trigger = i.consume_key(Modifiers::CTRL, Key::Space);
            fmt = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
            // Ctrl+Enter: run the statement at the cursor (taken before the TextEdit, which would add a line). Only
            // noted here: the context is locked while its input is (reading the editor's state would wait forever).
            run_here = i.consume_key(Modifiers::COMMAND, Key::Enter);
            // (before the popup's keys, which would take them with Alt too)
            if i.consume_key(Modifiers::ALT, Key::ArrowUp) { to_block = Some(true); }
            if i.consume_key(Modifiers::ALT, Key::ArrowDown) { to_block = Some(false); }
            if n > 0 {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) { ac.sel = (ac.sel + 1) % n; ac.scroll = true; }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) { ac.sel = (ac.sel + n - 1) % n; ac.scroll = true; }
                if i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab) { accept = Some(ac.sel); }
            }
            // Tab with lines selected, and Shift+Tab (the TextEdit would put a tab in place of the selection)
            back_tabs = i.count_and_consume_key(Modifiers::SHIFT, Key::Tab);
            if i.key_pressed(Key::Tab) && indents(text, a, b) { tabs = i.count_and_consume_key(Modifiers::NONE, Key::Tab); }
        });
        if let Some(r) = range.filter(|_| tabs + back_tabs > 0) {
            let (mut x, mut y) = (a, b);
            let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
            undo_step(&mut st, text);
            for k in 0..tabs + back_tabs { (x, y) = shift_lines(text, x, y, k >= tabs); }
            let (from, to) = if r.primary.index.0 < r.secondary.index.0 { (y, x) } else { (x, y) };
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
            st.store(&ctx, id);
        }
        if let Some(r) = range.filter(|_| comment) { comment_lines(&ctx, id, text, r); }
        past_end_keys(&ctx, id, text, char_w);
    }
    if let (Some(up), Some(r)) = (to_block, TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range())) {
        go_to_block(&ctx, id, text, r.primary.index.0, up);
    }
    if run_here { ctx.data_mut(|d| d.insert_temp(egui::Id::unique(RUN_AT_CURSOR), true)); }
    // Replace the word typed so far with the chosen column or function, before the TextEdit lays the text out.
    if let Some((ins, _)) = accept.and_then(|k| ac.items.get(k)).cloned() {
        if let Some(mut st) = TextEditState::load(&ctx, id) {
            if let Some(cur) = st.cursor.char_range().map(|r| r.primary.index.0).filter(|&c| c >= ac.start) {
                text.replace_range(byte_at(text, ac.start)..byte_at(text, cur), &ins);
                // a function's brackets: the cursor goes between them
                let back = usize::from(ins.ends_with("()"));
                st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(ac.start + ins.chars().count() - back))));
                st.store(&ctx, id);
            }
        }
        ac.active = false;
        ctx.memory_mut(|m| m.request_focus(id));
    }

    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::TOP), |ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        let (grect, _) = ui.allocate_exact_size(vec2(gw, size.y), Sense::hover());
        let avail = vec2(size.x - gw, size.y);
        let f2 = font.clone();
        let mut layouter = |ui: &egui::Ui, t: &dyn egui::TextBuffer, _w: f32| ui.fonts_mut(|f| f.layout_job(highlight(t.as_str(), f2.clone(), dark)));

        // (each tab's editor scrolls on its own: with a shared id, switching tabs would take the other tab's offset)
        let out = egui::ScrollArea::both().id_salt(id.with("scroll")).auto_shrink([false, false]).show(ui, |ui| {
            // (the cursor is painted below: it can be past the end of its line)
            let caret = std::mem::replace(&mut ui.visuals_mut().text_cursor.stroke, egui::Stroke::NONE);
            // (a text opened here, such as a view's or a package's source, starts at its first line, not at its end)
            let o = egui::TextEdit::multiline(&mut *text).cursor_at_end(false)
                .id(id).code_editor().layouter(&mut layouter).desired_width(avail.x).min_size(avail).show(ui);
            paint_caret(ui, id, &o, text, char_w, caret);
            // found matches: a translucent mark over each visible one, a stronger one over the selected match
            let clip = ui.clip_rect();
            for &(a, b) in &marks {
                let (p, q) = (o.galley.pos_from_cursor(CCursor::new(a)), o.galley.pos_from_cursor(CCursor::new(b)));
                let r = egui::Rect::from_min_max(p.min, pos2(q.max.x, p.max.y)).translate(o.galley_pos.to_vec2());
                if !r.intersects(clip) { continue; }
                let alpha = if selected == Some((a, b)) { 140 } else { 60 };
                ui.painter().rect_filled(r, 2., Color32::from_rgba_unmultiplied(255, 170, 0, alpha));
            }
            // the bracket next to the cursor and its partner, boxed; one without a partner in red
            let cursor = o.state.cursor.char_range().filter(|r| r.is_empty() && o.response.has_focus()).map(|r| r.primary.index.0);
            let blue = if dark { Color32::from_rgb(120, 170, 255) } else { Color32::from_rgb(0, 90, 220) };
            let boxed = |(a, b): (usize, usize), color: Color32| {
                let (p, q) = (o.galley.pos_from_cursor(CCursor::new(a)), o.galley.pos_from_cursor(CCursor::new(b)));
                let r = egui::Rect::from_min_max(p.min, pos2(q.max.x, p.max.y)).translate(o.galley_pos.to_vec2());
                if !r.intersects(clip) { return; }
                ui.painter().rect(r.expand2(vec2(0.5, 0.)), 2., color.gamma_multiply(0.17), egui::Stroke::new(1., color), egui::StrokeKind::Inside);
            };
            if let Some((at, partner)) = cursor.and_then(|c| common::sql::bracket_pair(text, c)) {
                let color = if partner.is_some() { blue } else { Color32::from_rgb(230, 40, 40) };
                for c in std::iter::once(at).chain(partner) { boxed((c, c + 1), color); }
            }
            // the PL/SQL block the cursor is in: a line down its left side, and its keywords boxed when the cursor is at one
            if let Some(c) = cursor {
                let blocks = code_blocks(ui.ctx(), id, text);
                if let Some(b) = common::blocks::around(&blocks, c) {
                    if b.touched(c) { for w in b.words() { boxed(w, blue); } }
                    // (at the indentation of its first or last line, the smaller one)
                    let indent = |at: usize| {
                        let end = byte_at(text, at);
                        let start = text[..end].rfind('\n').map_or(0, |n| n + 1);
                        let spaces = text[start..end].chars().take_while(|c| c.is_whitespace()).count();
                        o.galley.pos_from_cursor(CCursor::new(at - text[start..end].chars().count() + spaces))
                    };
                    let (p, q) = (indent(b.open.0), indent(b.close.0));
                    if q.top() > p.bottom() + 1. {
                        let x = o.galley_pos.x + p.left().min(q.left()) - 2.;
                        let y = egui::Rangef::new(o.galley_pos.y + p.bottom(), o.galley_pos.y + q.top());
                        ui.painter().vline(x, y, egui::Stroke::new(1., blue.gamma_multiply(0.6)));
                    }
                }
            }
            if let Some(c) = ui.data_mut(|d| d.remove_temp::<usize>(id.with("went"))) {
                ui.scroll_to_rect(o.galley.pos_from_cursor(CCursor::new(c)).translate(o.galley_pos.to_vec2()).expand(row_h), None);
            }
            // compile errors (and warnings): a wavy line under the word at each one's place, its line faintly tinted
            let starts = if errors.is_empty() { vec![] } else { line_starts(text) };
            for e in errors {
                let (a, b) = e.range(text, &starts);
                let (p, q) = (o.galley.pos_from_cursor(CCursor::new(a)), o.galley.pos_from_cursor(CCursor::new(b)));
                let r = egui::Rect::from_min_max(p.min, pos2(q.max.x, p.max.y)).translate(o.galley_pos.to_vec2());
                if !r.intersects(clip) { continue; }
                let c = if e.warning { ui.visuals().warn_fg_color } else { ui.visuals().error_fg_color };
                ui.painter().rect_filled(egui::Rect::from_x_y_ranges(clip.x_range(), r.y_range()), 0., c.gamma_multiply(0.08));
                let (y, n) = (r.bottom() - 1., ((r.width() / 2.).ceil() as usize).max(2));
                let wave = (0..=n).map(|k| pos2(r.left() + 2. * k as f32, y + if k % 2 == 0 { 1. } else { -1. })).collect();
                ui.painter().add(egui::Shape::line(wave, egui::Stroke::new(1., c)));
            }
            if let Some(c) = scroll_to {
                let r = o.galley.pos_from_cursor(CCursor::new(c)).translate(o.galley_pos.to_vec2());
                if std::mem::take(&mut find.scroll_top) {
                    // a member the outline went to: near the top, two lines below it, and the text scrolled fully
                    // left so the lines are seen from their start
                    let left = o.galley_pos.x;
                    let r = egui::Rect::from_x_y_ranges(left..=left, r.min.y - 2. * row_h..=r.max.y - 2. * row_h);
                    ui.scroll_to_rect(r, Some(Align::Min));
                } else {
                    ui.scroll_to_rect(r.expand(row_h), None);
                }
            }
            // (`reveal`: the tab was just chosen; the cursor is scrolled to only when it is out of view)
            if reveal {
                if let Some(c) = o.state.cursor.char_range() {
                    let r = o.galley.pos_from_cursor(c.primary).translate(o.galley_pos.to_vec2());
                    ui.scroll_to_rect(r.expand(row_h), None);
                }
            }
            page_cursor(ui, id, &o, (page, shift), size.y, row_h);
            drag_scroll(ui, &o.response);
            o
        }).inner;
        // egui drops the focus on Esc before the editor sees the key: an Esc that closes the popup gives it back
        if out.response.lost_focus() && ac.active && ctx.input(|i| i.key_pressed(Key::Escape)) {
            ac.active = false;
            ctx.memory_mut(|m| m.request_focus(id));
        }

        // without a selection, the menu acts at the clicked position (where the TextEdit just put the cursor)
        if ctx.input(|i| i.pointer.secondary_pressed()) && out.response.hovered()
            && ctx.data(|d| d.get_temp::<CCursorRange>(msel)).is_none_or(|r| r.is_empty()) {
            if let Some(r) = out.state.cursor.char_range() { ctx.data_mut(|d| d.insert_temp(msel, r)); }
        }
        if let Some(r) = ctx.data(|d| d.get_temp::<CCursorRange>(rsel)) {
            let (pressed, held) = ctx.input(|i| (i.pointer.secondary_pressed(), i.pointer.secondary_down() || i.pointer.secondary_released()));
            let ours = held && (!pressed || out.response.hovered());
            if ours {
                let mut st = out.state.clone();
                st.cursor.set_char_range(Some(r));
                st.store(&ctx, id);
            } else {
                ctx.data_mut(|d| d.remove::<CCursorRange>(rsel));
            }
        }
        // the name under the pointer when the menu is opened, for "Open declaration"
        let word_id = id.with("right_click_name");
        if ctx.input(|i| i.pointer.secondary_pressed()) && out.response.hovered() {
            let name = ctx.input(|i| i.pointer.interact_pos()).and_then(|p| {
                let c = out.galley.cursor_from_pos(p - out.galley_pos).index.0;
                complete::name_at(text, byte_at(text, c)).filter(|n| declarable(n)).map(|n| (n, c))
            });
            ctx.data_mut(|d| d.insert_temp(word_id, name));
        }
        let mut clip = None::<&str>;
        let mut comment = None::<CCursorRange>; // the menu's Toggle comment, on these lines
        out.response.context_menu(|ui| {
            let range = ctx.data(|d| d.get_temp::<CCursorRange>(msel));
            let selected = range.is_some_and(|r| !r.is_empty());
            let key = |k| ctx.format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, k));
            if ui.add_enabled(selected, egui::Button::new(tr("Cut")).shortcut_text(key(Key::X))).clicked() { clip = Some("cut"); ui.close(); }
            if ui.add_enabled(selected, egui::Button::new(tr("Copy")).shortcut_text(key(Key::C))).clicked() { clip = Some("copy"); ui.close(); }
            if ui.add(egui::Button::new(tr("Paste")).shortcut_text(key(Key::V))).clicked() { clip = Some("paste"); ui.close(); }
            ui.separator();
            let sel = TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()).is_some_and(|r| !r.is_empty());
            let shortcut = ctx.format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::F));
            if ui.add(egui::Button::new(tr(if sel { "Format selection" } else { "Format" })).shortcut_text(shortcut)).clicked() {
                fmt = true;
                ui.close();
            }
            // ("Ctrl+/": egui spells the key out)
            let slash = ctx.format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Slash)).replace("Slash", "/");
            if ui.add_enabled(range.is_some(), egui::Button::new(tr("Toggle comment")).shortcut_text(slash))
                .on_hover_text(tr("Comment the selected lines (or the cursor's) out with --, or back in")).clicked() {
                comment = range;
                ui.close();
            }
            if let Some((name, at)) = ctx.data(|d| d.get_temp::<Option<(String, usize)>>(word_id)).flatten() {
                ui.separator();
                let hint = tr("Go to where it is declared: in this text (a cursor, variable, parameter, local procedure…), \
                    otherwise the database object's definition in a new tab");
                if ui.button(trf!("Open declaration of {}", name)).on_hover_text(hint).clicked() {
                    declaration = Some((name, at));
                    ui.close();
                }
            }
            if let Some(r) = range {
                let blocks = code_blocks(&ctx, id, text);
                let c = r.primary.index.0;
                if common::blocks::around(&blocks, c).is_some() {
                    ui.separator();
                    let items = [(true, tr("Go to the beginning of the block"), Key::ArrowUp, common::blocks::beginning(&blocks, c)),
                        (false, tr("Go to the end of the block"), Key::ArrowDown, common::blocks::end(&blocks, c))];
                    for (up, label, k, there) in items {
                        let key = ctx.format_shortcut(&egui::KeyboardShortcut::new(Modifiers::ALT, k));
                        if ui.add_enabled(there.is_some(), egui::Button::new(label).shortcut_text(key)).clicked() {
                            go_to_block(&ctx, id, text, c, up);
                            ui.close();
                        }
                    }
                }
            }
            if can_back {
                let alt_left = ctx.format_shortcut(&egui::KeyboardShortcut::new(Modifiers::ALT, Key::ArrowLeft));
                if ui.add(egui::Button::new(tr("Back")).shortcut_text(alt_left)).on_hover_text(tr("Return to where you were before the last jump"))
                    .clicked() {
                    back = true;
                    ui.close();
                }
            }
        });
        if fmt {
            format_text(&ctx, id, text);
            ac.active = false;
        }
        if let Some(r) = comment { comment_lines(&ctx, id, text, r); }
        if let (Some(what), Some(r)) = (clip, ctx.data(|d| d.get_temp::<CCursorRange>(msel))) {
            let (a, b) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
            let (ba, bb) = (byte_at(text, a), byte_at(text, b));
            match what {
                "copy" => ctx.copy_text(text[ba..bb].to_string()),
                "cut" => {
                    ctx.copy_text(text[ba..bb].to_string());
                    text.replace_range(ba..bb, "");
                    let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
                    st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(a))));
                    st.store(&ctx, id);
                }
                _ => {
                    let c = ctx.clone();
                    crate::clipboard::read(move |t| match t {
                        Ok(t) => { c.data_mut(|d| d.insert_temp(paste_id, (t, r))); c.request_repaint(); }
                        Err(e) => log_clipboard_error(&e),
                    });
                }
            }
            ctx.memory_mut(|m| m.request_focus(id));
        }

        let mut want = vec![];
        let focused = out.response.has_focus();
        let cur = out.cursor_range.filter(|r| r.is_empty()).map(|r| r.primary.index.0);
        let changed = out.response.changed();
        // Typing opens the popup: for a table name after two letters (FROM em|), for a column after `alias.` or on a
        // word in a column position; Ctrl+Space always does.
        let opens = |c: &complete::Ctx| focused && (trigger || (changed && (c.qual.is_some()
            || (c.table_name && c.prefix.chars().count() >= 2) || (c.column_pos && !c.prefix.is_empty()))));
        match cur.and_then(|ci| { let pos = byte_at(text, ci); Some((pos, complete::context(text, pos)?)) }) {
            Some((pos, c)) if ac.active || opens(&c) => {
                let start = text[..c.start].chars().count();
                let fresh = opens(&c);
                if ac.active && start != ac.start { ac.active = false; } // the cursor left the word
                if ac.active || fresh {
                    if !ac.active { *ac = Completion { active: true, start, manual: trigger, ..Default::default() }; }
                    let refs = complete::tables(text, pos);
                    let scope = match &c.qual { Some(q) => complete::resolve(&refs, q), None => refs.iter().collect() };
                    let (p, mut pending, mut items) = (c.prefix.to_uppercase(), false, vec![]);
                    if c.table_name {
                        items = names.iter().filter(|(n, _)| n.to_uppercase().starts_with(&p))
                            .map(|(n, k)| (complete::insert_text(n, c.lower), k.clone())).collect();
                    }
                    for r in scope.into_iter().filter(|_| !c.table_name) {
                        match cols.get(&r.table) {
                            Some(Some(v)) => for col in v.iter().filter(|col| col.to_uppercase().starts_with(&p)) {
                                let it = (complete::insert_text(col, c.lower), r.alias.clone().unwrap_or(r.table.clone()));
                                if !items.contains(&it) { items.push(it); }
                            },
                            Some(None) => pending = true,
                            None => { pending = true; want.push(r.table.clone()); }
                        }
                    }
                    // Oracle's functions after the columns, where an expression can go (not after `alias.`)
                    // (by typing: from two letters on, and not for a keyword such as OR or FROM)
                    let typed = p.chars().count() >= 2 && !complete::KEYWORDS.contains(&p.as_str());
                    if c.column_pos && !c.table_name && c.qual.is_none() && (ac.manual || typed) {
                        for f in complete::functions(&p, c.lower) {
                            if !items.iter().any(|i: &(String, String)| i.0.eq_ignore_ascii_case(&f.0)) { items.push(f); }
                        }
                    }
                    // Nothing more to offer once the only match is what is already typed.
                    if items.len() == 1 && items[0].0.eq_ignore_ascii_case(&c.prefix) { items.clear(); }
                    if items != ac.items { ac.sel = 0; ac.scroll = true; ac.items = items; }
                    if ac.items.is_empty() && !pending { ac.active = false; }
                }
            }
            Some(_) if changed || trigger => want = complete::tables(text, byte_at(text, cur.unwrap_or(0))).into_iter()
                .map(|r| r.table).filter(|t| !cols.contains_key(t)).collect(), // prefetch while the query is written
            _ => ac.active = false,
        }
        if ac.active && !ac.items.is_empty() {
            let at = out.galley.pos_from_cursor(CCursor::new(ac.start)).translate(out.galley_pos.to_vec2());
            let w = ac.items.iter().map(|i| i.0.chars().count()).max().unwrap_or(0);
            egui::Area::new(id.with("completion")).order(Order::Foreground).fixed_pos(at.left_bottom()).show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(row_h * 12. + 20.).show(ui, |ui| {
                        for (k, (ins, from)) in ac.items.iter().enumerate() {
                            let r = ui.selectable_label(k == ac.sel, RichText::new(format!("{ins:<w$}  {from}")).font(font.clone()));
                            if k == ac.sel && ac.scroll { r.scroll_to_me(None); }
                            if r.clicked() { ac.pick = Some(k); }
                        }
                    });
                });
            });
            ac.scroll = false;
        }
        if !focused && ac.pick.is_none() { ac.active = false; }

        // Line numbers are painted at the galley's row positions, so they stay aligned and visible while scrolling. A line
        // with a compile error has its number on the error color (a warning's color when it has only warnings).
        let p = ui.painter_at(grect);
        let (err_c, warn_c) = (ui.visuals().error_fg_color, ui.visuals().warn_fg_color);
        let mark = |n: usize| {
            let mut on = errors.iter().filter(|e| e.line == n).peekable();
            on.peek()?;
            Some(if on.any(|e| !e.warning) { err_c } else { warn_c })
        };
        for (n, row) in out.galley.rows.iter().enumerate() {
            let y = out.galley_pos.y + row.rect().center().y;
            if y < grect.top() - row_h || y > grect.bottom() + row_h { continue; }
            match mark(n) {
                Some(c) => {
                    let r = egui::Rect::from_x_y_ranges(grect.left() + 2.0..=grect.right() - 4., y - row_h / 2.0..=y + row_h / 2.);
                    p.rect_filled(r, 2., c);
                    p.text(pos2(grect.right() - 8., y), Align2::RIGHT_CENTER, n + 1, font.clone(), Color32::WHITE);
                }
                None => { p.text(pos2(grect.right() - 8., y), Align2::RIGHT_CENTER, n + 1, font.clone(), weak); }
            }
        }
        // the messages of the line under the pointer (on its number or its text)
        let hover = ctx.input(|i| i.pointer.hover_pos())
            .filter(|p| grect.contains(*p) || (out.response.hovered() && out.response.rect.contains(*p)));
        if let Some(pos) = hover.filter(|_| !errors.is_empty()) {
            let below = pos.y - out.galley_pos.y;
            let line = (below >= 0. && below <= out.galley.rect.height())
                .then(|| out.galley.rows.iter().position(|r| r.rect().bottom() >= below)).flatten();
            let on: Vec<&ErrorMark> = errors.iter().filter(|e| Some(e.line) == line).collect();
            if !on.is_empty() {
                egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), id.with("compile_error"), egui::PopupAnchor::Pointer).show(|ui| {
                    for e in on {
                        let c = if e.warning { warn_c } else { err_c };
                        ui.label(RichText::new(trf!("Line {}, column {}: {}", e.line + 1, e.col + 1, e.text)).color(c));
                    }
                });
            }
        }
        (want, declaration, back)
    }).inner
}

/// A name's character, for the filter bar's completion (letters, digits, `_ $ #`, and a quoted name's `"`).
fn is_ident_char(c: char) -> bool { c.is_alphanumeric() || "_$#\"".contains(c) }

/// The filter bar's completion: the column names that the word before the char index `cursor` starts (ignoring case),
/// in their SQL form, and where that word starts. None in a string literal, after no word, or when the only name is the
/// word itself.
fn filter_completions(text: &str, cursor: usize, columns: &[String]) -> Option<(usize, Vec<String>)> {
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    if chars[..cursor].iter().filter(|&&c| c == '\'').count() % 2 == 1 { return None; }
    let start = cursor - chars[..cursor].iter().rev().take_while(|c| is_ident_char(**c)).count();
    // a number is not a name
    if start == cursor || chars[start].is_ascii_digit() { return None; }
    let word = chars[start..cursor].iter().filter(|&&c| c != '"').collect::<String>().to_uppercase();
    let mut items: Vec<String> = columns.iter().filter(|c| c.to_uppercase().starts_with(&word))
        .map(|c| common::table::display_name(c)).collect();
    items.dedup();
    let typed: String = chars[start..cursor].iter().collect();
    if items.is_empty() || (items.len() == 1 && items[0].eq_ignore_ascii_case(&typed)) { return None; }
    Some((start, items))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_run_time_grows_into_minutes_and_hours() {
        use super::run_time;
        assert_eq!(run_time(0.), "0.0 s");
        assert_eq!(run_time(59.94), "59.9 s");
        assert_eq!(run_time(60.), "1:00");
        assert_eq!(run_time(754.6), "12:34");
        assert_eq!(run_time(3600.), "1:00:00");
        assert_eq!(run_time(3725.), "1:02:05");
    }

    #[test]
    fn a_dragged_tab_goes_next_to_the_nearest() {
        use egui::{pos2, Rect};
        // two rows: A B C, then D
        let r = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), egui::vec2(50., 20.));
        let rects = [r(0., 0.), r(60., 0.), r(120., 0.), r(0., 24.)];
        assert_eq!(super::drop_slot(&rects, pos2(10., 10.)), (0, false));
        assert_eq!(super::drop_slot(&rects, pos2(100., 5.)), (1, true));
        assert_eq!(super::drop_slot(&rects, pos2(400., 10.)), (2, true)); // past the end of the first row
        assert_eq!(super::drop_slot(&rects, pos2(300., 34.)), (3, true)); // past the end of the second row
        assert_eq!(super::drop_slot(&rects, pos2(-20., 30.)), (3, false));
    }

    #[test]
    fn filter_bar_completion() {
        use super::filter_completions;
        let cols: Vec<String> = ["EMPNO", "ENAME", "SAL", "Mixed Case"].iter().map(|s| s.to_string()).collect();
        assert_eq!(filter_completions("e", 1, &cols), Some((0, vec!["EMPNO".into(), "ENAME".into()])));
        assert_eq!(filter_completions("sal > 1 and en", 14, &cols), Some((12, vec!["ENAME".into()])));
        assert_eq!(filter_completions("ENAME", 5, &cols), None);
        assert_eq!(filter_completions("ename = 'e", 10, &cols), None);
        assert_eq!(filter_completions("sal > 1", 7, &cols), None);
        assert_eq!(filter_completions("\"mi", 3, &cols), Some((0, vec!["\"Mixed Case\"".into()])));
        assert_eq!(filter_completions("x ", 2, &cols), None);
    }

    #[test]
    fn schema_of_login() {
        use super::schema_of;
        assert_eq!(schema_of("kub"), "KUB");
        assert_eq!(schema_of("admin[hr]"), "HR");
        assert_eq!(schema_of("\"MixedCase\""), "MixedCase");
    }

    #[test]
    fn compile_error_places() {
        use super::{line_starts, ErrorMark};
        let e = |line, position| common::CompileError { line, position, text: "PLS-00201".into(), warning: false };
        // the unit's source starts on line 2 (from 0), column 2 ("  procedure p is")
        let text = "-- x\ncreate or replace\n  procedure p is\nbegin\n  foo_bar(1);\nend;";
        let at = common::sql::line_col(text, text.find("procedure").unwrap());
        assert_eq!(at, (2, 2));
        let m = ErrorMark::new(&e(3, 3), at);
        assert_eq!((m.line, m.col), (4, 2));
        let starts = line_starts(text);
        let (a, b) = m.range(text, &starts);
        assert_eq!(text.chars().skip(a).take(b - a).collect::<String>(), "foo_bar");
        // on the unit's first line the column counts from its keyword
        let m = ErrorMark::new(&e(1, 11), at);
        assert_eq!((m.line, m.col), (2, 12));
        let (a, b) = m.range(text, &starts);
        assert_eq!(text.chars().skip(a).take(b - a).collect::<String>(), "p");
        // past the line's end: the line's text
        let m = ErrorMark::new(&e(2, 40), at);
        let (a, b) = m.range(text, &starts);
        assert_eq!(text.chars().skip(a).take(b - a).collect::<String>(), "begin");
        // a punctuation mark: itself
        let m = ErrorMark::new(&e(3, 10), at);
        let (a, b) = m.range(text, &starts);
        assert_eq!(text.chars().skip(a).take(b - a).collect::<String>(), "(");
    }

    #[test]
    fn sessions_round_trip() {
        use super::{session_key, SavedTab, Session};
        let l = super::ConnectReq { user: " hr ".into(), connect_string: "db/XE".into(), ..Default::default() };
        assert_eq!(session_key(&l), "HR@db/XE");
        let s = Session { active: 1, tabs: vec![
            SavedTab::Sql { title: "SQL 1".into(), sql: "select 1 from dual".into(), saved_sql: String::new(), is_object: false,
                file_name: Some("a.sql".into()), file_path: None, crlf: false },
            SavedTab::Object { name: "EMP".into(), view: false, sequence: false, synonym: false, link: false, java: None, mview: false, database: None, section: crate::table_view::Section::Data, filter: "SAL > 1".into(), order: Some((2, true)) },
            SavedTab::Object { name: "USERS".into(), view: false, sequence: false, synonym: false, link: false, java: None, mview: false, database: Some("TABLESPACE".into()), section: crate::table_view::Section::Details, filter: String::new(), order: None },
            SavedTab::TableEditor { name: "DEPT".into() },
            SavedTab::Search,
            SavedTab::SearchText { query: "dbms_output".into(), match_case: true },
            SavedTab::Diff { title: "a.diff".into(), text: "--- a\n+++ b\n".into(), file_path: Some("/x/a.diff".into()), crlf: true },
        ]};
        let map = std::collections::HashMap::from([(session_key(&l), s.clone())]);
        let back: std::collections::HashMap<String, Session> = serde_json::from_str(&serde_json::to_string(&map).unwrap()).unwrap();
        assert_eq!(back[&session_key(&l)], s);
    }

    #[test]
    fn grid_moves() {
        use super::{grid_move, CellRange, GridMove::*};
        let at = |r, c| CellRange::cell(r, c);
        let mv = |s, m, ext| grid_move(s, m, ext, 10, 1..4, 3); // 10 rows, columns 1..=3 shown (0 hidden)
        assert_eq!(mv(at(0, 1), Up, false).cursor, (0, 1)); // stays at the edges
        assert_eq!(mv(at(0, 1), Left, false).cursor, (0, 1)); // not into the hidden column
        assert_eq!(mv(at(9, 3), Down, false).cursor, (9, 3));
        assert_eq!(mv(at(9, 3), Right, false).cursor, (9, 3));
        assert_eq!(mv(at(4, 2), Home, false).cursor, (4, 1));
        assert_eq!(mv(at(4, 2), End, false).cursor, (4, 3));
        assert_eq!(mv(at(4, 2), Top, false).cursor, (0, 1));
        assert_eq!(mv(at(4, 2), Bottom, false).cursor, (9, 3));
        assert_eq!(mv(at(4, 2), PageDown, false).cursor, (7, 2));
        assert_eq!(mv(at(8, 2), PageDown, false).cursor, (9, 2));
        assert_eq!(mv(at(1, 2), PageUp, false).cursor, (0, 2));
        // Shift keeps the start: the range grows, and shrinks back
        let s = mv(mv(at(4, 2), Down, true), Right, true);
        assert_eq!((s.anchor, s.cursor, s.count()), ((4, 2), (5, 3), 4));
        assert_eq!(mv(s, Up, true).count(), 2);
        assert_eq!(mv(at(4, 2), Bottom, true).cursor, (9, 2)); // Ctrl+Shift+End keeps the column
    }

    #[test]
    fn keys_wait_for_rows() {
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let text = egui::Event::Text("a".into());
        assert_eq!(split_after_rows(&[key(Key::ArrowDown), key(Key::ArrowDown), key(Key::ArrowLeft), text.clone()]), Some(2));
        assert_eq!(split_after_rows(&[text.clone(), key(Key::ArrowUp), text.clone()]), Some(2));
        assert_eq!(split_after_rows(&[text, key(Key::ArrowLeft), key(Key::ArrowDown), key(Key::ArrowUp)]), None);
    }

    #[test]
    fn lines_are_indented() {
        // the selection is marked by [ ]
        let run = |t: &str, back: bool| {
            let (a, b) = (t.chars().position(|c| c == '[').unwrap(), t.chars().position(|c| c == ']').unwrap() - 1);
            let mut s = t.replace(['[', ']'], "");
            let (a, b) = shift_lines(&mut s, a, b, back);
            let mut c: Vec<char> = s.chars().collect();
            c.insert(b, ']');
            c.insert(a, '[');
            c.into_iter().collect::<String>()
        };
        assert_eq!(run("a\n[б;\n\n  c;\n]d", false), "a\n[  б;\n\n    c;\n]d");
        assert_eq!(run("a\n[  б;\n\n    c;\n]d", true), "a\n[б;\n\n  c;\n]d");
        assert_eq!(run("  i[f a\n  b] c", false), "    i[f a\n    b] c");
        assert_eq!(run("  i[f a\n b] c", true), "i[f a\nb] c");
        assert_eq!(run("a\n []  b", true), "a\n[] b"); // the cursor's line, without a selection
        assert_eq!(run("[\ta\nb]", false), "[\t\ta\n\tb]");
        assert_eq!(run("[\ta\nb]", true), "[a\nb]");
        assert!(indents("ab\ncd", 1, 4) && indents("  ab\n", 2, 4) && indents("ab\ncd", 0, 3));
        assert!(!indents("ab cd", 0, 2) && !indents("ab", 1, 1));
    }

    /// Ctrl+/ in the editor comments the cursor's line out, and back in.
    #[test]
    fn ctrl_slash_toggles_the_comment() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("editor");
        let mut text = "a\nselect 1".to_string();
        let (mut ac, cols, mut find) = (Completion::default(), ColCache::new(), Find::default());
        let mut frame = |text: &mut String, press: bool| {
            let mut input = egui::RawInput::default();
            if press {
                input.events.push(egui::Event::Key { key: Key::Slash, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
            }
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| { editor(ui, text, id, &mut ac, &cols, &[], &mut find, false, &[], false); });
            });
            out.textures_delta.clear();
        };
        frame(&mut text, false);
        let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(4))));
        st.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&mut text, false);
        frame(&mut text, true);
        assert_eq!(text, "a\n-- select 1");
        frame(&mut text, true);
        assert_eq!(text, "a\nselect 1");
    }

    #[test]
    fn reload_takes_the_file_s_text_and_ctrl_z_brings_the_editor_s_back() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("editor");
        let mut t = Tab::new(0, "a.sql".into(), "select 1 from dual".into(), false);
        t.sql = "select 1 from dual -- mine".into();
        t.disk.notice = Some(DiskNotice::Changed("select 2".into(), true));
        let (mut ac, cols, mut find) = (Completion::default(), ColCache::new(), Find::default());
        let mut frame = |text: &mut String, undo: bool| {
            let mut input = egui::RawInput::default();
            if undo {
                input.events.push(egui::Event::Key { key: Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
            }
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| { editor(ui, text, id, &mut ac, &cols, &[], &mut find, false, &[], false); });
            });
            out.textures_delta.clear();
        };
        frame(&mut t.sql, false);
        let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(20)))); // past the end of the file's text
        st.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&mut t.sql, false);
        reload(&ctx, id, &mut t, "select 2".into(), true);
        assert_eq!((t.sql.as_str(), t.crlf, t.disk.notice.clone()), ("select 2", true, None));
        assert!(t.unsaved().is_empty());
        let at = TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0);
        assert_eq!(at, Some(8));
        frame(&mut t.sql, false);
        frame(&mut t.sql, true);
        assert_eq!(t.sql, "select 1 from dual -- mine");
    }

    /// Dragging a selection below (above) the editor scrolls the text on, also while the pointer is held still.
    #[test]
    fn a_selection_dragged_past_the_edge_scrolls_the_text() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("editor");
        let mut text: String = (1..=300).map(|n| format!("line {n}\n")).collect();
        let (mut ac, cols, mut find) = (Completion::default(), ColCache::new(), Find::default());
        let mut time = 0.;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            let screen_rect = Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(600., 400.)));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() }, |ui| {
                // (a status bar below: the pointer is past the editor, but in the window)
                egui::Panel::bottom("bar").exact_size(60.).show(ui, |_| {});
                egui::CentralPanel::default().show(ui, |ui| { editor(ui, &mut text, id, &mut ac, &cols, &[], &mut find, false, &[], false); });
            });
            out.textures_delta.clear();
            TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()).map_or((0, 0), |r| (r.secondary.index.0, r.primary.index.0))
        };
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let (from, below, above) = (pos2(200., 100.), pos2(200., 390.), pos2(200., -60.)); // (above the window)
        frame(vec![]);
        frame(vec![egui::Event::PointerMoved(from)]);
        let (start, _) = frame(vec![button(from, true)]);
        assert!(start > 0);
        frame(vec![egui::Event::PointerMoved(below)]);
        let (a, first) = frame(vec![]);
        for _ in 0..5 { frame(vec![]); }
        let (b, second) = frame(vec![]);
        assert!(a == start && b == start && second > first, "{start} {a} {b}: {first} {second}");
        for _ in 0..400 { frame(vec![]); }
        let (c, end) = frame(vec![]);
        assert!(c == start && end >= 300 * 8, "{end}"); // the text's end
        frame(vec![egui::Event::PointerMoved(above)]);
        for _ in 0..400 { frame(vec![]); }
        assert_eq!(frame(vec![]), (start, 0));
        // released: it stays as it is
        let done = frame(vec![button(above, false)]);
        for _ in 0..5 { frame(vec![]); }
        assert_eq!(frame(vec![]), done);
    }

    #[test]
    fn the_app_opens_with_the_cursor_in_the_password() {
        let ctx = egui::Context::default();
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut frame = eframe::Frame::_new_kittest();
        let mut show = |app: &mut App, typed: &str| {
            let events = if typed.is_empty() { vec![] } else { vec![egui::Event::Text(typed.into())] };
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| eframe::App::ui(app, ui, &mut frame));
            out.textures_delta.clear();
        };
        let sql = app.tabs[0].sql.clone();
        show(&mut app, "");
        show(&mut app, "tiger");
        assert_eq!((app.login.password.as_str(), app.tabs[0].sql.as_str()), ("tiger", sql.as_str()));
        // and after logging out
        app.logout();
        show(&mut app, "");
        show(&mut app, "lion");
        assert_eq!((app.login.password.as_str(), app.tabs[0].sql.as_str()), ("lion", sql.as_str()));
    }

    #[test]
    fn esc_closes_a_dialog_before_it_clears_the_selection() {
        let ctx = egui::Context::default();
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut frame = eframe::Frame::_new_kittest();
        app.connected = true;
        app.tabs[0].result = Some(RunResp::Rows { columns: vec!["A".into()], rows: vec![vec![Some("1".into())]], edit: None, more: false, types: vec![] });
        app.tabs[0].sel = Some(CellRange::cell(0, 0));
        app.close_ask = Some(app.tabs[0].id);
        let mut show = |app: &mut App, esc: bool| {
            let key = |pressed| egui::Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            let events = if esc { vec![key(true), key(false)] } else { vec![] };
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| eframe::App::ui(app, ui, &mut frame));
            out.textures_delta.clear();
        };
        for _ in 0..3 { show(&mut app, false); }
        ctx.memory_mut(|m| m.stop_text_input());
        show(&mut app, true);
        assert!(app.close_ask.is_none() && app.tabs[0].sel.is_some());
        for _ in 0..2 { show(&mut app, false); }
        ctx.memory_mut(|m| m.stop_text_input());
        show(&mut app, true);
        assert!(app.tabs[0].sel.is_none());
    }

    #[test]
    fn an_opened_text_starts_at_its_first_line() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("view_editor");
        let mut text = "CREATE OR REPLACE VIEW v AS\nSELECT 1 x\nFROM dual".to_string();
        let (mut ac, cols, mut find) = (Completion::default(), ColCache::new(), Find::default());
        ctx.memory_mut(|m| m.request_focus(id));
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| { editor(ui, &mut text, id, &mut ac, &cols, &[], &mut find, false, &[], true); });
            });
            out.textures_delta.clear();
        }
        assert_eq!(cursor_line_col(&ctx, id, &text), Some((1, 1)));
    }

    #[test]
    fn a_new_tab_does_not_get_an_earlier_run_s_cursor() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique(("editor", 3u64));
        // what a tab with this id in an earlier run left (egui keeps it on disk): its cursor far down its longer text
        let mut st = TextEditState::default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(500))));
        st.store(&ctx, id);
        forget_old_editor(&ctx, 3);
        let mut text = "select 1\nfrom dual".to_string();
        let (mut ac, cols, mut find) = (Completion::default(), ColCache::new(), Find::default());
        ctx.memory_mut(|m| m.request_focus(id));
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| { editor(ui, &mut text, id, &mut ac, &cols, &[], &mut find, false, &[], true); });
            });
            out.textures_delta.clear();
        }
        assert_eq!(cursor_line_col(&ctx, id, &text), Some((1, 1)));
    }

    #[test]
    fn built_in_functions_are_colored() {
        let font = egui::FontId::monospace(12.);
        let fu = highlight("sum(", font.clone(), true).sections[0].format.color;
        let colored = |sql: &str| {
            let job = highlight(sql, font.clone(), true);
            job.sections.iter().filter(|s| s.format.color == fu).map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(colored("select count(*), Round (sal, 2), sysdate, count, t.sum(x), my_sum(x) from emp"),
            ["count", "Round", "sysdate"]);
        assert_ne!(fu, highlight("from", font.clone(), true).sections[0].format.color);
    }

    #[test]
    fn column_aliases_are_colored() {
        let aliases = |sql: &str| classify(sql).into_iter().filter(|p| p.1 == Class::Alias).map(|p| sql[p.0].to_string()).collect::<Vec<_>>();
        // after AS, and right after a column's expression
        assert_eq!(aliases("select e.ename as name, count(*) cnt, sal * 12 \"Yearly\", 'x' t, 5 five, ename from emp e"),
            ["name", "cnt", "\"Yearly\"", "t", "five"]);
        // CASE, window functions, keywords that are values, a quoted name with words in it
        assert_eq!(aliases("SELECT CASE WHEN a > 1 THEN 'y' END flag, row_number() over (order by sal desc) rn, rownum r, \
            null AS \"Select from\", sysdate now FROM t"), ["flag", "rn", "r", "\"Select from\"", "now"]);
        // not: columns without aliases, a table's alias, names in brackets, a member, DISTINCT
        assert!(aliases("select distinct deptno, e.*, t.col, nvl(a, b), cast(x as number) from emp e join dept d on 1 = 1").is_empty());
        assert!(aliases("select max(sal) keep (dense_rank first order by hiredate) from emp").is_empty());
        // subqueries have lists of their own; PL/SQL's INTO ends the list
        assert_eq!(aliases("select (select max(x) m from t) top, a from (select 1 a from dual) q where b in (select c d from u)"),
            ["m", "top", "a", "d"]);
        assert_eq!(aliases("begin select count(*) n into v from t; select a b bulk collect into l from t; end;"), ["n", "b"]);
        // over several lines, with comments, and while it is being typed
        assert_eq!(aliases("select a -- the first\n  x,\n  b /* two */ y\nfrom t"), ["x", "y"]);
        assert_eq!(aliases("select a x, b"), ["x"]);
        assert_eq!(aliases("with q as (select 1 one from dual) select one alias_too from q"), ["one", "alias_too"]);
        // the text and other colours are kept
        let sql = "select \"SELECT\" s from dual";
        let pieces = classify(sql);
        assert_eq!(pieces.iter().map(|p| &sql[p.0.clone()]).collect::<String>(), sql);
        assert!(pieces.iter().any(|p| &sql[p.0.clone()] == "\"SELECT\"" && p.1 == Class::Plain)); // a quoted name is no keyword
    }

    #[test]
    fn keywords_have_no_declaration() {
        assert!(!declarable("select") && !declarable("LATERAL") && !declarable("Number"));
        assert!(!declarable("count") && !declarable("To_Char") && !declarable("SYSDATE"));
        assert!(declarable("emp") && declarable("pkg.select_all") && declarable("\"SELECT\""));
    }

    #[test]
    fn lines_are_commented_out_and_back_in() {
        // the selection is marked by [ ]
        let run = |t: &str| {
            let (a, b) = (t.chars().position(|c| c == '[').unwrap(), t.chars().position(|c| c == ']').unwrap() - 1);
            let mut s = t.replace(['[', ']'], "");
            let (a, b) = toggle_comment(&mut s, a, b);
            let mut c: Vec<char> = s.chars().collect();
            c.insert(b, ']');
            c.insert(a, '[');
            c.into_iter().collect::<String>()
        };
        // the marks line up at the least indentation; blank lines are left alone
        assert_eq!(run("x\n[  б;\n\n    c;\n]d"), "x\n[  -- б;\n\n  --   c;\n]d");
        assert_eq!(run("x\n[  -- б;\n\n  --   c;\n]d"), "x\n[  б;\n\n    c;\n]d");
        // a cursor goes on with its text; without a selection, the cursor's line
        assert_eq!(run("a\nse[]lect 1"), "a\n-- se[]lect 1");
        assert_eq!(run("a\n-- se[]lect 1"), "a\nse[]lect 1");
        assert_eq!(run("[]x"), "-- []x");
        assert_eq!(run("--[]x"), "[]x"); // (a mark without a space after it)
        assert_eq!(run("--  x[]"), " x[]"); // (one space goes with it)
        // one line not commented out: all of them are
        assert_eq!(run("[-- a\nb]"), "[-- -- a\n-- b]");
        // a blank line alone
        assert_eq!(run("a\n[]\nb"), "a\n-- []\nb");
    }

    /// A cursor three columns past the end of an empty line.
    #[test]
    fn keys_past_the_end() {
        let press = |k, text: &str, event: Option<egui::Event>| {
            let ctx = egui::Context::default();
            let id = egui::Id::unique("e");
            let mut t = text.to_string();
            let rect = egui::Rect::from_center_size(pos2(30., 5.), vec2(0., 10.));
            ctx.data_mut(|d| d.insert_temp(id.with("caret"), Caret { rect, past: 3, since: 0. }));
            let mut st = TextEditState::default();
            st.cursor.set_char_range(Some(CCursorRange { h_pos: Some(30.), ..CCursorRange::one(CCursor::new(2)) }));
            st.store(&ctx, id);
            let event = event.unwrap_or(egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            ctx.input_mut(|i| i.events = vec![event]);
            past_end_keys(&ctx, id, &mut t, 10.);
            let r = TextEditState::load(&ctx, id).unwrap().cursor.char_range().unwrap();
            (t, r.primary.index.0, r.h_pos, ctx.input(|i| i.events.len()))
        };
        let t = "a\n\nb";
        assert_eq!(press(Key::ArrowLeft, t, None), (t.into(), 2, Some(20.), 0));
        assert_eq!(press(Key::Backspace, t, None), (t.into(), 2, Some(20.), 0));
        assert_eq!(press(Key::ArrowRight, t, None), (t.into(), 2, Some(40.), 0));
        // the gap is filled, and the TextEdit then types after it
        assert_eq!(press(Key::A, t, Some(egui::Event::Text("x".into()))), ("a\n   \nb".into(), 5, None, 1));
        assert_eq!(press(Key::A, t, Some(egui::Event::Paste("x".into()))), ("a\n   \nb".into(), 5, None, 1));
        // the other keys are the TextEdit's, except Down on the last line
        assert_eq!(press(Key::ArrowDown, t, None), (t.into(), 2, Some(30.), 1));
        assert_eq!(press(Key::Enter, t, None), (t.into(), 2, Some(30.), 1));
        assert_eq!(press(Key::ArrowDown, "a\n", None), ("a\n".into(), 2, Some(30.), 0));
    }

    #[test]
    fn cursor_places() {
        let at = |n| super::char_line_col("ціна\n\n ab", n);
        assert_eq!([at(0), at(3), at(4), at(5), at(6), at(9), at(99)], [(1, 1), (1, 4), (1, 5), (2, 1), (3, 1), (3, 4), (3, 4)]);
    }

    #[test]
    fn durations() {
        assert_eq!(super::duration(0.4237), "0.42 s");
        assert_eq!(super::duration(12.34), "12.3 s");
        assert_eq!(super::duration(125.4), "2 min 05 s");
    }

    use super::*;

    #[test]
    fn find_matches() {
        assert_eq!(find_all("Select x FROM t where select", "select", false, false), vec![(0, 6), (22, 28)]);
        assert_eq!(find_all("Select x FROM t where select", "select", true, false), vec![(22, 28)]);
        assert_eq!(find_all("ааа", "аа", false, false), vec![(0, 2)]); // char positions, no overlaps
        assert!(find_all("abc", "", false, false).is_empty());
        // whole words
        assert_eq!(find_all("id emp_id id$ (ID) idid e.id", "id", false, true), vec![(0, 2), (15, 17), (26, 28)]);
        assert_eq!(find_all("мій мійка", "мій", false, true), vec![(0, 3)]);
        assert_eq!(find_all("emp.id temp.id", "emp.", false, true), vec![(0, 4)]);
        assert_eq!(find_all("aaa aa", "aa", false, true), vec![(4, 6)]);
    }

    #[test]
    fn pending_grid_changes() {
        let e = EditInfo { table: "emp".into(), key: vec![(0, "ID".into())], cols: vec![Some("ID".into()), Some("NAME".into()), None] };
        let row = |id: &str| vec![Some(id.to_string()), Some("n".to_string()), None];
        let rows = vec![row("1"), row("2"), row("3"), vec![None, None, None], vec![None, None, None], vec![None, None, None]];
        let mut edits = HashMap::new();
        edits.insert((0, 1), Some("edited".to_string())); // an update
        edits.insert((1, 1), Some("gone".to_string()));   // on a row being deleted: not sent
        edits.insert((3, 1), Some("new".to_string()));    // an insert
        edits.insert((3, 0), Some("9".to_string()));
        edits.insert((5, 1), Some("x".to_string()));      // added, then deleted: nothing
        let new_rows: BTreeSet<usize> = [3, 4, 5].into(); // 4 stays empty: nothing
        let deleted: BTreeSet<usize> = [1, 5].into();

        assert_eq!(change_count(&edits, &new_rows, &deleted), 3);
        let (req, sent) = build_save(&e, &rows, &edits, &new_rows, &deleted, true);
        assert_eq!(req.rows.len(), 1);
        assert_eq!(req.rows[0].key, [Some("1".to_string())]);
        assert_eq!(req.rows[0].set, [("NAME".to_string(), Some("edited".to_string()))]);
        assert_eq!(req.deletes, [[Some("2".to_string())]]);
        assert_eq!(req.inserts, [[("ID".to_string(), Some("9".to_string())), ("NAME".to_string(), Some("new".to_string()))]]);
        assert_eq!(sent, [((0, 1), Some("edited".to_string()))]);
        // an edit to a key column still finds the row by its original key
        let (req, _) = build_save(&e, &rows, &HashMap::from([((0, 0), Some("7".to_string()))]), &BTreeSet::new(), &BTreeSet::new(), true);
        assert_eq!(req.rows[0].key, [Some("1".to_string())]);
    }

    #[test]
    fn unsaved_work_of_a_tab() {
        // text a tab opened with is not "typed", in any amount
        let mut t = Tab::new(0, "EMP".into(), "select * from emp".into(), false);
        assert!(t.unsaved().is_empty());
        t.sql += "\n"; // whitespace only
        assert!(t.unsaved().is_empty());
        t.sql = "select 1 from dual".into();
        assert_eq!(t.unsaved(), ["typed SQL"]);
        t.sql = "  ".into(); // emptied: nothing to lose
        assert!(t.unsaved().is_empty());
        t.edits.insert((0, 0), None);
        assert_eq!(t.unsaved(), ["1 unsaved grid change(s)"]);

        let mut n = Tab::new(1, "SQL 2".into(), String::new(), false);
        assert!(n.unsaved().is_empty());
        n.sql = "x".into();
        assert_eq!(n.unsaved(), ["typed SQL"]);

        // a tab with a file: emptying it is a change too
        let mut f = Tab::new(3, "a.sql".into(), "select 1".into(), false);
        f.file_name = Some("a.sql".into());
        f.sql.clear();
        assert_eq!(f.unsaved(), ["typed SQL"]);

        // a table editor: only its own changes count
        let mut e = Tab::new(2, "Table: (new)".into(), String::new(), false);
        e.table = Some(TableEditor::new_table());
        assert!(e.unsaved().is_empty());
        e.table.as_mut().unwrap().def.name = "OTHER".into();
        assert_eq!(e.unsaved(), ["unapplied table changes"]);
    }

    #[test]
    fn changes_to_a_tab_s_file_on_disk() {
        use files::DiskCheck::*;
        let stamp = (std::time::UNIX_EPOCH, 1);
        let changed = |s: &str| Changed(stamp, Ok((s.to_string(), false)));
        let mut t = Tab::new(0, "a.sql".into(), "select 1".into(), false);
        t.file_path = Some("/x/a.sql".into());
        t.disk.text = Some("select 1".into());
        // the time changed, the text did not (a checkout, say): nothing to say
        t.disk_checked(changed("select 1"));
        assert_eq!((t.disk.notice.clone(), t.disk.stamp), (None, Some(stamp)));
        // another text: offered, whether or not the editor has unsaved text
        t.sql = "select 2".into();
        t.disk_checked(changed("select 3"));
        assert_eq!(t.disk.notice, Some(DiskNotice::Changed("select 3".into(), false)));
        // Keep mine: the editor's text is now unsaved against the file's
        t.keep_mine();
        assert_eq!((t.disk.notice.clone(), t.unsaved()), (None, vec!["typed SQL".to_string()]));
        // the file was given what the editor has: that counts as saved
        t.disk_checked(changed("select 2"));
        assert!(t.disk.notice.is_none() && t.unsaved().is_empty());
        // gone: said once, and not again until it comes back
        t.disk_checked(Gone);
        assert_eq!(t.disk.notice.take(), Some(DiskNotice::Gone));
        t.disk_checked(Gone);
        assert!(t.disk.notice.is_none());
        t.disk_checked(changed("select 2"));
        assert!(!t.disk.gone && t.disk.notice.is_none());
        // not UTF-8 any more
        t.disk_checked(Changed(stamp, Err("not UTF-8".into())));
        assert_eq!(t.disk.notice, Some(DiskNotice::Unreadable("not UTF-8".into())));

        // a tab restored with the session: compared with the text it was saved with
        let mut r = Tab::new(1, "b.sql".into(), "select 1".into(), false);
        r.file_path = Some("/x/b.sql".into());
        r.sql = "select 1 -- typed".into();
        r.disk_checked(changed("select 1"));
        assert!(r.disk.notice.is_none());
        r.disk_checked(changed("select 9"));
        assert!(matches!(r.disk.notice, Some(DiskNotice::Changed(..))));
        // an object's tab saved to a file: its first look only takes the file's text in
        let mut o = Tab::new(2, "PACKAGE: P".into(), "package p".into(), true);
        o.file_path = Some("/x/p.pks".into());
        o.disk_checked(changed("package p -- old file"));
        assert!(o.disk.notice.is_none());
        o.disk_checked(changed("package p -- newer"));
        assert!(o.disk.notice.is_some());
    }

    const PROC_DIFF: &str = "--- a/db/calc_bonus.sql\n+++ b/db/calc_bonus.sql\n@@ -3,3 +3,3 @@\n begin\n-  return p_sal * 0.1;\n+  return p_sal * 0.15;\n end;\n";
    const PROC_DB: &str = "CREATE OR REPLACE EDITIONABLE FUNCTION \"HR\".\"CALC_BONUS\" (p_sal number)\nreturn number is\nbegin\n  return p_sal * 0.1;\nend;";

    #[test]
    fn the_objects_a_diff_changes() {
        let sources: BTreeSet<(String, String)> = [("FUNCTION", "CALC_BONUS"), ("PACKAGE", "PKG"), ("PACKAGE BODY", "PKG")]
            .map(|(k, n)| (k.to_string(), n.to_string())).into();
        let objects = |diff: &str| diff_objects(&DiffView::parse(diff).unwrap(), &sources).into_iter().map(|(k, n, _)| format!("{k} {n}")).collect::<Vec<_>>();
        // a .sql file: the one object with that name
        assert_eq!(objects(PROC_DIFF), ["FUNCTION CALC_BONUS"]);
        // its type from the extension; a name the schema does not have; a package's spec and body by their extensions
        let two = "--- a/x/HR.PKG.pkb\n+++ b/x/HR.PKG.pkb\n@@ -1 +1 @@\n-a\n+b\n--- a/other.prc\n+++ b/other.prc\n@@ -1 +1 @@\n-a\n+b\n";
        assert_eq!(objects(two), ["PACKAGE BODY PKG"]);
        // a .sql file named like a package: both its spec and body have that name, so it is not known which
        assert!(objects("--- pkg.sql\n+++ pkg.sql\n@@ -1 +1 @@\n-a\n+b\n").is_empty());
        // a new file has no source in the database to change
        assert!(objects("--- /dev/null\n+++ b/calc_bonus.sql\n@@ -0,0 +1 @@\n+a\n").is_empty());
    }

    #[test]
    fn a_diff_s_object_whole() {
        let hunks = || DiffView::parse(PROC_DIFF).unwrap().files().remove(0).hunks;
        let (v, note) = whole_view(vec![("FUNCTION", "CALC_BONUS".into(), hunks(), Ok(PROC_DB.into()))]);
        let v = v.unwrap();
        assert!(!v.same() && note.is_none());
        // the database has the change already: shown, and said so
        let (v, note) = whole_view(vec![("FUNCTION", "CALC_BONUS".into(), hunks(), Ok(PROC_DB.replace("0.1;", "0.15;")))]);
        assert!(v.unwrap().same());
        assert_eq!(note.as_deref(), Some("FUNCTION CALC_BONUS: the database has these changes already"));
        // the changes do not fit the database's source, or it could not be read: not shown, and why
        let (v, note) = whole_view(vec![
            ("FUNCTION", "CALC_BONUS".into(), hunks(), Ok(PROC_DB.replace("0.1;", "0.2;"))),
            ("FUNCTION", "OTHER".into(), hunks(), Err("ORA-31603: object not found".into())),
        ]);
        let note = note.unwrap();
        assert!(v.is_none() && note.starts_with("FUNCTION CALC_BONUS: ") && note.ends_with("\nFUNCTION OTHER: ORA-31603: object not found"), "{note}");
    }

    #[test]
    fn unsaved_tabs_summary() {
        let tab = |id, typed: bool| {
            let mut t = Tab::new(id, format!("SQL {id}"), String::new(), false);
            if typed { t.sql = "select 1".into(); }
            t
        };
        assert!(unsaved_summary(&[tab(1, false)]).is_empty());
        assert_eq!(unsaved_summary(&[tab(1, false), tab(2, true)]), ["SQL 2: typed SQL"]);
        let many: Vec<Tab> = (0..12).map(|i| tab(i, true)).collect();
        let lines = unsaved_summary(&many);
        assert_eq!((lines.len(), lines.last().unwrap().as_str()), (11, "and 2 more"));
    }

    #[test]
    fn cell_ranges() {
        let s = CellRange { anchor: (3, 2), cursor: (1, 4) }; // dragged up and to the right
        assert_eq!((s.rows(), s.cols(), s.count()), (1..=3, 2..=4, 9));
        assert!(s.contains(2, 3) && !s.contains(0, 3) && !s.contains(2, 5));
    }

    #[test]
    fn selection_copy_text() {
        let cols: Vec<String> = ["A", "B", "C"].iter().map(|s| s.to_string()).collect();
        let data = [[Some("1"), Some("x\ty"), None], [Some("2"), Some("z"), Some("w")]];
        let value = |r: usize, c: usize| data[r][c];
        let range = CellRange { anchor: (0, 1), cursor: (1, 2) };
        assert_eq!(selection_text(&cols, range, false, false, value), "\"x\ty\"\t\nz\tw");
        assert_eq!(selection_text(&cols, range, true, false, value), "B\tC\n\"x\ty\"\t\nz\tw");
        assert_eq!(selection_text(&cols, range, true, true, value), "B,C\nx\ty,\nz,w\n");
        // one cell: the plain value, even with characters that would be quoted in a block
        assert_eq!(selection_text(&cols, CellRange::cell(0, 1), false, false, value), "x\ty");
        assert_eq!(selection_text(&cols, CellRange::cell(0, 2), false, false, value), "");
        // one line: a column top to bottom, a block row by row; NULLs left out
        assert_eq!(line_text(CellRange { anchor: (1, 0), cursor: (0, 0) }, value), "1, 2");
        assert_eq!(line_text(range, value), "x\ty, z, w");
    }

    #[test]
    fn csv_quoting() {
        let cols = vec!["ID".to_string(), "NAME".to_string()];
        let out = csv(&cols, [vec![Some("1"), Some("a,b")], vec![Some("2"), None], vec![Some("3"), Some("say \"hi\"\nbye")]]);
        assert_eq!(out, "ID,NAME\n1,\"a,b\"\n2,\n3,\"say \"\"hi\"\"\nbye\"\n");
    }
}
