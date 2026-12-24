---
name: g1-boot
description: Working with g1-boot - runs a g1-ui View in an initramfs on DRM/KMS with the CPU renderer and evdev keyboards with XKB layouts - run, BootOptions, Keymap, Outcome, Error, restore_console. Use when using g1::boot or changing anything in crates/boot.
---

# g1-boot

User-facing docs live in `docs/boot/`; `initramfs.md` there is the list of what an initramfs needs
and must stay exact.

## Files

| File | Holds |
|---|---|
| `src/lib.rs` | the whole public API: `run`, `restore_console`, `BootOptions`, `Keymap`, `Outcome`, `Error` |
| `src/sys/linux/mod.rs` | the loop and `Session`, whose drop order is what hands the machine back |
| `src/sys/linux/drm.rs` | mode setting with dumb buffers, by raw ioctl |
| `src/sys/linux/evdev.rs` | finding, grabbing and reading keyboards; lock lights |
| `src/sys/linux/keyboard.rs` | codes to `InputEvent`s, repeat; the layout tests |
| `src/sys/linux/xkb.rs` | `libxkbcommon` through `dlopen`, compose |
| `src/sys/linux/console.rs` | `KD_GRAPHICS`, `K_OFF`, signals |
| `src/sys/linux/ffi.rs` | `ioctl`, `mmap`, `poll`, `dlopen` |

Drawing is `g1_ui::SoftwareRenderer`; change it in `crates/ui`.

## Rules

- Nothing typed may be printed or stored, in errors, `Debug` output or traces.
- Link nothing beyond libc: other libraries are opened at run time. A new library, data file or
  device goes into `docs/boot/initramfs.md` and `examples/boot/qemu/initramfs.sh`.
- Every way out of `run` restores through `Drop`, so a panic restores too.
- A frame is drawn after each Enter, so the view acts on it before later keys are applied.
- `reopen` drops the old screen before opening the next: a card has one master.

## Testing

`cargo test -p g1-boot` runs the layout tests against the host's libxkbcommon and data.
`examples/boot/qemu/test.sh` boots the probe in headless QEMU and types at it; run it after any
change to the Linux backend (it takes under a minute with KVM). It reads the serial console only.
`test.sh window` shows the greeter for a person to look at.
