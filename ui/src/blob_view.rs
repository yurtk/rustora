//! The BLOB viewer: a window with one BLOB cell of a result, read from the database in parts, shown as hex, as text
//! or as an image, and saved to a file; its text edited, or changed by a diff; or a file's content put in its place.
use crate::app::{default_button, dialog_button, dialog_closed};
use crate::i18n::{tr, trf};
use crate::diff_apply::apply;
use crate::diff_view::{self, DiffView};
use common::{LobChunk, LobReq, LobWriteReq, LobWritten};
use eframe::egui::{self, RichText};

/// Bytes read per request.
const CHUNK: usize = 1 << 20;
/// Read for viewing at most this much; Save reads the rest.
pub const VIEW_CAP: u64 = 16 << 20;
/// The text view shows at most this much.
const TEXT_CAP: usize = 1 << 20;
/// Images are scaled down to fit this size (the largest texture a GPU surely takes is 8192).
const IMAGE_MAX: u32 = 4096;
/// The longest text put in a CLOB from a file: the grid holds the whole of it.
const CLOB_CAP: usize = 16 << 20;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Hex, Text, Image }

/// What the first bytes say the content is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Kind { pub name: &'static str, pub ext: &'static str, pub image: bool, pub text: bool }

/// Recognises common file types by their first bytes, and UTF-8 text.
pub fn kind(data: &[u8]) -> Kind {
    let k = |name, ext, image| Kind { name, ext, image, text: false };
    let starts = |m: &[u8]| data.starts_with(m);
    if starts(b"\x89PNG\r\n\x1a\n") { return k("PNG image", "png", true); }
    if starts(b"\xff\xd8\xff") { return k("JPEG image", "jpg", true); }
    if starts(b"GIF87a") || starts(b"GIF89a") { return k("GIF image", "gif", true); }
    if starts(b"RIFF") && data.get(8..12) == Some(b"WEBP") { return k("WebP image", "webp", true); }
    if starts(b"BM") && data.len() > 26 && data[6..10] == [0, 0, 0, 0] { return k("BMP image", "bmp", true); }
    if starts(b"%PDF-") { return k("PDF document", "pdf", false); }
    if starts(b"PK\x03\x04") { return k("ZIP archive (also .docx, .xlsx, .odt…)", "zip", false); }
    if starts(b"\x1f\x8b") { return k("gzip data", "gz", false); }
    if starts(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") { return k("Office document (.doc, .xls, .msg)", "bin", false); }
    // UTF-16 with a byte order mark (its ASCII has zero bytes, so it is checked before the control characters)
    if starts(b"\xff\xfe") || starts(b"\xfe\xff") { return Kind { name: "Text (UTF-16)", ext: "txt", image: false, text: true }; }
    if data.is_empty() { return Kind { name: "Empty", ext: "bin", image: false, text: false }; }
    let head = &data[..data.len().min(SAMPLE)];
    let utf8 = is_utf8(head);
    let control = head.iter().any(|&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c));
    if utf8 && !control {
        let t = String::from_utf8_lossy(head);
        let t = t.trim_start_matches('\u{feff}').trim_start();
        let (name, ext) = if t.starts_with("<?xml") { ("XML text", "xml") }
            else if t.starts_with('{') || t.starts_with('[') { ("JSON text", "json") }
            else { ("Text (UTF-8)", "txt") };
        return Kind { name, ext, image: false, text: true };
    }
    // (which 8-bit encoding: see `Encoding::guess`)
    if !control { return Kind { name: "Text (8-bit)", ext: "txt", image: false, text: true }; }
    k("Binary data", "bin", false)
}

/// How much of a text tells its encoding.
const SAMPLE: usize = 64 << 10;

/// The sample is UTF-8 (its end may cut a character in two).
fn is_utf8(sample: &[u8]) -> bool {
    match std::str::from_utf8(sample) { Ok(_) => true, Err(e) => e.error_len().is_none() && e.valid_up_to() + 4 > sample.len() }
}

/// A text encoding the Text view reads and writes (an index into `ENCODINGS`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Encoding(usize);

/// The encodings: name, what they are for, and the decoder. (Windows-1252 also reads ISO-8859-1, as browsers do.)
fn encodings() -> [(&'static str, &'static str, &'static encoding_rs::Encoding); 20] {
    use encoding_rs::*;
    [
        ("UTF-8", "", UTF_8),
        ("UTF-16 LE", "", UTF_16LE),
        ("UTF-16 BE", "", UTF_16BE),
        ("Windows-1250", "Central European", WINDOWS_1250),
        ("Windows-1251", "Cyrillic", WINDOWS_1251),
        ("Windows-1252", "Western European, also ISO-8859-1", WINDOWS_1252),
        ("Windows-1253", "Greek", WINDOWS_1253),
        ("Windows-1254", "Turkish", WINDOWS_1254),
        ("Windows-1257", "Baltic", WINDOWS_1257),
        ("ISO-8859-2", "Central European", ISO_8859_2),
        ("ISO-8859-4", "Baltic", ISO_8859_4),
        ("ISO-8859-5", "Cyrillic", ISO_8859_5),
        ("ISO-8859-7", "Greek", ISO_8859_7),
        ("ISO-8859-13", "Baltic", ISO_8859_13),
        ("ISO-8859-15", "Western European", ISO_8859_15),
        ("ISO-8859-16", "South-Eastern European", ISO_8859_16),
        ("KOI8-U", "Ukrainian", KOI8_U),
        ("KOI8-R", "Cyrillic", KOI8_R),
        ("IBM866", "Cyrillic (DOS)", IBM866),
        ("Mac Roman", "Western European (Mac)", MACINTOSH),
    ]
}

impl Encoding {
    pub const UTF8: Encoding = Encoding(0);

    pub fn all() -> impl Iterator<Item = Encoding> { (0..encodings().len()).map(Encoding) }

    fn named(name: &str) -> Encoding { Encoding::from_name(name).unwrap_or(Encoding::UTF8) }

    /// The encoding with this name ("Windows-1251"), as the settings keep it.
    pub fn from_name(name: &str) -> Option<Encoding> { encodings().iter().position(|e| e.0 == name).map(Encoding) }

    pub fn name(self) -> &'static str { encodings()[self.0].0 }

    /// The name and what it is for: "Windows-1250 — Central European".
    pub fn label(self) -> String {
        let (name, region, _) = encodings()[self.0];
        if region.is_empty() { name.to_string() } else { format!("{name} — {}", tr(region)) }
    }

    /// The one the content most likely is in: UTF-16 with a byte order mark, UTF-8 when it is valid UTF-8, and
    /// otherwise `default` (the one chosen in Settings) or, without one, Windows-1251 for Cyrillic text and
    /// Windows-1252 for the rest.
    pub fn guess(data: &[u8], default: Option<Encoding>) -> Encoding {
        let eight = |sample: &[u8]| default.unwrap_or_else(|| Encoding::named(if looks_1251(sample) { "Windows-1251" } else { "Windows-1252" }));
        let head = &data[..data.len().min(SAMPLE)];
        let k = kind(data);
        match k.name {
            "Text (UTF-16)" if data.starts_with(b"\xfe\xff") => Encoding::named("UTF-16 BE"),
            "Text (UTF-16)" => Encoding::named("UTF-16 LE"),
            "Text (8-bit)" | "Binary data" => eight(head),
            // (a beginning of ASCII alone tells nothing: the text from its first other character does)
            _ if k.text && head.is_ascii() => {
                let part = data.chunks(SAMPLE).position(|c| !c.is_ascii()).map(|n| &data[n * SAMPLE..]);
                let rest = part.map(|p| &p[p.iter().position(|b| !b.is_ascii()).unwrap_or(0)..]);
                rest.map(|r| &r[..r.len().min(SAMPLE)]).filter(|r| !is_utf8(r)).map_or(Encoding::UTF8, eight)
            }
            _ => Encoding::UTF8,
        }
    }

    fn is_utf16(self) -> bool { self.name().starts_with("UTF-16") }

    /// Every byte of the data has a meaning in this encoding.
    fn fits(self, data: &[u8]) -> bool { !encodings()[self.0].2.decode_without_bom_handling(data).1 }

    pub fn decode(self, data: &[u8]) -> String {
        // (a byte order mark stays in the text, so that writing it back keeps it)
        encodings()[self.0].2.decode_without_bom_handling(data).0.into_owned()
    }

    /// The text's bytes in this encoding; an error names the first character it has no code for.
    pub fn encode(self, text: &str) -> Result<Vec<u8>, String> {
        let (name, _, enc) = encodings()[self.0];
        // (encoding_rs writes UTF-16 as UTF-8, as the web standard has it)
        if enc == encoding_rs::UTF_16LE { return Ok(text.encode_utf16().flat_map(u16::to_le_bytes).collect()); }
        if enc == encoding_rs::UTF_16BE { return Ok(text.encode_utf16().flat_map(u16::to_be_bytes).collect()); }
        // (a byte order mark is for Unicode only)
        let text = if enc == encoding_rs::UTF_8 { text } else { text.strip_prefix('\u{feff}').unwrap_or(text) };
        let (bytes, _, unmappable) = enc.encode(text);
        if !unmappable { return Ok(bytes.into_owned()); }
        let bad = text.chars().find(|c| enc.encode(c.encode_utf8(&mut [0; 4])).2).unwrap_or('?');
        Err(trf!("{} has no code for the character “{}” (U+{})", name, bad, format!("{:04X}", bad as u32)))
    }
}

/// Whether text that is not UTF-8 reads as Windows-1251: most of its bytes above 0x7F are Cyrillic letters, and
/// they are most of its letters (in Latin-alphabet languages, accented letters are a minority).
fn looks_1251(head: &[u8]) -> bool {
    if head.contains(&0x98) { return false; }
    let high = head.iter().filter(|&&b| b >= 0x80).count();
    let cyrillic = head.iter().filter(|&&b| b >= 0xc0
        || matches!(b, 0xa1 | 0xa2 | 0xa5 | 0xa8 | 0xaa | 0xaf | 0xb2 | 0xb3 | 0xb4 | 0xb8 | 0xba | 0xbf)).count();
    let latin = head.iter().filter(|b| b.is_ascii_alphabetic()).count();
    high > 0 && cyrillic * 10 >= high * 7 && cyrillic * 10 >= (cyrillic + latin) * 6
}

/// A text's line breaks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LineEnds { CrLf, Lf, Cr }

impl LineEnds {
    const ALL: [Self; 3] = [Self::CrLf, Self::Lf, Self::Cr];

    fn name(self) -> &'static str { match self { Self::CrLf => "CRLF", Self::Lf => "LF", Self::Cr => "CR" } }

    /// The name and where they are the usual ones.
    fn label(self) -> &'static str {
        match self { Self::CrLf => "CRLF — Windows", Self::Lf => "LF — Linux, macOS", Self::Cr => "CR — Mac OS 9" }
    }

    /// How many of each kind (as in ALL) the text has.
    fn count(text: &str) -> [usize; 3] {
        let crlf = text.matches("\r\n").count();
        [crlf, text.matches('\n').count() - crlf, text.matches('\r').count() - crlf]
    }

    /// The kind the text has (LF when it has no line breaks); None when it has more than one.
    fn of(text: &str) -> Option<Self> {
        match Self::count(text) {
            [_, 0, 0] if text.contains('\n') => Some(Self::CrLf),
            [0, _, 0] => Some(Self::Lf),
            [0, 0, _] => Some(Self::Cr),
            _ => None,
        }
    }

    /// The kind the text has; None when it has no line breaks, or more than one kind.
    fn only(text: &str) -> Option<Self> { Self::of(text).filter(|_| text.contains(['\n', '\r'])) }

    /// The kind the lines of a diff have that stay in the text or come to it (the diff's own lines end with \n in a git
    /// diff, whatever the file has).
    fn of_diff(diff: &str) -> Option<Self> {
        if Self::only(diff) == Some(Self::Cr) { return Some(Self::Cr); }
        let lines: Vec<&str> = diff.split_inclusive('\n').collect();
        let (mut hunk, mut text) = (false, String::new());
        for (i, l) in lines.iter().enumerate() {
            if l.starts_with("@@") { hunk = true; }
            else if !l.starts_with([' ', '+', '-', '\\', '\r', '\n']) || l.starts_with("--- ") && lines.get(i + 1).is_some_and(|l| l.starts_with("+++ ")) { hunk = false; }
            else if hunk && l.starts_with([' ', '+']) { text += l; }
        }
        Self::only(&text)
    }

    /// The text with all its line breaks of this kind.
    fn write(self, text: &str) -> String {
        let t = plain_breaks(text);
        match self { Self::Lf => t, Self::CrLf => t.replace('\n', "\r\n"), Self::Cr => t.replace('\n', "\r") }
    }
}

