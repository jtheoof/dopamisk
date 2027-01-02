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

# A player that plays nothing: there's no PipeWire here, and a window says so.
mkdir -p /box/bin && ln -s /usr/bin/true /box/bin/pw-play
export PATH=/box/bin:$PATH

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
click() { # X Y TITLE, and how far to turn the wheel there instead
    local at
    at=$(rect "$3")
    echo "$(($1 + ${at%%,*})) $(($2 + $(cut -d, -f2 <<<"$at" | cut -d' ' -f1))) ${4:-}" >>/box/clicks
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
    size Dopamisk 300 560
    swaymsg '[title="^Dopamisk$"] move position 1600 500' >/dev/null
}

# The clients, the main on top of the others.
clients=()
log_in() {
    local who scene=3
    for who in "Mira Testpilot" "Cleo Sample" "Bram Testpilot" "Ana Prime"; do
        python3 -I /kit/client.py "$who" "/seed/scene-$scene.png" >/dev/null 2>&1 &
        clients+=($!)
        scene=$((scene - 1))
        sleep 1.5
        swaymsg "[title=\"^EVE - $who$\"] move position 0 0" >/dev/null
    done
    swaymsg '[title="^EVE - Ana Prime$"] focus' >/dev/null
}

if [ "${THEME:-}" = notifications ]; then
    # What came in the last hour and a half is new.
    seen=$(($(date +%s) - 5000))
    jq -n --argjson t $seen '[range(90000001; 90000005) | {(tostring): $t}] | add' \
        >"$HOME/.local/state/dopamisk/notifications-seen.json"
    for of in contracts mail; do
        cp "$HOME/.local/state/dopamisk/"{notifications,$of}-seen.json
    done
    cat >>"$DOPAMISK_CONFIG_DIR/config.toml" <<'EOF'
[[alerts.rules]]
popup = true
when = { what = "eve", of = ["attacked", "running-low"] }
EOF
    panel
    sleep 6
    open 210 Notifications
    size "$W" 640 560
    # Off the rows: the one under the pointer is lit.
    click 300 550 "$W"
    shot notifications-narrow "$W"
    size "$W" 900 640
    click 450 630 "$W"
    shot notifications "$W"
    # The mail at the top of the day. Pictures that can't be had in the box
    # keep Dopamisk from asking EVE for a while.
    sleep 12
    click 700 271 "$W"
    sleep 2
    click 450 630 "$W"
    shot notification-mail "$W"
    click 700 271 "$W"
    # The kinds, and what's in the second group.
    click 450 78 "$W"
    click 272 218 "$W"
    shot notification-kinds "$W"
    exit
fi
if [ "${THEME:-}" = contracts ]; then
    panel
    open 342 Contracts
    size "$W" 560 640
    # Off the rows: the one under the pointer is lit.
    click 280 630 "$W"
    sleep 6
    size "$W" 480 680
    click 240 670 "$W"
    shot contracts-narrow "$W"
    size "$W" 760 640
    click 380 630 "$W"
    shot contracts "$W"
    # The one with a ship and more in it.
    click 300 269 "$W"
    size "$W" 760 860
    click 740 100 "$W"
    sleep 3
    shot contract "$W"
    exit
fi
if [ "${THEME:-}" = wormholes ]; then
    # The map shows where those in the game are.
    log_in
    panel
    open 78 Map
    size "$W" 1200 760
    click 194 66 "$W"
    sleep 14
    click 731 215 "$W"
    sleep 2
    shot map-wormholes "$W"
    exit
fi
if [ "${THEME:-}" = rows ]; then
    log_in
    panel
    open 78 Map
    size "$W" 1200 760
    click 194 66 "$W"
    # A row per jump. Off the button: the one under the pointer is lit.
    click 730 106 "$W"
    click 600 66 "$W"
    sleep 8
    shot map-rows "$W"
    exit
fi
if [ "${THEME:-}" = sovereignty ]; then
    log_in
    panel
    open 78 Map
    size "$W" 1200 760
    sleep 3
    click 560 455 "$W" 7
    sleep 2
    click 1190 20 "$W" 0
    sleep 4
    shot map-filter "$W"
    # The card of one that's contested.
    click 279 475 "$W"
    sleep 2
    shot map-card "$W"
    exit
fi
if [ "${THEME:-}" = timers ]; then
    log_in
    panel
    # Soon after the map has the timers: pictures that can't be had in the box
    # keep Dopamisk from asking EVE for a while, and the list says so.
    open 78 Map
    size "$W" 1200 760
    click 230 250 "$W"
    # Off the rows: the one under the pointer is lit.
    click 1190 20 "$W" 0
    sleep 2
    shot map-timers "$W"
    exit
fi
if [ "${THEME:-}" = opportunities ]; then
    python3 -I /kit/opportunities.py "$HOME/.cache/dopamisk/pictures"
    panel
    open 298 Opportunities
    size "$W" 763 900
    sleep 6
    shot opportunities "$W"
    click 590 540 "$W"
    # Off what the pointer lights up. The ring is full by then.
    click 740 890 "$W"
    sleep 1
    shot opportunity "$W"
    click 84 62 "$W"
    size "$W" 720 640
    shot opportunities-narrow "$W"
    exit
fi
if [ "${THEME:-}" = scanner ]; then
    python3 -I /kit/local.py "$HOME"
    panel
    wl-copy <"$HOME/local.txt"
    open 166 Scanner
    size "$W" 1100 480
    . /kit/scanner.sh
    exit
fi
if [ -n "${THEME:-}" ]; then
    panel
    open 254 Mining
    size "$W" 560 500
    copy "$HOME/survey.txt"
    copy "$HOME/survey2.txt"
    shot "theme-$THEME" "$W"
    exit
fi

log_in
/dopamisk daemon >/box/daemon.log 2>&1 &
daemon=$!
sleep 6
grim /out/previews.png

panel
open 435 Settings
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
