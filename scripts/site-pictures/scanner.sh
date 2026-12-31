# shellcheck shell=bash
# The Intel Scanner with a Local full of pilots, once it's open and the list
# is copied. Run by inside.sh, with its functions.
click 547 70 "$W"
sleep 5
W=$(title Scanner)
size "$W" 1240 490
shot scanner-local "$W"
