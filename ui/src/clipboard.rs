//! Reading the system clipboard for the editor's "Paste" menu item (Ctrl+V needs none of this: egui handles it).

/// Reads the clipboard's text and hands it to `done`: at once on the desktop, when the browser answers on the web
/// (which may ask the user for permission).
#[cfg(not(target_arch = "wasm32"))]
pub fn read(done: impl FnOnce(Result<String, String>) + 'static) {
    done(arboard::Clipboard::new().and_then(|mut c| c.get_text()).map_err(|e| e.to_string()));
}

#[cfg(target_arch = "wasm32")]
pub fn read(done: impl FnOnce(Result<String, String>) + 'static) {
    let Some(w) = web_sys::window() else { return done(Err("no browser window".into())) };
    let text = w.navigator().clipboard().read_text();
    wasm_bindgen_futures::spawn_local(async move {
        let r = wasm_bindgen_futures::JsFuture::from(text).await;
        done(r.ok().and_then(|v| v.as_string()).ok_or_else(|| "the browser did not allow reading the clipboard".to_string()));
    });
}
