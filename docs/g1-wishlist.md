# What TessOS needs from g1

This page lists gaps in g1 that affect TessOS. [The plan](../PLAN.md) tracks the work in TessOS
that depends on them.

## Terminal recovery

### `g1-tui`

`tess fix` needs a chat interface that runs directly on a Linux TTY when the graphical session
is broken. It must work without a window or display server.

## OpenGL rendering (non-GPU VMs)

### `ImageRenderer` target-height changes on OpenGL

Reusing one `ImageRenderer` across renders of different heights (as `tess-ui` does for title bar
backgrounds and buttons) clips the bottom of the smaller image under the OpenGL backend.

### Transparent windows on OpenGL

`WindowOptions::transparent` needs an alpha-enabled EGL surface on OpenGL so translucent Glass
widgets (`tess-search`, `tess-chat`, `tess-bar`) show through instead of clearing to opaque black
in non-GPU VMs.
