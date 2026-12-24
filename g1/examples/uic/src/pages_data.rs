//! Data display, rich text, layout shells, and Mail showcase pages (28..=42, but 37).

use g1::ui::{Element, Justify, column, label, row, shader, spacer, store};
use g1::uic::{
    Catalog, Column, Diff, LucideIcon, RowSelection, Size, Tone, Variant, avatar, badge, body_text,
    btn_outline, btn_primary, code_block_highlighted, code_view, color_picker, current_theme,
    data_table, diff_view, diff_viewer, empty_state, field, heading, icon_button, inline_code,
    kv_row, kv_text, log_viewer, markdown, master_detail, muted, notification_item, number_stepper,
    pagination, resizable_split, search_input, segmented, separator, set_catalog, settings_row,
    settings_section, sidebar_item, skeleton, skeleton_card, slider, sparkline, split_pane,
    status_bar, switch_toggle, table_cell, table_header, table_row, text_area, text_field,
    timeline_item, tr, tree_item, trn,
};

use crate::doc::{demo, p, page, props_table, sub};
use crate::shaders;
use crate::state::{Demo, SWATCHES};

pub(crate) fn table_page(d: &mut Demo) -> Element {
    let files = file_table(d);
    let selected = d.files.selected().count();
    let status = match d.last_file {
        Some(row) => format!("{selected} selected, last opened render-{row:06}.png"),
        None => format!("{selected} selected"),
    };
    let t = current_theme();
    let w = [110.0, 120.0, 70.0, 0.0];
    let tbl = column()
        .full_width()
        .border(1.0, t.panel_border())
        .rounded(t.style.radius)
        .clip()
        .child(table_header(&["Crate", "Role", "Deps", "Notes"], &w))
        .child(table_row(
            &["g1-core", "Foundation", "0", "std only"],
            &w,
            false,
        ))
        .child(table_row(
            &["g1-ui", "Framework", "2", "flex + quad renderer"],
            &w,
            true,
        ))
        .child(table_row(
            &["g1-uic", "Components", "3", "18 themes + Lucide icons"],
            &w,
            false,
        ));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Table",
            "Structured rows with fixed or growing columns, and a table to sort and select in.",
        ))
        .child(demo("table-basic", &mut d.tabs[50], tbl))
        .child(sub(
            "Data table",
            "100,000 rows, of which only the visible ones are built. Click a title to sort, drag the \
             edge between two titles, select with Ctrl, Shift and the arrow keys, open with a double \
             click or Enter.",
        ))
        .child(demo("table-data", &mut d.tabs[74], files))
        .child(muted(&status))
        .child(props_table(&[
            p(
                "sortable",
                "&dyn Fn(usize, usize, usize) -> Ordering",
                "",
                "Orders two rows by a column; titles then sort.",
            ),
            p(
                "selection",
                "RowSelection",
                "None",
                "None, One or Many rows.",
            ),
            p("empty", "Element", "\"No rows\"", "Shown without rows."),
            p(
                "build",
                "FnMut(usize, usize) -> Element",
                "",
                "Makes the cell of a row and column.",
            ),
            p(
                "Column::width",
                "f32",
                "shared",
                "The width to start with.",
            ),
            p("Column::min_width", "f32", "48", "The least it can be dragged to."),
            p("Column::right", "()", "off", "Aligns title and cells right."),
            p("Column::unsortable", "()", "off", "Leaves the column out of sorting."),
        ]))
}

const FILES: usize = 100_000;

/// The size in KB of a made-up file.
fn file_size(row: usize) -> usize {
    row * 7919 % 10_007
}

fn file_state(row: usize) -> (&'static str, Tone) {
    match row * 31 % 7 {
        0 => ("Failed", Tone::Danger),
        1 | 2 => ("Queued", Tone::Warning),
        _ => ("Done", Tone::Success),
    }
}

