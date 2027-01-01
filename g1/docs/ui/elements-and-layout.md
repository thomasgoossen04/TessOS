# Elements and layout

An `Element` is one node of the tree a view returns. It holds a style, optional content (text or
an image) and children, and is made by free functions and shaped by builder methods that take and
return it by value.

```rust
use g1_ui::{Align, Color, Element, Justify, column, div, label, row, spacer};

fn card(title: &str, body: &str) -> Element {
    column()
        .padding(16.0)
        .gap(8.0)
        .rounded(10.0)
        .background(Color::hex(0x1C202B))
        .border(1.0, Color::WHITE.with_alpha(0.1))
        .child(
            row()
                .align(Align::Center)
                .justify(Justify::SpaceBetween)
                .child(label(title).text_size(18.0).medium())
                .child(div().size(8.0, 8.0).rounded(4.0).background(Color::hex(0x4EB87B))),
        )
        .child(label(body).text_color(Color::WHITE.with_alpha(0.6)))
        .child(spacer())
}

let tree = card("Renders", "12 finished, 3 queued");
assert!(!tree.clicked());
```

## Making elements

| Function | Makes |
|----------|-------|
| `div()`, `column()` | a container whose children stack vertically |
| `row()` | a container whose children sit side by side |
| `label(text)` | text; it breaks into lines at spaces when it doesn't fit |
| `spacer()` | empty space that takes the free room (`div().grow(1.0)`) |
| `scroll_y(id)` | a column that scrolls with the mouse wheel or by dragging its scrollbar; its id keeps the position |
| `scroll_x(id)` | a row that scrolls sideways, with either direction of the wheel or its scrollbar along the bottom |
| `scroll_rows(id, count, height, row)` | a `scroll_y` of equally high rows that builds only the ones that show |
| `image(&Image)` | an image, sized to its pixels unless given a size |

`child(el)` and `children(iter)` add children; `children` takes anything iterable, so an `Option`,
a `Vec` or a `map` over the view's data all work.

`render` runs for every frame, so a list costs what its rows cost to build and lay out, seen or not.
That is fine for a few hundred; for tables, logs and files use `scroll_rows`, whose cost stays the
same however many rows there are:

```rust
use g1_ui::{Element, label, scroll_rows};

fn log(lines: &[String]) -> Element {
    scroll_rows("log", lines.len(), 20.0, |i| label(lines[i].as_str()).nowrap()).full_size()
}
```

Every row is made `height` logical pixels high, whatever it holds. Elements in a row keep their ids
while others scroll in and out of view, also ones without an `id`. A row out of view doesn't exist:
Tab passes it by and `rect_of` doesn't know it.

`canvas(commands)` draws `DrawCommand`s as given, with coordinates relative to the element and
clipped to it, for content that is not made of boxes and labels. It has no size of its own, so give
it one or let it grow. `canvas_with(|size, scale| commands)` makes the commands while painting, once
its size is known. `DrawCommand::Shape` draws pieces of curves, areas, rings and polygons;
`Shape::polyline` and `Shape::disc` make common ones. Use `Font::resolve_glyph`, `advance` and `line_metrics` to place glyphs.

## Layout

Layout follows a subset of flexbox. Every container lays its children out along its main axis
(`direction`: `Column` by default, `Row` for `row()`):

- **Sizes** are `Length::Auto` (fit the content), `Length::Px` (an `f32` converts to it) or
  `Length::Fraction` of the parent's content box (`full_width()` is `Fraction(1.0)`). `min_*` and
  `max_*` bound them.
- **Free space** along the main axis goes to children by their `grow`; without growing children,
  `justify` places them (`Start`, `Center`, `End`, `SpaceBetween`, `SpaceAround`).
  A row sized by its content is wide enough to give each growing child its content's width.
- **Overflow** is taken back from children by `shrink` (`1.0` by default) times their size, so a
  long truncated label gives up more room than a short button. `shrink(0.0)` keeps a size.
