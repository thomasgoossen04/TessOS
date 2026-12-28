//! The Default apps page: which app opens links, folders and each kind of file. The choices are the
//! ones `xdg-mime` keeps in the owner's `mimeapps.list`.

use crate::words::in_language;
use g1::uic::tr;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, TextField, column};
use g1::uic::{Tone, callout, muted, select_scrolling, settings_row, settings_section, text_field};
use tess_files::apps::{self, App, Programs};

use crate::view::MENU_ROWS;
use crate::work::{Job, Work};

/// A kind of file or link with one app for all its types.
struct Kind {
    id: &'static str,
    title: &'static str,
    hint: &'static str,
    /// The first stands for the kind: an app is on offer when it opens that one.
    types: &'static [&'static str],
}

const KINDS: [Kind; 9] = [
    Kind {
        id: "browser",
        title: "Web browser",
        hint: "Links and web pages.",
        types: &[
            "x-scheme-handler/https",
            "x-scheme-handler/http",
            "text/html",
            "application/xhtml+xml",
        ],
    },
    Kind {
        id: "mail",
        title: "Email",
        hint: "Email addresses on web pages.",
        types: &["x-scheme-handler/mailto"],
    },
    Kind {
        id: "folders",
        title: "File browser",
        hint: "Folders.",
        types: &["inode/directory"],
    },
    Kind {
        id: "text",
        title: "Text",
        hint: "Plain text, notes and settings files.",
        types: &["text/plain", "text/markdown"],
    },
    Kind {
        id: "pictures",
        title: "Pictures",
        hint: "PNG, JPEG, WebP, GIF and other pictures.",
        types: &[
            "image/png",
            "image/jpeg",
            "image/webp",
            "image/gif",
            "image/avif",
            "image/heif",
            "image/jxl",
            "image/bmp",
            "image/tiff",
            "image/svg+xml",
        ],
    },
    Kind {
        id: "videos",
        title: "Videos",
        hint: "MP4, MKV, WebM and other videos.",
        types: &[
            "video/mp4",
            "video/x-matroska",
            "video/webm",
            "video/quicktime",
            "video/x-msvideo",
            "video/mpeg",
            "video/ogg",
        ],
    },
    Kind {
        id: "music",
        title: "Music",
        hint: "MP3, FLAC, Ogg and other sound.",
        types: &[
            "audio/mpeg",
            "audio/flac",
            "audio/ogg",
            "audio/x-vorbis+ogg",
            "audio/x-opus+ogg",
            "audio/mp4",
            "audio/aac",
            "audio/x-wav",
            "audio/vnd.wave",
        ],
    },
    Kind {
        id: "documents",
        title: "PDF documents",
        hint: "",
        types: &["application/pdf"],
    },
    Kind {
        id: "archives",
        title: "Archives",
        hint: "ZIP, 7z, tar and other packed files.",
        types: &[
            "application/zip",
            "application/x-7z-compressed",
            "application/vnd.rar",
            "application/x-tar",
            "application/x-compressed-tar",
            "application/x-xz-compressed-tar",
            "application/x-zstd-compressed-tar",
            "application/x-bzip2-compressed-tar",
        ],
    },
];

/// A choice on its way to `mimeapps.list`.
type Save = (Vec<String>, App);

pub(crate) struct DefaultAppsPage {
    programs: Option<Programs>,
    /// The apps of each of [`KINDS`], looked up once per change.
    able: Vec<Vec<App>>,
    load: Option<Receiver<Programs>>,
    /// Saved one after another, since `xdg-mime` writes the whole file.
    unsaved: Vec<Save>,
    saving: Option<Receiver<Result<(), String>>>,
    open: [bool; KINDS.len()],
    /// The file ending the last section is about.
    pub(crate) ending: TextField,
    ending_open: bool,
    error: String,
}

fn sample() -> Programs {
    let app = |name: &str, types: &str| {
        let text =
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec=x\nMimeType={types}\n");
        App::parse(&format!("{}.desktop", name.to_lowercase()), &text)
    };
    let web = "x-scheme-handler/https;x-scheme-handler/http;text/html;";
    let apps = [
        app("Chromium", web),
        app("Files", "inode/directory;"),
        app("Firefox", &format!("{web}application/pdf;")),
        app("Loupe", "image/png;image/jpeg;"),
        app("mpv", "video/mp4;video/webm;audio/mpeg;audio/flac;"),
        app("Zed", "text/plain;text/markdown;"),
    ];
    Programs::new(
        apps.into_iter().flatten().collect(),
        "50:image/png:*.png\n50:text/markdown:*.md\n50:application/pdf:*.pdf\n",
    )
}

impl DefaultAppsPage {
    pub(crate) fn new() -> DefaultAppsPage {
        DefaultAppsPage {
            programs: None,
            able: Vec::new(),
            load: None,
            unsaved: Vec::new(),
            saving: None,
            open: [false; KINDS.len()],
            ending: TextField::default(),
            ending_open: false,
            error: String::new(),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            if self.programs.is_none() {
                self.show(sample());
            }
        } else if self.saving.is_none() && self.unsaved.is_empty() {
            self.load = Some(work.spawn(Programs::load));
        }
    }