fn file_table(d: &mut Demo) -> Element {
    let columns = [
        Column::new("Name").min_width(120.0),
        Column::new("State").width(110.0),
        Column::new("Size").width(110.0).right(),
        Column::new("").width(56.0).unsortable(),
    ];
    let last = &mut d.last_file;
    let table = data_table("files", &mut d.files, &columns, FILES)
        .sortable(&|column, a, b| match column {
            0 => a.cmp(&b),
            1 => file_state(a).0.cmp(file_state(b).0),
            _ => file_size(a).cmp(&file_size(b)),
        })
        .selection(RowSelection::Many)
        .build(|row, column| match column {
            0 => table_cell(format!("render-{row:06}.png")),
            1 => {
                let (state, tone) = file_state(row);
                badge(state, tone)
            }
            2 => table_cell(format!("{} KB", file_size(row))),
            _ => {
                let more = icon_button(
                    &format!("file-{row}"),
                    LucideIcon::Eye,
                    Variant::Ghost,
                    Size::Sm,
                );
                if more.clicked() {
                    *last = Some(row);
                }
                more
            }
        });
    if let Some(row) = d.files.opened() {
        d.last_file = Some(row);
    }
    let t = current_theme();
    column()
        .full_width()
        .border(1.0, t.panel_border())
        .rounded(t.style.radius)
        .clip()
        .child(table.height(360.0))
}

pub(crate) fn tree_page(d: &mut Demo) -> Element {
    let mut tree = column().width(280.0).gap(2.0);
    let r0 = tree_item("tr-0", "crates", 0, true, &mut d.tree_root, d.tree_sel == 0);
    if r0.clicked() {
        d.tree_sel = 0;
    }
    tree = tree.child(r0);
    if d.tree_root {
        let r1 = tree_item("tr-1", "uic/src", 1, true, &mut d.tree_src, d.tree_sel == 1);
        if r1.clicked() {
            d.tree_sel = 1;
        }
        tree = tree.child(r1);
        if d.tree_src {
            let mut leaf = false;
            let r2 = tree_item("tr-2", "lib.rs", 2, false, &mut leaf, d.tree_sel == 2);
            if r2.clicked() {
                d.tree_sel = 2;
            }
            let r3 = tree_item("tr-3", "theme.rs", 2, false, &mut leaf, d.tree_sel == 3);
            if r3.clicked() {
                d.tree_sel = 3;
            }
            tree = tree.child(r2).child(r3);
        }
    }
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Tree View",
            "Expandable hierarchical file list.",
        ))
        .child(demo("tree-basic", &mut d.tabs[51], tree))
}

pub(crate) fn timeline_page(d: &mut Demo) -> Element {
    let tl = column()
        .width(440.0)
        .child(timeline_item(
            "Implemented g1-uic",
            "Added 50+ components, 18 peer themes, and OKLCH seed colors.",
            "2m ago",
            Tone::Success,
            false,
        ))
        .child(timeline_item(
            "Added g1-ui hooks",
            "Exposed frame helpers for custom component crates.",
            "15m ago",
            Tone::Accent,
            true,
        ));
    let kv = column()
        .width(340.0)
        .gap(8.0)
        .child(kv_text("Preset", d.preset().name()))
        .child(kv_text(
            "Accent",
            d.accents(current_theme().palette.accent)[d.accent_idx()].0,
        ))
        .child(kv_row("Status", badge("Ready", Tone::Success)));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Timeline",
            "Chronological events and key-value rows.",
        ))
        .child(demo("timeline-basic", &mut d.tabs[52], tl))
        .child(demo("timeline-kv", &mut d.tabs[53], kv))
}

pub(crate) fn skeleton_page(d: &mut Demo) -> Element {
    let sk = column()
        .width(400.0)
        .gap(10.0)
        .child(skeleton_card())
        .child(skeleton(260.0, 12.0, 4.0))
        .child(skeleton(180.0, 12.0, 4.0));
    let emp = empty_state(
        "No workspaces yet",
        "Create a project to start building with g1-uic.",
        Some(btn_primary("New project")),
    )
    .width(420.0);
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Skeleton",
            "Loading placeholders and empty states.",
        ))
        .child(demo("skeleton-basic", &mut d.tabs[54], sk))
        .child(demo("skeleton-empty", &mut d.tabs[55], emp))
}

