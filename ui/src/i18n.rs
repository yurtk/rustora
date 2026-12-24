//! The interface language: English (the default), Ukrainian, German, French, Italian or Spanish, picked in Settings.
//!
//! Interface text is written in English in the code and wrapped in `tr("…")`, or in `trf!("… {} …", args)` when it has
//! values in it. The translations are gettext PO files, one per language, in `ui/i18n/` (see the README there): the
//! English text is the `msgid`, its translation the `msgstr`. A text without a translation stays English. Translations
//! may put the values in another order with `{0}`, `{1}`, …
//!
//! After adding or changing texts in the code, `cargo test -p ui update_translation_files -- --ignored` brings the PO
//! files up to date (new texts untranslated, removed ones dropped); a test fails while any text is untranslated.
use std::collections::HashMap;
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang { #[default] En, Uk, De, Fr, It, Es }

impl Lang {
    pub const ALL: [Lang; 6] = [Lang::En, Lang::Uk, Lang::De, Lang::Fr, Lang::It, Lang::Es];

    /// The code it is saved as ("en", "uk", …).
    pub fn code(self) -> &'static str {
        match self { Lang::En => "en", Lang::Uk => "uk", Lang::De => "de", Lang::Fr => "fr", Lang::It => "it", Lang::Es => "es" }
    }

    pub fn from_code(c: &str) -> Lang { Lang::ALL.into_iter().find(|l| l.code() == c).unwrap_or_default() }

    /// The language's own name, as the Settings list shows it.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English", Lang::Uk => "Українська", Lang::De => "Deutsch", Lang::Fr => "Français",
            Lang::It => "Italiano", Lang::Es => "Español",
        }
    }
}

// the app's language; in tests, each test thread's own, so that tests in another language do not disturb the others
#[cfg(not(test))]
static LANG: AtomicU8 = AtomicU8::new(0);
#[cfg(not(test))]
fn index() -> usize { LANG.load(Ordering::Relaxed) as usize % Lang::ALL.len() }
#[cfg(not(test))]
fn store(k: usize) { LANG.store(k as u8, Ordering::Relaxed); }
#[cfg(test)]
thread_local! { static LANG: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
fn index() -> usize { LANG.with(|l| l.get()) }
#[cfg(test)]
fn store(k: usize) { LANG.with(|l| l.set(k)); }

pub fn set(l: Lang) { store(Lang::ALL.iter().position(|&x| x == l).unwrap_or(0)); }

pub fn current() -> Lang { Lang::ALL[index()] }

/// The translations of a language: `ui/i18n/<code>.po`, compiled into the program. English has none: the texts in the
/// code are English.
fn po_file(l: Lang) -> Option<&'static str> {
    match l {
        Lang::En => None,
        Lang::Uk => Some(include_str!("../i18n/uk.po")),
        Lang::De => Some(include_str!("../i18n/de.po")),
        Lang::Fr => Some(include_str!("../i18n/fr.po")),
        Lang::It => Some(include_str!("../i18n/it.po")),
        Lang::Es => Some(include_str!("../i18n/es.po")),
    }
}

/// A language's translations by English text (the ones translated and not marked fuzzy), read once.
fn catalog(l: Lang) -> &'static HashMap<String, String> {
    static ALL: OnceLock<Vec<HashMap<String, String>>> = OnceLock::new();
    let all = ALL.get_or_init(|| Lang::ALL.iter().map(|&l| po_file(l).map(|t| po::parse(t).into_iter()
        .filter(|e| !e.msgid.is_empty() && !e.msgstr.is_empty() && !e.fuzzy())
        .map(|e| (e.msgid, e.msgstr)).collect()).unwrap_or_default()).collect());
    &all[Lang::ALL.iter().position(|&x| x == l).unwrap_or(0)]
}

/// `s` in the current language; `s` itself in English or when it has no translation.
pub fn tr(s: &str) -> &str {
    let l = current();
    if l == Lang::En { return s; }
    catalog(l).get(s).map_or(s, String::as_str)
}

