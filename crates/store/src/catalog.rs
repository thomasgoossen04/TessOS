//! Curated catalog of popular Linux applications for the App Store's Discover page.

use g1::uic::{UiIcon, tr};

use crate::pacman::PkgSource;

/// Browsing categories shown on the Discover page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    All,
    Browsers,
    Development,
    Creative,
    Productivity,
    Gaming,
    System,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::All,
        Category::Browsers,
        Category::Development,
        Category::Creative,
        Category::Productivity,
        Category::Gaming,
        Category::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::All => "All",
            Category::Browsers => "Browsers",
            Category::Development => "Development",
            Category::Creative => "Creative & Media",
            Category::Productivity => "Productivity",
            Category::Gaming => "Gaming",
            Category::System => "System & Tools",
        }
    }

    pub fn translated_label(self) -> String {
        match self {
            Category::All => tr!("All"),
            Category::Browsers => tr!("Browsers"),
            Category::Development => tr!("Development"),
            Category::Creative => tr!("Creative & Media"),
            Category::Productivity => tr!("Productivity"),
            Category::Gaming => tr!("Gaming"),
            Category::System => tr!("System & Tools"),
        }
    }
}

/// One curated app entry in the Discover catalog.
#[derive(Clone, Copy, Debug)]
pub struct FeaturedApp {
    pub title: &'static str,
    pub package: &'static str,
    pub source: PkgSource,
    pub category: Category,
    pub icon: UiIcon,
    pub summary: &'static str,
}

impl FeaturedApp {
    pub fn translated_title(&self) -> String {
        match self.package {
            "tess-fiction-writer" => tr!("Fiction Writer"),
            _ => self.title.to_owned(),
        }
    }

    pub fn translated_summary(&self) -> String {
        match self.package {
            "tess-fiction-writer" => tr!(
                "Direct chapter drafts and keep characters, worlds and plans together across books."
            ),
            "firefox" => tr!("Fast, private and extensible web browser from Mozilla."),
            "chromium" => tr!("Open-source web browser project behind Chrome."),
            "zen-browser-bin" => {
                tr!("Calm, privacy-focused Firefox-based browser with vertical tabs.")
            }
            "zed" => tr!("High-performance, GPU-accelerated code editor written in Rust."),
            "neovim" => tr!("Hyperextensible Vim-based text editor for the terminal."),
            "visual-studio-code-bin" => {
                tr!("Full-featured code editor with extensions and integrated debugging.")
            }
            "docker" => tr!("Container runtime for packaging and running isolated services."),
            "blender" => {
                tr!("3D modeling, sculpting, animation, rendering and video editing suite.")
            }
            "gimp" => tr!("GNU Image Manipulation Program for photo editing and illustration."),
            "obs-studio" => {
                tr!("Screen recording and live streaming studio with Wayland capture.")
            }
            "vlc" => tr!("Versatile media player for video, audio and network streams."),
            "libreoffice-fresh" => {
                tr!("Documents, spreadsheets and presentations compatible with Office formats.")
            }
            "obsidian" => tr!("Local-first Markdown knowledge base and note-taking workspace."),
            "discord" => tr!("Voice, video and text chat for communities and teams."),
            "steam" => tr!("PC gaming platform with Proton support for Windows games."),
            "lutris" => {
                tr!("Unified game launcher for Wine, Proton, emulators and native titles.")
            }
            "btop" => tr!("Fast terminal resource monitor for CPU, memory, disks and network."),
            "fastfetch" => tr!("Quick system information summary for the terminal."),
            _ => self.summary.to_owned(),
        }
    }
}

