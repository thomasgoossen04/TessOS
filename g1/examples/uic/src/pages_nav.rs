//! Navigation and overlay component pages (19..=27).

use g1::ui::{Element, column, row};
use g1::uic::{
    Size, Variant, accordion, body_text, breadcrumb, btn, btn_danger, btn_outline, btn_secondary,
    menu_item, muted, pagination, popover_menu, segmented, separator, sidebar_item, stepper, tabs,
    tooltip,
};

use crate::doc::{demo, page};
use crate::state::Demo;

pub(crate) fn tabs_page(d: &mut Demo) -> Element {
    let labels = ["Design", "Code", "Tokens"];
    let t = tabs("demo-tabs", &labels, d.demo_tab);
    if let Some(i) = t.selected() {
        d.demo_tab = i;
    }
    let t_preview = column()
        .width(380.0)
        .gap(12.0)
        .child(t)
        .child(muted(&format!("Active tab: {}", labels[d.demo_tab])));

    let s = segmented("demo-seg", &["Day", "Week", "Month"], d.demo_seg);
    if let Some(i) = s.selected() {
        d.demo_seg = i;
    }
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Tabs",
            "Tab bars and sliding segmented controls.",
        ))
        .child(demo("tabs-basic", &mut d.tabs[30], t_preview))
        .child(demo("tabs-segmented", &mut d.tabs[31], s))
}

pub(crate) fn accordion_page(d: &mut Demo) -> Element {
    let preview = column()
        .width(460.0)
        .gap(8.0)
        .child(accordion(
            "faq-1",
            "Where do the 18 themes live?",
            &mut d.acc_a,
            body_text("All 18 presets live in crates/uic/themes.json, shared with the HTML visual reference."),
        ))
        .child(accordion(
            "faq-2",
            "How do seed colors work?",
            &mut d.acc_b,
            body_text("OKLCH hue rotation matches source luminance, clamps chroma to sRGB, and preserves 4.5:1 foreground contrast."),
        ));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Accordion",
            "Collapsible disclosure panels.",
        ))
        .child(demo("accordion-basic", &mut d.tabs[32], preview))
}

pub(crate) fn stepper_page(d: &mut Demo) -> Element {
    let back = btn("Back", Variant::Outline, Size::Sm).disabled(d.step == 0);
    let next = btn("Next", Variant::Primary, Size::Sm).disabled(d.step >= 3);
    if back.clicked() && d.step > 0 {
        d.step -= 1;
    }
    if next.clicked() && d.step < 3 {
        d.step += 1;
    }
    let st = column()
        .full_width()
        .gap(14.0)
        .align_center()
        .child(stepper(
            &["Configure", "Compile", "Bundle", "Deploy"],
            d.step,
        ))
        .child(row().gap(8.0).child(back).child(next));

    let pag = pagination("demo-pag", &mut d.pag_page, 5);
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Stepper",
            "Multi-step indicators and pagination.",
        ))
        .child(demo("stepper-basic", &mut d.tabs[33], st))
        .child(demo("stepper-pagination", &mut d.tabs[34], pag))
}

pub(crate) fn breadcrumb_page(d: &mut Demo) -> Element {
    let bc = breadcrumb(&["Docs", "Components", "Breadcrumb"]);
    let s1 = sidebar_item("demo-sb-1", "Overview", d.sb_item == 0, "ok");
    let s2 = sidebar_item("demo-sb-2", "Inbox", d.sb_item == 1, "2");
    if s1.clicked() {
        d.sb_item = 0;
    }
    if s2.clicked() {
        d.sb_item = 1;
    }
    let sb = column().width(220.0).gap(4.0).child(s1).child(s2);
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Breadcrumb",
            "Hierarchical trails and sidebar items.",
        ))
        .child(demo("breadcrumb-basic", &mut d.tabs[35], bc))
        .child(demo("breadcrumb-sidebar", &mut d.tabs[36], sb))
}

pub(crate) fn tooltip_page(d: &mut Demo) -> Element {
    let tip = tooltip(
        "demo-tip",
        "Open command palette",
        "Ctrl+K",
        btn_outline("Hover me"),
    );
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Tooltip",
            "Floating label shown on hover.",
        ))
        .child(demo("tooltip-basic", &mut d.tabs[37], tip))
}

pub(crate) fn menu_page(d: &mut Demo) -> Element {
    let m1 = menu_item("pm-dup", "Duplicate", "Ctrl+D", false);
    let m2 = menu_item("pm-exp", "Export JSON", "", false);
    let m3 = menu_item("pm-del", "Delete", "Del", true);
    if m1.clicked() {
        d.last_menu = "Duplicate";
    }
    if m2.clicked() {
        d.last_menu = "Export JSON";
    }
    if m3.clicked() {
        d.last_menu = "Delete";
    }
    let preview = column()
        .gap(10.0)
        .align_center()
        .child(popover_menu(240.0, vec![m1, m2, separator(), m3]))
        .child(muted(&format!("Last action: {}", d.last_menu)));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Popover Menu",
            "Action list with optional shortcuts.",
        ))
        .child(demo("menu-basic", &mut d.tabs[38], preview))
}

pub(crate) fn dialog_page(d: &mut Demo) -> Element {
    let open_modal = btn_secondary("Open dialog");
    if open_modal.clicked() {
        d.modal_open = true;
    }
    let open_alert = btn_danger("Reset workspace");
    if open_alert.clicked() {
        d.alert_open = true;
    }
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Dialog",
            "Centered modal dialogs and confirmation alerts.",
        ))
        .child(demo("dialog-modal", &mut d.tabs[39], open_modal))
        .child(demo("dialog-alert", &mut d.tabs[40], open_alert))
}

pub(crate) fn drawer_page(d: &mut Demo) -> Element {
    let open = btn_secondary("Open drawer");
    if open.clicked() {
        d.drawer_open = true;
    }
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Drawer",
            "Edge-anchored slide-over panel.",
        ))
        .child(demo("drawer-basic", &mut d.tabs[41], open))
}

pub(crate) fn palette_page(d: &mut Demo) -> Element {
    let open = btn_outline("Open palette (Ctrl+K)");
    if open.clicked() {
        d.palette_open = true;
        d.palette_query.set_text("");
    }
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Command Palette",
            "Keyboard-driven command launcher.",
        ))
        .child(demo("palette-basic", &mut d.tabs[42], open))
}