/// A message made elsewhere (in `common`, or by the database layer), or before the language was changed, in the
/// current language: a text of the translations, in English or any language, or one of the English texts with a
/// single `{}` whose fixed parts match. Anything else, such as Oracle's own messages, stays as it is.
pub fn tr_msg(s: &str) -> String {
    let langs = || Lang::ALL.into_iter().skip(1).map(catalog);
    if langs().any(|c| c.contains_key(s)) { return tr(s).to_string(); }
    // a status written before the language was changed
    if let Some(en) = langs().find_map(|c| c.iter().find(|(_, t)| *t == s).map(|(en, _)| en)) { return tr(en).to_string(); }
    if current() == Lang::En { return s.to_string(); }
    for en in catalog(current()).keys() {
        let Some((pre, post)) = en.split_once("{}") else { continue };
        if post.contains('{') || pre.len() + post.len() < 6 { continue; }
        if let Some(mid) = s.strip_prefix(pre).and_then(|r| r.strip_suffix(post)) {
            return fill(tr(en), &[&mid]);
        }
    }
    s.to_string()
}

/// `template` with `{}` replaced by the next value and `{0}`, `{1}`, … by that value.
pub fn fill(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(template.len() + 16);
    let (mut next, mut rest) = (0, template);
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if after[..j].chars().all(|c| c.is_ascii_digit()) => {
                let k = if j == 0 { next += 1; next - 1 } else { after[..j].parse().unwrap_or(usize::MAX) };
                if let Some(a) = args.get(k) { let _ = write!(out, "{a}"); }
                rest = &after[j + 1..];
            }
            _ => { out.push('{'); rest = after; }
        }
    }
    out.push_str(rest);
    out
}

/// A text with values in it, in the current language: `trf!("Opened {}", name)`. The values are put in with
/// `Display`; format them first (`format!("{x:.2}")`) when they need more.
#[macro_export]
macro_rules! trf {
    ($s:literal $(, $a:expr)* $(,)?) => { $crate::i18n::fill($crate::i18n::tr($s), &[$(&$a as &dyn std::fmt::Display),*]) };
}

pub use crate::trf;

/// Reading and writing gettext PO files: the parts RustOra uses (no plural forms or contexts).
mod po {
    /// One text: its English `msgid`, its translation, and the comments before it (`#:` source files, `#,` flags such
    /// as fuzzy, `#.` notes for translators, `# ` the translator's own).
    #[derive(Debug, Default, Clone, PartialEq)]
    pub struct Entry {
        pub comments: Vec<String>,
        pub msgid: String,
        pub msgstr: String,
    }

    impl Entry {
        /// Marked fuzzy: a guess to check, not used until the mark is removed.
        pub fn fuzzy(&self) -> bool {
            self.comments.iter().any(|c| c.strip_prefix("#,").is_some_and(|f| f.split(',').any(|f| f.trim() == "fuzzy")))
        }
    }

    /// The entries of a PO file, the header (empty `msgid`) first. Obsolete entries (`#~`) are left out.
    pub fn parse(text: &str) -> Vec<Entry> {
        #[derive(PartialEq)]
        enum Part { None, Id, Str }
        let mut out = vec![];
        let (mut e, mut part) = (Entry::default(), Part::None);
        let mut done = |e: &mut Entry, part: &mut Part| {
            if *part != Part::None { out.push(std::mem::take(e)); }
            *part = Part::None;
        };
        for line in text.lines().map(str::trim) {
            if line.is_empty() { done(&mut e, &mut part); continue; }
            if line.starts_with("#~") { continue; }
            if line.starts_with('#') {
                if part == Part::Str { done(&mut e, &mut part); }
                e.comments.push(line.to_string());
            } else if let Some(r) = line.strip_prefix("msgid ") {
                if part == Part::Str { done(&mut e, &mut part); }
                e.msgid = unquote(r);
                part = Part::Id;
            } else if let Some(r) = line.strip_prefix("msgstr ") {
                e.msgstr = unquote(r);
                part = Part::Str;
            } else if line.starts_with('"') {
                match part { Part::Id => e.msgid += &unquote(line), Part::Str => e.msgstr += &unquote(line), Part::None => {} }
            }
        }
        done(&mut e, &mut part);
        out
    }

