#!/usr/bin/python3.12
"""A small GTK3 application for the Computer accessibility tests.

It exposes, through AT-SPI: push buttons, a text entry, a menu bar with items, a check button, a
slider and (with --rows N) a list of N rows. Every state change is also written, as JSON, to the
file given with --state, so a test can check what really happened in the application without
asking the accessibility tree that is under test.

    a11y_fixture.py --name NAME --state PATH [--rows N] [--title TITLE] [--no-a11y]

Prints READY <pid> on stdout once the window is mapped. Test workload only: it holds no data.
"""
import argparse
import json
import os
import sys
import time

import gi

gi.require_version("GLib", "2.0")
from gi.repository import GLib  # noqa: E402

# The application name the accessibility tree reports is fixed when the toolkit starts, so the
# program name has to be set before GTK is imported.
_ap = argparse.ArgumentParser()
_ap.add_argument("--name", default="a11yfixture")
_ap.add_argument("--state", required=True)
_ap.add_argument("--rows", type=int, default=0)
_ap.add_argument("--title", default=None)
_ap.add_argument("--no-a11y", action="store_true", help="never register with the accessibility bus")
_ap.add_argument("--hang-on-click", action="store_true", help="a hostile application: a click never returns")
ARGS = _ap.parse_args()
if ARGS.no_a11y:
    os.environ["NO_AT_BRIDGE"] = "1"
GLib.set_prgname(ARGS.name)
GLib.set_application_name(ARGS.name)

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # noqa: E402


def main() -> int:
    args = ARGS
    if not Gtk.init_check(None)[0]:
        print("no display", file=sys.stderr)
        return 2

    state = {"clicks": 0, "entry": "", "check": False, "menu": "", "slider": 0.0, "pid": os.getpid()}

    def save() -> None:
        tmp = args.state + ".tmp"
        with open(tmp, "w") as f:
            json.dump(state, f)
        os.replace(tmp, args.state)

    win = Gtk.Window(title=args.title or args.name)
    win.set_default_size(420, 320)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
    win.add(box)

    bar = Gtk.MenuBar()
    file_item = Gtk.MenuItem(label="File")
    file_menu = Gtk.Menu()
    file_item.set_submenu(file_menu)
    for label in ("Open", "Quit"):
        item = Gtk.MenuItem(label=label)

        def on_item(_w, label=label):
            state["menu"] = label
            save()
            if label == "Quit":
                Gtk.main_quit()

        item.connect("activate", on_item)
        file_menu.append(item)
    bar.append(file_item)
    box.pack_start(bar, False, False, 0)

    button = Gtk.Button(label="Press Me")
    status = Gtk.Label(label="clicks: 0")

    def on_click(_b):
        if ARGS.hang_on_click:
            # The main loop is blocked: no accessibility call is answered from now on.
            time.sleep(3600)
        state["clicks"] += 1
        status.set_text("clicks: %d" % state["clicks"])
        save()

    button.connect("clicked", on_click)
    box.pack_start(button, False, False, 0)
    box.pack_start(status, False, False, 0)

    entry = Gtk.Entry()
    entry.get_accessible().set_name("Name field")

    def on_changed(e):
        state["entry"] = e.get_text()
        save()

    entry.connect("changed", on_changed)
    box.pack_start(entry, False, False, 0)

    check = Gtk.CheckButton(label="Enable feature")

    def on_toggle(c):
        state["check"] = c.get_active()
        save()

    check.connect("toggled", on_toggle)
    box.pack_start(check, False, False, 0)

    scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
    scale.get_accessible().set_name("Volume")

    def on_scale(s):
        state["slider"] = s.get_value()
        save()

    scale.connect("value-changed", on_scale)
    box.pack_start(scale, False, False, 0)

    if args.rows:
        sw = Gtk.ScrolledWindow()
        sw.set_min_content_height(120)
        lb = Gtk.ListBox()
        for i in range(args.rows):
            row = Gtk.ListBoxRow()
            hb = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
            hb.add(Gtk.Label(label="row %d" % i))
            hb.add(Gtk.Button(label="item %d" % i))
            row.add(hb)
            lb.add(row)
        sw.add(lb)
        box.pack_start(sw, True, True, 0)

    win.connect("destroy", Gtk.main_quit)
    win.show_all()
    save()

    def ready():
        print("READY %d" % os.getpid(), flush=True)
        return False

    GLib.idle_add(ready)
    Gtk.main()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
