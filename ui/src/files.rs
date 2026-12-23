//! Opening and saving SQL files (and opening diffs, see `diff_view`). On the desktop: native file dialogs and direct writes, on a worker thread because
//! the dialogs block. In the browser: its file picker, and saving is a download (a page cannot write to the disk).
//!
//! The editor always holds `\n` line ends; a file's own line ends are remembered and restored when saving.

pub struct OpenedFile {
    /// Full path; None in the browser, which does not reveal it.
    pub path: Option<String>,
    pub name: String,
    pub text: String,
    pub crlf: bool,
}

pub struct SavedFile { pub path: Option<String>, pub name: String }

/// A file's modification time and size: when they change, another program may have written it.
pub type Stamp = (std::time::SystemTime, u64);

/// What a look at an open file found (see `check`; the browser cannot look).
#[derive(Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum DiskCheck {
    /// The same time and size as before, or it could not be looked at now.
    Same,
    /// It is not there (deleted, moved or renamed).
    Gone,
    /// Written since: its new time and size, and its text and line ends (or why it cannot be read as text).
    Changed(Stamp, Result<(String, bool), String>),
}

/// File types offered by the file dialogs.
const EXTENSIONS: &[&str] = &["sql", "pks", "pkb", "prc", "fnc", "trg", "vw", "tab", "txt", "diff", "patch"];

/// The folder the last file was opened from: "Open…" starts there. Empty before the first one, and in the browser,
/// whose picker keeps its own.
static OPEN_DIR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn open_dir() -> String { OPEN_DIR.lock().unwrap().clone() }

pub fn set_open_dir(dir: String) { *OPEN_DIR.lock().unwrap() = dir; }

/// The folder the last file was saved to through the dialog (Save as…, or Save of a tab without a file): the dialog
/// starts there, and in the folder of "Open…" before the first one. Empty then, and in the browser, which downloads.
static SAVE_DIR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn save_dir() -> String { SAVE_DIR.lock().unwrap().clone() }

pub fn set_save_dir(dir: String) { *SAVE_DIR.lock().unwrap() = dir; }

/// Text of a file's bytes, without a UTF-8 byte order mark, with `\n` line ends, and whether it used `\r\n`.
/// Other encodings are refused: opening them lossily would corrupt the file when it is saved again.
pub fn decode(bytes: &[u8]) -> Result<(String, bool), String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|e| crate::i18n::trf!(
        "The file is not UTF-8 text (invalid byte at position {}). Convert it to UTF-8 first, so that it is not corrupted when saved.",
        e.valid_up_to()))?;
    let crlf = text.contains("\r\n");
    Ok((if crlf { text.replace("\r\n", "\n") } else { text.to_string() }, crlf))
}

/// A file's bytes for the editor's text.
pub fn encode(text: &str, crlf: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n");
    if crlf { text.replace('\n', "\r\n").into_bytes() } else { text.into_bytes() }
}

/// A file name suggested for a tab: its title without characters file systems reject, with `.sql` added.
pub fn suggested_name(title: &str) -> String {
    let base: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    format!("{}.sql", base.trim())
}

