// No console window behind the app in Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod about;
mod bind_dialog;
mod blob_view;
mod calendar;
mod app;
mod clipboard;
mod complete;
mod debugger;
mod diff_apply;
mod diff_view;
mod drop_table;
mod files;
mod format;
mod i18n;
mod secrets;
mod seq_dialog;
mod settings;
mod source_search;
mod table_editor;
mod table_view;
mod job_view;
mod mview_dialog;
mod comments_dialog;
mod outline_panel;
mod run_log;
#[cfg(not(target_arch = "wasm32"))] #[path = "backend_native.rs"] mod backend;
#[cfg(target_arch = "wasm32")] #[path = "backend_web.rs"] mod backend;

/// Renders with wgpu (Vulkan / DirectX 12 / Metal); `--opengl` or RUSTORA_RENDERER=glow uses OpenGL instead, for
/// machines where wgpu finds no usable GPU device (virtual machines, remote desktops, Wine).
#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    show_panics();
    keep_old_settings();
    let opengl = std::env::args().any(|a| a == "--opengl")
        || std::env::var("RUSTORA_RENDERER").is_ok_and(|r| r.eq_ignore_ascii_case("glow") || r.eq_ignore_ascii_case("opengl"));
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1200., 750.]).with_app_id(APP_ID)
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../../packaging/icon.png")).expect("valid icon png")),
        renderer: if opengl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu },
        wgpu_options: wgpu_options(),
        ..Default::default()
    };
    let r = eframe::run_native("RustOra", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))));
    if let Err(e) = &r { startup_error(&format!("{e}"), opengl); }
    r
}

/// The release .exe has no console: a panic is shown in a message box too, instead of the program just vanishing.
#[cfg(all(windows, not(debug_assertions)))]
fn show_panics() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK, MB_ICONERROR};
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (text, title) = (wide(&format!("RustOra stopped because of an internal error:\n{info}")), wide("RustOra"));
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR); }
    }));
}

#[cfg(all(not(target_arch = "wasm32"), not(all(windows, not(debug_assertions)))))]
fn show_panics() {}

/// The renderer's settings: wgpu's defaults, except in the 32-bit Windows build, where its DirectX 12 backend fails
/// to build egui's shaders ("The parameter is incorrect") and its Vulkan validation callback crashes. There it uses
/// Vulkan, without validation; WGPU_BACKEND and WGPU_VALIDATION still choose otherwise.
#[cfg(not(target_arch = "wasm32"))]
fn wgpu_options() -> eframe::WgpuConfiguration {
    #[allow(unused_mut)]
    let mut o = eframe::WgpuConfiguration::default();
    #[cfg(all(windows, target_arch = "x86"))]
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(s) = &mut o.wgpu_setup {
        use eframe::wgpu::{Backends, InstanceFlags};
        let d = &mut s.instance_descriptor;
        if std::env::var_os("WGPU_BACKEND").is_none() { d.backends = Backends::VULKAN; }
        if std::env::var_os("WGPU_VALIDATION").is_none() { d.flags.remove(InstanceFlags::VALIDATION); }
        if std::env::var_os("WGPU_DEBUG").is_none() { d.flags.remove(InstanceFlags::DEBUG); }
    }
    o
}

/// Names the settings folder (and the Linux window class).
#[cfg(not(target_arch = "wasm32"))]
const APP_ID: &str = "rustora";

/// The app was called OraDev: its settings move along on the first start under the new name.
#[cfg(not(target_arch = "wasm32"))]
fn keep_old_settings() {
    let (Some(old), Some(new)) = (eframe::storage_dir("oradev"), eframe::storage_dir(APP_ID)) else { return };
    let (from, to) = (old.join("app.ron"), new.join("app.ron"));
    if from.exists() && !to.exists() && std::fs::create_dir_all(&new).is_ok() { let _ = std::fs::copy(from, to); }
}

/// The release .exe has no console, so a failure to start is shown in a message box.
#[cfg(all(windows, not(target_arch = "wasm32")))]
fn startup_error(e: &str, opengl: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let hint = if opengl { "" } else { "\n\nIf this is a graphics error, start RustOra with the --opengl option." };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(&format!("RustOra could not start:\n{e}{hint}")), wide("RustOra"));
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR); }
}

#[cfg(all(not(windows), not(target_arch = "wasm32")))]
fn startup_error(e: &str, opengl: bool) {
    if !opengl { eprintln!("{e}\nIf this is a graphics error, start RustOra with the --opengl option."); }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use web_sys::wasm_bindgen::JsCast;
    wasm_bindgen_futures::spawn_local(async {
        let canvas = web_sys::window().unwrap().document().unwrap()
            .get_element_by_id("the_canvas_id").unwrap()
            .dyn_into::<web_sys::HtmlCanvasElement>().unwrap();
        eframe::WebRunner::new()
            .start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
            .await.expect("failed to start eframe");
    });
}