pub(crate) fn code_page(d: &mut Demo) -> Element {
    let source: Vec<&str> = include_str!("pages_data.rs").lines().collect();
    let cb = code_block_highlighted(
        "demo-code",
        "rust",
        &[
            "// Resolve a seeded theme and apply it",
            "let theme = UicTheme::preset(ThemePreset::Dusk, Mode::Dark, Seed::Amber);",
            "apply_theme(cx, theme);",
            "let save = btn_primary(\"Save\");",
        ],
        true,
    );
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Code Block",
            "Syntax-highlighted snippet viewer with copy button.",
        ))
        .child(demo("code-basic", &mut d.tabs[56], cb))
        .child(sub(
            "Long files",
            "code_view scrolls on its own and builds only the lines that show.",
        ))
        .child(code_view("demo-long-code", "rust", &source, 260.0))
}

pub(crate) fn markdown_page(d: &mut Demo) -> Element {
    let md = markdown(
        "demo-md",
        &[
            "### Lightweight Markdown",
            "Supports **bold** text, `inline code`, and lists:",
            "- Zero external parser dependencies",
            "- Shares the active `UicTheme` palette",
            "> Built directly on g1-ui flex containers.",
            "```rust",
            "let count = 42;",
            "```",
        ],
    )
    .full_width();
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Markdown",
            "Basic block and inline Markdown rendering.",
        ))
        .child(demo("markdown-basic", &mut d.tabs[57], md))
}

const PATCH: &str = "@@ -12,4 +12,5 @@ fn main() {
 let mut app = App::default();
-let options = AppOptions { size: (800, 600), ..Default::default() };
+let options = AppOptions { size: (1280, 800), ..Default::default() };
+app.load(\"notes.txt\");
 run(&mut app, options)?;
 Ok(())
";

pub(crate) fn diff_logs_page(d: &mut Demo) -> Element {
    let df = diff_viewer(
        "crates/uic/src/lib.rs",
        &[
            "@@ -1,2 +1,4 @@",
            " pub use badge::{avatar, badge};",
            "-// empty scaffold",
            "+pub use seed::{Seed, apply_seed};",
            "+pub use theme::{Mode, ThemePreset, UicTheme};",
        ],
    );
    let filt = segmented(
        "demo-log-filter",
        &["All", "INFO+", "WARN+", "ERR"],
        d.log_filter,
    );
    if let Some(i) = filt.selected() {
        d.log_filter = i;
    }
    let lv = log_viewer(
        &[0, 1, 2, 3],
        &["12:00:01", "12:00:02", "12:00:05", "12:00:09"],
        &[
            "Parsed 18 themes from themes.json",
            "Window opened at 1280x800",
            "Slow frame: 21.4ms",
            "Connection refused on peer socket",
        ],
        d.log_filter as u8,
    );
    let logs = column().full_width().gap(10.0).child(filt).child(lv);
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Diff & Logs",
            "Unified diff and severity-filtered log viewers.",
        ))
        .child(demo("diff-basic", &mut d.tabs[58], df))
        .child(sub(
            "Files",
            "diff_view numbers the lines, marks the part of a line that changed and shows both sides.",
        ))
        .child(column().height(150.0).child(diff_view(
            "demo-diff",
            "rust",
            &Diff::parse(PATCH),
            true,
        )))
        .child(demo("diff-log", &mut d.tabs[59], logs))
}