/// The text with \n for every line break.
fn plain_breaks(text: &str) -> String {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_string() }
}

/// A size in bytes as people read it: "512 bytes", "12.1 KB", "3.4 MB".
pub fn size_text(n: u64) -> String {
    const K: f64 = 1024.;
    let f = n as f64;
    let one = |v: f64| format!("{v:.1}");
    if n < 1024 { trf!("{} bytes", n) }
    else if f < K * K { trf!("{} KB", one(f / K)) }
    else if f < K * K * K { trf!("{} MB", one(f / K / K)) }
    else { trf!("{} GB", one(f / K / K / K)) }
}

/// A diff file opened for the text: shown before / after, with the result in `edit` when its changes fit.
struct Review {
    name: String,
    bytes: Vec<u8>,
    /// The encoding it is read in, and whether that was chosen; the line breaks of its lines.
    enc: Encoding,
    enc_chosen: bool,
    ends: Option<LineEnds>,
    /// The files in it, and the one taken for this text (the first that fits, until one is chosen).
    files: Vec<String>,
    chosen: Option<usize>,
    /// The whole text with the changes; the diff itself when they cannot be made.
    view: DiffView,
    /// Parts of the diff made, those of them found at other lines, and those the text has already; or why they do not fit.
    result: Result<(usize, usize, usize), String>,
}

impl Review {
    /// Makes the changes in `text` (with \n line breaks); returns the new text, when there are any to make.
    fn new(name: String, bytes: Vec<u8>, chosen: Option<usize>, text: &str, enc: Encoding, enc_chosen: bool) -> Result<(Self, Option<String>), String> {
        let diff = enc.decode(&bytes);
        let diff = diff.trim_start_matches('\u{feff}');
        let ends = LineEnds::of_diff(diff);
        let mut view = DiffView::parse(&if ends == Some(LineEnds::Cr) { plain_breaks(diff) } else { diff.to_string() })
            .ok_or_else(|| trf!("{} has no changes in the unified diff format", name))?;
        view.embedded = true;
        if view.damaged() {
            let result = Err(tr("The diff looks incomplete: it cannot be applied").to_string());
            return Ok((Self { name, bytes, enc, enc_chosen, ends, files: vec![], chosen: None, view, result }, None));
        }
        let files = view.files();
        let mut made: Vec<_> = files.iter().map(|f| apply(text, &f.hunks)).collect();
        let sel = chosen.filter(|&c| c < made.len()).or_else(|| made.iter().position(|r| r.as_ref().is_ok_and(|p| p.applied > 0)))
            .or_else(|| made.iter().position(|r| r.is_ok())).unwrap_or(0);
        let names = files.into_iter().map(|f| if f.new.is_empty() || f.new == "/dev/null" { f.old } else { f.new }).collect();
        let (result, new) = match made.swap_remove(sel) {
            Ok(p) => {
                let new = (p.applied > 0).then_some(p.text);
                if let Some(t) = &new { view = DiffView::texts(text, t); }
                (Ok((p.applied, p.moved, p.skipped)), new)
            }
            Err(e) => (Err(e), None),
        };
        Ok((Self { name, bytes, enc, enc_chosen, ends, files: names, chosen: Some(sel), view, result }, new))
    }
}

impl Review {
    /// The file of it taken, when it fits (read in another encoding, another one may).
    fn fitting(&self) -> Option<usize> { self.chosen.filter(|_| self.result.is_ok()) }
}

/// A file opened to be put in the field: shown in place of the value until it is written or discarded.
struct Loaded {
    name: String,
    bytes: Vec<u8>,
    /// The encoding its text is read in (a BLOB gets the bytes as they are, unless its own encoding or line breaks are
    /// kept; a CLOB the text).
    enc: Encoding,
    /// It has ASCII characters alone.
    ascii: bool,
    /// Compared with the value in the Text view, once asked for.
    compare: bool,
    view: Option<DiffView>,
}

/// What Apply asks when an opened file, or a diff, is in another encoding than the field's text or has other line breaks:
/// to keep the field's, or to replace them with the file's.
struct Question {
    /// The field's and the file's (None: the file has line breaks of more than one kind), where they differ.
    enc: Option<[Encoding; 2]>,
    ends: Option<(LineEnds, Option<LineEnds>)>,
    /// The file's are chosen.
    file_enc: bool,
    file_ends: bool,
    /// Why the text cannot be written so.
    error: Option<String>,
}

/// What a file is asked for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask { Diff, Content }

pub struct BlobView {
    /// The result tab whose cursor holds the BLOB, and the cell.
    pub cursor: u64,
    pub row: usize,
    pub col: usize,
    column: String,
    size: u64,
    data: Vec<u8>,
    busy: bool,
    error: Option<String>,
    /// None until the first part shows what the content is.
    mode: Option<Mode>,
    /// The Text view's encoding; None until the first part shows it.
    encoding: Option<Encoding>,
    /// Read all of it, then hand it over to be saved.
    save: bool,
    /// The Text view's text, and its line breaks (None: of more than one kind).
    text: Option<String>,
    breaks: Option<LineEnds>,
    image: Option<Result<(egui::TextureHandle, [usize; 2]), String>>,
    /// Where an edited text is written: the table, the column and the row's key; or why it cannot be.
    target: Result<Target, &'static str>,
    /// The text being edited, with \n line breaks, and the ones it is written with. None: the text has more than one kind,
    /// and is edited and written with them as they are.
    edit: Option<String>,
    ends: Option<LineEnds>,
    /// The text a diff has changed had more than one kind: they all become `ends`.
    unified: bool,
    focus_edit: bool,
    /// A diff file being looked at, and one to be asked for.
    review: Option<Review>,
    ask: Option<Ask>,
    loaded: Option<Loaded>,
    /// Asked by Apply; and the encoding the text is written in then, where it is not the one it is read in.
    question: Option<Question>,
    write_enc: Option<Encoding>,
    /// There is no value yet.
    null: bool,
    /// The encoding for texts that are not UTF-8 (Settings), and one Make default chose, to be saved.
    default_enc: Option<Encoding>,
    new_default: Option<Encoding>,
    /// The bytes to write, until they are handed over; then `writing` until written.
    write: Option<Vec<u8>>,
    writing: Option<Vec<u8>>,
    /// The outcome of the last write, or an encoding error.
    note: Option<Result<String, String>>,
    /// A CLOB's text, not a BLOB: no reading in parts, no encodings, no hex or image view.
    clob: bool,
    /// Set when the window is closed.
    pub closed: bool,
}

/// The table, column and key (columns and values) a BLOB cell is written to.
pub type Target = (String, String, Vec<(String, Option<String>)>);

impl BlobView {
    /// The window for a BLOB cell of `size` bytes (None: NULL).
    pub fn new(cursor: u64, row: usize, col: usize, column: String, size: Option<u64>, target: Result<Target, &'static str>,
        default_enc: Option<Encoding>) -> Self {
        Self { cursor, row, col, column, size: size.unwrap_or(0), data: vec![], busy: false, error: None, mode: None, encoding: None, save: false, text: None, breaks: None,
            image: None, target, edit: None, ends: None, unified: false, focus_edit: false, review: None, ask: None, loaded: None, question: None, write_enc: None, null: size.is_none(),
            default_enc, new_default: None, write: None, writing: None, note: None, clob: false, closed: false }
    }

    /// The window for a CLOB cell: its text (which the grid already has), to read and edit as text only.
    pub fn new_text(cursor: u64, row: usize, col: usize, column: String, text: Option<String>, target: Result<Target, &'static str>) -> Self {
        let null = text.is_none();
        let data = text.unwrap_or_default().into_bytes();
        Self { size: data.len() as u64, data, mode: Some(Mode::Text), encoding: Some(Encoding::UTF8), clob: true, null,
            ..Self::new(cursor, row, col, column, None, target, None) }
    }

    /// The encoding for the files opened that are not UTF-8.
    pub fn with_default(mut self, enc: Option<Encoding>) -> Self { self.default_enc = enc; self }

    /// A CLOB's text as it is now (after Apply, the written one), for the grid.
    pub fn clob_text(&self) -> Option<String> { self.clob.then(|| String::from_utf8_lossy(&self.data).into_owned()) }