fn check_size(name: &str, size: u64, max: usize) -> Result<(), String> {
    if size <= max as u64 { return Ok(()); }
    let text = crate::blob_view::size_text;
    Err(crate::i18n::trf!("{} is too large ({}): files up to {} are opened here", name, text(size), text(max as u64)))
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;
    use std::path::{Path, PathBuf};

    fn dialog() -> rfd::FileDialog {
        rfd::FileDialog::new().add_filter("SQL files", EXTENSIONS).add_filter("All files", &["*"])
    }

    fn any_dialog() -> rfd::FileDialog { rfd::FileDialog::new().add_filter("All files", &["*"]) }

    fn file_name(path: &Path) -> String {
        path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
    }

    pub(super) fn read_file(path: &Path) -> Result<OpenedFile, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (text, crlf) = decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(OpenedFile { path: Some(path.display().to_string()), name: file_name(path), text, crlf })
    }

    pub(super) fn write_file(path: &Path, text: &str, crlf: bool) -> Result<SavedFile, String> {
        std::fs::write(path, encode(text, crlf)).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(SavedFile { path: Some(path.display().to_string()), name: file_name(path) })
    }

    /// Looks at open files on a worker thread (a disk may be slow): (tab, path, the stamp it had); `done` gets what
    /// was found for each.
    pub fn check(files: Vec<(u64, String, Option<Stamp>)>, done: impl FnOnce(Vec<(u64, DiskCheck)>) + Send + 'static) {
        std::thread::spawn(move || done(files.into_iter().map(|(id, path, known)| (id, check_file(Path::new(&path), known))).collect()));
    }

    pub(super) fn check_file(path: &Path, known: Option<Stamp>) -> DiskCheck {
        let m = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return DiskCheck::Gone,
            Err(_) => return DiskCheck::Same, // (no access just now, say): nothing is known to have changed
        };
        let stamp = (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len());
        if known == Some(stamp) { return DiskCheck::Same; }
        match std::fs::read(path) {
            Ok(bytes) => DiskCheck::Changed(stamp, decode(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DiskCheck::Gone,
            Err(_) => DiskCheck::Same, // (being written, say): looked at again next time
        }
    }

    /// Asks for a file and reads it; None if the dialog was cancelled.
    pub fn open(done: impl FnOnce(Result<Option<OpenedFile>, String>) + Send + 'static) {
        std::thread::spawn(move || done(pick(dialog()).map(|p| read_file(&p)).transpose()));
    }

    /// Asks for a file (`any`: not only SQL and diff files) and reads it as it is, if it is not larger than `max`: its
    /// name and bytes; None if the dialog was cancelled.
    pub fn open_bytes(any: bool, max: usize, done: impl FnOnce(Result<Option<(String, Vec<u8>)>, String>) + Send + 'static) {
        std::thread::spawn(move || done(pick(if any { any_dialog() } else { dialog() }).map(|p| {
            let err = |e| format!("{}: {e}", p.display());
            check_size(&file_name(&p), std::fs::metadata(&p).map_err(err)?.len(), max)?;
            Ok((file_name(&p), std::fs::read(&p).map_err(err)?))
        }).transpose()));
    }

    /// The first of the folders that is there now (one may be gone, or on a disk that is not there now): a dialog
    /// starts in it.
    pub(super) fn start_dir(dirs: &[String]) -> Option<PathBuf> {
        dirs.iter().filter(|d| !d.is_empty()).map(PathBuf::from).find(|d| d.is_dir())
    }

    fn starting_in(d: rfd::FileDialog, dirs: &[String]) -> rfd::FileDialog {
        match start_dir(dirs) { Some(dir) => d.set_directory(dir), None => d }
    }

    fn pick(d: rfd::FileDialog) -> Option<PathBuf> {
        let picked = starting_in(d, &[open_dir()]).pick_file();
        // (also when the file cannot be read: another one is probably chosen there)
        if let Some(p) = picked.as_deref().and_then(Path::parent) { set_open_dir(p.display().to_string()); }
        picked
    }

    /// Writes to `path`, or asks where (suggesting `name`) when it is None; None if the dialog was cancelled.
    pub fn save(path: Option<String>, name: String, text: String, crlf: bool, done: impl FnOnce(Result<Option<SavedFile>, String>) + Send + 'static) {
        std::thread::spawn(move || {
            let Some(path) = path else {
                let target = starting_in(dialog(), &[save_dir(), open_dir()]).set_file_name(&name).save_file();
                return done(target.map(|p| save_asked(&p, &text, crlf)).transpose());
            };
            done(write_file(Path::new(&path), &text, crlf).map(Some));
        });
    }

    /// Writes a file chosen in the dialog; once written, the dialog starts in its folder next time.
    pub(super) fn save_asked(path: &Path, text: &str, crlf: bool) -> Result<SavedFile, String> {
        let saved = write_file(path, text, crlf)?;
        if let Some(dir) = path.parent() { set_save_dir(dir.display().to_string()); }
        Ok(saved)
    }

    /// Asks where to write `bytes` as they are (suggesting `name`); None if the dialog was cancelled.
    pub fn save_bytes(name: String, bytes: Vec<u8>, done: impl FnOnce(Result<Option<SavedFile>, String>) + Send + 'static) {
        std::thread::spawn(move || {
            let target = any_dialog().set_file_name(&name).save_file();
            done(target.map(|p| {
                std::fs::write(&p, &bytes).map_err(|e| format!("{}: {e}", p.display()))?;
                Ok(SavedFile { path: Some(p.display().to_string()), name: file_name(&p) })
            }).transpose());
        });
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use web_sys::{js_sys, wasm_bindgen::{JsCast, JsValue}};

    /// Asks for a file and reads it. The browser may not report a cancelled picker: then `done` is simply never called.
    pub fn open(done: impl FnOnce(Result<Option<OpenedFile>, String>) + Send + 'static) {
        wasm_bindgen_futures::spawn_local(async move {
            let picked = rfd::AsyncFileDialog::new().add_filter("SQL files", EXTENSIONS).pick_file().await;
            let Some(file) = picked else { return done(Ok(None)) };
            let name = file.file_name();
            let bytes = file.read().await;
            done(decode(&bytes).map(|(text, crlf)| Some(OpenedFile { path: None, name, text, crlf })));
        });
    }

    /// Asks for a file (`any`: not only SQL and diff files) and reads it as it is, if it is not larger than `max`: its
    /// name and bytes (see `open`).
    pub fn open_bytes(any: bool, max: usize, done: impl FnOnce(Result<Option<(String, Vec<u8>)>, String>) + Send + 'static) {
        wasm_bindgen_futures::spawn_local(async move {
            let d = rfd::AsyncFileDialog::new();
            let picked = if any { d } else { d.add_filter("SQL files", EXTENSIONS) }.pick_file().await;
            let Some(file) = picked else { return done(Ok(None)) };
            let name = file.file_name();
            if let Err(e) = check_size(&name, file.inner().size() as u64, max) { return done(Err(e)); }
            done(Ok(Some((name, file.read().await))));
        });
    }

    /// Hands the text to the browser as a download named `name`.
    pub fn save(_path: Option<String>, name: String, text: String, crlf: bool, done: impl FnOnce(Result<Option<SavedFile>, String>) + Send + 'static) {
        done(download(&name, &encode(&text, crlf)).map(|()| Some(SavedFile { path: None, name })));
    }

    /// Hands `bytes` to the browser as a download named `name`.
    pub fn save_bytes(name: String, bytes: Vec<u8>, done: impl FnOnce(Result<Option<SavedFile>, String>) + Send + 'static) {
        done(download(&name, &bytes).map(|()| Some(SavedFile { path: None, name })));
    }

    fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
        let err = |e: JsValue| crate::i18n::trf!("The browser refused the download: {}", format!("{e:?}"));
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).map_err(err)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(err)?;
        let doc = web_sys::window().and_then(|w| w.document()).ok_or("no browser document")?;
        let a: web_sys::HtmlAnchorElement = doc.create_element("a").map_err(err)?.unchecked_into();
        a.set_href(&url);
        a.set_download(name);
        a.click();
        web_sys::Url::revoke_object_url(&url).map_err(err)
    }
}

