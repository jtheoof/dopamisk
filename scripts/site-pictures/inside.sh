#!/bin/bash
# In the box: a headless sway, made-up clients, and Dopamisk's windows, one
# after the other. The places to click are in the window's own pixels.
set -u
export XDG_RUNTIME_DIR=/box/xdg HOME=/box/home TZ=UTC
export DOPAMISK_CONFIG_DIR=/box/config DOPAMISK_RUNTIME_DIR=/box/runtime
export DOPAMISK_SOCKET_PATH=/box/runtime/d.sock DOPAMISK_EVE_DIR=/eve
export DOPAMISK_FAKE_EVE=http://127.0.0.1:8080

cat >/box/sway.conf <<'EOF'
output HEADLESS-1 resolution 3840x2160 scale 2 bg #15171c solid_color
default_border none
for_window [app_id=".*"] floating enable
seat * hide_cursor 100
EOF
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    sway -c /box/sway.conf >/box/sway.log 2>&1 &
for _ in $(seq 60); do
    sleep .1
    SWAYSOCK=$(find /box/xdg -name 'sway-ipc.*.sock' | head -1)
    [ -n "$SWAYSOCK" ] && break
done
export SWAYSOCK
sleep .3
WAYLAND_DISPLAY=$(basename "$(find /box/xdg -name 'wayland-?')")
export WAYLAND_DISPLAY

# The logins, and an EVE that answers what ship they're in.
printf box | gnome-keyring-daemon --unlock --components=secrets >/dev/null 2>&1
sleep .5
for login in "$HOME"/logins/*; do
    secret-tool store --label="made up" service dopamisk-eve-login \
        character "${login##*/}" <"$login"
done
python3 -I /kit/fake_eve.py >/box/eve.log 2>&1 &
: >/box/clicks
(tail -n0 -f /box/clicks | python3 -I -u /kit/pointer.py) &


# Where a window is: "X,Y WxH".
rect() {
    swaymsg -t get_tree | jq -r --arg t "$1" '
        [recurse(.nodes[], .floating_nodes[]) | select(.app_id and .name == $t)][0].rect
        | "\(.x),\(.y) \(.width)x\(.height)"'
}
# The whole title of the one with this in it.
title() {
    swaymsg -t get_tree | jq -r --arg t "$1" '
        [recurse(.nodes[], .floating_nodes[]) | select(.app_id and (.name // "" | contains($t)))][0].name'
}
click() { # X Y TITLE
    local at
    at=$(rect "$3")
    echo "$(($1 + ${at%%,*})) $(($2 + $(cut -d, -f2 <<<"$at" | cut -d' ' -f1)))" >>/box/clicks
    sleep .7
}
size() { # TITLE WIDTH HEIGHT
    swaymsg "[title=\"^$1$\"] resize set $2 $3, move position 420 40, focus" >/dev/null
    sleep 1
}
away() { swaymsg "[title=\"^$1$\"] move position 40 1075" >/dev/null; }
shot() { grim -g "$(rect "$2")" "/out/$1.png"; }
copy() {
    wl-copy <"$1"
    sleep 2
}
open() { # its entry in the main window, and what's in its title
    # A client that had the focus is over it.
    swaymsg '[title="^Dopamisk$"] focus' >/dev/null
    click 80 "$1" Dopamisk
    sleep 2
    W=$(title "$2")
}
panel() {
    /dopamisk panel >/box/panel.log 2>&1 &
    sleep 4
    size Dopamisk 300 428
    swaymsg '[title="^Dopamisk$"] move position 1600 640' >/dev/null
}

if [ -n "${THEME:-}" ]; then
    panel
    open 210 Mining
    size "$W" 560 500
    copy "$HOME/survey.txt"
    copy "$HOME/survey2.txt"
    shot "theme-$THEME" "$W"
    exit
fi

# The clients, the main on top of the others.
scene=3
clients=()
for who in "Mira Testpilot" "Cleo Sample" "Bram Testpilot" "Ana Prime"; do
    python3 -I /kit/client.py "$who" "/seed/scene-$scene.png" >/dev/null 2>&1 &
    clients+=($!)
    scene=$((scene - 1))
    sleep 1.5
    swaymsg "[title=\"^EVE - $who$\"] move position 0 0" >/dev/null
done
swaymsg '[title="^EVE - Ana Prime$"] focus' >/dev/null
/dopamisk daemon >/box/daemon.log 2>&1 &
daemon=$!
sleep 6
grim /out/previews.png

panel
open 303 Settings
size "$W" 760 560
click 100 170 "$W"
shot characters "$W"
# Higher in the drawing of the monitor, which has faces under the previews.
sed -i 's/, 686\]/, 608]/' "$DOPAMISK_CONFIG_DIR/preview_positions.toml"
size "$W" 1100 1000
click 255 23 "$W"
# Up, so that the drawing isn't under the previews themselves.
swaymsg "[title=\"^$W$\"] move position 420 -180" >/dev/null
sleep 7
grim -g "420,0 1100x600" /out/layout.png
kill $daemon
. /kit/windows.sh
