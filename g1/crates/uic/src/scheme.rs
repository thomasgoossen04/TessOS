//! Hand-picked color schemes: well-known palettes, each with the role its colors play written out
//! for light and dark. [`apply_scheme`] dresses a theme in one and keeps what makes the theme its
//! own, such as ink outlines, a loud second color or a colored desktop.

use g1_ui::{Color, Shadows};

use crate::seed::{contrast, ensure_contrast, to_lch, tone};
use crate::theme::{DEFAULT_SELECTION, Mode, Palette};

/// A color of a [`Scheme`] to use as the accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hue {
    /// The scheme's text color: black on light, white on dark.
    Ink,
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Pink,
}

impl Hue {
    pub const ALL: [Hue; 9] = [
        Hue::Ink,
        Hue::Red,
        Hue::Orange,
        Hue::Yellow,
        Hue::Green,
        Hue::Cyan,
        Hue::Blue,
        Hue::Purple,
        Hue::Pink,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Hue::Ink => "Ink",
            Hue::Red => "Red",
            Hue::Orange => "Orange",
            Hue::Yellow => "Yellow",
            Hue::Green => "Green",
            Hue::Cyan => "Cyan",
            Hue::Blue => "Blue",
            Hue::Purple => "Purple",
            Hue::Pink => "Pink",
        }
    }

    pub fn from_name(name: &str) -> Option<Hue> {
        Hue::ALL.into_iter().find(|hue| hue.name() == name)
    }
}

/// The colors of a [`Scheme`] in one mode, as its makers publish them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SchemeColors {
    /// Behind everything.
    pub canvas: Color,
    /// Panels and windows.
    pub surface: Color,
    /// Inputs and wells.
    pub field: Color,
    /// Quiet buttons and hovered rows.
    pub raised: Color,
    pub line: Color,
    pub border: Color,
    pub muted: Color,
    pub text: Color,
    pub red: Color,
    pub orange: Color,
    pub yellow: Color,
    pub green: Color,
    pub cyan: Color,
    pub blue: Color,
    pub purple: Color,
    /// The same as another one in schemes with fewer hues.
    pub pink: Color,
}

/// Takes the colors in the order of the fields.
const fn colors(c: [u32; 16]) -> SchemeColors {
    SchemeColors {
        canvas: Color::hex(c[0]),
        surface: Color::hex(c[1]),
        field: Color::hex(c[2]),
        raised: Color::hex(c[3]),
        line: Color::hex(c[4]),
        border: Color::hex(c[5]),
        muted: Color::hex(c[6]),
        text: Color::hex(c[7]),
        red: Color::hex(c[8]),
        orange: Color::hex(c[9]),
        yellow: Color::hex(c[10]),
        green: Color::hex(c[11]),
        cyan: Color::hex(c[12]),
        blue: Color::hex(c[13]),
        purple: Color::hex(c[14]),
        pink: Color::hex(c[15]),
    }
}

impl SchemeColors {
    pub fn hue(&self, hue: Hue) -> Color {
        match hue {
            Hue::Ink => self.text,
            Hue::Red => self.red,
            Hue::Orange => self.orange,
            Hue::Yellow => self.yellow,
            Hue::Green => self.green,
            Hue::Cyan => self.cyan,
            Hue::Blue => self.blue,
            Hue::Purple => self.purple,
            Hue::Pink => self.pink,
        }
    }
}

/// A color scheme any theme can wear; see [`crate::UicTheme::with_scheme`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scheme {
    pub name: &'static str,
    pub light: SchemeColors,
    pub dark: SchemeColors,
    /// The accent when none is chosen.
    pub accent: Hue,
    /// The color beside the accent in themes with two loud colors.
    pub second: Hue,
}

impl Scheme {
    pub fn from_name(name: &str) -> Option<&'static Scheme> {
        SCHEMES.iter().find(|scheme| scheme.name == name)
    }

    pub fn colors(&self, mode: Mode) -> &SchemeColors {
        match mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        }
    }

    /// The accents to choose from: each color once, and `Ink` in a black and white scheme.
    pub fn hues(&self) -> Vec<Hue> {
        let mut hues: Vec<Hue> = Vec::new();
        for hue in Hue::ALL {
            let color = |hue| (self.light.hue(hue), self.dark.hue(hue));
            let wanted = hue != Hue::Ink || self.accent == Hue::Ink;
            if wanted && !hues.iter().any(|&other| color(other) == color(hue)) {
                hues.push(hue);
            }
        }
        hues
    }
}

