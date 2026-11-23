//! The Settings window: the interface language, rows to fetch, the BLOB viewer's text encoding and regional formats for the data grid, and the Oracle session language.
use crate::i18n::{tr, trf};
use common::regional::{nls_for_locale, ColKind, Preset, Regional, NLS_LANGUAGES, NLS_TERRITORIES};
use crate::blob_view::Encoding;
use eframe::egui::{self, RichText};

#[derive(Default)]
pub struct Settings {
    pub open: bool,
}

/// A sample shown under the fields, in the formats being edited.
const SAMPLE_DATE: &str = "2026-11-20 14:05:09";
const SAMPLE_TS: &str = "2026-11-20 09:30:00.250";
const SAMPLE_NUM: &str = "-1234567.89";

impl Settings {
    /// Shows the window; returns true when the formats changed.
    pub fn show(&mut self, ctx: &egui::Context, regional: &mut Regional, page_size: &mut usize, blob_encoding: &mut String,
        locale: Option<&str>) -> bool {
        if !self.open { return false; }
        let before = regional.clone();
        let mut close = false;
        let m = egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(440.);
            ui.label(RichText::new(tr("Settings")).size(20.).strong());
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Interface language")).strong());
                let now = crate::i18n::current();
                egui::ComboBox::from_id_salt("ui_lang").selected_text(now.name()).show_ui(ui, |ui| {
                    for l in crate::i18n::Lang::ALL {
                        if ui.selectable_label(now == l, l.name()).clicked() { crate::i18n::set(l); }
                    }
                });
            });
            ui.add_space(6.);
            ui.separator();
            ui.label(RichText::new(tr("Data grid")).strong());
            ui.horizontal(|ui| {
                ui.label(tr("Rows to fetch"));
                ui.add(egui::DragValue::new(page_size).range(10..=crate::app::FETCH_ALL_CAP).speed(10));
                if ui.small_button(tr("Default")).on_hover_text(trf!("{} rows", crate::app::DEFAULT_PAGE_SIZE)).clicked() { *page_size = crate::app::DEFAULT_PAGE_SIZE; }
            });
            ui.label(RichText::new(tr("How many rows a query returns at first, and per \"Fetch next\". \
                Also set as \"Page size\" on the result bar.")).color(note_color(ui)));
            ui.horizontal(|ui| {
                ui.label(tr("BLOB text encoding"));
                let now = Encoding::from_name(blob_encoding);
                let auto = tr("Automatic");
                egui::ComboBox::from_id_salt("blob_encoding_default").width(260.).height(400.)
                    .selected_text(now.map_or(auto.to_string(), Encoding::label)).show_ui(ui, |ui| {
                        if ui.selectable_label(now.is_none(), auto).clicked() { blob_encoding.clear(); }
                        for e in Encoding::all() {
                            if ui.selectable_label(now == Some(e), e.label()).clicked() { *blob_encoding = e.name().to_string(); }
                        }
                    });
            });
            ui.label(RichText::new(tr("For BLOB texts that are not UTF-8 (UTF-8, and UTF-16 with a byte order mark, are \
                recognised). Automatic: Windows-1251 for Cyrillic text, otherwise Windows-1252.")).color(note_color(ui)));
            ui.add_space(6.);
            ui.separator();
            ui.label(RichText::new(tr("Regional formats")).strong());
            ui.label(RichText::new(tr("How dates, times and numbers are shown in the data grid. Values are edited, \
                saved and copied as CSV in the database's form (2026-11-20 14:05:09, 1234.5).")).color(note_color(ui)));
            ui.add_space(4.);
            egui::Grid::new("regional").num_columns(2).spacing([12., 6.]).show(ui, |ui| {
                ui.label(tr("Format"));
                egui::ComboBox::from_id_salt("preset").width(260.).selected_text(label(regional.preset, locale)).show_ui(ui, |ui| {
                    for p in Preset::ALL {
                        if ui.selectable_label(regional.preset == p, label(p, locale)).clicked() {
                            *regional = Regional { preset: p, ..regional.clone() }.resolved(locale);
                        }
                    }
                });
                ui.end_row();
                let field = |ui: &mut egui::Ui, name: &str, hint: &str, value: &mut String, width: f32| {
                    ui.label(name);
                    let changed = ui.add(egui::TextEdit::singleline(value).desired_width(width)).on_hover_text(hint).changed();
                    ui.end_row();
                    changed
                };
                let mut edited = field(ui, tr("Date"), tr("YYYY year, YY two-digit year, MM month, DD day"), &mut regional.date, 160.);
                edited |= field(ui, tr("Time"), tr("HH24 hour (0-23), HH hour (1-12), MI minutes, SS seconds, AM / PM; empty: no time"),
                    &mut regional.time, 160.);
                edited |= field(ui, tr("Decimal separator"), tr("Between the whole and fractional part of numbers"), &mut regional.decimal, 40.);
                // editing a field makes the formats custom
                if edited { regional.preset = Preset::Custom; }
                ui.label(tr("Digit grouping"));
                egui::ComboBox::from_id_salt("group").selected_text(group_label(&regional.group)).show_ui(ui, |ui| {
                    for g in ["", " ", "\u{a0}", ",", ".", "'"] {
                        ui.selectable_value(&mut regional.group, g.to_string(), group_label(g));
                    }
                });
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut regional.hide_midnight, tr("Show DATE values at 00:00:00 without the time"));
                ui.end_row();
            });
            ui.add_space(6.);
            ui.label(RichText::new(tr("Sample")).strong());
            ui.monospace(format!("{}\n{}\n{}", regional.show(SAMPLE_DATE, ColKind::Date),
                regional.show(SAMPLE_TS, ColKind::Timestamp), regional.show(SAMPLE_NUM, ColKind::Number)));
            ui.add_space(6.);
            ui.separator();
            ui.label(RichText::new(tr("Oracle session language and territory")).strong());
            ui.label(RichText::new(tr("Like the NLS_LANG setting: how Oracle itself turns dates and \
                numbers into text (TO_CHAR, TRIM(date), date || ''), how text sorts, and the language of its messages. \
                Empty: the database's default. Applied when you connect and when this window closes.")).color(note_color(ui)));
            ui.add_space(4.);
            egui::Grid::new("nls").num_columns(2).spacing([12., 6.]).show(ui, |ui| {
                ui.label(tr("Language"));
                nls_field(ui, "nls_language", &mut regional.nls_language, NLS_LANGUAGES);
                ui.end_row();
                ui.label(tr("Territory"));
                nls_field(ui, "nls_territory", &mut regional.nls_territory, NLS_TERRITORIES);
                ui.end_row();
                ui.label("");
                ui.horizontal(|ui| {
                    let (l, t) = nls_for_locale(locale);
                    if ui.add_enabled(!l.is_empty() || !t.is_empty(), egui::Button::new(tr("From the system")))
                        .on_hover_text(format!("{l} / {t}")).clicked() {
                        (regional.nls_language, regional.nls_territory) = (l, t);
                    }
                    if ui.button(tr("Database default")).clicked() {
                        regional.nls_language.clear();
                        regional.nls_territory.clear();
                    }
                });
                ui.end_row();
            });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                if ui.button(tr("Close")).clicked() { close = true; }
                if ui.button(tr("Reset")).on_hover_text(tr("Formats from the system")).clicked() {
                    *regional = Regional::preset(Preset::System, locale);
                }
            });
        });
        if close || m.should_close() { self.open = false; }
        *regional != before
    }
}