    fn show(&mut self, programs: Programs) {
        self.able = KINDS
            .iter()
            .map(|kind| programs.able(kind.types[0]))
            .collect();
        self.programs = Some(programs);
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(programs) = self.load.poll() {
            self.show(programs);
        }
        if let Some(Err(e)) = self.saving.poll() {
            self.error = e;
            // The page shows what the files say again.
            self.unsaved.clear();
            self.refresh(work);
        }
        if self.saving.is_none() && !self.unsaved.is_empty() {
            let (types, app) = self.unsaved.remove(0);
            if !work.simulated() {
                self.saving = Some(work.spawn(move || {
                    let types: Vec<&str> = types.iter().map(String::as_str).collect();
                    apps::set_default(&types, &app)
                }));
            }
        }
    }

    fn choose(&mut self, types: &[&str], app: App) {
        let Some(mut programs) = self.programs.take() else {
            return;
        };
        programs.choose(types, &app);
        self.show(programs);
        // Read before the choice.
        self.load = None;
        self.error.clear();
        let types = types.iter().map(|t| (*t).to_owned()).collect();
        self.unsaved.push((types, app));
    }

    /// The name of the app chosen for `mime`.
    #[cfg(test)]
    pub(crate) fn chosen(&self, mime: &str) -> Option<String> {
        let programs = self.programs.as_ref()?;
        programs
            .is_chosen(mime)
            .then(|| programs.able(mime).remove(0).name)
    }

    pub(crate) fn render(&mut self) -> Element {
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(&tr!("Default apps"), &self.error, Tone::Danger));
        }
        let Some(programs) = &self.programs else {
            return page.child(muted(&tr!("Reading the installed apps…")));
        };
        let mut chosen: Option<(Vec<&str>, App)> = None;
        let mut rows = Vec::new();
        for ((kind, able), open) in KINDS.iter().zip(&self.able).zip(&mut self.open) {
            let control = if able.is_empty() {
                muted(&tr!("No app for this is installed"))
            } else {
                let id = format!("app-{}", kind.id);
                let known = programs.is_chosen(kind.types[0]);
                let (control, app) = pick_app(&id, able, known, open);
                if let Some(app) = app {
                    // The app may not open every type of the kind; those keep theirs.
                    let types = kind.types.iter().enumerate();
                    let types = types
                        .filter(|(i, mime)| *i == 0 || programs.handles(&app, mime))
                        .map(|(_, mime)| *mime)
                        .collect();
                    chosen = Some((types, app));
                }
                control
            };
            rows.push(settings_row(
                &in_language(kind.title),
                &in_language(kind.hint),
                control,
            ));
        }
        page = page.child(settings_section(
            &tr!("Apps"),
            &tr!("What opens when you click a link or a file."),
            rows,
        ));
        self.ending.placeholder = tr!("Such as docx");

        let field = text_field(&mut self.ending).width(240.0);
        let mut rows = vec![settings_row(
            &tr!("File ending"),
            &tr!("The letters after the last dot of the file's name."),
            field,
        )];
        let ending = self.ending.text.trim();
        if !ending.is_empty() {
            match programs.type_of(ending) {
                Some(mime) => {
                    // Those made for the type come first, then every other app.
                    let mut all = programs.able(mime);
                    let made = all.len();
                    for app in programs.pickable() {
                        if !all[..made].iter().any(|a| a.id == app.id) {
                            all.push(app.clone());
                        }
                    }
                    let known = programs.is_chosen(mime);
                    let (control, app) = pick_app("app-ending", &all, known, &mut self.ending_open);
                    if let Some(app) = app {
                        chosen = Some((vec![mime], app));
                    }
                    rows.push(settings_row(&tr!("Opens with"), mime, control));
                }
                None => rows.push(settings_row(
                    &tr!("Opens with"),
                    "",
                    muted(&tr!("No file type has this ending")),
                )),
            }
        }
        page = page.child(settings_section(
            &tr!("One file type"),
            &tr!("An app for files with one ending, whichever apps are made for it."),
            rows,
        ));
        if let Some((types, app)) = chosen {
            let types: Vec<String> = types.into_iter().map(str::to_owned).collect();
            let types: Vec<&str> = types.iter().map(String::as_str).collect();
            self.choose(&types, app);
        }
        page
    }
}

/// A dropdown of `apps`, and the one just picked. The first is the default when it is `known`.
fn pick_app(id: &str, apps: &[App], known: bool, open: &mut bool) -> (Element, Option<App>) {
    let not_chosen = tr!("Not chosen");
    let mut names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
    if !known {
        names.insert(0, &not_chosen);
    }
    let mut index = 0;
    let menu = select_scrolling(id, &names, &mut index, open, MENU_ROWS).width(240.0);
    let picked = menu
        .changed()
        .then(|| {
            let index = if known {
                Some(index)
            } else {
                index.checked_sub(1)
            };
            index.and_then(|i| apps.get(i)).cloned()
        })
        .flatten();
    (menu, picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_goes_to_the_types_the_app_opens() {
        let mut page = DefaultAppsPage::new();
        page.show(sample());
        let programs = page.programs.as_ref().expect("programs");
        let loupe = programs.able("image/png").remove(0);
        assert!(programs.handles(&loupe, "image/jpeg"));
        assert!(!programs.handles(&loupe, "image/gif"));
        assert_eq!(page.chosen("image/png"), None);
        page.choose(&["image/png", "image/jpeg"], loupe);
        assert_eq!(page.chosen("image/jpeg").as_deref(), Some("Loupe"));
        assert_eq!(page.unsaved.len(), 1);
    }
}
