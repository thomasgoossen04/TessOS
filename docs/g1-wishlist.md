# What TessOS needs from g1

This page lists gaps in g1 that affect TessOS. [The plan](../PLAN.md) tracks the work in TessOS
that depends on them.

## Terminal recovery

### `g1-tui`

`tess fix` needs a chat interface that runs directly on a Linux TTY when the graphical session
is broken. It must work without a window or display server.