- **Across** the main axis, `align` on the parent (or `align_self` on a child) places children;
  `Stretch`, the default, makes an `Auto` child as wide (or tall) as the parent's content box.
- `padding`, `margin` and `gap` (space between children) are in logical pixels.
- `absolute(x, y)` and `inset(top, right, bottom, left)` take an element out of the flow and place
  it against its parent's content box; with both insets of an axis and an `Auto` size it spans
  between them. Absolute children are drawn in tree order, so later ones are on top.
- `overlay(anchor, OverlayOptions)` floats an element in the top layer without taking layout space
  or being clipped by its ancestors. Overlays are laid out after the normal tree against the
  anchor's current-frame rect, placed on `Side::Below` or `Side::Above` (flipping to the other side
  when there is not enough room) and clamped inside the viewport with `viewport_margin`. Set
  `match_width` for dropdowns that follow the trigger's width. Overlays are painted and hit-tested
  after everything else, and their wheel hit chain starts at the overlay so scrolling over one
  never scrolls the page beneath it.
- The root fills the window unless it is given a size.

Text is measured while laying out: a label gets its natural width, or breaks into lines when the
width it can get is narrower. In a row, growing children are measured against the width they will
receive, so text in them wraps to fit. `truncate()` keeps a label on one line and cuts it with an
ellipsis; `nowrap()` keeps it on one line uncut.

## Appearance

`background`, `border(width, color)`, `rounded(radius)`, `shadow`/`drop_shadow`/`shadows` and `opacity` (which
fades the element and everything in it). `clip()` cuts off children outside the element's box, inside its border
and following its rounded corners. A radius larger than half the box's shorter side is cut to it,
so `rounded(999.0)` makes a pill or a circle.

An element has up to six shadow layers, the first on top, as in CSS `box-shadow`. A `Shadow` with
`inset` set is cast inward from the edges, over the background and inside the border.
`Theme::field_shadows` and `Theme::knob_shadows` give the built-in controls theirs.

`offset(x, y)` draws an element away from its place without moving its neighbours. `dashed()` draws the border as dashes, and `outline(width, color, offset)` adds a line outside the
box that takes no room. `stepped(step)` cuts two square steps out of each corner of the background and border instead of
rounding them.

Text style is inherited: `text_size`, `text_color`, `font`/`medium()` and `line_height` on any
element apply to the labels inside it unless they set their own. The defaults come from the
`Theme`.

`hover`, `active` (pressed), `focus_visual` and `disabled_visual` take a `Visual`: a background,
border color and text color to use while the element is in that state. An image can't be recolored
that way: `disabled_image` names what it shows instead while it, or an element around it, is
disabled.

## Fonts

`Font::REGULAR` and `Font::MEDIUM` are the built-in Inter faces. `Font::load(bytes)` adds a TrueType
font with `glyf` outlines and returns its `Font`; fonts stay loaded for the rest of the program.
When the selected face lacks a character, labels and text inputs try regular Inter and then
installed symbol and emoji fonts. Each glyph uses its own font’s advance at the requested size.
The selected face sets the baseline and line height. For canvas text, use the font and glyph ID
from `Font::resolve_glyph(c)` together in `DrawCommand::Glyph`. Use `Font::glyph(c)` to check a
single face, and `Font::outline(glyph)` for the curves of a glyph, to draw text as a shape. When no face covers a character, labels use the selected face’s missing glyph.

Both renderers draw monochrome TrueType outlines in the text color. Coverage depends on installed
fonts such as Noto Sans Symbols 2, DejaVu Sans and Noto Emoji. On Linux, placing
`NotoEmoji-Regular.ttf` or `NotoEmoji[wght].ttf` in `~/.local/share/fonts` before starting the
program adds outline emoji. Noto Color Emoji’s embedded PNGs require bitmap decoding and color
rendering outside the single-channel glyph atlas.

Text runs left to right with one glyph per visible character and no shaping or kerning.
Variation selectors and zero-width joiners take no space. Joined emoji appear as separate glyphs.
