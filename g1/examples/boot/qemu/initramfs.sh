#!/usr/bin/env bash
# Builds a test initramfs from this machine's files: `initramfs.sh <out> <program>`.
# The program becomes /usr/bin/greeter; qemu/init runs it.
set -euo pipefail
out=$1
program=$2
here=$(dirname "$(realpath "$0")")
kernel=${KERNEL_VERSION:-$(uname -r)}
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT

mkdir -p "$root"/{usr/{bin,lib},dev,proc,sys,modules}
ln -s usr/bin "$root/bin"
ln -s usr/lib "$root/lib"
ln -s usr/lib "$root/lib64"
ln -s lib "$root/usr/lib64"

add() { # a host file, at the same path
    mkdir -p "$root$(dirname "$1")"
    cp -L "$1" "$root$1"
}
libraries() {
    ldd "$1" | grep -o '/[^ )]*' || true
}
binary() { # <host path> <name in /usr/bin>
    cp -L "$1" "$root/usr/bin/$2"
    for library in $(libraries "$1"); do
        cp -L "$library" "$root/usr/lib/$(basename "$library")"
    done
}

binary "$program" greeter
for tool in bash mount sleep insmod kbd_mode; do
    binary "$(command -v "$tool")" "$tool"
done

# libxkbcommon is opened at run time, so ldd doesn't see it.
cp -L /usr/lib/libxkbcommon.so.0 "$root/usr/lib/"
while read -r file; do
    case $file in '' | '#'*) continue ;; esac
    add "$file"
done <"$here/files.list"

i=10
for module in virtio_gpu virtio_input; do
    mkdir -p "$root/modules/$module"
    while read -r verb path _; do
        [ "$verb" = insmod ] || continue
        zstd -dqf "$path" -o "$root/modules/$module/$i-$(basename "$path" .zst)"
        i=$((i + 1))
    done < <(modprobe -S "$kernel" --show-depends "$module")
done

cp "$here/init" "$root/init"
chmod +x "$root/init"
(cd "$root" && find . | cpio --quiet -o -H newc -R 0:0 | zstd -q) >"$out"
