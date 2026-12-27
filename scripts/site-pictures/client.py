# A made-up client: a window with a drawing. Its process is called box-fake-eve.
import ctypes, sys

ctypes.CDLL(None).prctl(15, b"box-fake-eve", 0, 0, 0)
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, GLib

name, pic = sys.argv[1:]


def on(app):
    w = Gtk.ApplicationWindow(application=app, title="EVE - " + name, decorated=False)
    w.set_default_size(1920, 1080)
    p = Gtk.Picture.new_for_filename(pic)
    p.set_content_fit(Gtk.ContentFit.COVER)
    p.set_can_shrink(True)
    f = [0]

    def tick(*a):
        f[0] ^= 1
        p.set_opacity(1.0 if f[0] else 0.995)
        return True

    GLib.timeout_add(150, tick)
    w.set_child(p)
    w.present()


a = Gtk.Application(application_id="box.fake.c" + "".join(c for c in name if c.isalpha()))
a.connect("activate", on)
a.run([])