pub use imp::{open, open_bytes, save, save_bytes};
#[cfg(not(target_arch = "wasm32"))]
pub use imp::check;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ends_and_bom() {
        assert_eq!(decode(b"a\nb\n").unwrap(), ("a\nb\n".to_string(), false));
        assert_eq!(decode(b"a\r\nb\r\n").unwrap(), ("a\nb\n".to_string(), true));
        assert_eq!(decode(b"\xEF\xBB\xBFselect 1").unwrap(), ("select 1".to_string(), false));
        assert_eq!(decode("вибрати".as_bytes()).unwrap().0, "вибрати");
        // round trips keep the file's line ends
        assert_eq!(encode("a\nb\n", true), b"a\r\nb\r\n");
        assert_eq!(encode("a\nb\n", false), b"a\nb\n");
        assert_eq!(encode("a\r\nb", true), b"a\r\nb"); // never \r\r\n
    }

    #[test]
    fn other_encodings_are_refused() {
        // "вибір" in windows-1251
        let e = decode(b"select '\xE2\xE8\xE1\xB3\xF0'").unwrap_err();
        assert!(e.contains("not UTF-8") && e.contains("position 8"), "{e}");
    }

    #[test]
    fn suggested_names() {
        assert_eq!(suggested_name("SQL 2"), "SQL 2.sql");
        assert_eq!(suggested_name("PACKAGE: HR.PKG/A"), "PACKAGE_ HR.PKG_A.sql");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn file_round_trip() {
        let path = std::env::temp_dir().join(format!("rustora-files-test-{}.sql", std::process::id()));
        let saved = imp::write_file(&path, "select 1\nfrom dual\n", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"select 1\r\nfrom dual\r\n");
        assert!(saved.name.starts_with("rustora-files-test-"));
        let opened = imp::read_file(&path).unwrap();
        assert_eq!((opened.text.as_str(), opened.crlf), ("select 1\nfrom dual\n", true));
        assert_eq!(opened.path, saved.path);
        std::fs::remove_file(&path).unwrap();
        assert!(imp::read_file(&path).is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn save_as_starts_in_the_folder_saved_to_last() {
        let dir = std::env::temp_dir().join(format!("rustora-save-dir-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.sql");
        assert!(imp::save_asked(&dir.join("no such folder").join("a.sql"), "x", false).is_err());
        assert_ne!(save_dir(), dir.join("no such folder").display().to_string()); // (not when it could not be written)
        imp::save_asked(&path, "select 1\n", false).unwrap();
        assert_eq!(save_dir(), dir.display().to_string());
        assert_eq!(std::fs::read(&path).unwrap(), b"select 1\n");
        // the first folder that is there; the folder of Open… before the first Save as
        let (here, open) = (dir.display().to_string(), std::env::temp_dir().display().to_string());
        let gone = dir.join("gone").display().to_string();
        assert_eq!(imp::start_dir(&[here.clone(), open.clone()]), Some(dir.clone()));
        assert_eq!(imp::start_dir(&[gone.clone(), open.clone()]), Some(std::env::temp_dir()));
        assert_eq!(imp::start_dir(&[String::new(), open.clone()]), Some(std::env::temp_dir()));
        assert_eq!(imp::start_dir(&[gone, String::new()]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn changes_on_disk_are_noticed() {
        let path = std::env::temp_dir().join(format!("rustora-check-test-{}.sql", std::process::id()));
        std::fs::write(&path, "select 1\r\n").unwrap();
        let DiskCheck::Changed(stamp, text) = imp::check_file(&path, None) else { panic!("not read") };
        assert_eq!(text, Ok(("select 1\n".to_string(), true)));
        assert_eq!(imp::check_file(&path, Some(stamp)), DiskCheck::Same);
        std::fs::write(&path, "select 333\n").unwrap(); // (another size: noticed even within the clock's resolution)
        let DiskCheck::Changed(_, text) = imp::check_file(&path, Some(stamp)) else { panic!("not noticed") };
        assert_eq!(text, Ok(("select 333\n".to_string(), false)));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(imp::check_file(&path, Some(stamp)), DiskCheck::Gone);
    }
}
