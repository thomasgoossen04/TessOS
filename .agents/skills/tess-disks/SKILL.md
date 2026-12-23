---
name: tess-disks
description: The disk manager - drives, partitions, formatting, resizing, encryption and health through udisks, and what takes up the space folder by folder. Use when using or changing anything in crates/disks.
---

# tess-disks

What it does and why: [the docs](../../../docs/disks/index.md).

## Modules

- `src/lib.rs`: shared with `tess-files`: `space`, `size_text` and `udisks`.
- `src/udisks.rs`: udisks as plain maps (`Objects`), readers for its properties, `call`, and `explain`,
  which turns its errors into sentences.
- `src/model.rs`: `disks(&Objects, &dyn Machine)` makes `Disk`, `Part` and `Volume`. An encrypted volume
  has the open one in `inner`; `content()` is the one with the files. `protected` is why it can't be
  taken away, empty when it can. `fill` puts the free space between partitions.
- `src/ops.rs`: `Op` and `run`, every change. Runs on a thread and returns a sentence.
- `src/usage.rs`: `scan`, eight threads over a shared queue, into a flat `Tree`. `borders` are the mounts
  of other drives.
- `src/work.rs`: `watch` (drives on each signal of udisks and every five seconds), the wear of NVMe drives,
  and `Scan`, which stops when dropped.
- `src/view/`: `mod.rs` the window, `drive.rs` a drive, `dialogs.rs` every question, `space.rs` the
  disk usage. `src/sample.rs`: the drives of `--simulate` and the tests.

## Invariants

- Every `Op` that takes something away starts with `free_to_change` or `current_disk`, which read the drive
  again. Never act on the `Volume` that the window kept.
- When unsure whether something is in use, `model.rs` protects it.
- A new destructive dialog sets `danger` and gives an `op` only once `sure` is ticked.
- Shrink from the inside out, grow from the outside in (`resize_steps`).
- udisks leaves NVMe drives without their hardware at times; `Machine::serial` finds it.

## Changing it

`cargo test -p tess-disks` covers the model, the sizes, the count of folders, every part and dialog in every
theme, and what must be refused. `a_real_drive` in `ops.rs` does every change on a real drive and checks that
the files survive. It erases that drive, so it only runs in the VM, as root, on a spare disk of 6 GB with
`exfatprogs` and `ntfsprogs` installed:

```sh
TESS_DISKS_ERASE=/dev/vdb ./tess_disks-<hash> --ignored --nocapture
```

Run it after any change to `ops.rs`; it takes about two minutes. Preview the window with
`cargo run -p tess-disks -- --simulate`. Installed through `PACKAGES` in `crates/installer/src/packages.rs`.
