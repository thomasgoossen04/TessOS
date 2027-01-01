//! `Element`: one node of the tree a view builds every frame, with the builder methods that style
//! it and the queries that report what the user did to it last frame. The free functions (`div`,
//! `row`, `column`, `label`, ...) make elements.

use std::sync::Arc;

use crate::color::Color;
use crate::cx::{self, FrameIds};
use crate::event::{Action, Cursor, ElementId, Shortcut};
use crate::geom::{Edges, Point, Rect, Size};
use crate::image::Image;
use crate::paint::DrawCommand;
use crate::shader::Shader;
use crate::style::{
    Align, Direction, Justify, Length, Overflow, Overlay, OverlayOptions, Position, Shadow,
    Shadows, Style, TextStyle, Visual,
};
use crate::text::Font;

/// What `canvas_with` was given.
#[derive(Clone)]
pub(crate) struct DrawFn(pub(crate) Arc<dyn Fn(Size, f32) -> Vec<DrawCommand> + Send + Sync>);

impl std::fmt::Debug for DrawFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DrawFn")
    }
}

impl PartialEq for DrawFn {
    fn eq(&self, other: &DrawFn) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Content {
    #[default]
    None,
    Text(String),
    Image(Image),
    Canvas(Arc<[DrawCommand]>),
    Draw(DrawFn),
    Shader {
        shader: Shader,
        p0: [f32; 4],
        p1: [f32; 4],
    },
}

#[derive(Clone, Debug, Default)]
pub struct Element {
    pub(crate) content: Content,
    pub(crate) style: Style,
    pub(crate) text_style: TextStyle,
    pub(crate) children: Vec<Element>,
    pub(crate) id: ElementId,
    pub(crate) frame: FrameIds,
    pub(crate) interactive: bool,
    pub(crate) focusable: bool,
    pub(crate) takes_text: bool,
    pub(crate) captures: bool,
    pub(crate) disabled: bool,
    pub(crate) hover: Option<Visual>,
    pub(crate) active: Option<Visual>,
    pub(crate) focus: Option<Visual>,
    pub(crate) disabled_visual: Option<Visual>,
    pub(crate) disabled_image: Option<Image>,
    pub(crate) on_click: Option<Action>,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) shortcuts: Vec<(Shortcut, Action)>,
    pub(crate) changed: bool,
    pub(crate) submitted: bool,
    pub(crate) selected: Option<usize>,
    pub(crate) rect: Rect,
    pub(crate) measured: Size,
    pub(crate) content_length: f32,
    pub(crate) scroll_offset: f32,
    pub(crate) overlay: Option<Overlay>,
}

