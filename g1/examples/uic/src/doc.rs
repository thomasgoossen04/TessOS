//! Shared documentation page builders: headers, sections, Preview/Code demo cards, prop tables.

use g1::ui::{Align, Element, Justify, column, div, label, row};
use g1::uic::{
    Material, breadcrumb, code_block_highlighted, current_theme, heading, lead, muted, panel_frame,
    segmented, separator, table_header, table_row,
};

const SNIPPETS: &str = include_str!("snippets.txt");

pub(crate) struct Prop {
    pub(crate) name: &'static str,
    pub(crate) ty: &'static str,
    pub(crate) def: &'static str,
    pub(crate) desc: &'static str,
}

pub(crate) const fn p(
    name: &'static str,
    ty: &'static str,
    def: &'static str,
    desc: &'static str,
) -> Prop {
    Prop {
        name,
        ty,
        def,
        desc,
    }
}

pub(crate) fn snippet(id: &str) -> Vec<&'static str> {
    let mut lines = SNIPPETS.lines();
    let header = format!("### {id}");
    while let Some(line) = lines.next() {
        if line.trim() == header {
            let mut out = Vec::new();
            for body in lines {
                if body.starts_with("### ") {
                    break;
                }
                out.push(body);
            }
            while out.last().is_some_and(|l| l.trim().is_empty()) {
                out.pop();
            }
            return out;
        }
    }
    vec!["// snippet not found"]
}

pub(crate) fn page(group: &str, title: &str, summary: &str) -> Element {
    column()
        .gap(6.0)
        .child(breadcrumb(&["Docs", group, title]))
        .child(div().height(4.0))
        .child(heading(title, 1))
        .child(lead(summary))
        .child(div().height(8.0))
}

pub(crate) fn section(title: &str) -> Element {
    column()
        .gap(8.0)
        .padding_xy(0.0, 6.0)
        .child(heading(title, 2))
        .child(separator())
}

pub(crate) fn sub(title: &str, text: &str) -> Element {
    column()
        .gap(2.0)
        .child(heading(title, 3))
        .child(muted(text))
}

pub(crate) fn demo(id: &str, tab: &mut usize, preview: Element) -> Element {
    let t = current_theme();
    let bp = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let seg = segmented(&format!("{id}-tab"), &["Preview", "Code"], *tab);
    if let Some(i) = seg.selected() {
        *tab = i;
    }

    let header_bg = if t.style.material == Material::Glass {
        if t.mode.is_dark() {
            g1::ui::Color::rgba(1.0, 1.0, 1.0, 0.06)
        } else {
            g1::ui::Color::rgba(1.0, 1.0, 1.0, 0.35)
        }
    } else if t.has_backdrop() {
        bp.field.with_alpha(0.75)
    } else {
        bp.field
    };
    let mut header = row()
        .height(40.0)
        .padding_xy(12.0, 0.0)
        .justify(Justify::SpaceBetween)
        .align_center()
        .background(header_bg);
    header = header.child(seg);
    header = header.child(muted(id));

    let body = if *tab == 0 {
        column()
            .min_height(132.0)
            .padding(t.dense(24.0))
            .gap(12.0)
            .align(Align::Center)
            .justify(Justify::Center)
            .background(if t.surface_blur() > 0.0 {
                g1::ui::Color::TRANSPARENT
            } else {
                t.surface_fill()
            })
            .child(preview)
    } else {
        let lines = snippet(id);
        // The demo frame supplies the border and corners.
        code_block_highlighted(&format!("{id}-code"), "rust", &lines, false)
            .rounded(0.0)
            .border_width(0.0)
    };

    let mut frame = column()
        .full_width()
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(bw, t.panel_border())
        .rounded(t.style.panel_radius)
        .clip()
        .child(header)
        .child(div().full_width().height(bw).background(bp.line))
        .child(body);
    frame = panel_frame(frame.shadows(bp.panel_shadow));
    if t.style.material == Material::Pixel {
        frame = frame.padding(9.0);
    }
    frame
}

pub(crate) fn code(id: &str, lang: &str) -> Element {
    let lines = snippet(id);
    code_block_highlighted(id, lang, &lines, false)
}

pub(crate) fn props_table(rows: &[Prop]) -> Element {
    let t = current_theme();
    let bw = t.style.border_width.max(1.0);
    let widths = [150.0, 190.0, 90.0, 0.0];
    let mut table = column()
        .full_width()
        .border(bw, t.panel_border())
        .rounded(t.style.panel_radius)
        .clip()
        .child(table_header(
            &["Prop", "Type", "Default", "Description"],
            &widths,
        ));
    for (i, item) in rows.iter().enumerate() {
        let def = if item.def.is_empty() { "-" } else { item.def };
        table = table.child(table_row(
            &[item.name, item.ty, def, item.desc],
            &widths,
            i % 2 == 1,
        ));
    }
    column()
        .gap(8.0)
        .child(label("API Reference").text_size(14.5).medium())
        .child(table)
}
