#!/usr/bin/env bash
# Boots the probe in headless QEMU and types at it: `test.sh [scenario...]`.
# `test.sh window [layout] [theme]` opens a QEMU window with the greeter instead.
# Needs qemu, cpio, zstd and, for the simpledrm scenarios, the OVMF firmware.
set -uo pipefail
here=$(dirname "$(realpath "$0")")
repo=$(realpath "$here/../../..")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
kernel=${KERNEL_VERSION:-$(uname -r)}
vmlinuz=${KERNEL:-/usr/lib/modules/$kernel/vmlinuz}
firmware=${OVMF:-/usr/share/edk2/x64/OVMF.4m.fd}
accel=()
[ -w /dev/kvm ] && accel=(-enable-kvm -cpu host)

(cd "$repo" && cargo build --release -p example-boot --quiet) || exit 1
target=${CARGO_TARGET_DIR:-$repo/target}/release

virtio=(-vga none -device virtio-gpu-pci -device virtio-keyboard-pci)
append="console=ttyS0 loglevel=3 panic=-1"

boot() { # <initrd> <kernel words> <qemu args...>
    local initrd=$1 words=$2
    shift 2
    timeout 90 qemu-system-x86_64 "${accel[@]}" -machine q35,i8042=off -m 512 -no-reboot \
        -kernel "$vmlinuz" -initrd "$initrd" -append "$append $words" "$@"
}

if [ "${1:-}" = window ]; then
    # The probe stands in for the greeter: it takes its layout and theme from the kernel words.
    "$here/initramfs.sh" "$work/initrd" "$target/probe" || exit 1
    boot "$work/initrd" "G1_MODULES=virtio_gpu,virtio_input G1_LAYOUT=${2:-us} G1_THEME=${3:-glass}" \
        "${virtio[@]}" -serial stdio
    exit
fi

"$here/initramfs.sh" "$work/initrd" "$target/probe" || exit 1

wait_for() { # <log> <text>
    for _ in $(seq 600); do
        grep -qF "$2" "$1" 2>/dev/null && return 0
        sleep 0.1
    done
    return 1
}
press() {
    for key; do
        echo "sendkey $key"
        sleep 0.2
    done
}

# Feeds the monitor: the greeter's keys once it is up, then `ok` for the console after it.
drive() { # <log> <keys> <hotplug>
    wait_for "$1" "probe: ready" || { echo quit; return; }
    sleep 1
    if [ -n "$3" ]; then
        echo "device_add usb-kbd,bus=xhci.0"
        sleep 3
    fi
    if wants_late_gpu "$1"; then
        wait_for "$1" "native driver loaded"
        sleep 2
    fi
    # shellcheck disable=SC2086
    press $2
    wait_for "$1" "type on the console"
    sleep 1
    press o k ret
    wait_for "$1" "init: done"
    sleep 1
    echo quit
}
wants_late_gpu() { case $1 in *takeover*) return 0 ;; *) return 1 ;; esac; }

scenario() { # <name>
    local log=$work/$1.log words="G1_MODULES=virtio_gpu,virtio_input" keys="" hotplug=""
    local -a machine=("${virtio[@]}")
    local -a expect=("outcome Closed" "text matches" "console in text mode" "greeter exited with 0"
        "Unicode" "console read <ok>")
    case $1 in
    us) words+=" G1_EXPECT=Hi@AbC" keys="shift-h i shift-2 x backspace caps_lock a caps_lock b shift-c ret" ;;
    german) words+=" G1_LAYOUT=de G1_EXPECT=zy@" keys="y z alt_r-q ret" ;;
    french) words+=" G1_LAYOUT=fr G1_EXPECT=azqw" keys="q w a z ret" ;;
    intl) words+=" G1_VARIANT=intl G1_EXPECT=é" keys="apostrophe e ret" ;;
    themed) words+=" G1_THEME=blueprint G1_EXPECT=ab" keys="a b tab ret" ;;
    cancel)
        words+=" G1_EXPECT=ab" keys="a b esc"
        expect[0]="outcome Cancelled"
        ;;
    signal)
        words+=" G1_KILL=1"
        expect=("outcome Cancelled" "console in text mode" "Unicode" "console read <ok>")
        ;;
    usb-late)
        words+=" G1_EXPECT=late" keys="l a t e ret" hotplug=1
        machine=(-vga none -device virtio-gpu-pci -device qemu-xhci,id=xhci)
        ;;
    simpledrm)
        words="G1_MODULES=virtio_input G1_EXPECT=sd" keys="s d ret"
        machine=(-bios "$firmware" -vga none -device virtio-vga -device virtio-keyboard-pci)
        ;;
    takeover)
        words="G1_MODULES=virtio_input G1_LATE_GPU=1 G1_EXPECT=new" keys="n e w ret"
        machine=(-bios "$firmware" -vga none -device virtio-vga -device virtio-keyboard-pci)
        # The firmware's card goes and the native driver's takes its place under the greeter.
        expect+=("cards /dev/dri/card0" "cards /dev/dri/card1")
        ;;
    no-display)
        words="G1_MODULES=virtio_input"
        machine=(-vga none -device virtio-keyboard-pci)
        expect=("error no usable display" "greeter exited with 0" "console read <ok>")
        ;;
    *)
        echo "unknown scenario $1"
        return 1
        ;;
    esac
    : >"$log"
    if [ "$1" = no-display ]; then
        {
            wait_for "$log" "type on the console"
            sleep 1
            press o k ret
            wait_for "$log" "init: done"
            sleep 1
            echo quit
        }
    else
        drive "$log" "$keys" "$hotplug"
    fi | boot "$work/initrd" "$words" "${machine[@]}" -display none -serial "file:$log" \
        -monitor stdio >"$work/$1.qemu" 2>&1

    local failed=0 line
    for line in "${expect[@]}"; do
        grep -qF "$line" "$log" || { echo "$1: missing: $line"; failed=1; }
    done
    if [ "$1" = us ] && grep -qF "Hi@AbC" "$log"; then
        echo "$1: the typed text reached the log"
        failed=1
    fi
    if [ "$failed" = 0 ]; then
        echo "$1: passed ($(grep -o 'ready after [0-9]* ms' "$log" || echo 'not shown'))"
    else
        sed "s/^/    $1| /" "$log" "$work/$1.qemu"
    fi
    return "$failed"
}

names=("$@")
[ ${#names[@]} -gt 0 ] || names=(us german french intl themed cancel signal usb-late simpledrm takeover no-display)
pids=()
for name in "${names[@]}"; do
    scenario "$name" &
    pids+=($!)
done
status=0
for pid in "${pids[@]}"; do
    wait "$pid" || status=1
done
exit "$status"
