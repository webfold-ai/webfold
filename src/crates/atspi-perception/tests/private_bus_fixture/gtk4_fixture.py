#!/usr/bin/python3.12
"""The Computer accessibility fixture, written with GTK 4 (PyGObject).

Same widgets and state file as `a11y_fixture.py` (GTK 3): a button, a label, an entry named
"Name field", a check button, a scale named "Volume", a menu bar with File > Open / Quit, and (with
--rows N) a list of N rows.

    gtk4_fixture.py --name NAME --state PATH [--rows N]

Prints READY <pid> on stdout once the window is presented. Test workload only: it holds no data.
"""
import argparse
import json
import os
import sys

import gi

gi.require_version("GLib", "2.0")
from gi.repository import GLib  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("--name", default="gtk4fixture")
ap.add_argument("--state", required=True)
ap.add_argument("--rows", type=int, default=0)
ARGS = ap.parse_args()
GLib.set_prgname(ARGS.name)
GLib.set_application_name(ARGS.name)

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, Gtk  # noqa: E402


def main() -> int:
    state = {"clicks": 0, "entry": "", "check": False, "menu": "", "slider": 0.0, "pid": os.getpid()}

    def save():
        tmp = ARGS.state + ".tmp"
        with open(tmp, "w") as f:
            json.dump(state, f)
        os.replace(tmp, ARGS.state)

    app = Gtk.Application(application_id="org.example.%s" % ARGS.name.replace("-", "_"),
                          flags=Gio.ApplicationFlags.NON_UNIQUE)

    def on_activate(app):
        win = Gtk.ApplicationWindow(application=app, title=ARGS.name)
        win.set_default_size(420, 320)

        for label in ("Open", "Quit"):
            act = Gio.SimpleAction.new(label.lower(), None)

            def on_act(_a, _p, label=label):
                state["menu"] = label
                save()
                if label == "Quit":
                    app.quit()

            act.connect("activate", on_act)
            app.add_action(act)
        menu = Gio.Menu()
        file_menu = Gio.Menu()
        file_menu.append("Open", "app.open")
        file_menu.append("Quit", "app.quit")
        menu.append_submenu("File", file_menu)
        bar = Gtk.PopoverMenuBar.new_from_model(menu)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        box.append(bar)

        button = Gtk.Button(label="Press Me")
        status = Gtk.Label(label="clicks: 0")

        def on_click(_b):
            state["clicks"] += 1
            status.set_text("clicks: %d" % state["clicks"])
            save()

        button.connect("clicked", on_click)
        box.append(button)
        box.append(status)

        entry = Gtk.Entry()
        entry.update_property([Gtk.AccessibleProperty.LABEL], ["Name field"])

        def on_changed(e):
            state["entry"] = e.get_text()
            save()

        entry.connect("changed", on_changed)
        box.append(entry)

        check = Gtk.CheckButton(label="Enable feature")

        def on_toggle(c):
            state["check"] = c.get_active()
            save()

        check.connect("toggled", on_toggle)
        box.append(check)

        scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
        scale.update_property([Gtk.AccessibleProperty.LABEL], ["Volume"])

        def on_scale(s):
            state["slider"] = s.get_value()
            save()

        scale.connect("value-changed", on_scale)
        box.append(scale)

        if ARGS.rows:
            sw = Gtk.ScrolledWindow()
            sw.set_min_content_height(120)
            sw.set_vexpand(True)
            lb = Gtk.ListBox()
            for i in range(ARGS.rows):
                row = Gtk.ListBoxRow()
                hb = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
                hb.append(Gtk.Label(label="row %d" % i))
                hb.append(Gtk.Button(label="item %d" % i))
                row.set_child(hb)
                lb.append(row)
            sw.set_child(lb)
            box.append(sw)

        win.set_child(box)
        win.present()
        save()

        def ready():
            print("READY %d" % os.getpid(), flush=True)
            return False

        GLib.idle_add(ready)

    app.connect("activate", on_activate)
    return app.run([ARGS.name])


if __name__ == "__main__":
    sys.exit(main())