    /// The encoding Make default chose, to be kept in the settings.
    pub fn take_default(&mut self) -> Option<Encoding> { self.new_default.take() }

    /// "Open diff…" or "Open file…" was clicked: a file is to be asked for.
    pub fn take_ask(&mut self) -> Option<Ask> { self.ask.take() }

    /// A file to put in the field: it is shown, and written by Apply.
    pub fn file_opened(&mut self, name: String, bytes: Vec<u8>) {
        if self.edit.is_some() || self.review.is_some() || self.question.is_some() || self.writing() { return; }
        let k = kind(&bytes);
        if self.clob && !k.text && !bytes.is_empty() { return self.failed(trf!("{} is not a text file", name)); }
        let enc = Encoding::guess(&bytes, self.eight_bit());
        if !self.clob { self.mode = Some(if k.image { Mode::Image } else if k.text { Mode::Text } else { Mode::Hex }); }
        (self.text, self.image, self.note) = (None, None, None);
        let ascii = bytes.is_ascii();
        self.loaded = Some(Loaded { name, bytes, enc, ascii, compare: false, view: None });
    }

    /// The encoding an 8-bit file most likely is in: the one of the field's text, when that is 8-bit too.
    fn eight_bit(&self) -> Option<Encoding> { self.encoding.filter(|e| !self.clob && !e.name().starts_with("UTF")).or(self.default_enc) }

    /// Leaves the opened file: the field's value is shown again.
    fn discard_file(&mut self) {
        self.loaded = None;
        (self.text, self.image, self.note) = (None, None, None);
        if !self.clob { self.mode = None; }
    }

    /// The bytes the opened file gives the field: its own; or its text, with what the question's answer keeps of the field.
    fn file_value(&self, q: Option<&Question>) -> Result<Vec<u8>, String> {
        let Some(l) = &self.loaded else { return Ok(vec![]) };
        let enc = q.filter(|q| !q.file_enc).and_then(|q| q.enc).map(|e| e[0]);
        let ends = q.filter(|q| !q.file_ends).and_then(|q| q.ends).map(|e| e.0);
        if !self.clob && enc.is_none() && ends.is_none() { return Ok(l.bytes.clone()); }
        if !self.clob && !l.enc.fits(&l.bytes) { return Err(trf!("The file has bytes that are not {}: choose its encoding first", l.enc.name())); }
        let mut text = l.enc.decode(&l.bytes);
        if let Some(e) = ends { text = e.write(&text); }
        if self.clob {
            let text = text.trim_start_matches('\u{feff}');
            if text.len() > CLOB_CAP { return Err(trf!("Only texts up to {} are written to a CLOB here", size_text(CLOB_CAP as u64))); }
            return Ok(text.as_bytes().to_vec());
        }
        let Some(own) = enc else { return l.enc.encode(&text) };
        // (with a byte order mark when the field has one)
        let mark = own.decode(&self.data[..self.data.len().min(4)]).starts_with('\u{feff}');
        own.encode(&format!("{}{}", if mark { "\u{feff}" } else { "" }, text.trim_start_matches('\u{feff}')))
    }

    /// The bytes the edited text gives the field, in its encoding and with the line breaks chosen, or with a diff's.
    fn edit_value(&self, q: Option<&Question>) -> Result<Vec<u8>, String> {
        let ends = q.filter(|q| q.file_ends).and_then(|q| q.ends).map_or(self.ends, |e| e.1);
        let text = self.edited_with(ends).unwrap_or_default();
        match q.filter(|q| q.file_enc).and_then(|q| q.enc) {
            // (UTF-16 is told by its byte order mark)
            Some([_, e]) if e.is_utf16() && !text.starts_with('\u{feff}') => e.encode(&format!("\u{feff}{text}")),
            Some([_, e]) => e.encode(&text),
            None => self.encoding.unwrap_or(Encoding::UTF8).encode(&text),
        }
    }

    /// What has to be asked before the opened file or the diff's changes are written.
    fn to_ask(&self) -> Option<Question> {
        let read = |b: &[u8]| self.encoding.unwrap_or_else(|| Encoding::guess(&self.data, self.default_enc)).decode(b);
        let (enc, ends) = if let Some(l) = &self.loaded {
            if !(self.clob || kind(&self.data).text) || !kind(&l.bytes).text { return None; }
            let own = read(&self.data);
            // (the part read so far may end in the middle of a \r\n)
            let own = LineEnds::only(if self.complete() { &own } else { own.trim_end_matches('\r') });
            let file = l.enc.decode(&l.bytes);
            let theirs = LineEnds::of(&file);
            (self.other_encoding(), own.filter(|&o| file.contains(['\n', '\r']) && theirs != Some(o)).map(|o| (o, theirs)))
        } else {
            let (r, new, own) = (self.review.as_ref()?, self.edit.as_ref()?, self.encoding.unwrap_or(Encoding::UTF8));
            // (in ASCII characters alone, a diff or the text is the same in all but UTF-16)
            let differs = !r.bytes.is_ascii() && (!new.is_ascii() || own.is_utf16() || r.enc.is_utf16());
            // (line breaks chosen since are not asked about)
            let kept = LineEnds::only(&read(&self.data)).filter(|&e| self.ends == Some(e));
            ((!self.clob && own != r.enc && differs).then_some([own, r.enc]), kept.zip(r.ends).filter(|(o, d)| o != d).map(|(o, d)| (o, Some(d))))
        };
        (enc.is_some() || ends.is_some()).then_some(Question { enc, ends, file_enc: false, file_ends: false, error: None })
    }

    /// Apply: the opened file or the edited text is written, once it is known how.
    fn apply(&mut self) {
        self.note = None;
        self.question = self.to_ask();
        if self.question.is_none() { self.answered(); }
    }

    /// The question is answered (or there was none).
    fn answered(&mut self) {
        let q = self.question.take();
        match if self.loaded.is_some() { self.file_value(q.as_ref()) } else { self.edit_value(q.as_ref()) } {
            Ok(b) => {
                self.write_enc = q.and_then(|q| q.enc.map(|e| e[q.file_enc as usize]));
                self.write = Some(b);
            }
            // (another answer may do)
            Err(e) => match q { Some(q) => self.question = Some(Question { error: Some(e), ..q }), None => self.failed(e) },
        }
    }

