//! Form and input component pages (10..=18).

use g1::ui::{Element, column, row};
use g1::uic::{
    Tone, checkbox, field, muted, number_stepper, progress_bar, radio_group, search_input, select,
    slider, switch_toggle, text_area, text_field, toggle_group,
};

use crate::doc::{demo, p, page, props_table};
use crate::state::Demo;

pub(crate) fn checkbox_page(d: &mut Demo) -> Element {
    let preview = column()
        .gap(10.0)
        .child(checkbox("Strict clippy warnings", &mut d.check_a))
        .child(checkbox("Treat warnings as errors", &mut d.check_b));
    column()
        .gap(16.0)
        .child(page("Components", "Checkbox", "Binary selection control."))
        .child(demo("checkbox-basic", &mut d.tabs[20], preview))
}

pub(crate) fn switch_page(d: &mut Demo) -> Element {
    let preview = column()
        .gap(10.0)
        .child(switch_toggle("Incremental rebuilds", &mut d.switch_a))
        .child(switch_toggle("Verbose diagnostics", &mut d.switch_b));
    column()
        .gap(16.0)
        .child(page("Components", "Switch", "Immediate on/off toggle."))
        .child(demo("switch-basic", &mut d.tabs[21], preview))
}

pub(crate) fn slider_page(d: &mut Demo) -> Element {
    let preview = column()
        .width(340.0)
        .gap(12.0)
        .child(
            row()
                .gap(12.0)
                .align_center()
                .child(slider("demo-slider", &mut d.slider_val, 0.0, 100.0).grow(1.0))
                .child(muted(&format!("{:.0}%", d.slider_val))),
        )
        .child(progress_bar(d.slider_val / 100.0, Tone::Accent));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Slider",
            "Continuous range slider paired with a progress bar.",
        ))
        .child(demo("slider-basic", &mut d.tabs[22], preview))
}

pub(crate) fn select_page(d: &mut Demo) -> Element {
    let preview = column().width(280.0).child(field(
        "Region",
        "Primary deployment target.",
        select(
            "demo-region",
            &["eu-west-1", "us-east-1", "ap-south-1"],
            &mut d.select_idx,
            &mut d.select_open,
        ),
    ));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Select",
            "Inline-expanding option picker.",
        ))
        .child(demo("select-basic", &mut d.tabs[23], preview))
        .child(props_table(&[
            p("options", "&[&str]", "-", "Labels shown in the dropdown"),
            p("selected", "&mut usize", "-", "Currently picked index"),
            p(
                "open",
                "&mut bool",
                "-",
                "Whether the dropdown list is expanded",
            ),
        ]))
}

pub(crate) fn radio_page(d: &mut Demo) -> Element {
    let preview = field(
        "Backend",
        "Choose a graphics target.",
        radio_group("demo-radio", &["Vulkan", "Metal", "DX12"], &mut d.radio_idx),
    );
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Radio Group",
            "Mutually exclusive option list.",
        ))
        .child(demo("radio-basic", &mut d.tabs[24], preview))
}

pub(crate) fn number_page(d: &mut Demo) -> Element {
    let preview = field(
        "Workers",
        "Parallel worker threads (1..=16).",
        number_stepper("demo-num", &mut d.stepper_val, 1, 16, 1),
    );
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Number Stepper",
            "Clamped integer increment/decrement input.",
        ))
        .child(demo("number-basic", &mut d.tabs[25], preview))
}

pub(crate) fn text_field_page(d: &mut Demo) -> Element {
    let basic = column().width(320.0).child(field(
        "Project name",
        "Used in window titles and sidebar headers.",
        text_field(&mut d.name_field),
    ));
    let search =
        column()
            .width(320.0)
            .child(search_input("demo-search", &mut d.search_field, "Ctrl+K"));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Text Field",
            "Single-line text and search inputs.",
        ))
        .child(demo("text-basic", &mut d.tabs[26], basic))
        .child(demo("text-search", &mut d.tabs[27], search))
}

pub(crate) fn text_area_page(d: &mut Demo) -> Element {
    let preview = column().width(420.0).child(field(
        "Notes",
        "Soft-wrapping editor with selection and Ctrl+A/C/X/V.",
        text_area(&mut d.notes, 140.0),
    ));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Text Area",
            "Multi-line editable text box.",
        ))
        .child(demo("text-area-basic", &mut d.tabs[28], preview))
}

pub(crate) fn toggle_group_page(d: &mut Demo) -> Element {
    let preview = toggle_group("demo-toggle", &["B", "I", "Code"], &mut d.toggles);
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Toggle Group",
            "Multi-select toolbar of toggle buttons.",
        ))
        .child(demo("toggle-basic", &mut d.tabs[29], preview))
}
