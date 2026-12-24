# Terminal example

`g1-terminal` puts a terminal in a `g1-ui` view: a shell or command line program on a
pseudoterminal, emulated by libghostty-vt. This example is a small terminal emulator window.

It demonstrates:

- running your shell, or any command, in a window that closes when it exits
- colors, text attributes, full screen programs, scrollback, mouse reporting
- selecting, copying and pasting through the system clipboard
- the window title following the program, and zooming with `Ctrl` and the wheel, or `Ctrl+=`, `Ctrl+-` and `Ctrl+0`

It needs libghostty-vt (on Arch: `pacman -S libghostty-vt`; elsewhere set `G1_GHOSTTY_VT` to the
library's path) and a Wayland or X11 desktop.

```sh
cargo run -p example-terminal
cargo run -p example-terminal -- claude
```

See [the documentation](../../docs/terminal/index.md).