const fn scheme(
    name: &'static str,
    accent: Hue,
    second: Hue,
    light: [u32; 16],
    dark: [u32; 16],
) -> Scheme {
    Scheme {
        name,
        light: colors(light),
        dark: colors(dark),
        accent,
        second,
    }
}

/// The built-in schemes. Where their colors come from is in `docs/uic/schemes.md`.
#[rustfmt::skip]
pub static SCHEMES: [Scheme; 25] = [
    scheme("Mono", Hue::Ink, Hue::Ink,
        [0xf5f5f5, 0xffffff, 0xf5f5f5, 0xe5e5e5, 0xe5e5e5, 0xd4d4d4, 0x525252, 0x0a0a0a,
         0xdc2626, 0xea580c, 0xca8a04, 0x16a34a, 0x0891b2, 0x2563eb, 0x7c3aed, 0xdb2777],
        [0x0a0a0a, 0x171717, 0x262626, 0x404040, 0x262626, 0x404040, 0xa3a3a3, 0xfafafa,
         0xf87171, 0xfb923c, 0xfacc15, 0x4ade80, 0x22d3ee, 0x60a5fa, 0xa78bfa, 0xf472b6]),
    scheme("Catppuccin", Hue::Purple, Hue::Pink,
        [0xdce0e8, 0xeff1f5, 0xe6e9ef, 0xccd0da, 0xccd0da, 0x9ca0b0, 0x5c5f77, 0x4c4f69,
         0xd20f39, 0xfe640b, 0xdf8e1d, 0x40a02b, 0x179299, 0x1e66f5, 0x8839ef, 0xea76cb],
        [0x11111b, 0x1e1e2e, 0x313244, 0x45475a, 0x45475a, 0x6c7086, 0xa6adc8, 0xcdd6f4,
         0xf38ba8, 0xfab387, 0xf9e2af, 0xa6e3a1, 0x94e2d5, 0x89b4fa, 0xcba6f7, 0xf5c2e7]),
    scheme("Gruvbox", Hue::Orange, Hue::Yellow,
        [0xebdbb2, 0xfbf1c7, 0xf2e5bc, 0xebdbb2, 0xd5c4a1, 0xa89984, 0x665c54, 0x3c3836,
         0x9d0006, 0xaf3a03, 0xb57614, 0x79740e, 0x427b58, 0x076678, 0x8f3f71, 0x8f3f71],
        [0x1d2021, 0x282828, 0x3c3836, 0x504945, 0x504945, 0x7c6f64, 0xbdae93, 0xebdbb2,
         0xfb4934, 0xfe8019, 0xfabd2f, 0xb8bb26, 0x8ec07c, 0x83a598, 0xd3869b, 0xd3869b]),
    scheme("Solarized", Hue::Blue, Hue::Yellow,
        [0xeee8d5, 0xfdf6e3, 0xeee8d5, 0xeee8d5, 0xeee8d5, 0x93a1a1, 0x586e75, 0x073642,
         0xdc322f, 0xcb4b16, 0xb58900, 0x859900, 0x2aa198, 0x268bd2, 0x6c71c4, 0xd33682],
        [0x002b36, 0x073642, 0x002b36, 0x586e75, 0x586e75, 0x657b83, 0x93a1a1, 0xeee8d5,
         0xdc322f, 0xcb4b16, 0xb58900, 0x859900, 0x2aa198, 0x268bd2, 0x6c71c4, 0xd33682]),
    scheme("Everforest", Hue::Green, Hue::Orange,
        [0xefebd4, 0xfdf6e3, 0xf4f0d9, 0xe6e2cc, 0xe0dcc7, 0xa6b0a0, 0x5c6a72, 0x2d353b,
         0xf85552, 0xf57d26, 0xdfa000, 0x8da101, 0x35a77c, 0x3a94c5, 0xdf69ba, 0xdf69ba],
        [0x232a2e, 0x2d353b, 0x343f44, 0x475258, 0x475258, 0x7a8478, 0x9da9a0, 0xd3c6aa,
         0xe67e80, 0xe69875, 0xdbbc7f, 0xa7c080, 0x83c092, 0x7fbbb3, 0xd699b6, 0xd699b6]),
    scheme("Rosé Pine", Hue::Purple, Hue::Pink,
        [0xfaf4ed, 0xfffaf3, 0xf4ede8, 0xf2e9e1, 0xdfdad9, 0x9893a5, 0x797593, 0x464261,
         0xb4637a, 0xea9d34, 0xea9d34, 0x6d8f89, 0x56949f, 0x286983, 0x907aa9, 0xd7827e],
        [0x191724, 0x1f1d2e, 0x26233a, 0x403d52, 0x403d52, 0x6e6a86, 0x908caa, 0xe0def4,
         0xeb6f92, 0xf6c177, 0xf6c177, 0x95b1ac, 0x9ccfd8, 0x3e8fb0, 0xc4a7e7, 0xebbcba]),
    scheme("Tokyo Night", Hue::Blue, Hue::Purple,
        [0xd5d6db, 0xe9e9ed, 0xdfe0e5, 0xd5d6db, 0xcbccd1, 0x9699a3, 0x40434f, 0x343b58,
         0x8c4351, 0x965027, 0x8f5e15, 0x385f0d, 0x006c86, 0x2959aa, 0x5a3e8e, 0x5a3e8e],
        [0x16161e, 0x1a1b26, 0x24283b, 0x2f3549, 0x2f3549, 0x565f89, 0xa9b1d6, 0xc0caf5,
         0xf7768e, 0xff9e64, 0xe0af68, 0x9ece6a, 0x7dcfff, 0x7aa2f7, 0xbb9af7, 0xbb9af7]),
    scheme("Nord", Hue::Cyan, Hue::Blue,
        [0xd8dee9, 0xeceff4, 0xe5e9f0, 0xd8dee9, 0xd8dee9, 0xaebacf, 0x4c566a, 0x2e3440,
         0x99324b, 0xac4426, 0x9a7500, 0x4f894c, 0x398eac, 0x3b6ea8, 0x97365b, 0x97365b],
        [0x2e3440, 0x3b4252, 0x434c5e, 0x4c566a, 0x4c566a, 0x4c566a, 0xd8dee9, 0xeceff4,
         0xbf616a, 0xd08770, 0xebcb8b, 0xa3be8c, 0x88c0d0, 0x81a1c1, 0xb48ead, 0xb48ead]),
    scheme("Dracula", Hue::Purple, Hue::Pink,
        [0xf5f0da, 0xfffbeb, 0xfdf8e2, 0xcfcfde, 0xceccc0, 0xceccc0, 0x6c664b, 0x1f1f1f,
         0xcb3a2a, 0xa34d14, 0x846e15, 0x14710a, 0x036a96, 0x036a96, 0x644ac9, 0xa3144d],
        [0x1e2029, 0x282a36, 0x343746, 0x44475a, 0x44475a, 0x6272a4, 0x9ea8c7, 0xf8f8f2,
         0xff5555, 0xffb86c, 0xf1fa8c, 0x50fa7b, 0x8be9fd, 0x8be9fd, 0xbd93f9, 0xff79c6]),
    scheme("One", Hue::Blue, Hue::Purple,
        [0xf0f0f1, 0xfafafa, 0xf0f0f1, 0xe7e7e9, 0xdfdfe1, 0xa0a1a7, 0x696c77, 0x383a42,
         0xca1243, 0x986801, 0xc18401, 0x50a14f, 0x0184bc, 0x4078f2, 0xa626a4, 0xa626a4],
        [0x21252b, 0x282c34, 0x2c323c, 0x3e4452, 0x3e4452, 0x5c6370, 0xabb2bf, 0xc8ccd4,
         0xe06c75, 0xd19a66, 0xe5c07b, 0x98c379, 0x56b6c2, 0x61afef, 0xc678dd, 0xc678dd]),
    scheme("Ayu", Hue::Orange, Hue::Blue,
        [0xf3f4f5, 0xffffff, 0xf8f9fa, 0xe7eaed, 0xe7eaed, 0xa0a6ac, 0x5c6166, 0x404447,
         0xf07171, 0xfa8d3e, 0xf2ae49, 0x86b300, 0x4cbf99, 0x399ee6, 0xa37acc, 0xa37acc],
        [0x0b0e14, 0x131721, 0x202229, 0x323843, 0x323843, 0x565b66, 0xbfbdb6, 0xe6e1cf,
         0xf07178, 0xff8f40, 0xffb454, 0xaad94c, 0x95e6cb, 0x59c2ff, 0xd2a6ff, 0xd2a6ff]),
    scheme("Flexoki", Hue::Cyan, Hue::Orange,
        [0xf2f0e5, 0xfffcf0, 0xf2f0e5, 0xe6e4d9, 0xdad8ce, 0xb7b5ac, 0x6f6e69, 0x100f0f,
         0xaf3029, 0xbc5215, 0xad8301, 0x66800b, 0x24837b, 0x205ea6, 0x5e409d, 0xa02f6f],
        [0x100f0f, 0x1c1b1a, 0x282726, 0x343331, 0x403e3c, 0x575653, 0x9f9d96, 0xcecdc3,
         0xd14d41, 0xda702c, 0xd0a215, 0x879a39, 0x3aa99f, 0x4385be, 0x8b7ec8, 0xce5d97]),
    scheme("Selenized", Hue::Cyan, Hue::Yellow,
        [0xece3cc, 0xfbf3db, 0xece3cc, 0xd5cdb6, 0xd5cdb6, 0x909995, 0x53676d, 0x3a4d53,
         0xcc1729, 0xbc5819, 0xa78300, 0x428b00, 0x00978a, 0x006dce, 0x825dc0, 0xc44392],
        [0x103c48, 0x184956, 0x103c48, 0x2d5b69, 0x2d5b69, 0x72898f, 0xadbcbc, 0xcad8d9,
         0xfa5750, 0xed8649, 0xdbb32d, 0x75b938, 0x41c7b9, 0x4695f7, 0xaf88eb, 0xf275be]),
    scheme("GitHub", Hue::Blue, Hue::Green,
        [0xf6f8fa, 0xffffff, 0xf6f8fa, 0xd1d9e0, 0xd1d9e0, 0x818b98, 0x59636e, 0x1f2328,
         0xcf222e, 0x953800, 0x9a6700, 0x1a7f37, 0x1b7c83, 0x0969da, 0x8250df, 0x8250df],
        [0x010409, 0x0d1117, 0x151b23, 0x2f3742, 0x2f3742, 0x656c76, 0x9198a1, 0xf0f6fc,
         0xff7b72, 0xffa657, 0xd29922, 0x3fb950, 0x39c5cf, 0x58a6ff, 0xbe8fff, 0xbe8fff]),
    scheme("Kanagawa", Hue::Blue, Hue::Yellow,
        [0xe5ddb0, 0xf2ecbc, 0xe7dba0, 0xdcd5ac, 0xd5cea3, 0x8a8980, 0x545464, 0x43436c,
         0xc84053, 0xcc6d00, 0xde9800, 0x6f894e, 0x597b75, 0x4d699b, 0x624c83, 0xb35b79],
        [0x16161d, 0x1f1f28, 0x2a2a37, 0x363646, 0x363646, 0x54546d, 0xc8c093, 0xdcd7ba,
         0xe46876, 0xffa066, 0xe6c384, 0x98bb6c, 0x7aa89f, 0x7e9cd8, 0x957fb8, 0xd27e99]),
    scheme("Iceberg", Hue::Blue, Hue::Purple,
        [0xdcdfe7, 0xe8e9ec, 0xdcdfe7, 0xcad0de, 0xcad0de, 0x8389a3, 0x5b6389, 0x33374c,
         0xcc517a, 0xc57339, 0xb6662d, 0x668e3d, 0x3f83a6, 0x2d539e, 0x7759b4, 0x7759b4],
        [0x0f1117, 0x161821, 0x1e2132, 0x272c42, 0x2e313f, 0x6b7089, 0xa3adcb, 0xc6c8d1,
         0xe27878, 0xe2a478, 0xe9b189, 0xb4be82, 0x89b8c2, 0x84a0c6, 0xa093c7, 0xa093c7]),
    scheme("Night Owl", Hue::Blue, Hue::Purple,
        [0xf0f0f0, 0xfbfbfb, 0xf0f0f0, 0xe0e7ea, 0xd9d9d9, 0x90a7b2, 0x403f53, 0x403f53,
         0xde3d3b, 0xc96765, 0xdaaa01, 0x08916a, 0x0c969b, 0x4876d6, 0x994cc3, 0xd6438a],
        [0x010e1a, 0x011627, 0x0b2942, 0x1d3b53, 0x1d3b53, 0x5f7e97, 0x89a4bb, 0xd6deeb,
         0xef5350, 0xf78c6c, 0xffcb8b, 0x22da6e, 0x7fdbca, 0x82aaff, 0xc792ea, 0xff5874]),
    scheme("Material", Hue::Purple, Hue::Cyan,
        [0xeeeeee, 0xfafafa, 0xeeeeee, 0xe7e7e8, 0xd2d4d5, 0x94a7b0, 0x546e7a, 0x213b47,
         0xe53935, 0xf76d47, 0xf6a434, 0x91b859, 0x39adb5, 0x6182b8, 0x7c4dff, 0xff5370],
        [0x1b1e2b, 0x292d3e, 0x202331, 0x414863, 0x364367, 0x676e95, 0xa6accd, 0xeeffff,
         0xf07178, 0xf78c6c, 0xffcb6b, 0xc3e88d, 0x89ddff, 0x82aaff, 0xc792ea, 0xff5370]),
    scheme("Monokai", Hue::Green, Hue::Red,
        [0xede7e5, 0xfaf4f2, 0xede7e5, 0xd3cdcc, 0xd3cdcc, 0xa59fa0, 0x706b6e, 0x29242a,
         0xe14775, 0xe16032, 0xcc7a0a, 0x269d69, 0x1c8ca8, 0x1c8ca8, 0x7058be, 0x7058be],
        [0x1d1e19, 0x272822, 0x383830, 0x49483e, 0x49483e, 0x75715e, 0xa59f85, 0xf8f8f2,
         0xf92672, 0xfd971f, 0xe6db74, 0xa6e22e, 0x66d9ef, 0x66d9ef, 0xae81ff, 0xae81ff]),
    scheme("Nightfox", Hue::Blue, Hue::Orange,
        [0xe4dcd4, 0xf6f2ee, 0xe4dcd4, 0xd3c7bb, 0xd3c7bb, 0x837a72, 0x643f61, 0x3d2b5a,
         0xa5222f, 0x955f61, 0xac5402, 0x396847, 0x287980, 0x2848a9, 0x6e33ce, 0xa440b5],
        [0x131a24, 0x192330, 0x212e3f, 0x29394f, 0x39506d, 0x71839b, 0xaeafb0, 0xcdcecf,
         0xc94f6d, 0xf4a261, 0xdbc074, 0x81b29a, 0x63cdcf, 0x719cd6, 0x9d79d6, 0xd67ad2]),
    scheme("Carbon", Hue::Blue, Hue::Pink,
        [0xf4f4f4, 0xffffff, 0xf4f4f4, 0xe0e0e0, 0xe0e0e0, 0x8d8d8d, 0x525252, 0x161616,
         0xda1e28, 0xba4e00, 0x8e6a00, 0x198038, 0x007d79, 0x0f62fe, 0x8a3ffc, 0xd02670],
        [0x161616, 0x262626, 0x393939, 0x525252, 0x393939, 0x6f6f6f, 0xc6c6c6, 0xf4f4f4,
         0xff8389, 0xff832b, 0xf1c21b, 0x42be65, 0x08bdba, 0x78a9ff, 0xbe95ff, 0xff7eb6]),
    scheme("Horizon", Hue::Pink, Hue::Orange,
        [0xfadad1, 0xfdf0ed, 0xfadad1, 0xf9cbbe, 0xf9cbbe, 0x948c8a, 0x403c3d, 0x201c1d,
         0xda103f, 0xf6661e, 0xf77d26, 0x1eb980, 0x1d8991, 0x26bbd9, 0x8a31b9, 0xee64ac],
        [0x16161c, 0x1c1e26, 0x232530, 0x2e303e, 0x2e303e, 0x6c6f93, 0xbbbbbb, 0xd5d8da,
         0xe95678, 0xf09483, 0xfab795, 0x29d398, 0x59e1e3, 0x26bbd9, 0xb877db, 0xee64ac]),
    scheme("Zenbones", Hue::Blue, Hue::Orange,
        [0xd6cdc9, 0xf0edec, 0xd6cdc9, 0xcfc1ba, 0xcfc1ba, 0x888f94, 0x4f5e68, 0x2c363c,
         0xa8334c, 0x944927, 0x803d1c, 0x4f6c31, 0x3b8992, 0x286486, 0x88507d, 0x88507d],
        [0x1c1917, 0x352f2d, 0x1c1917, 0x403833, 0x403833, 0x888f94, 0xb4bdc3, 0xc4cacf,
         0xde6e7c, 0xb77e64, 0xd68c67, 0x819b69, 0x66a5ad, 0x6099c0, 0xb279a7, 0xb279a7]),
    scheme("Terracotta", Hue::Orange, Hue::Yellow,
        [0xdfd6d1, 0xefeae8, 0xdfd6d1, 0xd0c1bb, 0xd0c1bb, 0xc0aca4, 0x59453d, 0x352a25,
         0xa75045, 0xbd6942, 0xce943e, 0x7a894a, 0x847f9e, 0x625574, 0x8d5968, 0x8d5968],
        [0x241d1a, 0x362b27, 0x473933, 0x594740, 0x594740, 0xa78e84, 0xb8a59d, 0xdcd2ce,
         0xf6998f, 0xffa888, 0xffc37a, 0xb6c68a, 0xc0bcdb, 0xb0a4c3, 0xd8a2b0, 0xd8a2b0]),
    scheme("Modus", Hue::Blue, Hue::Yellow,
        [0xf2f2f2, 0xffffff, 0xf2f2f2, 0xe0e0e0, 0xc4c4c4, 0x9f9f9f, 0x595959, 0x000000,
         0xa60000, 0x884900, 0x6f5500, 0x006800, 0x005e8b, 0x0031a9, 0x531ab6, 0x721045],
        [0x000000, 0x1e1e1e, 0x303030, 0x535353, 0x535353, 0x646464, 0x989898, 0xffffff,
         0xff5f59, 0xfec43f, 0xd0bc00, 0x44bc44, 0x00d3d0, 0x2fafff, 0xb6a0ff, 0xfeacd0]),
];

