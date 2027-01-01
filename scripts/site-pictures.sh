#!/usr/bin/env bash
# Takes the pictures of site/img: Dopamisk with made-up characters, in a box.
#
# The box (bwrap) has its own processes, no network, and a made-up home: it
# can't reach your EVE clients, your config or your logins. In it run a
# headless sway, clients that are a drawing (scene.html), and Dopamisk. From
# outside it only sees, read-only, the system's own files (/usr, /etc, /sys),
# Dopamisk's assets and EVE's install folder, for the game's font: set EVE_DIR
# if it isn't in Steam's usual place.
#
# Usage:
#   scripts/site-pictures.sh BINARY
#
# BINARY is a debug build with scripts/site-pictures/box-only.patch, which has
# Dopamisk take processes called "box-fake-eve" for EVE clients, show
# Hyprland's previews on Sway, and call the box's monitor DP-1:
#
#   git apply scripts/site-pictures/box-only.patch
#   cargo build && cp target/debug/dopamisk target/site-pictures/
#   git apply -R scripts/site-pictures/box-only.patch
#   scripts/site-pictures.sh target/site-pictures/dopamisk
#
# Look at every picture before you commit it. The first run downloads item
# icons and prices from EVE's public servers.
#
# Needs: bwrap, sway, grim, wl-clipboard, jq, chromium, gnome-keyring,
# libsecret, python with gobject and gtk4, pillow and cryptography.
set -euo pipefail
cd "$(dirname "$0")/.."

binary=$(realpath "${1:?which binary? See the top of this script}")
kit=$PWD/scripts/site-pictures
work=$PWD/target/site-pictures
seed=$work/seed
eve=${EVE_DIR:-$HOME/.local/share/Steam/steamapps/compatdata/8500/pfx/drive_c/CCP/EVE}
# The box sees all of this folder, so it may only be the install.
[ -d "$eve/ResFiles" ] || { echo "no EVE install in $eve: set EVE_DIR" >&2; exit 1; }

mkdir -p "$seed" "$work/out"
cp assets/eve/types.json assets/eve/universe.json "$seed/"
python3 -I "$kit/fetch.py" "$seed"
for i in 0 1 2 3; do
    chromium --headless --hide-scrollbars \
        --user-data-dir="$work/chromium" --window-size=1920,1080 \
        --virtual-time-budget=5000 --screenshot="$seed/scene-$i.png" \
        "file://$kit/scene.html#$i" 2>/dev/null
done
chromium --headless --hide-scrollbars --user-data-dir="$work/chromium" \
    --window-size=1920,1080 --default-background-color=00000000 \
    --screenshot="$seed/interface.png" "file://$kit/interface.html" 2>/dev/null

gpu=()
for device in /dev/dri /dev/nvidia*; do gpu+=(--dev-bind-try "$device" "$device"); done
in_a_box() { # THEME, "notifications", "contracts", "wormholes", "rows", "sovereignty", "timers", "opportunities", "scanner", or nothing for all the rest
    local box
    box=$(mktemp -d "$work/box.XXXX")
    mkdir -p "$box"/{home,config,runtime,xdg}
    chmod 700 "$box/xdg"
    python3 -I "$kit/scene.py" "$box/home" "$box/config" "$seed" "$1"
    # A debug build reads its assets where it was built.
    env -i PATH=/usr/bin LANG=C.UTF-8 USER=ana THEME="$1" timeout 240 \
        bwrap --unshare-all --die-with-parent --hostname box \
        --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 \
        --symlink usr/bin /bin --symlink usr/bin /sbin --ro-bind /etc /etc \
        --ro-bind /sys /sys --proc /proc --dev /dev "${gpu[@]}" \
        --tmpfs /tmp --tmpfs /run --bind "$box" /box --bind "$work/out" /out \
        --ro-bind "$kit" /kit --ro-bind "$seed" /seed --ro-bind-try "$eve" /eve \
        --ro-bind "$binary" /dopamisk --ro-bind "$PWD/assets" "$PWD/assets" \
        --ro-bind-try "$HOME/.cargo/registry/src" "$HOME/.cargo/registry/src" \
        --chdir /box dbus-run-session -- bash /kit/inside.sh >"$box.log" 2>&1 || true
    rm -rf "$box"
}

rm -f "$work"/out/*
for theme in "" notifications contracts wormholes rows sovereignty timers opportunities scanner soe ore gallente; do in_a_box "$theme"; done
python3 -I "$kit/finish.py" "$work/out" site/img "$seed/interface.png"
