# Hybrid graphics

A laptop, and many a desktop, has two graphics cards: an integrated one on the processor, which
saves power, and a dedicated one, which is fast. This page covers how TessOS chooses between them
for each program, with `tess-gpu`.

## What the owner chooses

The [Graphics page of Settings](../settings/index.md#pages), or the `tess-gpu` command:

| Choice | Effect |
|--------|--------|
| Mode: Automatic | Each app goes by its own choice |
| Mode: Battery saver | Everything starts on the integrated card |
| Mode: Performance | Everything starts on the dedicated card |
| Games on the dedicated card (on) | Without a choice of their own, games start on the dedicated card: apps whose `.desktop` file has the category `Game`, `PrefersNonDefaultGPU` or `X-KDE-RunOnDiscreteGpu`, and Windows games of [`tess-proton`](../proton/index.md) |
| An app: Integrated or Dedicated | That app starts on that card |
| An app: Automatic | It starts on the card the desktop draws with, unless it is a game |

A choice is used when a program starts. One that is open, or that hands its work to a copy of itself
that is open, such as many browsers, stays where it is until it is closed.

It applies to what Spotlight, the start menu, the dock, the file browser and `tess-proton` start. A
program typed into a terminal or bound to a key runs where the desktop draws, unless it is started
with `tess-gpu`:

| Command | What it does |
|---------|--------------|
| `tess-gpu` | Shows the cards, which are asleep, and the choices |
| `tess-gpu run -- PROGRAM` | Starts a program on the dedicated card, whatever the mode |
| `tess-gpu run --integrated -- PROGRAM` | The same on the integrated card |
| `tess-gpu run --app ID -- PROGRAM` | Starts it where the choices put the app `ID` |
| `tess-gpu set ID auto\|integrated\|dedicated` | Chooses an app's card; `ID` is its `.desktop` file without the ending |
| `tess-gpu mode auto\|integrated\|dedicated` | Sets the mode |
| `tess-gpu games dedicated\|auto` | Whether games start on the dedicated card on their own |

### Steam

Steam starts its games itself, so they get the card Steam runs on. Steam is a game by its
`.desktop` file, so by default it and its games run on the dedicated card. For one game, its launch
options in Steam say otherwise: `tess-gpu run -- %command%` or
`tess-gpu run --integrated -- %command%`.

## How it works

The function that launchers call for this, `tess_gpu::prepare`, also gives programs
[their X11 scale](../desktop/x11.md).

TessOS does not switch the screen from one card to the other. The desktop keeps drawing where it
does, and a program on the other card renders there and hands its pictures over, which is called
PRIME render offload. Which card a program renders on is in its environment:

| Card | Environment |
|------|-------------|
| With NVIDIA's driver | `__NV_PRIME_RENDER_OFFLOAD`, `__GLX_VENDOR_LIBRARY_NAME=nvidia`, `__VK_LAYER_NV_optimus` |
| With Mesa's (AMD, Intel, nouveau) | `DRI_PRIME` with the card's PCI address, and `MESA_VK_DEVICE_SELECT`, which hides the other card from Vulkan programs |

Every variable of both is set or removed, so that a program started from one on the other card ends
up on its own.

### Which card is which

The cards are read from `/sys/bus/pci/devices` without waking one that sleeps. Intel's graphics on
the first PCI bus are integrated, and so are AMD's with a sensor for the north bridge's voltage.
Every other card, NVIDIA's among them, is dedicated. A computer that has two dedicated cards, or
where the guess is wrong, has the two named by hand on the Graphics page. A card given to a
[virtual machine](../vm/index.md) is left out.

Without one card of each kind, nothing is changed.

### The choices

They are the owner's, in `~/.config/tessos/graphics.conf`:

```
mode = auto
games = dedicated
app.steam = integrated
integrated = 0000:00:02.0
```

### Sleeping

A dedicated card saves power only asleep, and it sleeps only when nothing has it open. The Graphics
page names the owner's programs that keep it awake. On a computer whose monitors are plugged into
the dedicated card, the desktop itself does, and the card draws what has no choice of its own.
