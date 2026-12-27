# Releasing

How TessOS gets from this repository to its users. GitHub builds, signs and publishes; the owner of the
repository decides when.

## Channels

| Channel | When | On GitHub | Key |
|---------|------|-----------|-----|
| Release | The owner runs **Actions > Release > Run workflow** on `main` | A release for each version, tagged `v2026.12.24`, and `v2026.12.24.1` for a second one that day | The release key |
| Nightly | Each night that `main` has changed, and with **Actions > Nightly > Run workflow** | One prerelease, `nightly`, which each build replaces | The nightly key |

The version is a date because every app has [a version of its own](../../.agents/skills/versioning/SKILL.md).

A version's release holds the [thin ISO](../creator/index.md#thin-isos) with its parts list, and the ISO
creator for each system. The packages that installed systems update from are in the release `repo`, which
stays the same one, because the address is in their `pacman.conf`. `nightly` holds its thin ISO and its
packages together. The installer asks which channel the new system updates from and suggests the one of
its ISO. A system trusts the nightly key only while its owner has chosen nightly builds, or if it was
installed from a nightly ISO.

The channels have keys of their own because the nightly one is used without anyone watching. If it
leaks, systems that run releases are not affected.

## Changing the channel

**Settings > Updates > Channel** changes it on an installed system, with
`/usr/lib/tessos/tess-channel release|nightly`, which `tess-settings` brings with the public half of the
nightly key. It puts the server of the channel in `/etc/pacman.conf`, trusts the nightly key or stops
trusting it, and removes pacman's list of the other channel. It changes nothing if the channel can't be
reached.

pacman never goes back to an older version by itself. After a change from nightly to release, packages
that are newer than the release stay until a release catches up.

## What a workflow does

`.github/workflows/release.yml` and `nightly.yml` run on GitHub's own runners, which cost nothing for a
public repository. `.github/arch.sh` starts a container with Arch in them, where:

1. The packages are built, without access to any secret.
2. `cargo xtask release` signs them, builds the ISO, cuts the thin one, and makes the ISO from it again
   with `tess-creator` to prove that it can be done.
3. It publishes. A release is a draft until everything is uploaded. A nightly build loses the signature
   of its parts list first and gets the next one last, so the creator never offers half of one.

The release workflow also tests and builds the ISO creator on each system. All actions are pinned to a
commit, and only the step that signs gets the key.

A build that takes more than 40 minutes is stopped; one takes about 15. “The hosted runner lost
communication with the server”, without a log of the step, usually means that it ran out of memory. So a
`PKGBUILD` says how many compilers run at once: `cmake --build build --parallel "$(nproc)"`. Without the
number, `make` starts all of them together.

If a release fails half way, delete its draft and run the workflow again. If a nightly build fails, the
next night tries again. GitHub stops the schedule of a public repository without activity for 60 days,
and says so by mail.

## Setting it up

Once, by the owner:

1. `cargo xtask key --nightly` makes the nightly key. Commit the two files in `assets/keys/`.
2. Under **Settings > Environments** make `release` and `nightly`, and allow both only the branch `main`.
3. Give each the secret half of its key as the secret `SIGNING_KEY`, and `release` also the passphrase as
   `SIGNING_PASSPHRASE`:

   ```sh
   release=$(cut -d: -f1 pkg/tessos-keyring/tessos-trusted)
   nightly=$(cut -d: -f1 assets/keys/tessos-nightly-trusted)
   gpg --armor --export-secret-keys "$release" | gh secret set SIGNING_KEY --env release
   gh secret set SIGNING_PASSPHRASE --env release
   gpg --armor --export-secret-keys "$nightly" | gh secret set SIGNING_KEY --env nightly
   ```

Whoever can change `main` can change the workflows, and with them get at the keys. Keep a copy of both
off GitHub, which never shows a secret again.

`cargo xtask release` also works on a computer with `archiso`, `gh` and the key in its keyring.
