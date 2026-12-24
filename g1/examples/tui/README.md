# g1-tui example

A chat like the one a repair assistant needs when the graphical session is broken: a transcript that
follows a streamed reply, a message box that grows with its text, and a popup that asks before a
command runs. The assistant is scripted and nothing is executed.

```sh
cargo run -p example-tui
```

It runs in any terminal and on a Linux console (switch to one with `Ctrl+Alt+F3`). Type a message and
press Enter: the reply appears word by word, then the popup opens. `Ctrl+L` repaints the screen after
a kernel message and `Ctrl+C` quits.
