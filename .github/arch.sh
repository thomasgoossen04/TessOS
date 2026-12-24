#!/bin/bash
# Runs a step of a release in Arch, as the ISO and the packages can only be built there. The
# workflows start the container with it, from the root of the checkout:
#
#   arch.sh start           make the container, with what the build needs
#   arch.sh run COMMAND..   run a command in it as an ordinary user, with this standard input
#
# GH_TOKEN reaches a command only when it is set for that step.
set -euo pipefail

engine=${ENGINE:-docker}
name=tessos-build

start() {
    # Privileged, because mkarchiso mounts file systems in a user namespace. The first process has to
    # be one that waits for orphans, such as a shell: pacman leaves many gpg processes behind.
    "$engine" run --detach --privileged --name "$name" --volume "$PWD:/src" --workdir /src \
        docker.io/library/archlinux:base-devel bash -c "while sleep 60; do :; done"
    "$engine" exec "$name" bash -euo pipefail -c '
        pacman-key --init
        pacman-key --populate archlinux
        # What the packages name, and for those with C or C++ also what they link.
        needs=$(for build in pkg/*/PKGBUILD; do
            (
                makedepends=() depends=()
                source "$build"
                printf "%s\n" "${makedepends[@]}"
                [[ $pkgname == tess* && $pkgname != tess-titlebars ]] || printf "%s\n" "${depends[@]}"
            )
        done | sed "s/[<>=].*//; /^tess/d" | sort -u)
        pacman -Syu --noconfirm --needed archiso git github-cli rust $needs
        useradd --uid "$(stat -c %u /src)" --create-home builder
        echo builder:100000:65536 | tee /etc/subuid >/etc/subgid
        # The image comes without the capabilities of files, and mkarchiso needs these.
        setcap cap_setuid=ep /usr/bin/newuidmap
        setcap cap_setgid=ep /usr/bin/newgidmap
        # Or makepkg makes a package of debug symbols beside each one.
        echo "OPTIONS+=(!debug)" >/etc/makepkg.conf.d/tessos.conf
    '
}

run() {
    "$engine" exec --interactive --user builder --env HOME=/home/builder \
        ${GH_TOKEN:+--env GH_TOKEN} "$name" "$@"
}

action=${1:?start or run}
shift
case $action in
    start | run) "$action" "$@" ;;
    *) echo "unknown action $action" >&2; exit 1 ;;
esac
