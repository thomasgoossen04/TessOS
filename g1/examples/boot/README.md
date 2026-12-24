# g1-boot example

`g1-boot` runs a `g1-ui` view in an initramfs, before the root filesystem is mounted. This example is
a passphrase greeter: a themed backdrop, an ornate card, a header, an icon, a masked field and a
button. It neither prints nor stores what is typed.

```sh
cargo build --release -p example-boot
# In an initramfs, as root:
example-boot [layout] [variant] [theme]
```

It exits with 0 once a passphrase was entered, 1 when cancelled (Escape or a signal) and 2 when it
could not run, after which the console is usable for a text prompt. `theme` is a `g1-uic` preset
such as `dusk` or `glass`.

On a desktop it can't take the screen while a compositor holds it: it reports `no usable display`.

## Trying it in QEMU

Needs `qemu-system-x86_64`, `cpio`, `zstd` and, for two scenarios, OVMF.

```sh
examples/boot/qemu/test.sh                  # headless: every scenario
examples/boot/qemu/test.sh german usb-late  # some of them
examples/boot/qemu/test.sh window de dusk   # a window to look at and type into
```

The tests boot `src/bin/probe.rs`, which reports over the serial console whether the typed text is
the made-up value the test expects. `qemu/initramfs.sh` and `qemu/init` show what an initramfs holds.