impl Element {
    /// An element with the next id of the frame being built (or no id outside a frame).
    pub(crate) fn new(content: Content) -> Element {
        let (id, frame) = cx::with(|s| (s.next_id(), s.ids)).unwrap_or_default();
        Element {
            content,
            id,
            frame,
            ..Element::default()
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Element {
        self.id = id.into();
        self
    }

    pub fn element_id(&self) -> ElementId {
        self.id
    }

    pub fn style(mut self, style: Style) -> Element {
        self.style = style;
        self
    }

    pub fn direction(mut self, direction: Direction) -> Element {
        self.style.direction = direction;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Element {
        self.style.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Element {
        self.style.height = height.into();
        self
    }

    pub fn size(self, width: impl Into<Length>, height: impl Into<Length>) -> Element {
        self.width(width).height(height)
    }

    pub fn full_width(self) -> Element {
        self.width(Length::Fraction(1.0))
    }

    pub fn full_height(self) -> Element {
        self.height(Length::Fraction(1.0))
    }

    pub fn full_size(self) -> Element {
        self.full_width().full_height()
    }

    pub fn min_width(mut self, width: impl Into<Length>) -> Element {
        self.style.min_width = width.into();
        self
    }

    pub fn min_height(mut self, height: impl Into<Length>) -> Element {
        self.style.min_height = height.into();
        self
    }

    pub fn max_width(mut self, width: impl Into<Length>) -> Element {
        self.style.max_width = width.into();
        self
    }

    pub fn max_height(mut self, height: impl Into<Length>) -> Element {
        self.style.max_height = height.into();
        self
    }

    pub fn padding(mut self, padding: f32) -> Element {
        self.style.padding = Edges::all(padding);
        self
    }

    pub fn padding_xy(mut self, x: f32, y: f32) -> Element {
        self.style.padding = Edges::xy(x, y);
        self
    }

    pub fn padding_edges(mut self, edges: Edges) -> Element {
        self.style.padding = edges;
        self
    }

    pub fn margin(mut self, margin: f32) -> Element {
        self.style.margin = Edges::all(margin);
        self
    }

    pub fn margin_edges(mut self, edges: Edges) -> Element {
        self.style.margin = edges;
        self
    }

    /// Space between children along the main axis.
    pub fn gap(mut self, gap: f32) -> Element {
        self.style.gap = gap;
        self
    }

    /// Share of the parent's free main-axis space this element takes.
    pub fn grow(mut self, grow: f32) -> Element {
        self.style.grow = grow;
        self
    }

    /// Share of the parent's overflow this element gives up (`1.0` by default, `0.0` never).
    pub fn shrink(mut self, shrink: f32) -> Element {
        self.style.shrink = shrink;
        self
    }

    /// How children are placed across the main axis.
    pub fn align(mut self, align: Align) -> Element {
        self.style.align_items = align;
        self
    }

    pub fn align_center(self) -> Element {
        self.align(Align::Center)
    }

    pub fn align_self(mut self, align: Align) -> Element {
        self.style.align_self = Some(align);
        self
    }

    pub fn justify(mut self, justify: Justify) -> Element {
        self.style.justify = justify;
        self
    }

    pub fn justify_center(self) -> Element {
        self.justify(Justify::Center)
    }

    /// Takes the element out of the flow and places it `x` right of and `y` below the top left of
    /// its parent's content box.
    pub fn absolute(mut self, x: f32, y: f32) -> Element {
        self.style.position = Position::Absolute {
            top: Some(y),
            right: None,
            bottom: None,
            left: Some(x),
        };
        self
    }

    /// Takes the element out of the flow, at these offsets from its parent's content box edges.
    /// With both offsets of an axis and an `Auto` size, it spans between them.
    pub fn inset(
        mut self,
        top: Option<f32>,
        right: Option<f32>,
        bottom: Option<f32>,
        left: Option<f32>,
    ) -> Element {
        self.style.position = Position::Absolute {
            top,
            right,
            bottom,
            left,
        };
        self
    }

    /// Floats the element in the top layer, painted and hit-tested above the rest of the frame,
    /// positioned relative to `anchor` and kept inside the viewport. It takes no layout space and
    /// is not clipped by its ancestors.
    pub fn overlay(mut self, anchor: impl Into<ElementId>, options: OverlayOptions) -> Element {
        self.overlay = Some(Overlay {
            anchor: anchor.into(),
            options,
        });
        self
    }

    pub fn overflow(mut self, overflow: Overflow) -> Element {
        self.style.overflow = overflow;
        self
    }

    /// Cuts off children outside the element's box.
    pub fn clip(self) -> Element {
        self.overflow(Overflow::Clip)
    }

    pub fn background(mut self, color: Color) -> Element {
        self.style.background = Some(color);
        self
    }

    pub fn border(mut self, width: f32, color: Color) -> Element {
        self.style.border_width = width;
        self.style.border_color = Some(color);
        self
    }

    pub fn border_width(mut self, width: f32) -> Element {
        self.style.border_width = width;
        self
    }

    pub fn rounded(mut self, radius: f32) -> Element {
        self.style.corner_radius = radius;
        self
    }

    /// Draws the element and everything in it `x` right and `y` down of its place in the layout,
    /// which its neighbours keep as if it had not moved.
    pub fn offset(mut self, x: f32, y: f32) -> Element {
        self.style.offset = Point::new(x, y);
        self
    }

    /// Draws the border as dashes along straight edges; corners are not rounded.
    pub fn dashed(mut self) -> Element {
        self.style.dashed = true;
        self
    }

    /// A line `width` wide around the box, `offset` away from it. It takes no layout space.
    pub fn outline(mut self, width: f32, color: Color, offset: f32) -> Element {
        self.style.outline_width = width;
        self.style.outline_color = Some(color);
        self.style.outline_offset = offset;
        self
    }

    /// Cuts two square steps of `step` pixels out of each corner of the background and border, as
    /// pixel art rounds a box. Shadows and clipping keep the plain rectangle.
    pub fn stepped(mut self, step: f32) -> Element {
        self.style.corner_step = step.max(0.0);
        self
    }

    /// Adds a shadow layer under the ones already there; layers past the sixth are ignored.
    pub fn shadow(mut self, shadow: Shadow) -> Element {
        if let Some(free) = self.style.shadows.iter_mut().find(|layer| layer.is_none()) {
            *free = Some(shadow);
        }
        self
    }

    /// Replaces all shadow layers.
    pub fn shadows(mut self, shadows: Shadows) -> Element {
        self.style.shadows = shadows;
        self
    }

    /// A soft drop shadow `blur` pixels wide, `y` pixels down.
    pub fn drop_shadow(self, y: f32, blur: f32, color: Color) -> Element {
        self.shadow(Shadow {
            offset: Point::new(0.0, y),
            blur,
            spread: 0.0,
            color,
            inset: false,
        })
    }

    /// Multiplies the alpha of the element and everything in it.
    pub fn opacity(mut self, opacity: f32) -> Element {
        self.style.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Blurs pixels already drawn behind this element's rounded box (frosted glass).
    pub fn backdrop_blur(mut self, radius: f32) -> Element {
        self.style.backdrop_blur = radius.max(0.0);
        self
    }

    pub fn text_size(mut self, size: f32) -> Element {
        self.text_style.size = Some(size);
        self
    }

    pub fn text_color(mut self, color: Color) -> Element {
        self.text_style.color = Some(color);
        self
    }

    pub fn font(mut self, font: Font) -> Element {
        self.text_style.font = Some(font);
        self
    }

    /// The built-in medium-weight font.
    pub fn medium(self) -> Element {
        self.font(Font::MEDIUM)
    }

    /// Line height as a multiple of the text size.
    pub fn line_height(mut self, factor: f32) -> Element {
        self.text_style.line_height = Some(factor);
        self
    }

    /// Keeps a label on one line, cut with an ellipsis when it doesn't fit.
    pub fn truncate(mut self) -> Element {
        self.text_style.truncate = true;
        self
    }

    /// Keeps a label on one line, never broken.
    pub fn nowrap(mut self) -> Element {
        self.text_style.nowrap = true;
        self
    }

    pub fn child(mut self, child: Element) -> Element {
        self.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = Element>) -> Element {
        self.children.extend(children);
        self
    }

    /// Makes the element take pointer input: it can be hovered, pressed and clicked, and it stops
    /// clicks from reaching elements below it.
    pub fn interactive(mut self) -> Element {
        self.interactive = true;
        self
    }

    /// Lets the element take keyboard focus (by click or Tab). Enter and Space click it.
    /// Makes an element that handles input itself: it is interactive and focusable, takes typed
    /// text, and while focused keeps Tab, Enter and Space, as well as the wheel over it. Read the
    /// input with `Cx::events`.
    pub fn capture_input(mut self) -> Element {
        self.interactive = true;
        self.focusable = true;
        self.takes_text = true;
        self.captures = true;
        self
    }

    pub fn focusable(mut self) -> Element {
        self.focusable = true;
        self.interactive = true;
        self
    }

    /// What the mouse pointer looks like over the element, which this makes interactive, and over
    /// what is in it and has no cursor of its own. Text inputs show `Cursor::Text`.
    pub fn cursor(mut self, cursor: Cursor) -> Element {
        self.cursor = Some(cursor);
        self.interactive = true;
        self
    }

    /// Marks the element as a text editor so Enter and Space are not turned into clicks.
    pub fn takes_text(mut self) -> Element {
        self.takes_text = true;
        self.focusable = true;
        self.interactive = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Element {
        self.disabled = disabled;
        self
    }

    /// Sends `action` to `View::on_action` when the element is clicked.
    pub fn on_click(mut self, action: Action) -> Element {
        self.on_click = Some(action);
        self.interactive = true;
        self
    }

    /// Sends `action` to `View::on_action` when the key combination is pressed while the element
    /// is on screen; the shortcut of an element drawn later wins.
    ///
    /// # Panics
    /// When `spec` isn't a valid shortcut (see `Shortcut::parse`).
    pub fn shortcut(mut self, spec: &str, action: Action) -> Element {
        let shortcut = Shortcut::parse(spec)
            .unwrap_or_else(|| panic!("`{spec}` is not a shortcut such as \"Ctrl+S\""));
        self.shortcuts.push((shortcut, action));
        self
    }

    pub fn hover(mut self, visual: Visual) -> Element {
        self.hover = Some(visual);
        self.interactive = true;
        self
    }

    pub fn hover_background(self, color: Color) -> Element {
        self.hover(Visual::background(color))
    }

    /// The look while the element is pressed.
    pub fn active(mut self, visual: Visual) -> Element {
        self.active = Some(visual);
        self.interactive = true;
        self
    }

    /// The look while the element has keyboard focus.
    pub fn focus_visual(mut self, visual: Visual) -> Element {
        self.focus = Some(visual);
        self
    }

    pub fn disabled_visual(mut self, visual: Visual) -> Element {
        self.disabled_visual = Some(visual);
        self
    }

    /// What an [`image`] shows instead while it, or an element around it, is disabled.
    pub fn disabled_image(mut self, image: &Image) -> Element {
        self.disabled_image = Some(image.clone());
        self
    }

    /// Whether the element was clicked (pressed and released on it) since the previous frame.
    pub fn clicked(&self) -> bool {
        !self.id.is_none() && self.frame.clicked == self.id && !self.disabled
    }

    pub fn right_clicked(&self) -> bool {
        !self.id.is_none() && self.frame.right_clicked == self.id && !self.disabled
    }

    pub fn hovered(&self) -> bool {
        !self.id.is_none() && self.frame.hovered == self.id
    }

    /// Whether the mouse button went down on the element and is still held.
    pub fn pressed(&self) -> bool {
        !self.id.is_none() && self.frame.pressed == self.id
    }

    pub fn focused(&self) -> bool {
        !self.id.is_none() && self.frame.focused == self.id
    }

    /// Whether a control changed its value this frame.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// Sets the `changed` flag returned by [`Element::changed`], for custom controls.
    pub fn mark_changed(mut self, changed: bool) -> Element {
        self.changed = changed;
        self
    }

    /// Whether Enter was pressed in a text input this frame.
    pub fn submitted(&self) -> bool {
        self.submitted
    }

    /// The tab chosen this frame, for `tabs`.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Sets the `selected` index returned by [`Element::selected`], for custom controls.
    pub fn mark_selected(mut self, selected: Option<usize>) -> Element {
        self.selected = selected;
        self
    }
}

/// An empty container; its children stack vertically.
pub fn div() -> Element {
    Element::new(Content::None)
}

/// A container whose children sit side by side.
pub fn row() -> Element {
    div().direction(Direction::Row)
}

/// A container whose children stack vertically.
pub fn column() -> Element {
    div().direction(Direction::Column)
}

/// Text. It breaks into lines at spaces when it is wider than the space it gets.
pub fn label(text: impl Into<String>) -> Element {
    Element::new(Content::Text(text.into()))
}

/// Empty space that takes the free room in its parent.
pub fn spacer() -> Element {
    div().grow(1.0)
}

/// A vertically scrolling column. The id keeps its scroll position from frame to frame.
pub fn scroll_y(id: impl Into<ElementId>) -> Element {
    column().id(id).overflow(Overflow::Scroll)
}

/// A row that scrolls sideways, with either direction of the wheel. The id keeps its scroll position
/// from frame to frame.
pub fn scroll_x(id: impl Into<ElementId>) -> Element {
    row().id(id).overflow(Overflow::Scroll)
}

/// Rows built above and below the ones that show.
const ROW_MARGIN: usize = 3;

/// A `scroll_y` of `count` rows, each `row_height` high, that calls `row` only for the ones that can
/// be seen, so its cost doesn't grow with `count`. Elements in a row keep their ids while it scrolls.
pub fn scroll_rows(
    id: impl Into<ElementId>,
    count: usize,
    row_height: f32,
    mut row: impl FnMut(usize) -> Element,
) -> Element {
    let id = id.into();
    let row_height = row_height.max(1.0);
    // The list's own height is last frame's, so the window's stands in where it is larger.
    let (offset, height) = cx::with(|s| {
        let last = s.rects.get(&id).map_or(0.0, |r| r.height);
        let offset = s.scroll.peek(id).unwrap_or(0.0);
        (offset, s.viewport.height.max(last))
    })
    .unwrap_or((0.0, f32::INFINITY));
    let shown = ((height / row_height).ceil() as usize)
        .saturating_add(2 * ROW_MARGIN + 1)
        .min(count);
    let first = ((offset / row_height) as usize)
        .saturating_sub(ROW_MARGIN)
        .min(count - shown);
    let gap = |rows: usize| div().height(rows as f32 * row_height).shrink(0.0);
    let mut list = scroll_y(id).child(gap(first));
    for index in first..first + shown {
        let outer = cx::with(|s| s.enter_scope(id.child(index as u64)));
        list = list.child(row(index).height(row_height).shrink(0.0));
        if let Some(outer) = outer {
            cx::with(|s| s.leave_scope(outer));
        }
    }
    list.child(gap(count - first - shown))
}

/// An element drawing `commands` as given, positioned relative to its top left corner inside the
/// padding and clipped to it. It has no size of its own.
pub fn canvas(commands: Vec<DrawCommand>) -> Element {
    Element::new(Content::Canvas(commands.into()))
}

/// A [`canvas`] whose commands depend on its size: `draw` is called with the size it was laid out at
/// and the target's pixels per logical pixel, while the frame is painted. It must not use `Cx`.
pub fn canvas_with(
    draw: impl Fn(Size, f32) -> Vec<DrawCommand> + Send + Sync + 'static,
) -> Element {
    Element::new(Content::Draw(DrawFn(Arc::new(draw))))
}

/// An image, sized to its pixels unless given a size.
pub fn image(image: &Image) -> Element {
    let (width, height) = (image.width() as f32, image.height() as f32);
    Element::new(Content::Image(image.clone())).size(width, height)
}

/// A custom GPU shader quad receiving [`crate::ShaderParams`] push constants (including `p0` and
/// `p1`). Keeps the UI animating while on screen so `time` advances smoothly.
pub fn shader(shader: Shader, p0: [f32; 4], p1: [f32; 4]) -> Element {
    cx::with(|s| s.animating = true);
    Element::new(Content::Shader { shader, p0, p1 })
}

/// Like [`shader`], without forcing continuous redraws when the shader is static.
pub fn shader_static(shader: Shader, p0: [f32; 4], p1: [f32; 4]) -> Element {
    Element::new(Content::Shader { shader, p0, p1 })
}