/// A language or territory: typed, or picked from the list (▾).
fn nls_field(ui: &mut egui::Ui, id: &str, value: &mut String, names: &[(&str, &str)]) {
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(value).desired_width(200.).hint_text(tr("database default")));
        if r.changed() { *value = value.to_uppercase(); }
        ui.menu_button("▾", |ui| {
            egui::ScrollArea::vertical().id_salt(id).max_height(260.).show(ui, |ui| {
                let mut seen = vec![];
                for (_, n) in names {
                    if seen.contains(n) { continue; }
                    seen.push(n);
                    if ui.selectable_label(value == n, *n).clicked() { *value = n.to_string(); ui.close(); }
                }
            });
        });
        if !value.is_empty() && !common::regional::valid_nls_name(value) {
            ui.colored_label(ui.visuals().error_fg_color, tr("letters and spaces only"));
        }
    });
}

/// The color of the explanations: the strong text color, toned down a little, to read easily in both themes.
fn note_color(ui: &egui::Ui) -> egui::Color32 {
    let v = ui.visuals();
    v.strong_text_color().lerp_to_gamma(v.panel_fill, 0.2)
}

fn label(p: Preset, locale: Option<&str>) -> String {
    match (p, locale) {
        (Preset::System, Some(l)) => trf!("From the system ({})", l),
        _ => tr(p.label()).to_string(),
    }
}

fn group_label(g: &str) -> &'static str {
    tr(match g {
        "" => "None (1234567)",
        " " => "Space (1 234 567)",
        "\u{a0}" => "Non-breaking space (1 234 567)",
        "," => "Comma (1,234,567)",
        "." => "Period (1.234.567)",
        "'" => "Apostrophe (1'234'567)",
        _ => "Other",
    })
}

/// The system's language and region ("uk-UA", "en_US.UTF-8"), for the "From the system" formats.
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_TIME", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty())
}

#[cfg(windows)]
pub fn system_locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

#[cfg(target_arch = "wasm32")]
pub fn system_locale() -> Option<String> {
    web_sys::window()?.navigator().language()
}