pub(crate) fn sparkline_color_page(d: &mut Demo) -> Element {
    let sp = row()
        .gap(24.0)
        .align_center()
        .child(sparkline(
            &[4.0, 9.0, 7.0, 14.0, 18.0, 16.0, 24.0, 21.0],
            Tone::Accent,
            28.0,
        ))
        .child(sparkline(
            &[22.0, 19.0, 20.0, 14.0, 11.0, 8.0, 9.0, 5.0],
            Tone::Danger,
            28.0,
        ));
    let cp = color_picker("demo-swatches", &SWATCHES, &mut d.swatch_idx);
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Sparkline & Color",
            "Compact trend bars and swatch pickers.",
        ))
        .child(demo("widgets-spark", &mut d.tabs[60], sp))
        .child(demo("widgets-color", &mut d.tabs[61], cp))
}

pub(crate) fn notification_page(d: &mut Demo) -> Element {
    let mut col = column().width(420.0).gap(8.0);
    if d.notif[0] {
        let n = notification_item(
            "nf-1",
            "Build succeeded",
            "cargo xtask check finished with zero warnings.",
            "just now",
            Tone::Success,
            true,
        );
        if n.changed() {
            d.notif[0] = false;
        }
        col = col.child(n);
    }
    if d.notif[1] {
        let n = notification_item(
            "nf-2",
            "Theme updated",
            "Switched seed color using OKLCH matching.",
            "4m ago",
            Tone::Accent,
            false,
        );
        if n.changed() {
            d.notif[1] = false;
        }
        col = col.child(n);
    }
    if !d.notif[0] && !d.notif[1] {
        let restore = btn_outline("Restore notifications");
        if restore.clicked() {
            d.notif = [true, true];
        }
        col = col.align_center().child(restore);
    }
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Notification",
            "Dismissible inbox notification items.",
        ))
        .child(demo("notification-basic", &mut d.tabs[62], col))
}

pub(crate) fn layouts_page(d: &mut Demo) -> Element {
    let t = current_theme();
    let settings = settings_section(
        "Compiler",
        "Default build flags for this workspace.",
        vec![
            settings_row(
                "Incremental",
                "Reuse compiled artifacts.",
                switch_toggle("", &mut d.switch_a),
            ),
            settings_row(
                "Verbose logs",
                "Print extra timing lines.",
                switch_toggle("", &mut d.switch_b),
            ),
        ],
    )
    .full_width();

    let mut list = column().padding(8.0).gap(4.0);
    let items = ["Overview", "Settings", "Logs"];
    for (i, &name) in items.iter().enumerate() {
        let si = sidebar_item(&format!("md-item-{i}"), name, d.md_item == i, "");
        if si.clicked() {
            d.md_item = i;
        }
        list = list.child(si);
    }
    let detail = column()
        .padding(16.0)
        .gap(6.0)
        .child(heading(items[d.md_item], 3))
        .child(body_text(
            "Select an item on the left to inspect its details.",
        ));
    let md = master_detail(170.0, list, detail).height(160.0);

    let sp = column()
        .full_width()
        .height(140.0)
        .border(1.0, t.panel_border())
        .rounded(t.style.radius)
        .clip()
        .child(
            split_pane(
                0.38,
                false,
                column().padding(12.0).child(muted("Left pane (38%)")),
                column().padding(12.0).child(muted("Right pane (62%)")),
            )
            .grow(1.0),
        )
        .child(status_bar(
            vec![muted("main"), muted("0 warnings")],
            vec![muted("UTF-8")],
        ));

    let pane = |text: &str| column().padding(12.0).child(muted(text));
    let side = resizable_split(
        "split-side",
        &mut d.split_side,
        true,
        pane("Editor"),
        pane("Terminal"),
    );
    let resizable = column()
        .full_width()
        .height(240.0)
        .border(1.0, t.panel_border())
        .rounded(t.style.radius)
        .clip()
        .child(resizable_split(
            "split-main",
            &mut d.split,
            false,
            pane("Files"),
            side,
        ));

    column()
        .gap(16.0)
        .child(page(
            "Layouts",
            "Layouts",
            "Settings groups, master-detail, split panes, and status bars.",
        ))
        .child(demo("layouts-settings", &mut d.tabs[43], settings))
        .child(demo("layouts-master", &mut d.tabs[44], md))
        .child(demo("layouts-split", &mut d.tabs[45], sp))
        .child(sub(
            "Resizable split",
            "Drag a line, or press Tab to reach it and move it with the arrow keys.",
        ))
        .child(demo("layouts-resizable", &mut d.tabs[75], resizable))
}

