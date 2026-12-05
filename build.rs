//! Gives the executable its icon, so Explorer and the taskbar show the logo.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/brand/exopen.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/brand/exopen.ico")
            .compile()
            .expect("embedding the icon needs the Windows SDK resource compiler");
    }
}
