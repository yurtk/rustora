//! The interface language: English (the default), Ukrainian, German, French, Italian or Spanish, picked in Settings.
//!
//! Interface text is written in English in the code and wrapped in `tr("…")`, or in `trf!("… {} …", args)` when it has
//! values in it; the translations are in `i18n_table.rs`, one row per English text. A text without a row stays English.
//! Translations may put the values in another order with `{0}`, `{1}`, …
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

fn table() -> &'static HashMap<&'static str, &'static [&'static str; 6]> {
    static MAP: OnceLock<HashMap<&'static str, &'static [&'static str; 6]>> = OnceLock::new();
    MAP.get_or_init(|| crate::i18n_table::T.iter().map(|row| (row[0], row)).collect())
}

/// `s` in the current language; `s` itself in English or when it has no translation.
pub fn tr(s: &str) -> &str {
    let k = index();
    if k == 0 { return s; }
    match table().get(s) { Some(row) if !row[k].is_empty() => row[k], _ => s }
}

/// A message made elsewhere (in `common`, or by the database layer), or before the language was changed, in the
/// current language: an exact text of the table in any language, or one of its English texts with a single `{}` whose
/// fixed parts match. Anything else, such as Oracle's own messages, stays as it is.
pub fn tr_msg(s: &str) -> String {
    if table().contains_key(s) { return tr(s).to_string(); }
    // a status written before the language was changed
    if let Some(row) = crate::i18n_table::T.iter().find(|row| row[1..].contains(&s)) { return tr(row[0]).to_string(); }
    if current() == Lang::En { return s.to_string(); }
    for row in crate::i18n_table::T {
        let Some((pre, post)) = row[0].split_once("{}") else { continue };
        if post.contains('{') || pre.len() + post.len() < 6 { continue; }
        if let Some(mid) = s.strip_prefix(pre).and_then(|r| r.strip_suffix(post)) {
            return fill(tr(row[0]), &[&mid]);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The sources' `tr("…")` and `trf!("…")` texts, unescaped.
    fn texts() -> Vec<(String, &'static str)> {
        let sources = [
            ("app.rs", include_str!("app.rs")), ("settings.rs", include_str!("settings.rs")),
            ("job_view.rs", include_str!("job_view.rs")), ("table_editor.rs", include_str!("table_editor.rs")),
            ("table_view.rs", include_str!("table_view.rs")), ("debugger.rs", include_str!("debugger.rs")),
            ("about.rs", include_str!("about.rs")), ("blob_view.rs", include_str!("blob_view.rs")), ("source_search.rs", include_str!("source_search.rs")),
            ("files.rs", include_str!("files.rs")), ("outline_panel.rs", include_str!("outline_panel.rs")),
            ("main.rs", include_str!("main.rs")), ("complete.rs", include_str!("complete.rs")),
        ];
        let mut v = vec![];
        for (file, src) in sources {
            for start in ["tr(", "trf!("] {
                let mut rest = src;
                while let Some(i) = rest.find(start) {
                    // not part of a longer name (str(", attr(")
                    let before = rest[..i].chars().last();
                    rest = rest[i + start.len()..].trim_start();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') { continue; }
                    let Some(r) = rest.strip_prefix('"') else { continue };
                    rest = r;
                    let mut s = String::new();
                    let mut chars = rest.char_indices();
                    while let Some((k, c)) = chars.next() {
                        match c {
                            '"' => { rest = &rest[k + 1..]; break; }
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
        "Double-click to open: columns, data, SQL", "Double-click to open: details, run log, SQL", "Double-click to open",
        "a job not created yet", "unapplied job changes", "PL/SQL to create the job", "PL/SQL to apply the changes",
        "SQL to apply", "SQL to create the table", "Unique", "Check", "Foreign key", "function", "procedure",
        "The job needs a name", "The job needs a type and an action, or a program", "The table needs a name",
        "The table needs at least one column", "\"{}\" is not a date: write it as YYYY-MM-DD HH:MI:SS, optionally with a time zone",
        "not connected", "the query is no longer open; run it again", "{} is not a database object you can open",
        "Empty fields use the database defaults.",
        "PNG image", "JPEG image", "GIF image", "WebP image", "BMP image", "PDF document",
        "ZIP archive (also .docx, .xlsx, .odt…)", "gzip data", "Office document (.doc, .xls, .msg)", "Empty", "XML text",
        "JSON text", "Text (UTF-8)", "Binary data",
    ];

    #[test]
    fn dynamic_texts_are_translated() {
        let missing: Vec<&&str> = DYNAMIC.iter().filter(|s| !table().contains_key(**s)).collect();
        assert!(missing.is_empty(), "no translation: {missing:?}");
    }

    fn holes(s: &str) -> usize { fill(s, &[&'\u{1}' as &dyn std::fmt::Display; 9]).matches('\u{1}').count() }

    #[test]
    fn every_text_is_translated() {
        let missing: Vec<String> = texts().into_iter().filter(|(s, _)| !table().contains_key(s.as_str()))
            .map(|(s, f)| format!("{f}: {s:?}")).collect();
        assert!(missing.is_empty(), "no translation:\n{}", missing.join("\n"));
        for row in crate::i18n_table::T {
            for (k, t) in row.iter().enumerate().skip(1) {
                assert!(!t.is_empty(), "{:?}: empty {}", row[0], Lang::ALL[k].code());
                assert_eq!(holes(t), holes(row[0]), "{:?}: values in {} {t:?}", row[0], Lang::ALL[k].code());
            }
        }
        assert_eq!(table().len(), crate::i18n_table::T.len(), "a text is in the table twice");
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