/// Curated applications installable with one click from Arch repos or the AUR.
pub const FEATURED: &[FeaturedApp] = &[
    FeaturedApp {
        title: "Fiction Writer",
        package: "tess-fiction-writer",
        source: PkgSource::Official,
        category: Category::Creative,
        icon: UiIcon::BookOpen,
        summary: "Direct chapter drafts and keep characters, worlds and plans together across books.",
    },
    FeaturedApp {
        title: "Firefox",
        package: "firefox",
        source: PkgSource::Official,
        category: Category::Browsers,
        icon: UiIcon::Globe,
        summary: "Fast, private and extensible web browser from Mozilla.",
    },
    FeaturedApp {
        title: "Chromium",
        package: "chromium",
        source: PkgSource::Official,
        category: Category::Browsers,
        icon: UiIcon::Globe,
        summary: "Open-source web browser project behind Chrome.",
    },
    FeaturedApp {
        title: "Zen Browser",
        package: "zen-browser-bin",
        source: PkgSource::Aur,
        category: Category::Browsers,
        icon: UiIcon::Sparkles,
        summary: "Calm, privacy-focused Firefox-based browser with vertical tabs.",
    },
    FeaturedApp {
        title: "Zed",
        package: "zed",
        source: PkgSource::Official,
        category: Category::Development,
        icon: UiIcon::Code,
        summary: "High-performance, GPU-accelerated code editor written in Rust.",
    },
    FeaturedApp {
        title: "Neovim",
        package: "neovim",
        source: PkgSource::Official,
        category: Category::Development,
        icon: UiIcon::Terminal,
        summary: "Hyperextensible Vim-based text editor for the terminal.",
    },
    FeaturedApp {
        title: "VS Code",
        package: "visual-studio-code-bin",
        source: PkgSource::Aur,
        category: Category::Development,
        icon: UiIcon::Code,
        summary: "Full-featured code editor with extensions and integrated debugging.",
    },
    FeaturedApp {
        title: "Docker",
        package: "docker",
        source: PkgSource::Official,
        category: Category::Development,
        icon: UiIcon::Box,
        summary: "Container runtime for packaging and running isolated services.",
    },
    FeaturedApp {
        title: "Blender",
        package: "blender",
        source: PkgSource::Official,
        category: Category::Creative,
        icon: UiIcon::Layers,
        summary: "3D modeling, sculpting, animation, rendering and video editing suite.",
    },
    FeaturedApp {
        title: "GIMP",
        package: "gimp",
        source: PkgSource::Official,
        category: Category::Creative,
        icon: UiIcon::Palette,
        summary: "GNU Image Manipulation Program for photo editing and illustration.",
    },
    FeaturedApp {
        title: "OBS Studio",
        package: "obs-studio",
        source: PkgSource::Official,
        category: Category::Creative,
        icon: UiIcon::Camera,
        summary: "Screen recording and live streaming studio with Wayland capture.",
    },
    FeaturedApp {
        title: "VLC",
        package: "vlc",
        source: PkgSource::Official,
        category: Category::Creative,
        icon: UiIcon::Play,
        summary: "Versatile media player for video, audio and network streams.",
    },
    FeaturedApp {
        title: "LibreOffice",
        package: "libreoffice-fresh",
        source: PkgSource::Official,
        category: Category::Productivity,
        icon: UiIcon::File,
        summary: "Documents, spreadsheets and presentations compatible with Office formats.",
    },
    FeaturedApp {
        title: "Obsidian",
        package: "obsidian",
        source: PkgSource::Official,
        category: Category::Productivity,
        icon: UiIcon::BookOpen,
        summary: "Local-first Markdown knowledge base and note-taking workspace.",
    },
    FeaturedApp {
        title: "Discord",
        package: "discord",
        source: PkgSource::Official,
        category: Category::Productivity,
        icon: UiIcon::MessageSquare,
        summary: "Voice, video and text chat for communities and teams.",
    },
    FeaturedApp {
        title: "Steam",
        package: "steam",
        source: PkgSource::Official,
        category: Category::Gaming,
        icon: UiIcon::Zap,
        summary: "PC gaming platform with Proton support for Windows games.",
    },
    FeaturedApp {
        title: "Lutris",
        package: "lutris",
        source: PkgSource::Official,
        category: Category::Gaming,
        icon: UiIcon::Rocket,
        summary: "Unified game launcher for Wine, Proton, emulators and native titles.",
    },
    FeaturedApp {
        title: "btop",
        package: "btop",
        source: PkgSource::Official,
        category: Category::System,
        icon: UiIcon::Activity,
        summary: "Fast terminal resource monitor for CPU, memory, disks and network.",
    },
    FeaturedApp {
        title: "Fastfetch",
        package: "fastfetch",
        source: PkgSource::Official,
        category: Category::System,
        icon: UiIcon::Info,
        summary: "Quick system information summary for the terminal.",
    },
];

/// Returns all curated apps matching `category`.
pub fn by_category(category: Category) -> Vec<&'static FeaturedApp> {
    FEATURED
        .iter()
        .filter(|app| category == Category::All || app.category == category)
        .collect()
}
