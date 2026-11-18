//! Embeds the application icon in the Windows .exe (other targets need nothing).
fn main() {
    println!("cargo:rerun-if-changed=../packaging/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../packaging/icon.ico");
        res.compile().expect("compiling Windows resources (needs windres from MinGW-w64)");
    }
}