/// Moves `color` in lightness until it reads on all of `behind`, which are all light or all dark.
fn readable(color: Color, behind: &[Color]) -> Color {
    behind
        .iter()
        .fold(color, |color, &behind| ensure_contrast(color, behind))
}

/// The scheme's lightest or darkest color, whichever reads on `fill`; the light one if both do.
fn on(fill: Color, c: &SchemeColors) -> Color {
    let (light, dark) = if to_lch(c.text).lum > to_lch(c.surface).lum {
        (c.text, c.canvas)
    } else {
        (c.surface, c.text)
    };
    let better = contrast(light, fill) >= 4.5 || contrast(light, fill) >= contrast(dark, fill);
    let text = if better { light } else { dark };
    if contrast(text, fill) >= 4.5 {
        return text;
    }
    // Pure black or white always reads.
    if contrast(Color::WHITE, fill) >= contrast(Color::BLACK, fill) {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

/// Returns `base` in the colors of `scheme`, with `accent` or else the scheme's own one. Colors that
/// would be hard to read where they are used as text move in lightness and keep their hue.
pub fn apply_scheme(base: &Palette, scheme: &Scheme, mode: Mode, accent: Option<Hue>) -> Palette {
    let c = scheme.colors(mode);
    let dark = mode.is_dark();
    let hue = accent.unwrap_or(scheme.accent);
    let second = match scheme.second {
        Hue::Ink => hue,
        second if second == hue => scheme.accent,
        second => second,
    };
    let (accent, second) = (c.hue(hue), to_lch(c.hue(second)));
    let lum = |color: Color| to_lch(color).lum;
    let near = |a: Color, b: Color| contrast(a, b) < 1.3;
    let fills = [c.surface, c.field, c.canvas];

    // Themes without a selection color get a tint of the accent, over a panel or the canvas.
    let selected = |over: Color| {
        let amount = match (base.selection, dark) {
            (None, _) => DEFAULT_SELECTION,
            (Some(_), true) => 0.22,
            (Some(_), false) => 0.16,
        };
        over.lerp(accent, amount)
    };
    let text = readable(
        c.text,
        &[
            c.surface,
            c.field,
            c.canvas,
            c.raised,
            selected(c.surface),
            selected(c.canvas),
        ],
    );
    let muted = readable(c.muted, &fills);

    let base_canvas = to_lch(base.canvas);
    let canvas = if base.canvas == base.surface {
        c.surface
    } else if !dark && base_canvas.c > 0.045 && base_canvas.lum < 0.65 {
        // A desktop in a color of its own.
        tone(second.h, base_canvas.c.min(second.c), base_canvas.lum, 1.0)
    } else {
        c.canvas
    };

    let outline = |old: Color, new: Color| {
        if near(old, base.text) {
            text
        } else if dark && lum(old) < lum(base.canvas) {
            c.canvas.lerp(Color::BLACK, 0.4)
        } else if !dark && lum(old) > lum(base.surface) {
            c.surface.lerp(Color::WHITE, 0.6)
        } else {
            new
        }
    };
    let line = outline(base.line, c.line);
    let border = outline(base.border, c.border);

    let base_secondary = to_lch(base.secondary);
    // A shade of the accent is a quiet button; another hue is a second loud color.
    let turn = (base_secondary.h - to_lch(base.accent).h).cos();
    let loud = base_secondary.c > 0.05 && turn < 0.88;
    let (secondary, on_secondary) =
        if contrast(base.secondary, base.surface) > 8.0 && base_secondary.c < 0.05 {
            (text, on(text, c))
        } else if loud {
            let chroma = base_secondary.c.min(second.c);
            let fill = tone(second.h, chroma, base_secondary.lum, 1.0);
            (fill, on(fill, c))
        } else {
            (c.raised, text)
        };

    let emphasis = readable(accent, &fills);
    let tint = |amount: f32| c.surface.lerp(accent, amount);
    let danger = readable(c.red, &fills);
    // The scheme's shades stand in for the theme's, and what is neither is tinted.
    let neutral = to_lch(c.surface);
    let shades = [
        (base.border, border),
        (base.text, text),
        (base.accent, accent),
        (base.surface, c.surface),
        (base.canvas, canvas),
    ];
    let tinted = |shadows: Shadows| {
        shadows.map(|layer| {
            layer.map(|mut shadow| {
                let old = shadow.color;
                let solid = old.with_alpha(1.0);
                let shade = shades.iter().find(|(from, _)| *from == solid);
                let lum = lum(solid);
                shadow.color = match shade {
                    Some((_, to)) => to.with_alpha(old.a),
                    None if !(0.0001..=0.99).contains(&lum) => old,
                    None => {
                        let lum = (lum * neutral.lum / to_lch(base.surface).lum).min(1.0);
                        tone(neutral.h, neutral.c, lum, old.a)
                    }
                };
                shadow
            })
        })
    };

    Palette {
        canvas,
        surface: c.surface,
        field: c.field,
        text,
        muted,
        line,
        border,
        accent,
        on_accent: on(accent, c),
        emphasis,
        secondary,
        on_secondary,
        success: readable(c.green, &fills),
        warning: readable(c.yellow, &fills),
        danger,
        on_danger: on(danger, c),
        syntax: readable(if hue == Hue::Purple { c.blue } else { c.purple }, &fills),
        literal: readable(c.cyan, &fills),
        panel_border: base.panel_border.map(|old| outline(old, c.line)),
        control_border: base.control_border.map(|_| accent),
        inset: base.inset.map(|_| if dark { c.canvas } else { c.surface }),
        selection: base.selection.map(|_| selected(c.surface)),
        focus_ring: base.focus_ring.map(|_| tint(0.45)),
        segment_fill: base
            .segment_fill
            .map(|_| if dark { c.raised } else { c.surface }),
        segment_text: base
            .segment_text
            .map(|_| if dark { text } else { emphasis }),
        danger_border: base.danger_border.map(|_| danger),
        panel_shadow: tinted(base.panel_shadow),
        button_shadow: tinted(base.button_shadow),
        field_shadow: tinted(base.field_shadow),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Seed, ThemePreset, Tone, UicTheme, tone_surface, tone_text};

    fn every(mut check: impl FnMut(&UicTheme, &UicTheme, &str)) {
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                let plain = UicTheme::preset(preset, mode, Seed::Original);
                for scheme in &SCHEMES {
                    for hue in scheme.hues() {
                        let name =
                            format!("{} {mode:?} {} {}", preset.name(), scheme.name, hue.name());
                        check(&plain, &plain.with_scheme(scheme, Some(hue)), &name);
                    }
                }
            }
        }
    }

    #[test]
    fn everything_reads_in_every_theme() {
        every(|_, t, name| {
            let p = &t.palette;
            for (what, fg, bg) in [
                ("text", p.text, p.surface),
                ("text on field", p.text, p.field),
                ("text on controls", p.text, t.control_fill()),
                (
                    "text on selection",
                    p.text,
                    p.selection
                        .unwrap_or_else(|| p.surface.lerp(p.accent, DEFAULT_SELECTION)),
                ),
                ("muted", p.muted, p.surface),
                ("muted on field", p.muted, p.field),
                ("on accent", p.on_accent, p.accent),
                ("on secondary", p.on_secondary, p.secondary),
                ("on danger", p.on_danger, p.danger),
                ("emphasis", p.emphasis, p.surface),
                ("success", p.success, p.surface),
                ("warning", p.warning, p.surface),
                ("danger", p.danger, p.surface),
                ("syntax", p.syntax, p.field),
                ("literal", p.literal, p.field),
            ] {
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.4, "{name}: {what} has {ratio:.2}");
            }
            for tone in [Tone::Accent, Tone::Success, Tone::Warning, Tone::Danger] {
                let tint = tone_surface(t, tone);
                let fill = p.surface.lerp(tint.with_alpha(1.0), tint.a);
                let ratio = contrast(tone_text(t, tone), fill);
                assert!(ratio >= 4.4, "{name}: {tone:?} has {ratio:.2}");
            }
        });
    }

    #[test]
    fn the_accent_is_the_published_color() {
        let nord = Scheme::from_name("Nord").expect("Nord");
        let t = UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Original);
        assert_eq!(t.with_scheme(nord, None).palette.accent, nord.dark.cyan);
        let red = t.with_scheme(nord, Some(Hue::Red));
        assert_eq!(red.palette.accent, nord.dark.red);
        assert_eq!(red.palette.surface, nord.dark.surface);
        assert_eq!(red.style, t.style);
    }

    #[test]
    fn themes_keep_their_character() {
        every(|plain, t, name| {
            let (old, new) = (&plain.palette, &t.palette);
            assert_eq!(
                old.canvas == old.surface,
                new.canvas == new.surface,
                "{name}"
            );
            if old.border == old.text {
                assert_eq!(new.border, new.text, "{name}");
            }
            assert_eq!(old.selection.is_some(), new.selection.is_some(), "{name}");
        });
        let gruvbox = Scheme::from_name("Gruvbox").expect("Gruvbox");
        let bauhaus = UicTheme::preset(ThemePreset::Bauhaus, Mode::Light, Seed::Original);
        let second = to_lch(bauhaus.with_scheme(gruvbox, None).palette.secondary);
        assert!(second.c > 0.1);
        let terminal = UicTheme::preset(ThemePreset::Terminal, Mode::Dark, Seed::Original);
        let quiet = terminal.with_scheme(gruvbox, None).palette.secondary;
        assert_eq!(quiet, gruvbox.dark.raised);
    }

    #[test]
    fn black_and_white_has_no_color_until_one_is_chosen() {
        let mono = Scheme::from_name("Mono").expect("Mono");
        for preset in ThemePreset::ALL {
            for mode in [Mode::Light, Mode::Dark] {
                let t = UicTheme::preset(preset, mode, Seed::Original);
                let p = t.with_scheme(mono, None).palette;
                for color in [p.canvas, p.surface, p.accent, p.secondary, p.border, p.text] {
                    assert!(to_lch(color).c < 0.002, "{} {mode:?}", preset.name());
                }
                let blue = t.with_scheme(mono, Some(Hue::Blue)).palette;
                assert_eq!(blue.accent, mono.colors(mode).blue);
            }
        }
    }

    #[test]
    fn hues_repeat_no_color() {
        let mono = Scheme::from_name("Mono").expect("Mono");
        assert_eq!(mono.hues(), Hue::ALL);
        for scheme in &SCHEMES {
            let hues = scheme.hues();
            assert!(
                hues.len() >= 6 && hues.contains(&scheme.accent),
                "{}",
                scheme.name
            );
            assert_eq!(Scheme::from_name(scheme.name), Some(scheme));
        }
        assert!(
            !Scheme::from_name("Nord")
                .expect("Nord")
                .hues()
                .contains(&Hue::Pink)
        );
    }
}
