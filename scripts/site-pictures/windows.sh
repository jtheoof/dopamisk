# shellcheck shell=bash disable=SC2154
# The windows, after the clients: sourced by inside.sh.
size "$W" 1100 760
click 435 23 "$W"; sleep 2
# In-Game Threat's bell: off for the picture, then on again. Off what the pointer lights up.
click 518 329 "$W"; click 300 600 "$W"; sleep 1; shot alerts "$W"
click 518 329 "$W"; click 300 600 "$W"
click 482 480 "$W"; sleep 1; size "$W" 700 840; sleep 1; shot alerts-sounds "$W"
away "$W"

# News for the map, or its card would have gone by now.
python3 -I - <<'EOF'
import codecs, pathlib, time
line = time.strftime("[ %Y.%m.%d %H:%M:%S ] Scout Example > SV5-8N  Rook Mockup  Vex Placeholder  Loki  Sabre")
for log in pathlib.Path("/box/home").rglob("example.intel_*.txt"):
    log.open("ab").write(codecs.BOM_UTF16_LE + (line + chr(13) + chr(10)).encode("utf-16-le"))
EOF
open 78 Map
sleep 1; size "$W" 1200 760; sleep 2
click 194 66 "$W"; sleep 14; shot map-near "$W"
click 125 66 "$W"; sleep 3; shot map-regions "$W"
click 251 66 "$W"; sleep 3; shot map-ansiblex "$W"
click 55 66 "$W"; sleep 3; shot map-new-eden "$W"; away "$W"

copy "$HOME/probes.txt"
open 254 Mining
size "$W" 1200 440; copy "$HOME/survey.txt"; copy "$HOME/survey2.txt"
sleep 18; shot mining "$W"
size "$W" 560 640; shot mining-narrow "$W"
size "$W" 1000 340; click 40 70 "$W"; sleep 1; click 977 318 "$W"; shot mining-sites "$W"; away "$W"

open 122 "- Intel"
size "$W" 900 400; sleep 2; shot intel "$W"; away "$W"
# As if copied in the game: the tab has her system then.
swaymsg '[title="^EVE - Ana Prime$"] focus' >/dev/null; sleep .5
copy "$HOME/dscan.txt"
open 166 Scanner
size "$W" 900 420; sleep 1; shot scanner "$W"; away "$W"
open 342 Assets
size "$W" 560 560; click 18 238 "$W"; sleep 1; click 540 400 "$W"; shot assets-narrow "$W"; away "$W"

# EVE's settings can only be saved with every client closed.
kill "${clients[@]}"
sleep 3
open 391 Settings
size "$W" 1100 1000; click 542 23 "$W"; sleep 1; click 207 62 "$W"; sleep 3
size "$W" 1100 860; shot overview "$W"; size "$W" 700 860; shot overview-narrow "$W"
size "$W" 1100 620; click 40 62 "$W"; sleep 2; shot sync "$W"; away "$W"

swaymsg -t get_tree | jq -r '[recurse(.nodes[], .floating_nodes[]) | select(.app_id)][] | .name' >/out/windows.txt
cp /box/panel.log /box/daemon.log /box/eve.log /out/
