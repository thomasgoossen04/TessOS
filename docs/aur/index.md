# Extra software and the AUR check

An installed TessOS has Arch's multilib repository on, and `yay` for the
[AUR](https://aur.archlinux.org). `yay` comes from the TessOS repository, built from a pinned
release (`pkg/yay/`).

Anyone can upload to the AUR, and a PKGBUILD runs code as the owner while it builds. `tess-aur`
checks a package's names against published lists of compromised packages before any of that code
runs. A listed package is asked about on the terminal; the answer holds until its PKGBUILD changes.

| Command | What it does |
|---------|--------------|
| `yay -S NAME` | Builds through the check: `/usr/local/bin/yay` has yay run `tess-aur` in place of makepkg |
| `tess-aur check NAME…` | Says which of the names are listed |
| `tess-aur installed` | Checks the installed packages that are in no repository |

- The lists are the URLs in `/etc/tessos/aur-lists`. They are fetched at most once a day and kept
  in `~/.cache/tess-aur`. When none answers and nothing is kept, the build goes on with a notice.
- A listed name is a reason to read the PKGBUILD, not proof: a package stays on a list after it has
  been cleaned. An unlisted name is no guarantee either. The lists only hold what someone found.
- `makepkg` run by hand, and `/usr/bin/yay`, skip the check.
