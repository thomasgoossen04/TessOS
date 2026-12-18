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