    /// Asks it.
    fn ask_question(&mut self, ctx: &egui::Context) {
        let Some(q) = &mut self.question else { return };
        let mut answer = None;
        let m = egui::Modal::new(egui::Id::unique("blob_question")).show(ctx, |ui| {
            ui.set_width(520.);
            ui.heading(tr("Encoding and line breaks"));
            ui.label(tr("The file's encoding or line breaks are not the same as the field's. Apply can keep the field's, or replace them with the file's in the whole text."));
            ui.add_space(6.);
            let before = (q.file_enc, q.file_ends);
            egui::Grid::new("blob_question_grid").num_columns(3).spacing([16., 6.]).show(ui, |ui| {
                if let Some([own, file]) = q.enc {
                    ui.label(tr("Encoding"));
                    ui.radio_value(&mut q.file_enc, false, trf!("Keep {}", own.name()));
                    ui.radio_value(&mut q.file_enc, true, trf!("Replace with {}", file.name()));
                    ui.end_row();
                }
                if let Some((own, file)) = q.ends {
                    ui.label(tr("Line breaks"));
                    ui.radio_value(&mut q.file_ends, false, trf!("Keep {}", own.name()));
                    let theirs = file.map_or_else(|| tr("As they are in the file (mixed)").to_string(), |e| trf!("Replace with {}", e.name()));
                    ui.radio_value(&mut q.file_ends, true, theirs);
                    ui.end_row();
                }
            });
            if before != (q.file_enc, q.file_ends) { q.error = None; }
            if let Some(e) = &q.error { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); }
            ui.add_space(8.);
            ui.horizontal(|ui| {
                if default_button(ui, tr("Apply")).clicked() { answer = Some(true); }
                if dialog_button(ui, tr("Cancel")).clicked() { answer = Some(false); }
            });
        });
        if m.should_close() && answer.is_none() { answer = Some(false); } // Esc or a click outside
        match answer {
            Some(true) => self.answered(),
            Some(false) => self.question = None,
            None => {}
        }
        if self.question.is_none() { dialog_closed(ctx); }
    }

    /// Why the opened file cannot be compared with the value, if it cannot.
    fn compare_blocker(&self) -> Option<String> {
        let l = self.loaded.as_ref()?;
        if self.size.max(l.bytes.len() as u64) > TEXT_CAP as u64 { return Some(trf!("Only values up to {} are compared here", size_text(TEXT_CAP as u64))); }
        if let Some(e) = &self.error { return Some(crate::i18n::tr_msg(e).to_string()); }
        if !self.complete() { return Some(tr("Reading…").to_string()); }
        let text = |b: &[u8]| b.is_empty() || kind(b).text;
        if !(self.clob || text(&self.data)) || !text(&l.bytes) { return Some(tr("Only texts are compared").to_string()); }
        None
    }

    /// The opened file beside the value, line by line (made again when an encoding changes).
    fn compare(&mut self) {
        let enc = self.encoding.unwrap_or_else(|| Encoding::guess(&self.data, self.default_enc));
        let left = plain_breaks(&enc.decode(&self.data));
        if let Some(l) = self.loaded.as_mut().filter(|l| l.view.is_none()) {
            let right = plain_breaks(&l.enc.decode(&l.bytes));
            let bare = |t: &str| t.trim_start_matches('\u{feff}').to_string();
            let mut v = DiffView::texts(&bare(&left), &bare(&right));
            v.with_file = true;
            l.view = Some(v);
        }
    }

    /// The field's encoding and the opened file's, when the file's text is in another one.
    fn other_encoding(&self) -> Option<[Encoding; 2]> {
        let l = self.loaded.as_ref().filter(|_| !self.clob)?;
        if !kind(&self.data).text || !kind(&l.bytes).text { return None; }
        let guess = Encoding::guess(&self.data, self.default_enc);
        let own = self.encoding.unwrap_or(guess);
        // (ASCII characters are the same in all but UTF-16: such a text of the field says nothing of its encoding, unless
        // one was chosen for it, and such a file fits any)
        let known = own != guess || !self.data.is_ascii();
        let fits = l.ascii && !own.is_utf16() && !l.enc.is_utf16();
        (own != l.enc && known && !fits).then_some([own, l.enc])
    }

    fn writing(&self) -> bool { self.write.is_some() || self.writing.is_some() }

    /// Starts editing the text as it is in the table.
    fn start_edit(&mut self, enc: Encoding) {
        let t = enc.decode(&self.data);
        self.ends = LineEnds::of(&t);
        self.edit = Some(if self.ends.is_some() { plain_breaks(&t) } else { t });
        (self.unified, self.note) = (false, None);
    }

    /// The edited text gets these line breaks throughout.
    fn set_ends(&mut self, ends: LineEnds) {
        if let Some(t) = self.edit.as_mut().filter(|t| t.contains('\r')) { *t = plain_breaks(t); }
        self.ends = Some(ends);
    }

    /// The edited text as it is written to the table.
    fn edited_text(&self) -> Option<String> { self.edited_with(self.ends) }

    fn edited_with(&self, ends: Option<LineEnds>) -> Option<String> {
        let t = self.edit.as_ref()?;
        Some(ends.map_or_else(|| t.clone(), |e| e.write(t)))
    }

    /// A diff file to show and apply.
    pub fn diff_opened(&mut self, name: String, bytes: Vec<u8>) { self.open_diff(name, bytes, None, None); }

    /// Shows a diff; again, with another encoding or another of its files.
    fn open_diff(&mut self, name: String, bytes: Vec<u8>, chosen: Option<usize>, diff_enc: Option<Encoding>) {
        // (an edit begun meanwhile is kept)
        if self.edit.is_some() && self.review.is_none() || self.loaded.is_some() || self.question.is_some() || self.edit_blocker().is_some() { return; }
        let enc = self.encoding.unwrap_or(Encoding::UTF8);
        let mut text = enc.decode(&self.data);
        let mut ends = LineEnds::of(&text);
        let count = LineEnds::count(&text);
        // (a diff compares whole lines, which a \r at their ends would make different: such a text gets the kind it has
        // the most of; lone \r in a text with \n are left in its lines)
        let unified = ends.is_none() && count[0] > 0;
        if unified { ends = (0..3).max_by_key(|&k| (count[k], 3 - k)).map(|k| LineEnds::ALL[k]); }
        if ends.is_some() { text = plain_breaks(&text); }
        self.note = None;
        let guess = || if std::str::from_utf8(&bytes).is_ok() { Encoding::UTF8 } else { Encoding::guess(&bytes, self.eight_bit()) };
        let read = diff_enc.unwrap_or_else(guess);
        match Review::new(name, bytes, chosen, &text, read, diff_enc.is_some()) {
            Ok((r, new)) => (self.review, self.edit, self.ends, self.unified) = (Some(r), new, ends, unified),
            Err(e) => { (self.review, self.edit) = (None, None); self.failed(e); }
        }
    }

    /// Shows why something could not be done.
    pub fn failed(&mut self, e: String) { self.note = Some(Err(e)); }

    /// It holds something not written to the table: an edited text, a diff's changes, or a file's content.
    pub fn edited(&self) -> bool { self.edit.is_some() || self.review.is_some() || self.loaded.is_some() || self.write.is_some() || self.writing.is_some() }

    /// The edited text to write, once Apply has encoded it.
    pub fn take_write(&mut self, autocommit: bool) -> Option<LobWriteReq> {
        // (a part being read comes first: it is of the old value)
        if self.busy { return None; }
        let data = self.write.take()?;
        let (table, column, key) = self.target.clone().ok()?;
        self.writing = Some(data.clone());
        Some(LobWriteReq { cursor: self.cursor, row: self.row, col: self.col, table, column, key, data, autocommit, clob: self.clob })
    }

    /// The edited text has been written (or not).
    pub fn written(&mut self, r: Result<LobWritten, String>) {
        let data = self.writing.take().unwrap_or_default();
        let enc = self.write_enc.take();
        match r {
            Ok(w) => {
                // (a CLOB's size is in characters; the window counts its bytes)
                self.size = if self.clob { data.len() as u64 } else { w.size };
                self.data = data;
                self.null = false;
                self.error = None;
                if let Some(e) = enc.or(self.loaded.take().map(|l| l.enc)).filter(|_| !self.clob) { self.encoding = Some(e); }
                self.text = None;
                self.image = None;
                (self.edit, self.review) = (None, None);
                self.note = Some(Ok(tr(if w.open_tx { "Written to the table, not committed" } else { "Written to the table" }).to_string()));
            }
            Err(e) => self.note = Some(Err(e)),
        }
    }

    /// Whether all of the BLOB has been read.
    fn complete(&self) -> bool { self.data.len() as u64 >= self.size }

    /// The next part to read, if one is needed (for viewing up to VIEW_CAP; all of it to save).
    pub fn next_read(&mut self) -> Option<LobReq> {
        if self.busy || self.error.is_some() || self.writing() { return None; }
        let have = self.data.len() as u64;
        let want = if self.save { self.size } else { self.size.min(VIEW_CAP) };
        if have >= want { return None; }
        self.busy = true;
        Some(LobReq { cursor: self.cursor, row: self.row, col: self.col, offset: have, len: CHUNK.min((want - have) as usize) })
    }

    /// A part has been read.
    pub fn chunk(&mut self, r: Result<LobChunk, String>) {
        self.busy = false;
        match r {
            Ok(c) => {
                // (changed since it was fetched: the size is the one the database reports now)
                self.size = if c.data.is_empty() { self.data.len() as u64 } else { c.size };
                self.data.extend_from_slice(&c.data);
                if self.loaded.is_none() { self.text = None; }
                if self.complete() && self.loaded.is_none() { self.image = None; }
            }
            Err(e) => { self.error = Some(e); self.save = false; }
        }
    }

    /// The file name and content to save, once Save has read all of it.
    pub fn take_save(&mut self) -> Option<(String, Vec<u8>)> {
        if !self.save || !self.complete() { return None; }
        self.save = false;
        let base: String = self.column.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
        Some((format!("{base}_{}.{}", self.row + 1, kind(&self.data).ext), self.data.clone()))
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let title = trf!("{} · row {}", self.column, self.row + 1);
        egui::Window::new(title).id(egui::Id::unique("blob_view")).open(&mut open).default_size([760., 520.]).resizable(true)
            .collapsible(false).show(ctx, |ui| self.body(ui));
        self.ask_question(ctx);
        if !open { self.closed = true; }
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        // two panels need more room
        if self.review.is_some() || self.loaded.as_ref().is_some_and(|l| l.compare) { ui.set_min_width((ui.ctx().content_rect().width() - 60.).clamp(300., 1000.)); }
        let k = kind(&self.data);
        let have = self.data.len() as u64;
        if self.mode.is_none() && (have > 0 || self.complete()) {
            self.mode = Some(if k.image && self.size <= VIEW_CAP { Mode::Image } else if k.text { Mode::Text } else { Mode::Hex });
        }
        ui.horizontal(|ui| {
            if self.clob {
                ui.strong(tr("Text (CLOB)"));
                if self.null { ui.label("· NULL"); return; }
                let chars = self.edited_text().map_or_else(|| String::from_utf8_lossy(&self.data).chars().count(), |t| t.chars().count());
                ui.label(format!("· {}", trf!("{} characters", chars)));
                return;
            }
            if self.null { ui.strong("NULL"); return; }
            ui.strong(if have == 0 && !self.complete() { tr("Reading…") } else { tr(k.name) });
            ui.label(format!("· {}", size_text(self.size)));
            if self.busy {
                ui.spinner();
                ui.weak(trf!("{} read", size_text(have)));
            }
        });
        if let Some(e) = &self.error { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); }
        ui.horizontal(|ui| {
            if !self.clob {
                let mut mode = self.mode.unwrap_or(Mode::Hex);
                ui.selectable_value(&mut mode, Mode::Hex, tr("Hex"));
                ui.selectable_value(&mut mode, Mode::Text, tr("Text"));
                if self.loaded.as_ref().map_or(k, |l| kind(&l.bytes)).image { ui.selectable_value(&mut mode, Mode::Image, tr("Image")); }
                if self.mode.is_some() { self.mode = Some(mode); }
                ui.separator();
            }
            let saving = self.save && !self.complete();
            if ui.add_enabled(!saving && self.error.is_none() && self.loaded.is_none() && !self.null, egui::Button::new(tr("Save to file…")))
                .on_hover_text(tr("Write the whole value to a file")).clicked() {
                self.save = true;
            }
            let free = self.edit.is_none() && self.review.is_none() && !saving && !self.writing();
            if ui.add_enabled(free, egui::Button::new(tr("Open file…")))
                .on_disabled_hover_text(if saving { tr("Reading all of it to save…") } else { tr("Apply or discard the changes first") })
                .on_hover_text(tr("Choose a file, look at it or compare it with the value, and put its content in the field")).clicked() {
                self.ask = Some(Ask::Content);
                self.note = None;
            }
            if saving { ui.weak(tr("Reading all of it to save…")); }
        });
        if self.loaded.is_some() { self.file_bar(ui); }
        else if self.size > VIEW_CAP {
            ui.weak(trf!("Only the first {} are shown; Save to file writes all of it.", size_text(VIEW_CAP)));
        }
        ui.separator();
        if self.mode != Some(Mode::Text) { self.show_note(ui); }
        match self.mode {
            None => {}
            Some(Mode::Hex) => self.hex(ui),
            Some(Mode::Text) => self.text(ui),
            Some(Mode::Image) => self.image(ui),
        }
    }

    /// The opened file, and what can be done with it.
    fn file_bar(&mut self, ui: &mut egui::Ui) {
        let Some(l) = &self.loaded else { return };
        let (writing, compare) = (self.writing(), l.compare && self.mode == Some(Mode::Text));
        let (about, name) = (format!("· {} · {}", tr(kind(&l.bytes).name), size_text(l.bytes.len() as u64)), l.name.clone());
        ui.horizontal(|ui| {
            ui.label(tr("File"));
            // (the value's beginning tells its encoding and line breaks)
            let unread = self.data.is_empty() && !self.complete() && self.error.is_none();
            let why = self.target.as_ref().err().map(|w| tr(w)).or(unread.then(|| tr("Reading…")));
            if ui.add_enabled(!writing && why.is_none(), egui::Button::new(tr("Apply"))).on_disabled_hover_text(why.unwrap_or_default())
                .on_hover_text(tr("Write the file's content to the table, in place of the value")).clicked() { self.apply(); }
            if ui.add_enabled(!writing, egui::Button::new(tr("Discard"))).on_hover_text(tr("Leave the field as it is")).clicked() { self.discard_file(); }
            let why = self.compare_blocker();
            if ui.add_enabled(why.is_none(), egui::Button::new(tr("Compare")).selected(compare)).on_disabled_hover_text(why.unwrap_or_default())
                .on_hover_text(tr("Show the field's text and the file's in two panels, with the differences marked")).clicked() {
                self.mode = Some(Mode::Text);
                if let Some(l) = &mut self.loaded { l.compare = !compare; }
            }
            if writing { ui.spinner(); }
            ui.strong(name);
            ui.weak(about);
        });
        if let Some([own, file]) = self.other_encoding() {
            ui.colored_label(ui.visuals().warn_fg_color,
                trf!("The field's text is in {}, the file's in {}: Apply asks which one to write.", own.name(), file.name()));
        }
    }

    fn show_note(&self, ui: &mut egui::Ui) {
        match &self.note {
            Some(Ok(m)) => { ui.label(m.as_str()); }
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); }
            None => {}
        }
    }

    fn hex(&self, ui: &mut egui::Ui) {
        let data = self.loaded.as_ref().map_or(&self.data, |l| &l.bytes);
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let rows = data.len().div_ceil(16);
        egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, row_h, rows, |ui, range| {
            for r in range {
                ui.add(egui::Label::new(RichText::new(hex_line(data, r * 16)).monospace()).extend());
            }
        });
    }

    /// Why the text cannot be edited now, if it cannot.
    fn edit_blocker(&self) -> Option<String> {
        if let Err(why) = &self.target { return Some(tr(why).to_string()); }
        if self.size > TEXT_CAP as u64 { return Some(trf!("Only values up to {} are edited here", size_text(TEXT_CAP as u64))); }
        if !self.complete() || self.error.is_some() { return Some(tr("Reading…").to_string()); }
        None
    }

    /// The Text view's text: the value's, or the opened file's.
    fn read_text(&mut self, enc: Encoding) {
        if self.text.is_some() { return; }
        let data = self.loaded.as_ref().map_or(&self.data, |l| &l.bytes);
        let cut = data.len() > TEXT_CAP;
        let mut t = enc.decode(&data[..data.len().min(TEXT_CAP)]);
        // (the end may be in the middle of a \r\n)
        self.breaks = LineEnds::of(if cut { t.trim_end_matches('\r') } else { &t });
        // (a lone \r is not shown as a line break)
        if self.breaks == Some(LineEnds::Cr) { t = plain_breaks(&t); }
        if cut { t += &format!("\n\n{}", tr("[the rest is not shown]")); }
        self.text = Some(t);
    }

    /// The text's line breaks: choosing others starts an edit, which Apply writes.
    fn line_breaks(&mut self, ui: &mut egui::Ui, enc: Encoding) {
        let editing = self.edit.is_some();
        if !editing { self.read_text(enc); }
        let now = if editing { self.ends } else { self.breaks };
        let why = if self.writing() { Some(String::new()) } else if editing { None } else { self.edit_blocker() };
        ui.label(tr("Line breaks"));
        let mut chosen = None;
        let r = ui.add_enabled_ui(why.is_none(), |ui| {
            egui::ComboBox::from_id_salt("blob_line_breaks").width(70.).selected_text(now.map_or(tr("Mixed"), LineEnds::name)).show_ui(ui, |ui| {
                for e in LineEnds::ALL { if ui.selectable_label(now == Some(e), e.label()).clicked() && now != Some(e) { chosen = Some(e); } }
            }).response
        }).inner;
        match why {
            Some(w) => { if !w.is_empty() { r.on_disabled_hover_text(w); } }
            None => {
                r.on_hover_text(if now.is_some() { tr("What ends the lines of the text: choose another kind, and Apply changes them all") }
                    else { tr("The text has line breaks of more than one kind: they stay as they are unless you choose one for all of them") });
            }
        }
        if let Some(e) = chosen {
            if !editing { self.start_edit(enc); }
            self.set_ends(e);
        }
    }

    fn text(&mut self, ui: &mut egui::Ui) {
        let enc = match &self.loaded {
            Some(l) => l.enc,
            None => *self.encoding.get_or_insert_with(|| Encoding::guess(&self.data, self.default_enc)),
        };
        let editing = self.edit.is_some();
        let writing = self.writing();
        let mut again = None; // the diff read again: the file of it chosen, and its encoding
        ui.horizontal(|ui| {
            // (a CLOB is text already: the database holds it in its own character set; a file for it is not)
            if !self.clob || self.loaded.is_some() {
                ui.label(tr("Encoding"));
                let r = egui::ComboBox::from_id_salt("blob_encoding").selected_text(enc.label()).height(400.).show_ui(ui, |ui| {
                    for e in Encoding::all() {
                        if ui.selectable_label(e == enc, e.label()).clicked() && e != enc {
                            self.text = None;
                            match &mut self.loaded { Some(l) => (l.enc, l.view) = (e, None), None => self.encoding = Some(e) }
                            if let Some(r) = &self.review { again = Some((r.fitting(), r.enc_chosen.then_some(r.enc))); }
                        }
                    }
                }).response;
                if editing && self.review.is_none() { r.on_hover_text(tr("Apply writes the text in this encoding")); }
                if self.default_enc != Some(enc) && ui.small_button(tr("Make default"))
                    .on_hover_text(tr("Open texts that are not UTF-8 in this encoding from now on (also in Settings)")).clicked() {
                    self.default_enc = Some(enc);
                    self.new_default = Some(enc);
                }
            }
            // (not for a file, which is put in the field as it is, nor for a diff that changes nothing)
            let breaks = self.loaded.is_none() && (editing || self.review.is_none());
            if breaks { self.line_breaks(ui, self.encoding.unwrap_or(enc)); }
            if self.loaded.is_none() && (breaks || !self.clob) { ui.separator(); }
            if editing {
                if ui.add_enabled(!writing, egui::Button::new(tr("Apply"))).on_hover_text(tr("Write the edited text to the table")).clicked() { self.apply(); }
                if ui.add_enabled(!writing, egui::Button::new(tr("Discard"))).on_hover_text(tr("Discard the changes")).clicked() {
                    (self.edit, self.review) = (None, None);
                    self.note = None;
                }
                if self.review.is_some() && ui.add_enabled(!writing, egui::Button::new(tr("Edit")))
                    .on_hover_text(tr("Edit the text with these changes before writing it")).clicked() {
                    self.review = None;
                    self.focus_edit = true;
                }
                if writing { ui.spinner(); }
            } else if self.review.is_some() {
                if ui.button(tr("Close diff")).clicked() { self.review = None; }
            } else if self.loaded.is_none() {
                let why = self.edit_blocker();
                let r = ui.add_enabled(why.is_none(), egui::Button::new(tr("Edit")));
                let r = match &why { Some(w) => r.on_disabled_hover_text(w.as_str()), None => r.on_hover_text(tr("Change the text and write it back to the table")) };
                if r.clicked() {
                    self.start_edit(enc);
                    self.focus_edit = true;
                }
                let r = ui.add_enabled(why.is_none(), egui::Button::new(tr("Open diff…")));
                let r = match &why { Some(w) => r.on_disabled_hover_text(w.as_str()),
                    None => r.on_hover_text(tr("Open a .diff or .patch file, see the text before and after its changes, and write them to the table")) };
                if r.clicked() { self.ask = Some(Ask::Diff); self.note = None; }
            }
        });
        if let Some(r) = &self.review {
            ui.horizontal(|ui| {
                ui.label(tr("File"));
                ui.add_enabled_ui(!writing, |ui| {
                    ui.label(tr("Encoding"));
                    egui::ComboBox::from_id_salt("blob_diff_encoding").selected_text(r.enc.label()).height(400.).show_ui(ui, |ui| {
                        for e in Encoding::all() {
                            if ui.selectable_label(e == r.enc, e.label()).clicked() && e != r.enc { again = Some((r.fitting(), Some(e))); }
                        }
                    }).response.on_hover_text(tr("The encoding the diff is read in"));
                    if r.files.len() > 1 {
                        let sel = r.chosen.unwrap_or(0);
                        egui::ComboBox::from_id_salt("blob_diff_file").width(220.).selected_text(&r.files[sel]).show_ui(ui, |ui| {
                            for (k, f) in r.files.iter().enumerate() {
                                if ui.selectable_label(k == sel, f).clicked() && k != sel { again = Some((Some(k), r.enc_chosen.then_some(r.enc))); }
                            }
                        });
                    }
                });
                ui.add(egui::Label::new(RichText::new(&r.name).strong()).truncate());
            });
        }
        if let Some((chosen, diff_enc)) = again {
            // (another file of the diff: the line breaks chosen stay)
            let ends = self.ends.filter(|_| self.encoding == Some(enc) && self.edit.is_some());
            if let Some(r) = self.review.take() {
                let was = (self.edit.take(), self.ends, self.unified);
                self.open_diff(r.name.clone(), r.bytes.clone(), chosen, diff_enc);
                // (no diff when read so: all stays as it was)
                if self.review.is_none() {
                    (self.review, self.encoding) = (Some(r), Some(enc));
                    (self.edit, self.ends, self.unified) = was;
                }
            }
            if let Some(e) = ends.filter(|_| self.edit.is_some()) { self.set_ends(e); }
        }
        self.show_note(ui);
        if self.loaded.as_ref().is_some_and(|l| l.compare) && self.compare_blocker().is_none() {
            self.compare();
            let same = self.loaded.as_ref().is_some_and(|l| l.bytes == self.data);
            if let Some(v) = self.loaded.as_mut().and_then(|l| l.view.as_mut()) {
                if v.same() && !same { ui.label(tr("The lines are the same: only line breaks or the encoding differ.")); }
                diff_view::show(ui, v, None, true);
            }
            return;
        }
        if let Some(r) = &mut self.review {
            match &r.result {
                Err(e) => { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); }
                Ok((0, ..)) => { ui.label(tr("The database has all these changes already.")); }
                Ok((n, moved, skipped)) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(trf!("All the changes fit: {} part(s) of the diff.", n));
                        if *moved > 0 { ui.label(trf!("{} of them at other lines: the source has changed since, elsewhere.", moved)); }
                        if *skipped > 0 {
                            ui.colored_label(ui.visuals().warn_fg_color, trf!("{} more part(s) are in the database already, and were left as they are.", skipped));
                        }
                    });
                }
            }
            if let Some(e) = self.ends.filter(|_| self.unified && self.edit.is_some()) {
                ui.colored_label(ui.visuals().warn_fg_color, trf!("The text has line breaks of more than one kind: Apply writes them all as {}", e.name()));
            }
            diff_view::show(ui, &mut r.view, None, true);
            return;
        }
        // (the same field shows the text and edits it; it moves by pages with PageUp / PageDown)
        let id = egui::Id::unique("blob_text");
        let keys = if ui.ctx().memory(|m| m.has_focus(id)) { ui.ctx().input_mut(crate::app::page_keys) } else { (0, false) };
        let row_h = ui.fonts_mut(|f| f.row_height(&egui::TextStyle::Monospace.resolve(ui.style())));
        if let Some(buf) = &mut self.edit {
            let focus = std::mem::take(&mut self.focus_edit);
            let view_h = ui.available_height();
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                // the whole area takes clicks, however short the text
                let o = egui::TextEdit::multiline(buf).code_editor().id(id).min_size(ui.available_size()).show(ui);
                if focus { o.response.request_focus(); }
                crate::app::page_cursor(ui, id, &o, keys, view_h, row_h);
                crate::app::drag_scroll(ui, &o.response);
            });
            return;
        }
        self.read_text(self.loaded.as_ref().map_or(self.encoding.unwrap_or(enc), |l| l.enc));
        let text = self.text.as_deref().unwrap_or_default();
        if self.loaded.as_ref().map_or(self.data.len(), |l| l.bytes.len()) > TEXT_CAP { ui.weak(trf!("The first {} as text.", size_text(TEXT_CAP as u64))); }
        let view_h = ui.available_height();
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let o = egui::TextEdit::multiline(&mut &*text).code_editor().id(id).min_size(ui.available_size()).show(ui);
            crate::app::page_cursor(ui, id, &o, keys, view_h, row_h);
            crate::app::drag_scroll(ui, &o.response);
        });
    }

    fn image(&mut self, ui: &mut egui::Ui) {
        if !self.complete() && self.loaded.is_none() { ui.weak(tr("Reading…")); return; }
        let data = self.loaded.as_ref().map_or(&self.data, |l| &l.bytes);
        let img = self.image.get_or_insert_with(|| decode(ui.ctx(), data));
        match img {
            Err(e) => { ui.colored_label(ui.visuals().error_fg_color, trf!("Not shown: {}", e)); }
            Ok((tex, [w, h])) => {
                ui.weak(trf!("{} × {} pixels", w, h));
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    let size = tex.resolution_vec2();
                    let scale = (ui.available_width() / size.x).min(1.);
                    ui.add(egui::Image::new(&*tex).fit_to_exact_size(size * scale));
                });
            }
        }
    }
}

