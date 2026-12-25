# Fans

The Fans page sets how fast each fan runs. A fan can follow several temperatures at once, each with a
curve of its own, so the case fans can react to the graphics card and to the processor. The service
`tess-fans` drives the fans, also while Settings is closed.

**Control the fans** turns the service on. It is off until the owner does that, because the motherboard
and the graphics card control their fans well enough by themselves, and it asks for the password. Every
fan stays automatic until the owner chooses otherwise.

## What a fan can do

| Speed | What it does |
|-------|--------------|
| Automatic | The motherboard or the graphics card decides |
| Fixed | One speed |
| Curves | Follows one or more temperatures |
| Same as | Does what another fan does, so a set of fans is chosen once |

A fan has a name of the owner's own, and **Run at full speed** runs it at 100% for five seconds to find out
which one it is.

## Curves

A curve gives a speed for each temperature of one sensor. Between two points the speed goes along a slope,
or stays that of the last point passed with **Steps**. Before the first and after the last point it stays the
same.

With several curves, **Together** decides:

- **Highest**: the curve that asks for the most. Any of them can turn the fan up.
- **Lowest**: the curve that asks for the least. The fan turns up only when all of them ask for it.
- **Average**: the average of them.

A curve can have conditions: it only counts while other temperatures are at or above, or below, a
temperature. When no curve counts, the fan stops.

| To have the fan | Choose |
|-----------------|--------|
| run when the graphics card is over 60 °C, and also when the processor is over 80 °C | Two curves, 0% below 60 and below 80, together **Highest** |
| run only when the graphics card is over 60 °C and the processor over 80 °C at the same time | The same curves, together **Lowest** |
| follow the graphics card, but only while the processor is over 80 °C | One curve with a condition |

### How it changes

- **Slowest speed**: a fan stalls below some speed, so it runs at least this fast, or stops at 0%.
- **Speed up in** and **Slow down in**: the seconds between stopped and full speed.
- **Slow down after a drop of**: how far a temperature falls before the fan follows it down. A fan that
  starts at 60 °C with 3 °C here stops at 57 °C, and doesn't switch each second around 60.

NVIDIA's cards don't take a speed below about 30%. At 0% such a fan goes back to the card, which stops it
while it is cool.

## Safety

- When the processor or a graphics card in use reaches the limit under **Protection** (95 °C
  unless changed), every fan that isn't automatic runs at full speed until it is 5 °C cooler. A
  card is in use when one of its fans isn't automatic or a curve or condition names one of its sensors.
- When a temperature that a fan follows can't be read for ten seconds, the fan runs at full speed, and the
  page says why. So does every fan that isn't automatic when the processor's can't be read, since the limit
  depends on it.
- The service writes down how each fan was before it takes it. When the service stops, crashes or hangs,
  systemd runs `tess-fans release`, which gives the fans back to the hardware.
- Drives, and graphics cards that could sleep, are only read when they are in use.

## Fans that aren't listed

The fans of a motherboard hang on a chip that can't announce itself, so nothing loads its driver. **Look
for fans** tries the kernel's drivers for such chips, keeps the one that finds fans and has it load at each
start through `/etc/modules-load.d/tessos-fans.conf`.

Some chips are too new for the kernel. For one of ITE, which Gigabyte uses, the page names the chip and
points to `it87-dkms-git` in the AUR, a version of the driver that knows more of them. Some motherboards
don't let their fans be set at all.

## How it works

| File | What it holds |
|------|---------------|
| `/etc/tessos/fans.json` | The owner's choices. The service follows changes to it at once |
| `/run/tess-fans/socket` | Where the page sends them |
| `/run/tess-fans/taken` | How the fans were before |

Only root can set a fan, and a password for each change would make a curve impossible to try out. So the
socket is open to the group `wheel`, whose members can become root anyway, and takes two requests: new
choices, which the service checks, and a fan to find. A program that runs as an administrator can
therefore slow the fans down; the limit above holds whatever it sends, between 70 and 105 °C.

The page reads the temperatures itself and works out what the curves ask for with the code the service
uses. `tess-fans report` prints the fans and temperatures with their ids, which stay the same after a
restart.
