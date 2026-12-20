//! Prepare the boot screens from the chosen appearance before building the initramfs.

use g1::ui::Color;
use g1::uic::ThemePreset;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use tess_ui::Appearance;

const DIR: &str = "/usr/share/plymouth/themes/tessos";
const LOGO: &str = include_str!("../../../../assets/logo/tessos-logo-dark.svg");

/// A border pattern for each preset, repeated across the head of the panel.
fn ornament(preset: ThemePreset) -> &'static str {
    match preset {
        ThemePreset::Dusk => r#"<path d="M0 19h12v2H0zM16 19h2v2h-2z"/>"#,
        ThemePreset::Office => r#"<rect width="40" height="4"/>"#,
        ThemePreset::Press => r#"<path d="M0 12h40v4H0zM0 19h40v1H0z"/>"#,
        ThemePreset::Bonbon => r#"<circle cx="10" cy="14" r="6"/><circle cx="30" cy="20" r="3"/>"#,
        ThemePreset::Folio => r#"<path d="M0 16h14v1H0zM26 16h14v1H26zM20 12l4 4-4 4-4-4z"/>"#,
        ThemePreset::Signal => r#"<path d="M0 0h12L0 12zM20 0h12L12 20H0zM40 0v12l-8 8H20z"/>"#,
        ThemePreset::Classic => r#"<rect width="40" height="22"/>"#,
        ThemePreset::Glass => r#"<path opacity=".45" d="M0 0h40v16Q30 8 20 16T0 16z"/>"#,
        ThemePreset::Material3 => r#"<rect x="3" y="12" width="34" height="8" rx="4"/>"#,
        ThemePreset::Fluent => r#"<circle cx="20" r="20" opacity=".22"/>"#,
        ThemePreset::Adwaita => r#"<rect width="40" height="24" opacity=".16"/>"#,
        ThemePreset::Terminal => {
            r#"<path opacity=".6" d="M0 4h40v1H0zM0 8h40v1H0zM0 12h40v1H0zM0 16h40v1H0zM0 20h40v1H0zM0 24h40v1H0z"/>"#
        }
        ThemePreset::Bauhaus => r#"<circle cx="10" cy="10" r="10"/><path d="M20 20L40 0v20z"/>"#,
        ThemePreset::Clay => r#"<rect x="6" y="6" width="28" height="18" rx="9" opacity=".45"/>"#,
        ThemePreset::Blueprint => {
            r#"<path opacity=".65" d="M0 0h1v30H0zM10 0h1v30h-1zM20 0h1v30h-1zM30 0h1v30h-1zM0 9h40v1H0zM0 19h40v1H0zM0 29h40v1H0z"/>"#
        }
        ThemePreset::Zen => r#"<rect y="16" width="40" height="1" opacity=".5"/>"#,
        ThemePreset::Game => r#"<path d="M0 0h18L0 18zM40 0v4L24 20H6L26 0z"/>"#,
        ThemePreset::Pixel => {
            r#"<path d="M0 0h10v10H0zM10 10h10v10H10zM20 0h10v10H20zM30 10h10v10H30z"/>"#
        }
    }
}