/// An image's texture (scaled down to IMAGE_MAX when larger) and its own size in pixels.
fn decode(ctx: &egui::Context, data: &[u8]) -> Result<(egui::TextureHandle, [usize; 2]), String> {
    let img = image::load_from_memory(data).map_err(|e| e.to_string())?;
    let size = [img.width() as usize, img.height() as usize];
    let img = if img.width() > IMAGE_MAX || img.height() > IMAGE_MAX { img.thumbnail(IMAGE_MAX, IMAGE_MAX) } else { img };
    let rgba = img.to_rgba8();
    let color = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Ok((ctx.load_texture("blob_image", color, egui::TextureOptions::LINEAR), size))
}

/// One line of the hex view: offset, 16 bytes in hex, and the same bytes as characters.
fn hex_line(data: &[u8], at: usize) -> String {
    let bytes = &data[at..(at + 16).min(data.len())];
    let mut s = format!("{at:08X}  ");
    for i in 0..16 {
        match bytes.get(i) { Some(b) => s += &format!("{b:02X} "), None => s += "   " }
        if i == 7 { s.push(' '); }
    }
    s.push(' ');
    s.extend(bytes.iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '·' }));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_kinds() {
        assert_eq!(kind(b"\x89PNG\r\n\x1a\n....").ext, "png");
        assert_eq!(kind(b"\xff\xd8\xff\xe0").ext, "jpg");
        assert_eq!(kind(b"%PDF-1.7").ext, "pdf");
        assert_eq!(kind(b"PK\x03\x04").ext, "zip");
        assert_eq!(kind("Привіт, світе\n".as_bytes()).ext, "txt");
        assert_eq!(kind(b"  {\"a\": 1}").ext, "json");
        assert_eq!(kind(b"\x00\x01\x02").ext, "bin");
        // text cut in the middle of a character
        assert!(kind(&"абв".as_bytes()[..5]).text);
    }

    #[test]
    fn windows_1251() {
        // "Звіт: їжак, ґанок, Єва № 5" in Windows-1251
        let b = b"\xc7\xe2\xb3\xf2: \xbf\xe6\xe0\xea, \xb4\xe0\xed\xee\xea, \xaa\xe2\xe0 \xb9 5";
        let cp1251 = Encoding::named("Windows-1251");
        assert_eq!(cp1251.decode(b), "Звіт: їжак, ґанок, Єва № 5");
        assert_eq!(cp1251.encode("Звіт: їжак, ґанок, Єва № 5").unwrap(), b);
        assert_eq!(kind(b).name, "Text (8-bit)");
        assert_eq!(Encoding::guess(b, None), cp1251);
        assert_eq!(Encoding::guess("Звіт".as_bytes(), None), Encoding::UTF8);
        // a default encoding is used for 8-bit text, not for UTF-8 or text with a byte order mark
        let koi8 = Encoding::named("KOI8-U");
        assert_eq!(Encoding::guess(b, Some(koi8)), koi8);
        assert_eq!(Encoding::guess("Звіт".as_bytes(), Some(koi8)), Encoding::UTF8);
        assert_eq!(Encoding::guess(b"\xff\xfeO\x00", Some(koi8)), Encoding::named("UTF-16 LE"));
        assert_eq!((Encoding::from_name("KOI8-U"), Encoding::from_name("nope")), (Some(koi8), None));
        assert_eq!(koi8.name(), "KOI8-U");
        // binary with high bytes is not taken for text
        assert_eq!(kind(&[0x80, 0x85, 0x90, 0x99, 0xc0, 0x00]).name, "Binary data");
    }

    #[test]
    fn european_encodings() {
        let cz = "Žluťoučký kůň úpěl ďábelské ódy";
        let cp1250 = Encoding::named("Windows-1250");
        let bytes = cp1250.encode(cz).unwrap();
        assert_eq!(bytes.len(), cz.chars().count());
        assert_eq!(cp1250.decode(&bytes), cz);
        assert_eq!(Encoding::guess(&bytes, None), Encoding::named("Windows-1252"), "8-bit text: Western European first");
        assert_eq!(Encoding::guess(&bytes, Some(cp1250)), cp1250);
        // Cyrillic with some Latin words is still Windows-1251
        let mixed = Encoding::named("Windows-1251").encode("Таблиця EMP: зарплата SAL у гривнях").unwrap();
        assert_eq!(Encoding::guess(&mixed, None), Encoding::named("Windows-1251"));
        let de = Encoding::named("ISO-8859-15");
        assert_eq!(de.decode(&de.encode("Grüße, 10 €").unwrap()), "Grüße, 10 €");
        // UTF-16 with its byte order mark
        let le = Encoding::named("UTF-16 LE");
        let b = le.encode("\u{feff}Ok").unwrap();
        assert_eq!(b, b"\xff\xfeO\x00k\x00");
        assert_eq!((Encoding::guess(&b, None), le.decode(&b).as_str()), (le, "\u{feff}Ok"));
        // a character the encoding has no code for
        let e = Encoding::named("Windows-1252").encode("Привіт").unwrap_err();
        assert!(e.contains("“П”") && e.contains("U+041F"), "{e}");
        assert_eq!(Encoding::all().count(), 20);
    }

    #[test]
    fn hex_lines() {
        let d: Vec<u8> = (0x41..0x53).collect();
        assert_eq!(hex_line(&d, 0), "00000000  41 42 43 44 45 46 47 48  49 4A 4B 4C 4D 4E 4F 50  ABCDEFGHIJKLMNOP");
        assert_eq!(hex_line(&d, 16), format!("00000010  51 52 {} QR", " ".repeat(3 * 14 + 1)));
    }

    #[test]
    fn clob_text() {
        let mut v = BlobView::new_text(3, 0, 1, "NOTES".into(), Some("Рядок 1\r\nРядок 2".into()), Ok(("T".into(), "NOTES".into(), vec![])));
        assert!(v.next_read().is_none(), "nothing to read: the grid has the text");
        v.write = Some(Encoding::UTF8.encode("Новий текст").unwrap());
        let req = v.take_write(true).unwrap();
        assert!(req.clob && req.data == "Новий текст".as_bytes());
        v.written(Ok(LobWritten { size: 11, open_tx: false }));
        assert_eq!(v.clob_text().as_deref(), Some("Новий текст"));
        assert!(v.complete());
        assert_eq!(BlobView::new(1, 0, 0, "B".into(), Some(5), Err("x"), None).clob_text(), None);
    }

    #[test]
    fn line_breaks() {
        use LineEnds::*;
        for (text, ends) in [("a\r\nb\r\n", Some(CrLf)), ("a\nb", Some(Lf)), ("a\rb\r", Some(Cr)), ("ab", Some(Lf)), ("", Some(Lf)),
            ("a\r\nb\nc", None), ("a\rb\nc", None), ("a\r\r\nb", None)] {
            assert_eq!(LineEnds::of(text), ends, "{text:?}");
        }
        for (e, t) in [(CrLf, "a\r\nb\r\nc\r\n"), (Lf, "a\nb\nc\n"), (Cr, "a\rb\rc\r")] {
            assert_eq!(e.write("a\rb\nc\r\n"), t);
            assert_eq!(e.write(t), t);
        }
    }

    #[test]
    fn line_breaks_are_kept_or_changed() {
        let view = |text: &str| BlobView::new_text(3, 0, 1, "NOTES".into(), Some(text.into()), Ok(("T".into(), "NOTES".into(), vec![])));
        let utf8 = Encoding::UTF8;
        // kept, whichever they are; edited with plain ones
        for t in ["a\r\nb", "a\nb", "a\rb"] {
            let mut v = view(t);
            egui::__run_test_ui(|ui| v.body(ui));
            assert_eq!(v.breaks, LineEnds::of(t));
            v.start_edit(utf8);
            assert_eq!((v.edit.as_deref(), v.edited_text().as_deref()), (Some("a\nb"), Some(t)));
            egui::__run_test_ui(|ui| v.body(ui));
        }
        // a text with lone \r is shown in lines
        let mut v = view("a\rb");
        v.read_text(utf8);
        assert_eq!(v.text.as_deref(), Some("a\nb"));
        // others chosen, and changed again
        v.start_edit(utf8);
        for (e, t) in [(LineEnds::CrLf, "a\r\nb"), (LineEnds::Lf, "a\nb"), (LineEnds::Cr, "a\rb")] {
            v.set_ends(e);
            assert_eq!(v.edited_text().as_deref(), Some(t));
        }
        // of more than one kind: as they are, until one is chosen for all
        let mixed = "a\r\nb\nc\rd";
        let mut v = view(mixed);
        egui::__run_test_ui(|ui| v.body(ui));
        assert_eq!(v.breaks, None);
        v.start_edit(utf8);
        egui::__run_test_ui(|ui| v.body(ui));
        assert_eq!(v.edited_text().as_deref(), Some(mixed));
        v.set_ends(LineEnds::CrLf);
        assert_eq!((v.edit.as_deref(), v.edited_text().as_deref()), (Some("a\nb\nc\nd"), Some("a\r\nb\r\nc\r\nd")));
        // a diff's changes: with the text's line breaks, or the most frequent ones
        let d = "--- x\n+++ x\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";
        for (text, new, unified) in [("a\rb\rc\r", "a\rB\rc\r", false), ("a\r\nb\nc\n", "a\nB\nc\n", true), ("a\r\nb\r\nc\n", "a\r\nB\r\nc\r\n", true),
            ("a\nb\nc\nd\re\n", "a\nB\nc\nd\re\n", false)] {
            let mut v = view(text);
            v.diff_opened("p.diff".into(), d.into());
            assert_eq!((v.edited_text().as_deref(), v.unified), (Some(new), unified), "{text:?}");
            egui::__run_test_ui(|ui| v.body(ui));
        }
        // a \r\n cut in two at the end of the part shown is still one
        let mut v = view(&format!("a\r\n{}\r\nb", "x".repeat(TEXT_CAP - 4)));
        v.read_text(utf8);
        assert_eq!(v.breaks, Some(LineEnds::CrLf));
    }

    #[test]
    fn a_diff_is_applied() {
        let cp1251 = Encoding::named("Windows-1251");
        let data = cp1251.encode("рядок 1\r\nціна 5\r\nрядок 3\r\n").unwrap();
        let mut v = BlobView::new(1, 0, 0, "B".into(), Some(data.len() as u64), Ok(("T".into(), "B".into(), vec![])), None);
        v.chunk(Ok(LobChunk { size: data.len() as u64, data }));
        v.encoding = Some(cp1251);
        // in the field's encoding, of two files: the second one fits
        let d = "--- x\n+++ x\n@@ -1 +1 @@\n-a\n+b\n--- y\n+++ y\n@@ -1,3 +1,4 @@\n рядок 1\n-ціна 5\n+ціна 6\n+знижка\n рядок 3\n";
        v.diff_opened("p.diff".into(), cp1251.encode(d).unwrap());
        let r = v.review.as_ref().unwrap();
        assert_eq!((r.files.len(), r.chosen, &r.result), (2, Some(1), &Ok((1, 0, 0))));
        assert_eq!((v.edit.as_deref(), v.ends), (Some("рядок 1\nціна 6\nзнижка\nрядок 3\n"), Some(LineEnds::CrLf)));
        egui::__run_test_ui(|ui| v.text(ui));
        // the other file does not fit: nothing to write
        v.open_diff("p.diff".into(), d.into(), Some(0), None);
        assert!(v.review.as_ref().unwrap().result.is_err() && v.edit.is_none());
        egui::__run_test_ui(|ui| v.text(ui));
        // written: the diff is done with, and has nothing more to change
        v.diff_opened("p.diff".into(), d.into());
        v.writing = Some(cp1251.encode(&v.edited_text().unwrap()).unwrap());
        let size = v.writing.as_ref().unwrap().len() as u64;
        v.written(Ok(LobWritten { size, open_tx: false }));
        assert!(v.review.is_none() && v.edit.is_none());
        v.diff_opened("p.diff".into(), d.into());
        assert_eq!((v.edit.as_deref(), &v.review.as_ref().unwrap().result), (None, &Ok((0, 0, 1))));
        // not a diff; and an edit is not lost to one
        v.diff_opened("p.txt".into(), b"abc".to_vec());
        assert!(v.review.is_none() && matches!(v.note, Some(Err(_))));
        v.edit = Some("mine".into());
        v.diff_opened("p.diff".into(), d.into());
        assert!(v.review.is_none() && v.edit.as_deref() == Some("mine"));
    }

    #[test]
    fn a_file_is_put_in_the_field() {
        let cp1251 = Encoding::named("Windows-1251");
        let target = || Ok(("T".into(), "B".into(), vec![]));
        let done = |v: &mut BlobView| {
            let req = v.take_write(false).unwrap();
            v.written(Ok(LobWritten { size: req.data.len() as u64, open_tx: true }));
            assert!(v.loaded.is_none() && !v.null);
            req.data
        };
        let apply = |v: &mut BlobView| v.write = Some(v.file_value(None).unwrap());
        // a NULL BLOB: nothing to read; an image, shown and written as it is
        let mut v = BlobView::new(1, 0, 0, "B".into(), None, target(), None);
        assert!(v.next_read().is_none());
        egui::__run_test_ui(|ui| v.body(ui));
        v.file_opened("a.gif".into(), b"GIF89a....".to_vec());
        assert!(v.mode == Some(Mode::Image) && v.compare_blocker().is_some());
        egui::__run_test_ui(|ui| v.body(ui));
        apply(&mut v);
        assert_eq!(done(&mut v), b"GIF89a....");
        // a text over a text: the field's in Windows-1251, the file's in UTF-8
        let old = cp1251.encode("ціна 5\r\nціна 6\r\n").unwrap();
        let mut v = BlobView::new(1, 0, 0, "B".into(), Some(old.len() as u64), target(), None);
        assert!(v.next_read().is_some());
        v.file_opened("a.txt".into(), "ціна 5\nціна 7\n".into());
        assert_eq!(v.compare_blocker().as_deref(), Some("Reading…"));
        // the write waits for the part being read, which is of the old value
        apply(&mut v);
        assert!(v.take_write(false).is_none() && v.next_read().is_none());
        v.write = None;
        v.chunk(Ok(LobChunk { size: old.len() as u64, data: old.clone() }));
        v.encoding = Some(cp1251);
        assert_eq!((v.compare_blocker(), v.other_encoding()), (None, Some([cp1251, Encoding::UTF8])));
        v.loaded.as_mut().unwrap().compare = true;
        egui::__run_test_ui(|ui| v.body(ui));
        assert!(!v.loaded.as_ref().unwrap().view.as_ref().unwrap().same());
        // left as it is
        v.discard_file();
        assert_eq!((v.data.clone(), v.loaded.is_none()), (old, true));
        // the same lines with other line breaks, in the field's encoding
        v.file_opened("b.txt".into(), cp1251.encode("ціна 5\nціна 6\n").unwrap());
        assert_eq!(v.other_encoding(), None);
        v.compare();
        assert!(v.loaded.as_ref().unwrap().view.as_ref().unwrap().same());
        apply(&mut v);
        assert_eq!((done(&mut v), v.encoding), (cp1251.encode("ціна 5\nціна 6\n").unwrap(), Some(cp1251)));
        // a CLOB gets the text, without a byte order mark; only a text
        let mut v = BlobView::new_text(1, 0, 0, "C".into(), None, target());
        egui::__run_test_ui(|ui| v.body(ui));
        v.file_opened("a.bin".into(), vec![0, 1, 2]);
        assert!(v.loaded.is_none() && v.note.is_some());
        v.file_opened("a.txt".into(), b"\xff\xfea\x00\x56\x04".to_vec());
        apply(&mut v);
        assert_eq!(done(&mut v), "aі".as_bytes());
        assert_eq!((v.clob_text().as_deref(), v.encoding), (Some("aі"), Some(Encoding::UTF8)));
        // an edit is not lost to a file
        v.edit = Some("mine".into());
        v.file_opened("a.txt".into(), b"x".to_vec());
        assert!(v.loaded.is_none());
    }

    /// A BLOB's window with this value, all of it read, in this encoding.
    fn blob(data: &[u8], enc: Encoding) -> BlobView {
        let mut v = BlobView::new(1, 0, 0, "B".into(), Some(data.len() as u64), Ok(("T".into(), "B".into(), vec![])), None);
        if !data.is_empty() { v.chunk(Ok(LobChunk { size: data.len() as u64, data: data.to_vec() })); }
        v.encoding = Some(enc);
        v
    }

    /// Apply, with the answer to its question (whether the file's encoding and line breaks are taken), if it asks: what it
    /// asks about, and the bytes written.
    fn applied(v: &mut BlobView, file_enc: bool, file_ends: bool) -> (Option<[&'static str; 2]>, Option<[&'static str; 2]>, Vec<u8>) {
        v.apply();
        let (mut enc, mut ends) = (None, None);
        if let Some(q) = &mut v.question {
            assert!(!q.file_enc && !q.file_ends, "the field's are kept unless others are chosen");
            enc = q.enc.map(|e| e.map(Encoding::name));
            ends = q.ends.map(|(o, f)| [o.name(), f.map_or("mixed", LineEnds::name)]);
            (q.file_enc, q.file_ends) = (file_enc, file_ends);
            egui::__run_test_ctx(|ctx| v.show(ctx));
            assert!(v.write.is_none(), "nothing is written before the answer");
            v.answered();
        }
        let data = v.take_write(true).map(|r| r.data).unwrap_or_default();
        v.written(Ok(LobWritten { size: data.len() as u64, open_tx: false }));
        (enc, ends, data)
    }

    #[test]
    fn a_file_asks_what_to_keep() {
        let (utf8, cp1251, utf16) = (Encoding::UTF8, Encoding::named("Windows-1251"), Encoding::named("UTF-16 LE"));
        let field = cp1251.encode("ціна 5\r\nціна 6\r\n").unwrap();
        let file = "ціна 7\nціна 8\n";
        let both = (Some(["Windows-1251", "UTF-8"]), Some(["CRLF", "LF"]));
        // all four answers; the window then reads the text as it was written
        for (e, l, enc, text) in [(false, false, cp1251, "ціна 7\r\nціна 8\r\n"), (true, true, utf8, file), (false, true, cp1251, file),
            (true, false, utf8, "ціна 7\r\nціна 8\r\n")] {
            let mut v = blob(&field, cp1251);
            v.file_opened("a.txt".into(), file.into());
            let (qe, ql, data) = applied(&mut v, e, l);
            assert_eq!(((qe, ql), data), (both, enc.encode(text).unwrap()));
            assert_eq!((v.encoding, v.loaded.is_none(), v.question.is_none()), (Some(enc), true, true));
        }
        // nothing differs, or there is nothing to keep: no question, and the file's own bytes
        let mixed = cp1251.encode("і\r\nі\n").unwrap();
        for (field, enc, file) in [(&field[..], cp1251, cp1251.encode("ціна 9\r\n").unwrap()), (b"", utf8, file.into()), (b"abc", utf8, field.clone()),
            (&mixed, cp1251, cp1251.encode("ї\nї").unwrap()), (&field, cp1251, b"one line".to_vec()), (&field, cp1251, b"\x89PNG\r\n\x1a\n..".to_vec())] {
            let mut v = blob(field, enc);
            v.file_opened("a".into(), file.clone());
            assert_eq!(applied(&mut v, false, false), (None, None, file));
        }
        // a file with line breaks of more than one kind; and one byte order mark or none, as the field has
        let mut v = blob(&utf16.encode("\u{feff}а\nб").unwrap(), utf16);
        v.file_opened("a".into(), "\u{feff}в\r\nг\nґ".into());
        assert_eq!(applied(&mut v, false, false), (Some(["UTF-16 LE", "UTF-8"]), Some(["LF", "mixed"]), utf16.encode("\u{feff}в\nг\nґ").unwrap()));
        let mut v = blob(&field, cp1251);
        v.file_opened("a".into(), utf16.encode("\u{feff}в\r\n").unwrap());
        assert_eq!(applied(&mut v, false, false), (Some(["Windows-1251", "UTF-16 LE"]), None, cp1251.encode("в\r\n").unwrap()));
        // ASCII alone is not the same in UTF-16
        let mut v = blob(&utf16.encode("\u{feff}a").unwrap(), utf16);
        v.file_opened("a".into(), b"b".to_vec());
        assert_eq!(applied(&mut v, false, false), (Some(["UTF-16 LE", "UTF-8"]), None, utf16.encode("\u{feff}b").unwrap()));
        // a character the field's encoding does not have: said in the question, which takes the other answer
        let mut v = blob(&field, cp1251);
        v.file_opened("a".into(), "日本\r\n".into());
        v.apply();
        v.answered();
        assert!(v.write.is_none() && v.question.as_ref().unwrap().error.as_ref().unwrap().contains("U+65E5"));
        egui::__run_test_ctx(|ctx| v.show(ctx));
        v.question.as_mut().unwrap().file_enc = true;
        v.answered();
        assert_eq!(v.take_write(true).unwrap().data, "日本\r\n".as_bytes());
        // bytes the encoding chosen for the file does not have are not written as something else
        let mut v = blob(&field, cp1251);
        v.file_opened("a".into(), cp1251.encode("ї\n").unwrap());
        v.loaded.as_mut().unwrap().enc = utf8;
        v.apply();
        v.answered();
        assert!(v.write.is_none() && v.question.as_ref().unwrap().error.is_some());
        // a CLOB: only the line breaks
        let clob = |t: &str| BlobView::new_text(3, 0, 1, "C".into(), Some(t.into()), Ok(("T".into(), "C".into(), vec![])));
        for (l, text) in [(false, "ціна 7\r\n"), (true, "ціна 7\n")] {
            let mut v = clob("ціна 5\r\n");
            v.file_opened("a.txt".into(), cp1251.encode("ціна 7\n").unwrap());
            assert_eq!(applied(&mut v, false, l), (None, Some(["CRLF", "LF"]), text.into()));
        }
    }

    #[test]
    fn a_diff_asks_what_to_keep() {
        let (utf8, cp1251, utf16) = (Encoding::UTF8, Encoding::named("Windows-1251"), Encoding::named("UTF-16 LE"));
        let field = cp1251.encode("ціна 5\r\nціна 6\r\n").unwrap();
        let d = "--- a\n+++ b\n@@ -1,2 +1,2 @@\n ціна 5\n-ціна 6\n+ціна 7\n";
        let new = "ціна 5\r\nціна 7\r\n";
        let lf = "ціна 5\nціна 7\n";
        let both = (Some(["Windows-1251", "UTF-8"]), Some(["CRLF", "LF"]));
        for (e, l, enc, text) in [(false, false, cp1251, new), (true, true, utf8, lf), (false, true, cp1251, lf), (true, false, utf8, new)] {
            let mut v = blob(&field, cp1251);
            v.diff_opened("p.diff".into(), d.into());
            let (qe, ql, data) = applied(&mut v, e, l);
            assert_eq!(((qe, ql), data), (both, enc.encode(text).unwrap()));
            assert_eq!((v.encoding, v.review.is_none(), v.edit.is_none()), (Some(enc), true, true));
        }
        // the diff's as the field's: no question (a git diff ends its own lines with \n)
        let git = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n ціна 5\r\n-ціна 6\r\n+ціна 7\r\n";
        let mut v = blob(&field, cp1251);
        v.diff_opened("p.diff".into(), cp1251.encode(git).unwrap());
        assert_eq!(applied(&mut v, false, false), (None, None, cp1251.encode(new).unwrap()));
        // line breaks chosen in the window are not asked about again
        let mut v = blob(&field, cp1251);
        v.diff_opened("p.diff".into(), cp1251.encode(d).unwrap());
        v.set_ends(LineEnds::Cr);
        assert_eq!(applied(&mut v, false, false), (None, None, cp1251.encode("ціна 5\rціна 7\r").unwrap()));
        // in UTF-16 (as PowerShell writes it), and that taken for the text: with a byte order mark
        let mut v = blob(&field, cp1251);
        v.diff_opened("p.diff".into(), utf16.encode(&format!("\u{feff}{}", d.replace('\n', "\r\n"))).unwrap());
        assert_eq!(applied(&mut v, true, false), (Some(["Windows-1251", "UTF-16 LE"]), None, utf16.encode(&format!("\u{feff}{new}")).unwrap()));
        // a diff for a CLOB in an 8-bit encoding
        let mut v = BlobView::new_text(3, 0, 1, "C".into(), Some("ціна 5\nціна 6\n".into()), Ok(("T".into(), "C".into(), vec![])));
        v.diff_opened("p.diff".into(), cp1251.encode(d).unwrap());
        assert_eq!(applied(&mut v, false, false), (None, None, lf.into()));
        // read in another encoding it does not fit; it is not a diff in UTF-16; it stays when the field is read in another one
        let mut v = blob(&field, cp1251);
        v.diff_opened("p.diff".into(), d.into());
        v.open_diff("p.diff".into(), d.into(), None, Some(Encoding::named("KOI8-U")));
        let r = v.review.as_ref().unwrap();
        assert!(r.result.is_err() && r.enc_chosen && r.fitting().is_none() && v.edit.is_none());
        egui::__run_test_ui(|ui| v.body(ui));
    }

    #[test]
    fn the_line_breaks_of_a_diff() {
        let of = LineEnds::of_diff;
        assert_eq!(of("--- a\n+++ b\n@@ -1 +1 @@\n-a\n+b\n"), Some(LineEnds::Lf));
        assert_eq!(of("--- a\r\n+++ b\r\n@@ -1 +1 @@\r\n-a\r\n+b\r\n"), Some(LineEnds::CrLf));
        assert_eq!(of("--- a\r+++ b\r@@ -1 +1 @@\r-a\r+b\r"), Some(LineEnds::Cr));
        // git's own lines, also between two files, and a mail's; a removed SQL comment; the lines it removes do not count
        assert_eq!(of(" x | 2 +-\n--- a\n+++ b\n@@ -1,2 +1,2 @@\n x\r\n--- c\n\r\n+b\r\n--- c\n+++ d\n@@ -1 +1 @@\n+b\r\n"), Some(LineEnds::CrLf));
        assert_eq!(of("@@ -1 +1 @@\n-a\r\n+a\n"), Some(LineEnds::Lf));
        assert_eq!(of("@@ -1,2 +1,2 @@\n a\r\n+a\n"), None);
    }

    #[test]
    fn eight_bit_text_far_in() {
        let cp1251 = Encoding::named("Windows-1251");
        let mut b = vec![b'x'; SAMPLE + 100];
        b.extend(cp1251.encode(" кінець тексту").unwrap());
        assert_eq!(Encoding::guess(&b, None), cp1251);
        b.truncate(SAMPLE + 100);
        assert_eq!(Encoding::guess(&b, None), Encoding::UTF8);
        b.extend(" кінець".as_bytes());
        assert_eq!(Encoding::guess(&b, None), Encoding::UTF8);
        // a byte order mark is not a character an 8-bit encoding lacks
        assert_eq!(cp1251.encode("\u{feff}ї").unwrap(), b"\xbf");
    }

    #[test]
    fn reads_in_parts_up_to_the_cap() {
        let mut v = BlobView::new(7, 2, 1, "PHOTO".into(), Some(VIEW_CAP + 10), Err("read-only"), None);
        let r = v.next_read().unwrap();
        assert_eq!((r.cursor, r.row, r.col, r.offset, r.len), (7, 2, 1, 0, CHUNK));
        assert!(v.next_read().is_none(), "one request at a time");
        v.chunk(Ok(LobChunk { size: VIEW_CAP + 10, data: vec![0; CHUNK] }));
        assert_eq!(v.next_read().unwrap().offset, CHUNK as u64);
        v.chunk(Ok(LobChunk { size: VIEW_CAP + 10, data: vec![0; VIEW_CAP as usize - CHUNK] }));
        assert!(v.next_read().is_none(), "enough to view");
        v.save = true;
        assert_eq!(v.next_read().unwrap().len, 10);
        assert!(v.take_save().is_none());
        v.chunk(Ok(LobChunk { size: VIEW_CAP + 10, data: vec![0; 10] }));
        let (name, bytes) = v.take_save().unwrap();
        assert_eq!((name.as_str(), bytes.len() as u64), ("photo_3.bin", VIEW_CAP + 10));
    }
}
