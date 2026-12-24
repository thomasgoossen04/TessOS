# tess-creator

The ISO creator: one program for Linux, Windows and macOS that makes the TessOS ISO of a release. It
needs nothing installed. It is for people who don't have TessOS, so it is no package of it: each
[release](../repo/releasing.md) has a build for every system.

## Use

On Linux it opens a window: choose a version and a folder, and press **Make the ISO**. In a terminal
it does the same on every system. On Windows and macOS there is no window, because g1 opens windows
only on Linux; started without options, it asks for the version.

| Option | What it does |
|--------|--------------|
| `--headless` | Stays in the terminal, and asks there |
| `--list` | Lists the releases |
| `-r`, `--release <tag>` | Makes that release without asking: a tag, `latest` or `nightly` |
| `-o`, `--output <path>` | The folder for the ISO, or the name of its file |
| `--folder <path>` | Uses a release in a folder instead of one on GitHub |
| `--key <file>` | The public key that signed the release in `--folder` |

With `--release` it asks nothing, so a script can use it. It exits with an error if there is no ISO.

An ISO that was interrupted stays as a `.part` file. Making the same one again checks what is there and
downloads the rest.

## Thin ISOs

Most of the ISO is packages of Arch, for an [installation without a network](../iso/index.md#offline-installation).
Arch's servers have them already, and GitHub takes no file of 2 GiB or more. So a release has:

- `<name>.thin.iso`: the ISO without the bytes of those packages. It doesn't start a computer.
- `<name>.parts`: the parts list. It has the size and SHA-256 of the ISO, of the thin ISO and of each
  package, and where in the ISO each package goes.
- `<name>.parts.sig`: its signature, by the key of the [channel](../repo/releasing.md#channels).

The creator writes the thin ISO and the packages to their places. The result is the ISO that was built
and tested, to the byte, on every system. It builds nothing, so it needs no Linux, no virtual machine
and no rights beyond writing a file.

Packages come from Arch's mirrors, or from [its archive](https://archive.archlinux.org), which keeps
every version, once the mirrors have a newer one. That way old releases can still be made.

## What it trusts

The keys of TessOS are built in. Nothing is used before the signature of the parts list was checked,
and the list has a checksum for everything else, so neither GitHub nor a mirror can change an ISO.
The list also names its version: an old release can't be passed off as a newer one. Connections use TLS
with the authorities in `crates/creator/roots/roots.pem`, the ones GitHub and Arch use and could move to.
