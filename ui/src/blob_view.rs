//! The BLOB viewer: a window with one BLOB cell of a result, read from the database in parts, shown as hex, as text
//! or as an image, and saved to a file.
use crate::i18n::{tr, trf};
use common::{LobChunk, LobReq};
use eframe::egui::{self, RichText};

/// Bytes read per request.
const CHUNK: usize = 1 << 20;
/// Read for viewing at most this much; Save reads the rest.
pub const VIEW_CAP: u64 = 16 << 20;
/// The text view shows at most this much.
const TEXT_CAP: usize = 1 << 20;
/// Images are scaled down to fit this size (the largest texture a GPU surely takes is 8192).
const IMAGE_MAX: u32 = 4096;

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
    if data.is_empty() { return Kind { name: "Empty", ext: "bin", image: false, text: false }; }
    let head = &data[..data.len().min(64 << 10)];
    let utf8 = match std::str::from_utf8(head) {
        Ok(_) => true,
        // cut in the middle of a character by the sample's end
        Err(e) => e.error_len().is_none() && e.valid_up_to() + 4 > head.len(),
    };
    if utf8 && !head.iter().any(|&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c)) {
        let t = String::from_utf8_lossy(head);
        let t = t.trim_start_matches('\u{feff}').trim_start();
        let (name, ext) = if t.starts_with("<?xml") { ("XML text", "xml") }
            else if t.starts_with('{') || t.starts_with('[') { ("JSON text", "json") }
            else { ("Text (UTF-8)", "txt") };
        return Kind { name, ext, image: false, text: true };
    }
    k("Binary data", "bin", false)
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
    /// Read all of it, then hand it over to be saved.
    save: bool,
    text: Option<String>,
    image: Option<Result<(egui::TextureHandle, [usize; 2]), String>>,
    /// Set when the window is closed.
    pub closed: bool,
}

impl BlobView {
    pub fn new(cursor: u64, row: usize, col: usize, column: String, size: u64) -> Self {
        Self { cursor, row, col, column, size, data: vec![], busy: false, error: None, mode: None, save: false, text: None,
            image: None, closed: false }
    }

    /// Whether all of the BLOB has been read.
    fn complete(&self) -> bool { self.data.len() as u64 >= self.size }

    /// The next part to read, if one is needed (for viewing up to VIEW_CAP; all of it to save).
    pub fn next_read(&mut self) -> Option<LobReq> {
        if self.busy || self.error.is_some() { return None; }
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
                self.text = None;
                if self.complete() { self.image = None; }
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
        if !open { self.closed = true; }
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        let k = kind(&self.data);
        let have = self.data.len() as u64;
        if self.mode.is_none() && (have > 0 || self.complete()) {
            self.mode = Some(if k.image && self.size <= VIEW_CAP { Mode::Image } else if k.text { Mode::Text } else { Mode::Hex });
        }
        ui.horizontal(|ui| {
            ui.strong(if have == 0 && !self.complete() { tr("Reading…") } else { tr(k.name) });
            ui.label(format!("· {}", size_text(self.size)));
            if self.busy {
                ui.spinner();
                ui.weak(trf!("{} read", size_text(have)));
            }
        });
        if let Some(e) = &self.error { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::tr_msg(e)); }
        ui.horizontal(|ui| {
            let mut mode = self.mode.unwrap_or(Mode::Hex);
            ui.selectable_value(&mut mode, Mode::Hex, tr("Hex"));
            ui.selectable_value(&mut mode, Mode::Text, tr("Text"));
            if k.image { ui.selectable_value(&mut mode, Mode::Image, tr("Image")); }
            if self.mode.is_some() { self.mode = Some(mode); }
            ui.separator();
            let saving = self.save && !self.complete();
            if ui.add_enabled(!saving && self.error.is_none(), egui::Button::new(tr("Save to file…")))
                .on_hover_text(tr("Write the whole value to a file")).clicked() {
                self.save = true;
            }
            if saving { ui.weak(tr("Reading all of it to save…")); }
        });
        if self.size > VIEW_CAP {
            ui.weak(trf!("Only the first {} are shown; Save to file writes all of it.", size_text(VIEW_CAP)));
        }
        ui.separator();
        match self.mode {
            None => {}
            Some(Mode::Hex) => self.hex(ui),
            Some(Mode::Text) => self.text(ui),
            Some(Mode::Image) => self.image(ui),
        }
    }

    fn hex(&self, ui: &mut egui::Ui) {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let rows = self.data.len().div_ceil(16);
        egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, row_h, rows, |ui, range| {
            for r in range {
                ui.add(egui::Label::new(RichText::new(hex_line(&self.data, r * 16)).monospace()).extend());
            }
        });
    }

    fn text(&mut self, ui: &mut egui::Ui) {
        let data = &self.data;
        let text = self.text.get_or_insert_with(|| {
            let mut t = String::from_utf8_lossy(&data[..data.len().min(TEXT_CAP)]).into_owned();
            if data.len() > TEXT_CAP { t += &format!("\n\n{}", tr("[the rest is not shown]")); }
            t
        });
        if self.data.len() > TEXT_CAP { ui.weak(trf!("The first {} as text.", size_text(TEXT_CAP as u64))); }
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut text.as_str()).code_editor().desired_width(f32::INFINITY));
        });
    }

    fn image(&mut self, ui: &mut egui::Ui) {
        if !self.complete() { ui.weak(tr("Reading…")); return; }
        let data = &self.data;
        let img = self.image.get_or_insert_with(|| decode(ui.ctx(), data));
        match img {
            Err(e) => { ui.colored_label(ui.visuals().error_fg_color, trf!("Not shown: {}", e)); }
            Ok((tex, [w, h])) => {
                ui.weak(trf!("{} × {} pixels", w, h));
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    let size = tex.size_vec2();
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
    fn hex_lines() {
        let d: Vec<u8> = (0x41..0x53).collect();
        assert_eq!(hex_line(&d, 0), "00000000  41 42 43 44 45 46 47 48  49 4A 4B 4C 4D 4E 4F 50  ABCDEFGHIJKLMNOP");
        assert_eq!(hex_line(&d, 16), format!("00000010  51 52 {} QR", " ".repeat(3 * 14 + 1)));
    }

    #[test]
    fn reads_in_parts_up_to_the_cap() {
        let mut v = BlobView::new(7, 2, 1, "PHOTO".into(), VIEW_CAP + 10);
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
