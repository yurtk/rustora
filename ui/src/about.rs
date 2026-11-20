//! The About window: version, licence, project page and the licence texts.
use crate::i18n::{tr, trf};
use eframe::egui::{self, RichText};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const MIT: &str = include_str!("../../LICENSE-MIT");
const APACHE: &str = include_str!("../../LICENSE-APACHE");
const NOTICES: &str = "THIRD-PARTY-LICENSES.txt";

#[derive(Default)]
pub struct About {
    pub open: bool,
    /// The licence text shown: MIT or APACHE.
    text: Option<&'static str>,
    #[cfg(not(target_arch = "wasm32"))]
    icon: Option<egui::TextureHandle>,
}

impl About {
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open { return; }
        let mut close = false;
        let m = egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
            ui.set_width(520.);
            ui.horizontal(|ui| {
                self.icon(ui);
                ui.vertical(|ui| {
                    ui.add_space(6.);
                    ui.label(RichText::new("RustOra").size(24.).strong());
                    ui.label(trf!("Version {}", VERSION));
                    ui.label(tr("A fast, native Oracle database client for developers."));
                });
            });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                ui.label(tr("Project page:"));
                ui.hyperlink(REPOSITORY);
            });
            ui.separator();
            ui.label(trf!("Licensed under {} (MIT license or Apache License 2.0, at your option).", LICENSE));
            ui.label(tr("Copyright (c) 2026 The RustOra authors."));
            ui.horizontal(|ui| {
                for (name, text) in [("MIT license", MIT), ("Apache License 2.0", APACHE)] {
                    let on = self.text == Some(text);
                    if ui.selectable_label(on, tr(name)).clicked() { self.text = if on { None } else { Some(text) }; }
                }
                third_party(ui);
            });
            if let Some(text) = self.text {
                // the licence's own line breaks are kept (no wrapping): long lines scroll sideways
                egui::ScrollArea::both().max_height(260.).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(text).monospace()).selectable(true).extend());
                });
            }
            ui.separator();
            ui.label(RichText::new(tr("Oracle Instant Client is not part of RustOra and comes under Oracle's own licence. \
                \"Oracle\" is a trademark of Oracle Corporation; RustOra is not affiliated with or endorsed by Oracle."))
                .weak());
            ui.add_space(4.);
            ui.vertical_centered(|ui| { if ui.button(tr("Close")).clicked() { close = true; } });
        });
        if close || m.should_close() {
            self.open = false;
            self.text = None;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn icon(&mut self, ui: &mut egui::Ui) {
        let icon = self.icon.get_or_insert_with(|| {
            let d = eframe::icon_data::from_png_bytes(include_bytes!("../../packaging/icon.png")).expect("valid icon png");
            let img = egui::ColorImage::from_rgba_unmultiplied([d.width as usize, d.height as usize], &d.rgba);
            ui.ctx().load_texture("about_icon", img, egui::TextureOptions::LINEAR)
        });
        ui.add(egui::Image::new(&*icon).fit_to_exact_size(egui::vec2(72., 72.)));
    }

    // the web build has the icon as its favicon; no PNG decoder is compiled in for one picture
    #[cfg(target_arch = "wasm32")]
    fn icon(&mut self, _: &mut egui::Ui) {}
}

/// A link to the third-party notices: the file next to the program (the Windows zip, the AppImage's
/// usr/share/doc/rustora) when there is one, else the copy served with the web app, else the one on GitHub.
fn third_party(ui: &mut egui::Ui) {
    #[cfg(not(target_arch = "wasm32"))]
    let url = std::env::current_exe().ok().and_then(|exe| {
        let dir = exe.parent()?.to_path_buf();
        [dir.join(NOTICES), dir.join("../share/doc/rustora").join(NOTICES)].into_iter()
            .find(|p| p.is_file())
            .and_then(|p| p.canonicalize().ok())
            .map(|p| format!("file://{}", p.display()))
    }).unwrap_or_else(|| format!("{REPOSITORY}/blob/main/{NOTICES}"));
    #[cfg(target_arch = "wasm32")]
    let url = NOTICES.to_string();
    ui.hyperlink_to(tr("Third-party licences"), url)
        .on_hover_text(tr("The licences of the libraries RustOra is built from"));
}