struct Letter {
    initials: &'static str,
    sender: &'static str,
    subject: &'static str,
    time: &'static str,
    tag: &'static str,
    tone: Tone,
    body: &'static str,
}

const LETTERS: &[Letter] = &[
    Letter {
        initials: "MK",
        sender: "Maren K.",
        subject: "18 house styles ready for review",
        time: "09:42",
        tag: "Design",
        tone: Tone::Accent,
        body: "Try switching between Dusk, Office, Glass, Terminal, Bauhaus, and Pixel in the sidebar. Selection and your reply draft stay intact across theme and seed changes.",
    },
    Letter {
        initials: "TR",
        sender: "Tomas R.",
        subject: "OKLCH contrast check passed",
        time: "Yesterday",
        tag: "QA",
        tone: Tone::Success,
        body: "All 16 seed colors preserve at least 4.5:1 foreground contrast on accent, secondary, surface, and field roles in both light and dark modes.",
    },
    Letter {
        initials: "NL",
        sender: "Nadia L.",
        subject: "Lucide icon cache numbers",
        time: "Mon",
        tag: "Perf",
        tone: Tone::Neutral,
        body: "Union-SDF rasterization caches each (icon, pixel size, color, stroke) key as a g1::ui::Image so frames stay well under budget.",
    },
    Letter {
        initials: "OP",
        sender: "Ops Bot",
        subject: "Nightly check reminder",
        time: "Sun",
        tag: "Alert",
        tone: Tone::Warning,
        body: "Run cargo xtask check before the final commit to verify formatting, clippy, tests, and cross-platform type-checks.",
    },
];

pub(crate) fn shaders_page(d: &mut Demo) -> Element {
    let quad = shader(
        shaders::geist_glow(),
        [d.shader_intensity, 0.0, 0.0, 0.0],
        [0.0; 4],
    )
    .size(480.0, 160.0)
    .rounded(8.0);
    let ctrl = row()
        .gap(12.0)
        .align_center()
        .child(muted("Intensity"))
        .child(slider("shader-intensity", &mut d.shader_intensity, 0.15, 1.0).width(200.0))
        .child(muted(&format!("{:.0}%", d.shader_intensity * 100.0)));
    let preview = column().gap(14.0).align_center().child(quad).child(ctrl);
    column()
        .gap(16.0)
        .child(page(
            "Rendering",
            "Shaders",
            "Custom GPU shaders written with g1::gpu::shader! and drawn inline with UI elements.",
        ))
        .child(demo("shader-basic", &mut d.tabs[46], preview))
        .child(props_table(&[
            p(
                "Shader::register",
                "(&'static ShaderModule, &str, &str)",
                "-",
                "Register and cache a custom shader pipeline",
            ),
            p(
                "shader",
                "(Shader, [f32; 4], [f32; 4])",
                "-",
                "Create a shader element with push-constant p0/p1",
            ),
            p(
                "ShaderParams",
                "repr(C) 80 bytes",
                "-",
                "viewport, size, rect, time, corner_radius, opacity, srgb, p0, p1",
            ),
        ]))
}

const LANGUAGES: [(&str, &str, &str); 3] = [
    ("English", "", ""),
    ("Deutsch", "de", include_str!("lang/de.json")),
    ("Français", "fr", include_str!("lang/fr.json")),
];

