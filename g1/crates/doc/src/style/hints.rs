//! Attributes that style an element, such as `width`, `bgcolor` and `align`, written as CSS.

use std::fmt::Write;

use crate::html::{Dom, Element, NodeId};

/// SVG attributes that are CSS properties of the same name.
const PRESENTATION: &[&str] = &[
    "clip-path",
    "clip-rule",
    "color",
    "display",
    "dominant-baseline",
    "fill",
    "fill-opacity",
    "fill-rule",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "letter-spacing",
    "marker-end",
    "marker-mid",
    "marker-start",
    "mask",
    "opacity",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "text-anchor",
    "visibility",
];

/// `50`, `50%` or `50px` as a CSS length.
fn length(value: &str) -> Option<String> {
    let value = value.trim();
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(value.len());
    let number: f32 = value[..end].parse().ok()?;
    let unit = if value[end..].starts_with('%') {
        "%"
    } else {
        "px"
    };
    Some(format!("{number}{unit}"))
}

fn color(value: &str) -> String {
    let value = value.trim();
    let bare = matches!(value.len(), 3 | 6) && value.bytes().all(|b| b.is_ascii_hexdigit());
    format!("{}{value}", if bare { "#" } else { "" })
}

/// The table around a cell or row, whose attributes reach into it.
fn table_of(dom: &Dom, id: NodeId) -> Option<&Element> {
    let mut parent = dom.node(id).parent;
    for _ in 0..4 {
        let element = dom.element(parent)?;
        if element.tag == "table" {
            return Some(element);
        }
        parent = dom.node(parent).parent;
    }
    None
}

pub(crate) fn hints(dom: &Dom, id: NodeId, element: &Element) -> String {
    let mut out = String::new();
    let mut set = |name: &str, value: &str| {
        let _ = write!(out, "{name}:{value};");
    };
    let tag = element.tag.as_str();
    if matches!(tag, "td" | "th") {
        let table = table_of(dom, id);
        let of_table = |name: &str| table.and_then(|t| t.attribute(name));
        if let Some(padding) = of_table("cellpadding").and_then(length) {
            set("padding", &padding);
        }
        if of_table("border").is_some_and(|b| b.trim() != "0") {
            set("border", "1px solid gray");
        }
    }
    let sized = matches!(
        tag,
        "img"
            | "table"
            | "td"
            | "th"
            | "video"
            | "canvas"
            | "iframe"
            | "object"
            | "embed"
            | "svg"
            | "hr"
            | "tr"
    );
    for (name, value) in &element.attributes {
        match name.as_str() {
            "width" | "height" if sized => {
                if let Some(value) = length(value) {
                    set(name, &value);
                }
            }
            "bgcolor" => set("background-color", &color(value)),
            "background" if matches!(tag, "body" | "table" | "tr" | "td" | "th") => {
                set("background-image", &format!("url(\"{}\")", value.trim()));
            }
            "text" if tag == "body" => set("color", &color(value)),
            "color" if matches!(tag, "font" | "hr") => set("color", &color(value)),
            "face" if tag == "font" => set("font-family", value),
            "size" if tag == "font" => {
                let steps = ["10px", "13px", "16px", "18px", "24px", "32px", "48px"];
                let number: i32 = value.trim().parse().unwrap_or(3);
                let relative = value.trim().starts_with(['+', '-']);
                let step = if relative { 3 + number } else { number };
                set("font-size", steps[(step.clamp(1, 7) - 1) as usize]);
            }
            "align" => align(tag, &value.to_ascii_lowercase(), &mut set),
            "valign" => set("vertical-align", value),
            "nowrap" => set("white-space", "nowrap"),
            "border" if matches!(tag, "table" | "img") => {
                if let Some(width) = length(value).filter(|w| w != "0px") {
                    set("border", &format!("{width} outset gray"));
                } else if value.trim().is_empty() {
                    set("border", "1px outset gray");
                }
            }
            "cellspacing" if tag == "table" => {
                if let Some(spacing) = length(value) {
                    set("border-spacing", &spacing);
                }
            }
            "hspace" if tag == "img" => {
                if let Some(space) = length(value) {
                    set("margin-left", &space);
                    set("margin-right", &space);
                }
            }
            "type" if matches!(tag, "ol" | "ul" | "li") => set(
                "list-style-type",
                match value.trim() {
                    "a" => "lower-alpha",
                    "A" => "upper-alpha",
                    "i" => "lower-roman",
                    "I" => "upper-roman",
                    "1" => "decimal",
                    other => other,
                },
            ),
            "cols" if tag == "textarea" => set("width", &format!("{}ch", value.trim())),
            "rows" if tag == "textarea" => {
                set("height", &format!("calc({} * 1.2em)", value.trim()))
            }
            "size" if tag == "input" => set("width", &format!("{}ch", value.trim())),
            "dir" if value.eq_ignore_ascii_case("rtl") => set("text-align", "right"),
            _ => {}
        }
    }
    out
}

fn align(tag: &str, value: &str, set: &mut impl FnMut(&str, &str)) {
    match (tag, value) {
        ("img" | "iframe" | "object" | "table", "left" | "right") => set("float", value),
        ("img", _) => set("vertical-align", value),
        ("table" | "hr", "center") => {
            set("margin-left", "auto");
            set("margin-right", "auto");
        }
        ("hr", "left") => set("margin-left", "0"),
        ("hr", "right") => set("margin-right", "0"),
        (_, "center" | "middle") => set("text-align", "-webkit-center"),
        (_, "left" | "right" | "justify") => set("text-align", value),
        _ => {}
    }
}

/// The attributes of an element in an `<svg>` that style it.
pub(crate) fn svg_hints(element: &Element) -> String {
    let mut out = String::new();
    for (name, value) in &element.attributes {
        if PRESENTATION.binary_search(&name.as_str()).is_ok() {
            let bare = matches!(name.as_str(), "font-size" | "letter-spacing")
                && value.trim().parse::<f32>().is_ok();
            let unit = if bare { "px" } else { "" };
            let _ = write!(out, "{name}:{}{unit};", value.trim());
        }
    }
    out
}
