//! Gives the Windows executable its icon.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut about = winresource::WindowsResource::new();
        about.set_icon("assets/icon.ico");
        about.set("ProductName", "iPhone Storage");
        about.set("FileDescription", "iPhone Storage");
        about.compile()?;
    }
    Ok(())
}
