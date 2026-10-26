#!/usr/bin/python3.12
"""The Computer accessibility fixture, written with Qt 5 or Qt 6 (PyQt).

Same widgets and same state file as `a11y_fixture.py` (GTK 3), so one scenario drives every toolkit:
push buttons, a line edit named "Name field", a check box, a slider named "Volume", a menu bar with
File > Open / Quit, and (with --rows N) a list of N rows.

    qt_fixture.py --qt 5|6 --name NAME --state PATH [--rows N] [--platform xcb|wayland]

Prints READY <pid> on stdout once the window is shown. Test workload only: it holds no data.
"""
import argparse
import json
import os
import sys

ap = argparse.ArgumentParser()
ap.add_argument("--qt", type=int, choices=(5, 6), required=True)
ap.add_argument("--name", default="qtfixture")
ap.add_argument("--state", required=True)
ap.add_argument("--rows", type=int, default=0)
ap.add_argument("--platform", default=None)
# Root-cause experiment: show the window from the event loop instead of before it.
ap.add_argument("--show-in-loop", action="store_true")
ARGS, QT_ARGV = ap.parse_known_args()

# The binding is written into each copy by common::copy_qt_fixture (the @QT@ placeholder), so a copy
# imports exactly one Qt major and the backend reads it from the file (computer_session::qt).
from PyQt@QT@ import QtCore, QtWidgets


def main() -> int:
    argv = [ARGS.name] + QT_ARGV
    if ARGS.platform:
        argv += ["-platform", ARGS.platform]
    app = QtWidgets.QApplication(argv)
    app.setApplicationName(ARGS.name)
    state = {"clicks": 0, "entry": "", "check": False, "menu": "", "slider": 0.0, "pid": os.getpid()}

    def save():
        tmp = ARGS.state + ".tmp"
        with open(tmp, "w") as f:
            json.dump(state, f)
        os.replace(tmp, ARGS.state)

    win = QtWidgets.QMainWindow()
    win.setWindowTitle(ARGS.name)
    win.resize(420, 320)

    file_menu = win.menuBar().addMenu("File")
    for label in ("Open", "Quit"):
        act = file_menu.addAction(label)

        def on_act(_checked=False, label=label):
            state["menu"] = label
            save()
            if label == "Quit":
                app.quit()

        act.triggered.connect(on_act)

    central = QtWidgets.QWidget()
    box = QtWidgets.QVBoxLayout(central)
    button = QtWidgets.QPushButton("Press Me")
    status = QtWidgets.QLabel("clicks: 0")

    def on_click():
        state["clicks"] += 1
        status.setText("clicks: %d" % state["clicks"])
        save()

    button.clicked.connect(on_click)
    box.addWidget(button)
    box.addWidget(status)

    entry = QtWidgets.QLineEdit()
    entry.setAccessibleName("Name field")

    def on_changed(text):
        state["entry"] = text
        save()

    entry.textChanged.connect(on_changed)
    box.addWidget(entry)

    check = QtWidgets.QCheckBox("Enable feature")

    def on_toggle(on):
        state["check"] = bool(on)
        save()

    check.toggled.connect(on_toggle)
    box.addWidget(check)

    orient = QtCore.Qt.Orientation.Horizontal if ARGS.qt == 6 else QtCore.Qt.Horizontal
    slider = QtWidgets.QSlider(orient)
    slider.setRange(0, 100)
    slider.setAccessibleName("Volume")

    def on_slider(v):
        state["slider"] = float(v)
        save()

    slider.valueChanged.connect(on_slider)
    box.addWidget(slider)

    if ARGS.rows:
        lst = QtWidgets.QListWidget()
        for i in range(ARGS.rows):
            lst.addItem("row %d" % i)
        box.addWidget(lst)

    win.setCentralWidget(central)
    if ARGS.show_in_loop:
        QtCore.QTimer.singleShot(0, win.show)
    else:
        win.show()
    save()
    QtCore.QTimer.singleShot(0, lambda: (print("READY %d" % os.getpid(), flush=True)))
    return app.exec() if ARGS.qt == 6 else app.exec_()


if __name__ == "__main__":
    sys.exit(main())