pub(crate) fn translation_page(d: &mut Demo) -> Element {
    let picker = segmented(
        "i18n-language",
        &LANGUAGES.map(|(name, _, _)| name),
        d.language,
    );
    if let Some(i) = picker.selected() {
        d.language = i;
        let (_, tag, json) = LANGUAGES[i];
        let catalog = match tag {
            "" => Catalog::default(),
            tag => Catalog::parse_json(tag, json).expect("the bundled catalogs are valid"),
        };
        set_catalog(catalog);
    }
    let count = u64::try_from(d.file_count).unwrap_or_default();
    let preview = column()
        .width(440.0)
        .gap(12.0)
        .child(picker)
        .child(body_text(&tr!("Hello, {name}!", name = "Ada")))
        .child(number_stepper("i18n-count", &mut d.file_count, 0, 99, 1))
        .child(body_text(&trn!(
            count,
            "{n} file selected",
            "{n} files selected"
        )))
        .child(row().gap(8.0).child(btn_primary(&tr!("Save"))))
        .child(pagination("i18n-pages", &mut d.file_page, 3))
        .child(code_block_highlighted(
            "i18n-code",
            "rust",
            &["tr!(\"Save\");"],
            false,
        ));

    column()
        .gap(16.0)
        .child(page(
            "Platform",
            "Translation",
            "Text looked up in a catalog per language, with placeholders and plurals.",
        ))
        .child(demo("i18n-basic", &mut d.i18n_tab, preview))
        .child(props_table(&[
            p(
                "tr!",
                "String",
                "-",
                "A translated text, with {name} placeholders",
            ),
            p(
                "trn!",
                "String",
                "-",
                "A translated singular or plural for a count",
            ),
            p(
                "set_catalog",
                "Catalog",
                "source text",
                "Chooses the language of the process",
            ),
            p(
                "untranslated",
                "Vec<String>",
                "-",
                "Keys the catalog in use lacks",
            ),
        ]))
}

pub(crate) fn storage_page(d: &mut Demo) -> Element {
    let local = store::local();
    let session = store::session();
    let input = text_field(&mut d.storage_note);
    if input.changed() {
        local.set("docs.note", &d.storage_note.text);
    }
    let clear_local = btn_outline("Clear local");
    if clear_local.clicked() {
        local.clear();
        d.storage_note.set_text("");
    }
    let clear_session = btn_outline("Clear session");
    if clear_session.clicked() {
        session.clear();
    }
    let backing = if local.is_persistent() {
        "Persistent (g1-store)"
    } else {
        "In-memory fallback"
    };
    let preview = column()
        .width(440.0)
        .gap(12.0)
        .child(field(
            "Persistent note",
            "Written to docs.note on every edit and restored on relaunch.",
            input,
        ))
        .child(row().gap(8.0).child(clear_local).child(clear_session))
        .child(kv_text("Backing store", backing))
        .child(kv_text("Local visits", &d.visits.to_string()))
        .child(kv_text("Session opens", &d.opens.to_string()))
        .child(kv_text(
            "Key counts",
            &format!("{} local · {} session", local.len(), session.len()),
        ));

    let keys = local.keys();
    let mut keys_col = column().gap(6.0).child(sub(
        "Local keys",
        "Sorted keys currently stored under this app's storage_id.",
    ));
    if keys.is_empty() {
        keys_col = keys_col.child(muted("(empty)"));
    } else {
        for chunk in keys.chunks(4) {
            let mut r = row().gap(6.0);
            for k in chunk {
                r = r.child(inline_code(k));
            }
            keys_col = keys_col.child(r);
        }
    }

    column()
        .gap(16.0)
        .child(page(
            "Platform",
            "Storage",
            "Scoped persistent (Local) and in-memory (Session) key-value storage backed by g1-store.",
        ))
        .child(demo("storage-note", &mut d.tabs[47], preview))
        .child(keys_col)
        .child(props_table(&[
            p("store::local()", "&'static Store", "-", "Persistent app-scoped store (ui-local.g1s)"),
            p("store::session()", "&'static Store", "-", "In-memory store cleared on exit"),
            p("get / set / remove / clear", "String, i64, f64, bool", "-", "Typed key-value operations returning Option/bool"),
        ]))
}