fn artwork(look: Appearance) -> [(&'static str, String); 3] {
    let theme = look.theme();
    let c = theme.colors();
    let accent = c.accent.to_hex();
    let text = c.text.to_hex();
    let logo = LOGO
        .replace(
            "width=\"1316\" height=\"400\"",
            "x=\"103\" y=\"45\" width=\"234\" height=\"72\"",
        )
        .replace("#92571c", &c.accent.lerp(Color::BLACK, 0.35).to_hex())
        .replace("#e9a866", &c.accent.lerp(Color::WHITE, 0.28).to_hex())
        .replace("#eebc8a", &c.accent.lerp(Color::WHITE, 0.48).to_hex())
        .replace("#e0862b", &accent)
        .replace("#e8eaf0", &text);
    let panel = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="440" height="336">
        <defs>
          <pattern id="trim" width="40" height="32" patternUnits="userSpaceOnUse">
            <g fill="{accent}">{trim}</g>
          </pattern>
          <clipPath id="frame"><rect width="440" height="336" rx="{radius}"/></clipPath>
        </defs>
        <g clip-path="url(#frame)">
          <rect width="440" height="336" fill="{surface}"/>
          <rect width="440" height="32" fill="url(#trim)"/>
          <rect width="440" height="336" rx="{radius}" fill="none" stroke="{border}" stroke-width="{width}"/>
        </g>
        {logo}
        </svg>"##,
        trim = ornament(look.preset),
        radius = theme.style.panel_radius,
        surface = c.surface.to_hex(),
        border = c.panel_border.to_hex(),
        width = 2.0 * theme.style.border_width
    );
    let prompt = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="124">
        <g text-anchor="middle" font-family="DejaVu Sans">
          <text x="180" y="18" fill="{text}" font-size="17">Enter disk passphrase</text>
          <rect x="2" y="39" width="356" height="48" rx="{radius}" fill="{field}" stroke="{accent}" stroke-width="2"/>
          <text x="180" y="114" fill="{muted}" font-size="13">Press Enter to unlock</text>
        </g></svg>"#,
        radius = theme.style.radius,
        field = c.field.to_hex(),
        muted = c.muted.to_hex()
    );
    let dot = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="6"><circle cx="3" cy="3" r="3" fill="{text}"/></svg>"#
    );
    [
        ("panel.png", panel),
        ("prompt.png", prompt),
        ("dot.png", dot),
    ]
}

fn script(look: Appearance) -> String {
    let c = look.theme().colors();
    let rgb = |c: Color| format!("{:.3}, {:.3}, {:.3}", c.r, c.g, c.b);
    include_str!("../../files/tessos.script")
        .replace("@canvas", &rgb(c.canvas))
        .replace("@text", &rgb(c.text))
        .replace("@muted", &rgb(c.muted))
}

fn png(svg: &str) -> io::Result<Vec<u8>> {
    let mut child = Command::new("/usr/bin/rsvg-convert")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(svg.as_bytes());
    let output = child.wait_with_output()?;
    written?;
    if !output.status.success() {
        return Err(io::Error::other("Could not render the Plymouth theme"));
    }
    Ok(output.stdout)
}

fn main() -> io::Result<()> {
    let config = std::env::args().nth(1).unwrap_or_default();
    let look = Appearance::parse(&config);
    if look.file() != config {
        return Err(io::Error::other("Expected a TessOS appearance"));
    }
    g1::fs::write_atomic("/etc/tessos/boot-theme.conf", config.as_bytes())
        .map_err(io::Error::other)?;
    std::fs::create_dir_all(DIR)?;
    for (name, svg) in artwork(look) {
        std::fs::write(format!("{DIR}/{name}"), png(&svg)?)?;
    }
    std::fs::write(format!("{DIR}/tessos.script"), script(look))?;
    std::fs::write(
        format!("{DIR}/tessos.plymouth"),
        include_str!("../../files/tessos.plymouth"),
    )?;
    if !Command::new("/usr/bin/mkinitcpio")
        .arg("-P")
        .status()?
        .success()
    {
        return Err(io::Error::other("Could not rebuild the initramfs"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::uic::{Mode, Seed};

    #[test]
    fn every_preset_has_its_own_trim_and_renders_in_both_modes() {
        let mut trims = std::collections::HashSet::new();
        for preset in ThemePreset::ALL {
            assert!(trims.insert(ornament(preset)));
            for mode in [Mode::Light, Mode::Dark] {
                let look = Appearance {
                    preset,
                    mode,
                    ..Default::default()
                };
                let script = script(look);
                assert!(!script.contains('@'));
                for (name, svg) in artwork(look) {
                    assert!(script.contains(name));
                    if name == "panel.png" {
                        assert!(svg.contains("aria-label=\"TessOS\""));
                        assert!(svg.contains(&look.theme().colors().accent.to_hex()));
                        assert!(!svg.contains("width=\"1316\""));
                    }
                    let data = png(&svg).expect("render");
                    assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
                }
            }
        }
    }

    #[test]
    fn seed_recolors_the_logo_and_field() {
        let look = Appearance::default();
        let custom = Appearance {
            seed: Seed::Custom(Color::hex(0x00aacb)),
            ..look
        };
        let images = artwork(custom);
        let original = artwork(look);
        for i in [0, 1] {
            assert_ne!(images[i], original[i]);
            assert!(
                images[i]
                    .1
                    .contains(&custom.theme().colors().accent.to_hex())
            );
        }
    }
}
