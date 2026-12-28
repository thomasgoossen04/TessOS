//! `tess-preview`, a window that shows files of many kinds. With `--thumbnail` it makes the small
//! picture of one instead. See `docs/preview/index.md`.

mod view;

use std::io::Write;
use std::path::PathBuf;

use g1::cli::Args;
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
use g1::uic::tr;
use tess_preview::thumb;

/// Show pictures, documents, 3D models and other files.
#[derive(Args)]
struct Cli {
    /// Print the picture of one file as this many rows of as many RGBA pixels, without a window.
    thumbnail: Option<usize>,
    /// The files to show.
    #[arg(positional)]
    files: Vec<PathBuf>,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    if let Some(side) = cli.thumbnail {
        let file = cli.files.first().ok_or("Name the file.")?;
        let pixels = thumb::make(file, side).ok_or("There is no picture of this file.")?;
        return std::io::stdout()
            .write_all(&pixels)
            .map_err(|e| e.to_string());
    }
    tess_ui::i18n::init();
    let mut app = view::Viewer::new(&cli.files);
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("Preview"),
            size: (1000, 760),
            min_size: Some((420, 320)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-preview".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut app, options).map_err(|e| e.to_string())
}
