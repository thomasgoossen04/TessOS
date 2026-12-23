# TessOS

An Arch-based Linux distribution that starts minimal and is shaped by AI. The installer handles
disks, users and drivers; then an AI setup session builds the system you need, and afterwards the
same AI tweaks and fixes it, down to the source of TessOS's own apps. Every change rests on a
bootable btrfs snapshot.

- Design and decisions: [docs/architecture.md](docs/architecture.md)
- What's next: [PLAN.md](PLAN.md) (a rolling queue)
- Needs from goosestack-1: [docs/g1-wishlist.md](docs/g1-wishlist.md)
- For coding agents: [AGENTS.md](AGENTS.md)

After cloning, enable the hooks once: `git config core.hooksPath .githooks`. The Rust code expects
goosestack-1 at `vendor/g1` (a symlink to a local checkout).

## Developing in a VM

Install once from an ISO built with `cargo xtask iso`, then reuse that VM disk (`cargo xtask vm`,
which keeps the disk by default; pass `--fresh` to wipe it) and update packages directly over HTTP
without rebuilding the ISO:

1. On the host, build and serve the local pacman repository (or rebuild only the packages you changed):

   ```sh
   cargo xtask dev
   # or incrementally:
   cargo xtask dev --pkg tess-chat --pkg tess-search
   ```

2. Inside the VM, point `[tessos]` at the host once:

   ```sh
   sudo sed -i '/^\[tessos\]$/a Server = http://10.0.2.2:8090' /etc/pacman.conf
   ```

   The VM trusts packages of the checkout its ISO was built in. For those of another checkout, run the
   `pacman-key` commands that `cargo xtask dev` prints.

3. Pull rebuilt packages anytime with `sudo pacman -Syu` (and install extra dev tools with
   `sudo pacman -S tess-dev`). QEMU forwards host port `2222` to guest SSH (`ssh -p 2222 <user>@localhost`).
