//! Compile small RGBA previews of the shipped wallpapers into the setup window.

use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let assets = PathBuf::from("../../assets/wallpapers");
    println!("cargo:rerun-if-changed={}", assets.display());
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output"));
    let mut entries = Vec::new();
    for file in fs::read_dir(assets).expect("wallpapers") {
        let path = file.expect("wallpaper").path();
        let name = path.file_stem().expect("name").to_string_lossy();
        let mut convert = Command::new("magick");
        match path.extension().and_then(|value| value.to_str()) {
            Some("svg") => {
                let png = out.join(format!("{name}.png"));
                assert!(
                    Command::new("rsvg-convert")
                        .args(["-w", "320", "-o"])
                        .arg(&png)
                        .arg(&path)
                        .status()
                        .expect("rsvg-convert")
                        .success()
                );
                convert.arg(png);
            }
            Some("webp") => {
                convert.arg(&path);
            }
            _ => continue,
        }
        let target = out.join(format!("{name}.rgba"));
        assert!(
            convert
                .args([
                    "-auto-orient",
                    "-resize",
                    "320x180^",
                    "-gravity",
                    "center",
                    "-extent",
                    "320x180",
                    "-depth",
                    "8"
                ])
                .arg(format!("rgba:{}", target.display()))
                .status()
                .expect("ImageMagick")
                .success()
        );
        assert_eq!(
            fs::metadata(&target).expect("thumbnail").len(),
            320 * 180 * 4
        );
        entries.push(format!(
            "({name:?},include_bytes!(concat!(env!(\"OUT_DIR\"),\"/{name}.rgba\")) as &[u8]),"
        ));
    }
    entries.sort();
    fs::write(
        out.join("previews.rs"),
        format!("&[{}]", entries.join("\n")),
    )
    .expect("preview manifest");
}