pub(crate) fn mail_showcase(d: &mut Demo) -> Element {
    let t = current_theme();
    let folders = ["Inbox", "Starred"];
    let mut folder_col = column().padding(10.0).gap(4.0).width(150.0).shrink(0.0);
    for (i, &name) in folders.iter().enumerate() {
        let count = if i == 0 {
            LETTERS.len().to_string()
        } else {
            d.mail_starred.iter().filter(|&&s| s).count().to_string()
        };
        let fi = sidebar_item(&format!("mail-f-{i}"), name, d.mail_folder == i, &count);
        if fi.clicked() {
            d.mail_folder = i;
        }
        folder_col = folder_col.child(fi);
    }

    let needle = d.mail_query.text.to_ascii_lowercase();
    let mut list_col = column()
        .padding(10.0)
        .gap(6.0)
        .width(260.0)
        .shrink(0.0)
        .child(search_input("mail-search", &mut d.mail_query, ""));
    for (i, l) in LETTERS.iter().enumerate() {
        if d.mail_folder == 1 && !d.mail_starred[i] {
            continue;
        }
        if !needle.is_empty()
            && !l.subject.to_ascii_lowercase().contains(&needle)
            && !l.sender.to_ascii_lowercase().contains(&needle)
        {
            continue;
        }
        let active = d.mail_sel == i;
        let sel_bg = t
            .palette
            .selection
            .unwrap_or_else(|| t.palette.accent.with_alpha(0.14));
        let item = column()
            .id(format!("mail-row-{i}").as_str())
            .padding(10.0)
            .gap(4.0)
            .rounded(t.style.radius)
            .background(if active { sel_bg } else { t.palette.surface })
            .border(
                1.0,
                if active {
                    t.palette.accent
                } else {
                    t.palette.line
                },
            )
            .focusable()
            .child(
                row()
                    .justify(Justify::SpaceBetween)
                    .child(label(l.sender).text_size(12.5).medium())
                    .child(muted(l.time)),
            )
            .child(label(l.subject).text_size(12.5).truncate())
            .child(badge(l.tag, l.tone));
        if item.clicked() {
            d.mail_sel = i;
            d.mail_sent = false;
        }
        list_col = list_col.child(item);
    }

    let cur = &LETTERS[d.mail_sel.min(LETTERS.len() - 1)];
    let star_btn = icon_button(
        "mail-star",
        LucideIcon::Star,
        if d.mail_starred[d.mail_sel] {
            Variant::Primary
        } else {
            Variant::Outline
        },
        Size::Sm,
    );
    if star_btn.clicked() {
        d.mail_starred[d.mail_sel] = !d.mail_starred[d.mail_sel];
    }
    let send_btn = btn_primary("Send reply");
    if send_btn.clicked() && !d.mail_reply.text.trim().is_empty() {
        d.mail_reply.set_text("");
        d.mail_sent = true;
    }

    let mut reader = column()
        .padding(18.0)
        .gap(12.0)
        .grow(1.0)
        .child(heading(cur.subject, 2))
        .child(
            row()
                .gap(10.0)
                .align_center()
                .child(avatar(cur.initials, cur.tone, Size::Md))
                .child(
                    column()
                        .child(label(cur.sender).text_size(13.0).medium())
                        .child(muted(&format!("To me · {}", cur.time))),
                )
                .child(spacer())
                .child(badge(cur.tag, cur.tone))
                .child(star_btn),
        )
        .child(separator())
        .child(body_text(cur.body))
        .child(separator())
        .child(text_area(&mut d.mail_reply, 90.0))
        .child(row().justify(Justify::End).gap(8.0).child(send_btn));
    if d.mail_sent {
        reader = reader.child(muted("Reply saved in memory (no network request sent)."));
    }

    let shell = master_detail(150.0, folder_col, master_detail(260.0, list_col, reader));
    column()
        .gap(16.0)
        .child(page(
            "Showcase",
            "Mail",
            "Combined inbox state kept in memory across theme, seed, and mode switches.",
        ))
        .child(shell)
}
