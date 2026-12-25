#!/usr/bin/env bash
# Replaces the TessOS packages of this system with builds of this checkout, without a release:
#   ./install_local.sh                     every installed one that this checkout has changed
#   ./install_local.sh tess-bar tess-disks only these, installed so far or not
#   ./install_local.sh --all               builds and installs them whether they changed or not
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

if ((EUID == 0)); then
    echo "Run this as yourself; it asks for your password to install." >&2
    exit 1
fi

all=() names=()
for arg in "$@"; do
    case $arg in
        --all) all=(--all) ;;
        -*)
            echo "usage: ./install_local.sh [--all] [<package>...]" >&2
            exit 1
            ;;
        *) names+=("$arg") ;;
    esac
done
named=${#names[@]}
if ((${#names[@]} == 0)); then
    # The programs of others (yay, mpvpaper, ...) are the same in a release.
    while read -r name version; do
        [[ $name == tess-* && -f pkg/$name/PKGBUILD ]] || continue
        if [[ $version == *:* ]]; then
            echo "$name stays: it is a fork made with \`tess fork\`. Name it to replace it."
            continue
        fi
        names+=("$name")
    done < <(pacman -Q)
fi
if ((${#names[@]} == 0)); then
    echo "No TessOS packages are installed." >&2
    exit 1
fi

# Settings and the App Store install plugins with pacman, which only finds released ones.
if ((named == 0)); then
    for plugin in pkg/*/plugin.conf; do
        name=$(basename "$(dirname "$plugin")")
        if ! pacman -Qq "$name" &>/dev/null && ! pacman -Si "$name" &>/dev/null; then
            echo "$name is a plugin without a release yet. To try it: ./install_local.sh $name"
        fi
    done
fi

# A change may need a package of pkg/ that isn't installed, which pacman only finds once it is released.
unmet() ( # <package> <depends or makedepends>
    depends=() makedepends=()
    source "pkg/$1/PKGBUILD"
    declare -n needed=$2
    ((${#needed[@]} > 0)) || return 0
    # It fails when it lists any.
    { pacman -T "${needed[@]}" || true; } | sed 's/[<>=].*//'
)
for ((i = 0; i < ${#names[@]}; i++)); do
    [[ -f pkg/${names[i]}/PKGBUILD ]] || continue
    while read -r name; do
        [[ -f pkg/$name/PKGBUILD && " ${names[*]} " != *" $name "* ]] || continue
        # The programs of others are the same in a release.
        [[ $name == tess-* ]] || ! pacman -Si "$name" &>/dev/null || continue
        echo "${names[i]} needs $name, so it is installed too."
        names+=("$name")
    done < <(unmet "${names[i]}" depends)
done

tools=$(for name in "${names[@]}"; do [[ ! -f pkg/$name/PKGBUILD ]] || unmet "$name" makedepends; done | sort -u)
if [[ -n $tools ]]; then
    echo "Building this needs programs that aren't installed. Install them and run this again:" >&2
    echo "    sudo pacman -S --needed --asdeps ${tools//$'\n'/ }" >&2
    exit 1
fi

cargo xtask local "${all[@]}" "${names[@]}"

build_date() { { LC_ALL=C pacman "$@" 2>/dev/null || true; } | sed -n 's/^Build Date *: //p'; }

archives=()
updated=" "
for name in "${names[@]}"; do
    # The build leaves one version of each.
    archive=$(compgen -G "$PWD/out/local/$name-[0-9]*.pkg.tar.zst")
    # The version alone doesn't tell: it stays the same between two builds of a change.
    if [[ $(build_date -Qi "$name") != "$(build_date -Qip "$archive")" ]]; then
        archives+=("$archive")
        updated+="$name "
    fi
done
if ((${#archives[@]} == 0)); then
    echo "This system already has the newest builds of this checkout."
    exit
fi

sudo pacman -U "${archives[@]}"

# tess-shell starts the bar again. Other apps take the new version when they are opened again.
if [[ $updated == *" tess-bar "* ]]; then
    pkill -u "$EUID" -x tess-bar || true
fi
if [[ $updated == *" tess-shell "* ]]; then
    echo "Log out and in again to run the new tess-shell."
fi
