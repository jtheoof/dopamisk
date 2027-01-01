"""A mouse for the headless sway: clicks at each "X Y" it reads from stdin, or
turns the wheel up there, for "X Y TURNS".

It speaks just enough Wayland for the wlr-virtual-pointer protocol.
"""

import os
import socket
import struct
import sys
import time

WIDTH, HEIGHT = 1920, 1080
LEFT = 0x110
MANAGER = "zwlr_virtual_pointer_manager_v1"

display = socket.socket(socket.AF_UNIX)
display.connect(f"{os.environ['XDG_RUNTIME_DIR']}/{os.environ['WAYLAND_DISPLAY']}")


def send(what, request, body=b""):
    display.sendall(struct.pack("=II", what, (len(body) + 8) << 16 | request) + body)


def text(value):
    raw = value.encode() + b"\0"
    return struct.pack("=I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


# The registry is 2, and 3 says when it was all told.
send(1, 1, struct.pack("=I", 2))
send(1, 0, struct.pack("=I", 3))
stream = display.makefile("rb")
manager = None
while True:
    who, size = struct.unpack("=II", stream.read(8))
    body = stream.read((size >> 16) - 8)
    if who == 3:
        break
    if who == 2 and size & 0xFFFF == 0:
        length = struct.unpack_from("=I", body, 4)[0]
        if body[8 : 8 + length - 1].decode() == MANAGER:
            manager = struct.unpack_from("=I", body)[0]
if manager is None:
    sys.exit("no virtual pointers here")
send(2, 0, struct.pack("=I", manager) + text(MANAGER) + struct.pack("=II", 1, 4))
send(4, 0, struct.pack("=II", 0, 5))


def now():
    return int(time.monotonic() * 1000) & 0xFFFFFFFF


def button(down):
    send(5, 2, struct.pack("=III", now(), LEFT, down))
    send(5, 4)


for line in sys.stdin:
    x, y, *turns = map(int, line.split())
    send(5, 1, struct.pack("=IIIII", now(), x, y, WIDTH, HEIGHT))
    send(5, 4)
    time.sleep(0.04)
    for _ in range(sum(turns)):
        send(5, 5, struct.pack("=I", 0))
        send(5, 7, struct.pack("=IIii", now(), 0, -15 * 256, -1))
        send(5, 4)
        time.sleep(0.03)
    if turns:
        continue
    button(1)
    time.sleep(0.05)
    button(0)
