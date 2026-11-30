#!/usr/bin/env python3
"""Dedicated disposable AT-SPI test window for AT-SPI2-cua live tests.

This is the ONLY application the live tests act on. It is deliberately not a
user application: it exists to be observed and clicked, it holds no user data,
and it is killed by the test harness at the end of the run.

Widgets chosen to exercise each actuation path the adapter claims:
  * push button            -> org.a11y.atspi.Action ("click")
  * entry (with text)      -> org.a11y.atspi.Text / EditableText ("set text")
  * combo box              -> org.a11y.atspi.Selection / Action ("select")
  * check button           -> org.a11y.atspi.Action ("toggle")
  * disabled button        -> present, insensitive, still implements Action; the adapter must
                              refuse it as `disabled_element` rather than act on it
  * self-renaming button   -> renames itself on request from the test, so a handle can be
                              caught pointing at an element that drifted underneath it
  * status label           -> text that changes, so an action's *effect* is
                              observable in a fresh observation (not inferred
                              from the model saying DONE)

Run standalone:  python3 tests/fixture/fixture_window.py
It prints "READY <pid>" on stdout once the window is mapped.

Only one instance may exist at a time, and the script enforces it rather than trusting the
caller: it takes an exclusive `flock` on `$XDG_RUNTIME_DIR/atspi-cua-fixture.lock` and exits
immediately if another instance holds it. Two windows sharing this application name are
indistinguishable on the bus, and every negative assertion the live suite makes ("this refused
act changed nothing") reads the whole in-scope desktop — so a second window silently makes a
passing guard look broken. Set ATSPI_FIXTURE_ALLOW_MULTI=1 to override deliberately.
"""
import fcntl
import os
import sys
import threading
import time

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk  # noqa: E402

LOCK_PATH = os.path.join(
    os.environ.get("XDG_RUNTIME_DIR", "/run/user/%d" % os.getuid()),
    "atspi-cua-fixture.lock",
)
# The test drops this file to make the fixture change its own accessibility tree.
RENAME_TRIGGER = os.path.join(os.path.dirname(LOCK_PATH), "atspi-cua-fixture-rename.request")


class SingletonRefusal(RuntimeError):
    """Another fixture window already holds the lock; starting one more would corrupt the suite."""


def acquire_singleton_lock():
    """Return the held lock fd, or None when multi-instance mode is deliberately enabled.

    Raises `SingletonRefusal` (naming the current holder) rather than returning a value, because
    "no lock held" and "refused" are different outcomes and a single sentinel conflating them made
    the documented `ATSPI_FIXTURE_ALLOW_MULTI=1` override exit silently instead of starting.
    """
    if os.environ.get("ATSPI_FIXTURE_ALLOW_MULTI") == "1":
        return None
    fd = os.open(LOCK_PATH, os.O_RDWR | os.O_CREAT, 0o600)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        os.lseek(fd, 0, os.SEEK_SET)
        holder = os.read(fd, 64).decode("utf-8", "replace").strip()
        os.close(fd)
        raise SingletonRefusal(
            "another fixture window is already running (pid %s); not starting a second one.\n"
            "Two windows share this application name on the bus, which makes the live suite's\n"
            "negative assertions read another process's state. Override with "
            "ATSPI_FIXTURE_ALLOW_MULTI=1 if you really mean it." % (holder or "unknown")
        )
    os.ftruncate(fd, 0)
    os.write(fd, ("%d\n" % os.getpid()).encode())
    os.fsync(fd)
    return fd  # held for the lifetime of the process; the kernel drops it if we are killed


class FixtureWindow(Gtk.Window):
    def __init__(self) -> None:
        super().__init__(title="atspi-cua-fixture")
        self.set_default_size(420, 240)
        self.set_border_width(8)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.add(box)

        self.button = Gtk.Button(label="Press Me")
        self.button.connect("clicked", self._on_button)
        box.pack_start(self.button, False, False, 0)

        self.entry = Gtk.Entry()
        self.entry.set_placeholder_text("type here")
        box.pack_start(self.entry, False, False, 0)

        self.combo = Gtk.ComboBoxText()
        for item in ("alpha", "beta", "gamma"):
            self.combo.append_text(item)
        self.combo.set_active(0)
        box.pack_start(self.combo, False, False, 0)

        self.check = Gtk.CheckButton(label="Toggle Me")
        self.check.connect("toggled", self._on_check)
        box.pack_start(self.check, False, False, 0)

        # An insensitive control that still implements org.a11y.atspi.Action. It exists so the
        # adapter's "disabled element" guard has something to refuse: a widget that is visible,
        # actionable and focusable-looking, and must still not be actuated. The refusal has to be
        # distinguishable from "this element has no Action interface" and from "the act was
        # refused downstream", so the control has to be real in every other respect.
        self.disabled = Gtk.Button(label="Disabled Me")
        self.disabled.set_sensitive(False)
        box.pack_start(self.disabled, False, False, 0)

        # A button that renames *itself*, on a timer, one second after it is clicked. The adapter
        # re-identifies an element by role/name/geometry immediately before acting, so a handle
        # whose element has drifted underneath it must be refused rather than used. There is no way
        # to arrange that drift from the test without a timer here: an act re-observes on its way
        # out, so any change the adapter itself caused is invisible to the next check. The delay is
        # what puts the change strictly between one observation and the next act.
        self.renamable = Gtk.Button(label="Rename Me")
        box.pack_start(self.renamable, False, False, 0)
        self._rename_count = 0

        # The fixture renames that button when — and only when — the test asks it to, by dropping a
        # sentinel file that a background thread watches for.
        #
        # A click would have been the obvious trigger and it does not work: `act` re-observes on
        # its way out, so a change the adapter itself caused is absorbed into the new observation
        # and the very next act is perfectly consistent again. The guard under test — comparing an
        # element's live role/name/geometry against what the handle recorded — can only be
        # exercised when something *else* moves the element between one observation and one act.
        # The sentinel gives the test exactly that, and only the test can set it, so no other test
        # can be moved out from under itself by it.
        threading.Thread(target=self._watch_rename_requests, daemon=True).start()

        self.status = Gtk.Label(label="status: idle")
        box.pack_start(self.status, False, False, 0)

    def _on_button(self, _button: Gtk.Button) -> None:
        self.status.set_text("status: button pressed")

    def _on_check(self, check: Gtk.CheckButton) -> None:
        self.status.set_text("status: check %s" % ("on" if check.get_active() else "off"))

    def _on_rename(self, *_args) -> None:
        """Change this button's accessible name, which is part of its recorded identity."""
        self._rename_count += 1
        self.renamable.set_label("Rename Me (%d)" % self._rename_count)
        self.status.set_text("status: renamed")

    def _watch_rename_requests(self) -> None:
        """Rename the self-renaming button whenever the test drops the sentinel file."""
        while True:
            if os.path.exists(RENAME_TRIGGER):
                try:
                    os.remove(RENAME_TRIGGER)
                    GLib.idle_add(self._on_rename, None)
                except OSError:
                    pass
            time.sleep(0.05)


def main() -> int:
    if not Gtk.init_check(None)[0]:
        print("no display", file=sys.stderr)
        return 2

    try:
        lock_fd = acquire_singleton_lock()
    except SingletonRefusal as refusal:
        print(str(refusal), file=sys.stderr)
        return 3

    win = FixtureWindow()
    win.connect("destroy", Gtk.main_quit)
    win.show_all()

    def announce() -> bool:
        print("READY %d" % os.getpid(), flush=True)
        return False

    GLib.idle_add(announce)
    Gtk.main()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())