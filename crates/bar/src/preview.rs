//! The picture of a bar mode that desktop setup and the settings app show on its tile.

use g1::ui::{Element, Justify, div, row, spacer};
use g1::uic::current_theme;

use crate::{Edge, SetupPanels};

/// A small desktop with the bar and taskbar of `panels`, in the current theme.
pub fn mini(panels: SetupPanels) -> Element {
    let p = current_theme().palette;
    let w = 144.0_f32;
    let h = 76.0_f32;
    let mut box_el = div()
        .size(w, h)
        .background(p.canvas)
        .rounded(6.0)
        .border(1.0, p.line)
        .clip();

    // Two subtle sample desktop windows inside the mini preview.
    box_el = box_el
        .child(
            div()
                .absolute(18.0, 18.0)
                .size(62.0, 38.0)
                .rounded(4.0)
                .background(p.surface)
                .border(1.0, p.line),
        )
        .child(
            div()
                .absolute(60.0, 26.0)
                .size(66.0, 34.0)
                .rounded(4.0)
                .background(p.surface)
                .border(1.0, p.muted),
        );

    if panels.bar_enabled {
        let thickness = if panels.windows_in_bar { 12.0 } else { 9.0 };
        let (x, y, bw, bh) = match panels.bar_edge {
            Edge::Top => (0.0, 0.0, w, thickness),
            Edge::Bottom => (0.0, h - thickness, w, thickness),
            Edge::Left => (0.0, 0.0, thickness, h),
            Edge::Right => (w - thickness, 0.0, thickness, h),
        };
        let mut bar = div()
            .absolute(x, y)
            .size(bw, bh)
            .background(p.surface)
            .border(1.0, p.accent);
        if !panels.bar_edge.is_vertical() {
            bar = bar.child(
                row()
                    .full_size()
                    .align_center()
                    .padding_xy(4.0, 0.0)
                    .gap(3.0)
                    .child(div().size(12.0, 4.0).rounded(2.0).background(p.accent))
                    .child(div().size(8.0, 4.0).rounded(2.0).background(p.muted))
                    .child(spacer())
                    .child(div().size(14.0, 4.0).rounded(2.0).background(p.muted)),
            );
        }
        box_el = box_el.child(bar);
    }

    if panels.taskbar_enabled {
        let (x, y, tw, th, rad) = if panels.taskbar_dock {
            match panels.taskbar_edge {
                Edge::Top => (w * 0.25, 4.0, w * 0.5, 11.0, 5.5),
                Edge::Bottom => (w * 0.25, h - 15.0, w * 0.5, 11.0, 5.5),
                Edge::Left => (4.0, h * 0.2, 11.0, h * 0.6, 5.5),
                Edge::Right => (w - 15.0, h * 0.2, 11.0, h * 0.6, 5.5),
            }
        } else {
            match panels.taskbar_edge {
                Edge::Top => (0.0, 0.0, w, 11.0, 0.0),
                Edge::Bottom => (0.0, h - 11.0, w, 11.0, 0.0),
                Edge::Left => (0.0, 0.0, 11.0, h, 0.0),
                Edge::Right => (w - 11.0, 0.0, 11.0, h, 0.0),
            }
        };
        let dock = div()
            .absolute(x, y)
            .size(tw, th)
            .rounded(rad)
            .background(p.surface)
            .border(1.0, p.accent)
            .child(
                row()
                    .full_size()
                    .align_center()
                    .justify(Justify::Center)
                    .gap(4.0)
                    .child(div().size(10.0, 5.0).rounded(2.0).background(p.accent))
                    .child(div().size(10.0, 5.0).rounded(2.0).background(p.muted))
                    .child(div().size(10.0, 5.0).rounded(2.0).background(p.muted)),
            );
        box_el = box_el.child(dock);
    }

    box_el
}
