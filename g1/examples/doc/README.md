# Document example

`g1-doc` shows documents in a `g1-ui` view: it reads HTML with its CSS and lays it out itself, so a
program can preview pages without embedding a browser. This example is a small viewer for HTML and Markdown.

It demonstrates:

- opening an `.html` file with the images and style sheets next to it, or a built-in page
- opening a Markdown file, which it turns into HTML; the reader look suits it
- SVG drawings in the page and background images, which stay sharp at any zoom
- switching between the page's own look and the reader look, which uses the app's theme
- showing the address of the hovered link, and following links to other local pages
- zooming with `Ctrl` and the wheel, or `Ctrl+=`, `Ctrl+-` and `Ctrl+0`
- selecting text with the mouse and copying it with `Ctrl+C`

```sh
cargo run -p example-doc
cargo run -p example-doc -- page.html
cargo run -p example-doc -- README.md
```

See [the documentation](../../docs/doc/index.md).