    fn unquote(s: &str) -> String {
        let s = s.trim().strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s);
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != '\\' { out.push(c); continue; }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(c) => out.push(c),
                None => {}
            }
        }
        out
    }

    /// A string as PO writes it: one quoted line, or for text with line breaks an empty first line and one line per
    /// line of the text.
    #[cfg(test)]
    pub fn quote(key: &str, s: &str) -> String {
        let q = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\t', "\\t")
            .replace('\r', "\\r").replace('\n', "\\n"));
        if !s.trim_end_matches('\n').contains('\n') { return format!("{key} {}\n", q(s)); }
        let mut out = format!("{key} \"\"\n");
        for part in s.split_inclusive('\n') { out += &q(part); out.push('\n'); }
        out
    }

    /// A PO file: the header entry, then the entries, each after a blank line.
    #[cfg(test)]
    pub fn write(entries: &[Entry]) -> String {
        let mut out = String::new();
        for (k, e) in entries.iter().enumerate() {
            if k > 0 { out.push('\n'); }
            for c in &e.comments { out += c; out.push('\n'); }
            out += &quote("msgid", &e.msgid);
            out += &quote("msgstr", &e.msgstr);
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn round_trip() {
            let text = "# a comment\nmsgid \"\"\nmsgstr \"\"\n\"Language: uk\\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\n\
                #: app.rs, settings.rs\nmsgid \"Close \\\"{}\\\"?\"\nmsgstr \"Закрити «{}»?\"\n\n\
                #, fuzzy\nmsgid \"Two\\nlines\"\nmsgstr \"\"\n\"Два\\n\"\n\"рядки\"\n\n#~ msgid \"old\"\n#~ msgstr \"старе\"\n";
            let e = parse(text);
            assert_eq!(e.len(), 3);
            assert_eq!(e[0].msgstr, "Language: uk\nContent-Type: text/plain; charset=UTF-8\n");
            assert_eq!((e[1].msgid.as_str(), e[1].msgstr.as_str()), ("Close \"{}\"?", "Закрити «{}»?"));
            assert_eq!(e[1].comments, ["#: app.rs, settings.rs"]);
            assert_eq!((e[2].msgstr.as_str(), e[2].fuzzy(), e[1].fuzzy()), ("Два\nрядки", true, false));
            assert_eq!(parse(&write(&e)), e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCES: &[(&str, &str)] = &[
        ("app.rs", include_str!("app.rs")), ("settings.rs", include_str!("settings.rs")),
        ("job_view.rs", include_str!("job_view.rs")), ("table_editor.rs", include_str!("table_editor.rs")),
        ("table_view.rs", include_str!("table_view.rs")), ("debugger.rs", include_str!("debugger.rs")),
        ("about.rs", include_str!("about.rs")), ("blob_view.rs", include_str!("blob_view.rs")), ("source_search.rs", include_str!("source_search.rs")),
        ("files.rs", include_str!("files.rs")), ("outline_panel.rs", include_str!("outline_panel.rs")),
        ("run_log.rs", include_str!("run_log.rs")),
        ("main.rs", include_str!("main.rs")), ("complete.rs", include_str!("complete.rs")), ("calendar.rs", include_str!("calendar.rs")),
        ("drop_table.rs", include_str!("drop_table.rs")),
        ("bind_dialog.rs", include_str!("bind_dialog.rs")),
        ("seq_dialog.rs", include_str!("seq_dialog.rs")),
        ("mview_dialog.rs", include_str!("mview_dialog.rs")), ("comments_dialog.rs", include_str!("comments_dialog.rs")),
        ("diff_view.rs", include_str!("diff_view.rs")), ("diff_apply.rs", include_str!("diff_apply.rs")),
    ];

    /// A string literal's text, unescaped, and what follows it; `rest` begins after its opening quote.
    fn literal(rest: &str) -> (String, &str) {
        let mut s = String::new();
        let mut chars = rest.char_indices();
        while let Some((k, c)) = chars.next() {
            match c {
                '"' => return (s, &rest[k + 1..]),
                '\\' => match chars.next() {
                    Some((_, 'n')) => s.push('\n'),
                    Some((_, 't')) => s.push('\t'),
                    Some((_, '\n')) => { while chars.clone().next().is_some_and(|(_, c)| c.is_whitespace()) { chars.next(); } }
                    Some((_, 'u')) => {
                        let hex: String = chars.by_ref().map(|(_, c)| c).take_while(|&c| c != '}').filter(|c| c.is_ascii_hexdigit()).collect();
                        s.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                    }
                    Some((_, c)) => s.push(c),
                    None => {}
                },
                c => s.push(c),
            }
        }
        (s, "")
    }

    /// The sources' `tr("…")` and `trf!("…")` texts, unescaped.
    fn texts() -> Vec<(String, &'static str)> {
        let mut v = vec![];
        for &(file, src) in SOURCES {
            // (in the order they come in the file)
            let mut rest = src;
            while let Some((i, start)) = ["tr(", "trf!("].iter().filter_map(|p| rest.find(p).map(|i| (i, *p))).min() {
                {
                    // not part of a longer name (str(", attr(")
                    let before = rest[..i].chars().last();
                    rest = rest[i + start.len()..].trim_start();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') { continue; }
                    let Some(r) = rest.strip_prefix('"') else { continue };
                    let (s, r) = literal(r);
                    rest = r;
                    v.push((s, file));
                }
            }
        }
        v
    }

    /// Texts passed to `tr` from variables (labels from `common`, lists of options, messages made elsewhere).
    const DYNAMIC: &[&str] = &[
        "From the system", "ISO 8601 (2026-11-20)", "Day.Month.Year (20.11.2026)", "Day/Month/Year (20/11/2026)",
        "Month/Day/Year (11/20/2026)", "Custom", "None (1234567)", "Space (1 234 567)", "Non-breaking space (1 234 567)",
        "Comma (1,234,567)", "Period (1.234.567)", "Apostrophe (1'234'567)", "Other",
        "Run now", "Enable", "Disable", "Stop", "Drop", "Create", "Apply",
        "Switch the trigger off: ALTER TRIGGER … DISABLE", "Switch the trigger on: ALTER TRIGGER … ENABLE", "Trigger", "Event",
        "Status", "Valid", "Disabled", "Primary key",
        "Its data is lost: this cannot be undone.", "It goes to the recycle bin, from where FLASHBACK TABLE can restore it.",
        "DROP VIEW commits the open transaction.", "DROP TABLE commits the open transaction.", "Drop the view (DROP VIEW)",
        "Drop the table (DROP TABLE)", "Compile the object's source",
        "Run the statement at the cursor (also Ctrl+Enter)",
        // the types of a bind variable
        "Text", "Number", "Date", "Expression",
        // the Edit sequence dialog: choices, and the checks of common::table::seq_alter_sql
        "Cache", "No cache", "Cycle", "No cycle", "Order", "No order", "Increment must be a whole number",
        "Min value must be a whole number", "Max value must be a whole number", "Cache size must be a whole number",
        "Start with must be a whole number", "Increment must be a whole number other than 0", "Cache size must be 2 or more",
        "The name must not be empty",
        // the Edit materialized view dialog's choices, and its button's tips
        "Complete", "Fast", "Force", "Never", "(unknown)", "On demand", "On commit", "Change the sequence's settings",
        "Change how the materialized view is refreshed, and its comment", "Also drop the foreign keys that refer to this view's primary or unique key",
        "Also drop the foreign keys of other tables that refer to this one",
        // an object's Details, named in db::object_details
        "Name", "Created", "Last DDL", "Comment", "Text length", "Read only", "Check option", "Triggers", "Rows", "Blocks",
        "Empty blocks", "Average row length", "Sample size", "Last analyzed", "Statistics stale", "Size", "Tablespace",
        "Logging", "Partitioned", "Partitioning", "Partitions", "Temporary", "Index-organized", "Compression",
        "Parallel degree", "Row movement", "Cache", "Nested", "Indexes",
        "Minimum value", "Maximum value", "Increment by", "Cycle", "Order", "Cache size", "Last number",
        "Refresh mode", "Refresh method", "Build mode", "Fast refreshable", "Last refresh type", "Last refresh", "Staleness",
        "Compile state", "Updatable", "Query rewrite", "Query length",
        "Target", "Database link", "Target type", "Target status", "User", "Host",
        "Contents", "Block size", "Logging", "Extent management", "Allocation type", "Segment space management", "Bigfile",
        "Data files", "Size", "Max size", "Used", "Free", "Your usage", "Your quota", "Your default", "User ID", "Account status",
        "Locked", "Expires", "Default tablespace", "Temporary tablespace", "Profile", "Objects you can see", "Original name",
        "Type", "Operation", "Tablespace", "Dropped", "Drop SCN", "Partition", "Can be restored", "Can be purged",
        "Space (blocks)", "Name in recycle bin", "Object browser", "Database objects", "Back to the objects of your schema",
        "Purge from the recycle bin", "Restore from the recycle bin", "Purge", "Restore", "Purging…", "Restoring…",
        "Committed and logged out", "Rolled back and logged out",
        "The database's objects: public synonyms and database links, recycle bin, tablespaces, users",
        "Kind", "Accessibility", "Abstract", "Final", "Inner", "Debug", "Source", "Superclass", "Outer class",
        "Start the job now, in the background, whatever its schedule", "Stop scheduling the job", "Schedule the job",
        "Stop the running job", "Commit or roll back first: scheduler calls commit the open transaction",
        "Every 15 minutes", "Every hour", "Every day at 02:00", "Working days at 08:00", "Every Sunday at 23:00",
        "First day of the month", "State", "Runs", "Failures", "Last start", "Last run took", "Next run", "Arguments",
        "Column", "Type", "Null?", "Default", "Comment", "Yes", "No", "Value", "Sort ascending", "Sort descending",
        "Step into", "Step over", "Step out", "Run", "To the next breakpoint or the end (F9)", "Abort the program",
        "Name", "Not null", "Columns", "Condition", "References", "Ref. columns", "On delete", "Unique",
        "Columns / expressions", "(default)", "No compress", "Compress (basic)", "Compress advanced (OLTP)", "None",
        "Degree", "On", "Off", "No action", "bytes", "MIT license", "Apache License 2.0",
        "Run the PL/SQL shown below (F5)", "Empty fields are left as they are. Changing the tablespace, initial extent or \
        min extents moves the table (ALTER TABLE ... MOVE ... UPDATE INDEXES).",
        "Auto-commit", "Manual commit", "Committed", "Rolled back", "Compile (F5)", "Run (F5)", "Format selection", "Format",
        "Double-click to open: columns, data, SQL", "Double-click to open: details, run log, SQL", "Double-click to open: details, SQL", "Double-click to open",
        "a job not created yet", "unapplied job changes", "PL/SQL to create the job", "PL/SQL to apply the changes",
        "SQL to apply", "SQL to create the table", "Unique", "Check", "Foreign key", "function", "procedure", "cursor",
        "The job needs a name", "The job needs a type and an action, or a program", "The table needs a name",
        "The table needs at least one column", "\"{}\" is not a date: write it as YYYY-MM-DD HH:MI:SS, optionally with a time zone",
        "not connected", "the query is no longer open; run it again", "{} is not a database object you can open",
        "Empty fields use the database defaults.",
        "PNG image", "JPEG image", "GIF image", "WebP image", "BMP image", "PDF document",
        "ZIP archive (also .docx, .xlsx, .odt…)", "gzip data", "Office document (.doc, .xls, .msg)", "Empty", "XML text",
        "JSON text", "Text (UTF-8)", "Binary data",
        "Text (UTF-16)", "Text (8-bit)", "Central European", "Cyrillic", "Western European, also ISO-8859-1", "Greek",
        "Turkish", "Baltic", "Western European", "South-Eastern European", "Ukrainian", "Cyrillic (DOS)",
        "Western European (Mac)", "Written to the table, not committed", "Written to the table", "Not a column of the table", "Save the new row first",
        "Debugging stopped", "Debugging stopped while {}", "The program ended without stopping in the debugger (see Output).",
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
        "December", "Mo", "Tu", "We", "Th", "Fr", "Sa", "Su", "Previous year", "Previous month", "Next month", "Next year",
    ];

    fn holes(s: &str) -> usize { fill(s, &[&'\u{1}' as &dyn std::fmt::Display; 9]).matches('\u{1}').count() }

    /// Every text to translate, in the order the sources have them, with the files it is in (none for `DYNAMIC`).
    fn catalog_texts() -> Vec<(String, Vec<&'static str>)> {
        let mut out: Vec<(String, Vec<&'static str>)> = vec![];
        for (s, f) in texts().into_iter().chain(DYNAMIC.iter().map(|s| (s.to_string(), ""))) {
            match out.iter_mut().find(|e| e.0 == s) {
                Some(e) => if !f.is_empty() && !e.1.contains(&f) { e.1.push(f); },
                None => out.push((s, if f.is_empty() { vec![] } else { vec![f] })),
            }
        }
        out
    }

    /// Notes for translators on short texts whose meaning the words alone do not show (`#.` in the PO files).
    const NOTES: &[(&str, &str)] = &[
        ("Drop", "button: deletes a scheduler job (DBMS_SCHEDULER.DROP_JOB)"),
        ("Mo", "calendar: Monday, as short as the column of a day allows (two letters)"),
        ("Tu", "calendar: Tuesday, two letters"), ("We", "calendar: Wednesday, two letters"),
        ("Th", "calendar: Thursday, two letters"), ("Fr", "calendar: Friday, two letters"),
        ("Sa", "calendar: Saturday, two letters"), ("Su", "calendar: Sunday, two letters"),
        ("May", "calendar: the month"),
        ("Drop…", "button: deletes a scheduler job, after asking"),
        ("Run", "debugger button: run to the next breakpoint"),
        ("Run now", "button: start a scheduler job at once"),
        ("Runs", "a scheduler job's number of runs so far"),
        ("State", "a scheduler job's state (SCHEDULED, RUNNING, DISABLED…)"),
        ("Stop", "button: interrupt the running statement, job or debugged program"),
        ("Record", "toggle: show the result one row at a time"),
        ("Revert", "button: discard unsaved changes"),
        ("Apply", "button: run the changes in the database"),
        ("Check", "kind of table constraint (CHECK)"),
        ("Unique", "kind of table constraint or index (UNIQUE)"),
        ("Default", "button or column: the default value"),
        ("Degree", "parallel degree of a table"),
        ("On", "table logging on"),
        ("Off", "table logging off"),
        ("Format", "menu item: reformat the SQL text"),
        ("Hex", "view of binary data as hexadecimal bytes"),
        ("Outline", "panel listing a package's procedures and functions"),
        ("Back", "go back to where the cursor was before a jump"),
        ("{} s", "a duration in seconds: \"0.42 s\""),
        ("{} min {} s", "a duration in minutes and seconds: \"2 min 05 s\""),
        ("{} · row {}", "window title: the column, then the row number"),
        ("{} of {}", "position: \"3 of 12\" (search results)"),
        (" and ", "joins two things that would be lost on closing a tab"),
    ];

    fn english_name(l: Lang) -> &'static str {
        match l { Lang::En => "English", Lang::Uk => "Ukrainian", Lang::De => "German", Lang::Fr => "French", Lang::It => "Italian", Lang::Es => "Spanish" }
    }

    /// The entries of a language's PO file (or, for None, of the template) for the texts in the code now: the
    /// translations and translators' comments `old` has, new texts untranslated, texts no longer in the code left out.
    fn entries(l: Option<Lang>, old: &[po::Entry]) -> Vec<po::Entry> {
        let header = old.iter().find(|e| e.msgid.is_empty()).cloned().unwrap_or_else(|| po::Entry {
            comments: vec![match l {
                Some(l) => format!("# {} translation of RustOra. How to translate: README.md beside this file.", english_name(l)),
                None => "# The texts of RustOra, untranslated: the start of a new language. See README.md beside this file.".into(),
            }],
            msgid: String::new(),
            msgstr: format!("Project-Id-Version: RustOra\nLanguage: {}\nMIME-Version: 1.0\nContent-Type: text/plain; charset=UTF-8\n\
                Content-Transfer-Encoding: 8bit\n", l.map_or("", Lang::code)),
        });
        let mut out = vec![header];
        for (s, files) in catalog_texts() {
            let prev = old.iter().find(|e| e.msgid == s);
            let kept = |p: &dyn Fn(&str) -> bool| prev.map_or(vec![], |e| e.comments.iter().filter(|c| p(c)).cloned().collect::<Vec<_>>());
            // in gettext's order: the translator's comments, notes, source files, flags
            let mut comments = kept(&|c| c == "#" || c.starts_with("# "));
            if let Some((_, n)) = NOTES.iter().find(|n| n.0 == s) { comments.push(format!("#. {n}")); }
            comments.push(if files.is_empty() { "#. shown from a list of options or a message made elsewhere".into() }
                else { format!("#: {}", files.iter().map(|f| format!("ui/src/{f}")).collect::<Vec<_>>().join(" ")) });
            comments.extend(kept(&|c| c.starts_with("#,")));
            out.push(po::Entry { comments, msgid: s, msgstr: prev.map(|e| e.msgstr.clone()).unwrap_or_default() });
        }
        out
    }

    fn i18n_dir() -> std::path::PathBuf { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n") }

    /// Brings the PO files and the template up to date with the texts in the code.
    #[test]
    #[ignore = "writes ui/i18n/*.po: run it after adding or changing texts in the code"]
    fn update_translation_files() {
        for l in Lang::ALL.into_iter().skip(1) {
            let path = i18n_dir().join(format!("{}.po", l.code()));
            let old = po::parse(&std::fs::read_to_string(&path).unwrap_or_default());
            let new = entries(Some(l), &old);
            let gone: Vec<&str> = old.iter().filter(|e| !e.msgid.is_empty() && !new.iter().any(|n| n.msgid == e.msgid))
                .map(|e| e.msgid.as_str()).collect();
            let todo = new.iter().filter(|e| !e.msgid.is_empty() && (e.msgstr.is_empty() || e.fuzzy())).count();
            std::fs::write(&path, po::write(&new)).unwrap();
            println!("{}: {todo} to translate; removed {gone:?}", path.display());
        }
        std::fs::write(i18n_dir().join("rustora.pot"), po::write(&entries(None, &[]))).unwrap();
    }

    /// The texts of `tr(if … { "…" } else { "…" })` are not found by `texts`: each has to be in `DYNAMIC` (or elsewhere).
    #[test]
    fn chosen_texts_are_listed() {
        let known = entries(None, &[]);
        let (mut seen, mut missing) = (0, vec![]);
        for &(file, src) in SOURCES {
            for part in src.split("tr(if ").skip(1) {
                let (mut rest, mut depth) = (part, 1);
                while let Some(i) = rest.find(['"', '(', ')']) {
                    let (before, c) = (rest[..i].trim_end(), rest.as_bytes()[i]);
                    rest = &rest[i + 1..];
                    match c {
                        b'(' => depth += 1,
                        b')' => { depth -= 1; if depth == 0 { break; } }
                        _ => {
                            let (s, r) = literal(rest);
                            rest = r;
                            // (a text, not one the condition compares with)
                            if before.ends_with('{') {
                                seen += 1;
                                if !known.iter().any(|e| e.msgid == s) { missing.push(format!("{file}: {s:?}")); }
                            }
                        }
                    }
                }
            }
        }
        assert!(seen > 40 && missing.is_empty(), "{seen} texts; add to DYNAMIC: {missing:#?}");
    }

    /// Every text in the code is translated in every language, with the same values, and the files have nothing else.
    #[test]
    fn every_text_is_translated() {
        let texts = catalog_texts();
        let mut problems = vec![];
        for l in Lang::ALL.into_iter().skip(1) {
            let file = po::parse(po_file(l).unwrap());
            let code = l.code();
            for (s, _) in &texts {
                match file.iter().find(|e| &e.msgid == s) {
                    None => problems.push(format!("{code}.po: missing {s:?}")),
                    Some(e) if e.msgstr.is_empty() || e.fuzzy() => problems.push(format!("{code}.po: not translated {s:?}")),
                    Some(e) if holes(&e.msgstr) != holes(s) => problems.push(format!("{code}.po: other values in {:?}", e.msgstr)),
                    _ => {}
                }
            }
            for (n, _) in NOTES { if !texts.iter().any(|t| t.0 == *n) { problems.push(format!("a note for a text not in the code: {n:?}")); } }
            for e in file.iter().filter(|e| !e.msgid.is_empty()) {
                if !texts.iter().any(|t| t.0 == e.msgid) { problems.push(format!("{code}.po: no longer in the code {:?}", e.msgid)); }
                if file.iter().filter(|x| x.msgid == e.msgid).count() > 1 { problems.push(format!("{code}.po: twice {:?}", e.msgid)); }
            }
        }
        let template = po::parse(&std::fs::read_to_string(i18n_dir().join("rustora.pot")).unwrap_or_default());
        if template.len() != texts.len() + 1 || texts.iter().any(|t| !template.iter().any(|e| e.msgid == t.0)) {
            problems.push("rustora.pot is not up to date".into());
        }
        assert!(problems.is_empty(), "{}\n(`cargo test -p ui update_translation_files -- --ignored` updates the files)", problems.join("\n"));
    }

    #[test]
    fn fills_and_finds() {
        assert_eq!(fill("{} of {}", &[&1, &"5"]), "1 of 5");
        assert_eq!(fill("{1} / {0} {", &[&"a", &"b"]), "b / a {");
        set(Lang::Uk);
        assert_eq!(tr("Connect"), "Підключитися");
        assert_eq!(tr("no such text"), "no such text");
        assert_eq!(tr_msg("The job needs a name"), tr("The job needs a name"));
        assert_eq!(tr_msg("There is no job X (dropped?)"), fill(tr("There is no job {} (dropped?)"), &[&"X"]));
        set(Lang::En);
        assert_eq!(tr("Connect"), "Connect");
        assert_eq!(tr_msg("Підключитися"), "Connect");
    }
}
