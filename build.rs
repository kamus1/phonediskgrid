//! Gives the Windows executable its icon, and puts inside what understands photos and videos.

use std::{env, path::Path};

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    println!("cargo::rerun-if-changed=film/film.c");
    let system = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if system == "windows" {
        let mut about = winresource::WindowsResource::new();
        about.set_icon("assets/icon.ico");
        about.set("ProductName", "PhoneDiskGrid");
        about.set("FileDescription", "PhoneDiskGrid");
        about.compile()?;
    }

    let target = env::var("TARGET").unwrap_or_default();
    let ffmpeg = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap_or_default())
        .join("film/lib")
        .join(&target);
    println!("cargo::rerun-if-changed={}", ffmpeg.display());
    if !ffmpeg.join("include").is_dir() {
        println!("cargo::error=FFmpeg is not built yet. Run: sh film/ffmpeg.sh {target}");
        return Ok(());
    }
    cc::Build::new()
        .file("film/film.c")
        .include(ffmpeg.join("include"))
        .opt_level(3)
        .warnings(false)
        .compile("film");
    println!(
        "cargo::rustc-link-search=native={}",
        ffmpeg.join("lib").display()
    );
    for part in ["avformat", "avcodec", "swscale", "swresample", "avutil"] {
        println!("cargo::rustc-link-lib=static={part}");
    }
    let others: &[&str] = match &*system {
        "windows" => &["bcrypt", "ole32", "user32"],
        _ => &["m", "pthread"],
    };
    for other in others {
        println!("cargo::rustc-link-lib={other}");
    }
    Ok(())
}
