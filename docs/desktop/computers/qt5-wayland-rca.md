# Qt 5 on Wayland does not register on the accessibility bus: root cause

Status: root cause located on the client side (Qt 5.15.13, Ubuntu 24.04 package); not fixed.
Our bus, launcher and start order were measured and are not the cause. No launch configuration we
control changed the outcome. One decision remains for the owner (last section).

Measured on this host: Qt 5.15.13 (`libqt5core5a`, `libqt5dbus5t64`), PyQt5 5.15.10, qtwayland5
5.15.13, Sway 1.9 headless, dbus-daemon 1.14.10, at-spi2-core as shipped.

## 1. Reproducer

`crates/computer-a11y/tests/qt5_rca.rs` (ignored test, configured by `RCA_*` variables). Each start is a
fresh Computer on Sway running the Qt 5 fixture (`tests/fixture/qt_fixture.py --qt 5`). A start counts as
registered only when a real registry query lists the application `tkapp`. No restart loop.

| configuration | starts | registered on first start |
|---|---|---|
| default, unloaded | 12 | 0 |
| default, all CPUs busy | 50 | 0 |
| private uid off | 6 | 0 |
| `AT_SPI_BUS_ADDRESS=<our bus>` exported before the app | 6 | 0 |
| `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1` | 4 | 0 |
| window shown from the event loop (`--show-in-loop`) | 6 | 0 |
| no `--name` (app called `qtfixture`) | 4 | 0 |

The application itself reports the failure on every start (stderr, `QT_LOGGING_RULES=qt.accessibility*=true`):

    qt.accessibility.atspi: Could not query active accessibility event listeners.
    qt.accessibility.atspi: Error in contacting registry:  "org.freedesktop.DBus.Error.Disconnected" "Not connected to D-Bus server"

So the miss is real, not a probe artefact. The same fixture registers on X11 (Xvfb with Openbox): the Qt 5 X11 scenario passes
(checked again for this document), so the failure is specific to the Wayland path.

Note on earlier numbers: in an earlier session (before the host restore, see the environment changes) the
same probe registered in a minority of starts. Those runs are not reproducible on this host now, so the rate
is not a stable property of Qt 5 here. The current measurement is 0 of 50 under load.

## 2. Trace of one failing start (strace of the app and of both bus daemons, timestamps)

Captured with `RCA_TRACE=1` (`tests/qt5_rca.rs`). Times are from the start of the run, 19:10:21 UTC.

- `21.1606` app thread 20434 connects to the **session** bus (`.../s`) and authenticates.
- `21.1640-21.1818` session bus: Hello and bus-management calls to `org.freedesktop.DBus`.
- `21.1836-21.1918` four calls to `/org/a11y/bus` on the session bus; the last one (`21.1918`) is the address
  request (`GetAddress`). Member names are truncated in the strace capture, so the earlier calls are not
  named here.
- `21.1959` the address reply arrives on thread 20434, which writes its eventfd and blocks in `read()` on
  the eventfd for the main thread (`21.1965` to `21.4094`).
- `21.2963-21.3986` main thread: font initialisation (fontconfig) and window creation; the accessibility
  cache is populated (`qt.accessibility.cache: insert`).
- `21.4095` main thread writes the eventfd, which releases thread 20434 (the request to connect).
- `21.4101` **main thread's first registry query fails immediately**: `Disconnected`, "Not connected to D-Bus
  server". The query never reaches any bus daemon.
- `21.4108` thread 20434 finally calls `connect()` on the **accessibility** bus socket (`run/at-spi/bus`).
  That is 0.7 ms after the failure.
- `21.4112` our accessibility daemon accepts the connection (0.4 ms after `connect`).
- `21.4120` EXTERNAL authentication completes. `21.4147` Hello is answered on the new connection.

Conclusion from the trace:

- Qt starts the connection to the accessibility bus asynchronously, after the `GetAddress` reply, and then
  makes its registry call on that connection before the connection exists. The call fails at once with
  `Disconnected`. Qt never retries.
- Our daemon never refuses, delays or closes a connection in this sequence. It accepts within 0.4 ms and
  answers Hello within 4 ms. Its listener has no backlog problem, and the connection the app opens later is
  accepted and served normally.
- The address reply itself takes about 4 ms. The delay is the main thread's: it handles the reply only when it
  gets to its event loop, and it makes the registry call in that same handler, before the connect that the
  worker thread performs after the handler returns.

Not done: the bus daemon's own debug log. Raising dbus-daemon's log level needs the launcher to start it with
`--verbose`, which the launcher controls. The strace of the daemon above replaces it for this question.

## 3. Environment variables and other inputs

| input | outcome | evidence |
|---|---|---|
| `QT_ACCESSIBILITY=1` | already set by the bus environment; no change | all rows above |
| `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1` | no change | 0/4 |
| `AT_SPI_BUS_ADDRESS` (our bus) | no change: Qt still opens the session bus and still registers late | 0/6; trace shows the same session-then-a11y order |
| `DBUS_SESSION_BUS_ADDRESS` | the path Qt uses to get the a11y address; changing it means no `GetAddress`, which is not a supported start | not varied |
| `XDG_RUNTIME_DIR`, Wayland socket | required for the Wayland path; not varied | - |
| private uid | not a factor | 0/6 with uid off |
| when the window is shown | not a factor | 0/6 with `--show-in-loop` |
| application name | not a factor | 0/4 without `--name` |

Earlier, the backend filtered `AT_SPI_BUS_ADDRESS` out of workload environments (the bus replaces anything a
caller sets, on purpose). The earlier "AT_SPI_BUS_ADDRESS did not help" note was taken in that filtered state.
The row above is the first valid test of it, done by exporting the variable in the shell that starts Qt.

## 4. Owner

Qt's. Evidence: the failing call is made by Qt on a connection that is not yet established, before any byte
reaches our bus; our daemon's side of the same connection is correct within milliseconds. Our launcher and
start order are already as strict as the bus allows: we wait for the registry to be activated and for
`org.a11y.Bus` to be owned before the workload starts, and the failure happens after both.

What would change the outcome, and whether we control it:

- A Qt 5 with a synchronous bus connection on Wayland, or an accessibility bridge that waits for its
  connection before the first registry call. Not in our control. Qt 6 on Wayland registers in this
  environment (the Qt 6 Wayland scenario passes, checked again for this document), so the defect is specific to
  Qt 5.15's bridge. I did not
  find the upstream bug number or a fixed release; I have not checked upstream.
- Running the Qt 5 app as an X11 client under Sway through XWayland. The X11 path reads the bus address
  synchronously from the display and registers reliably (proven on Xvfb). Attempted here: Xwayland starts
  under Sway with `-rootless`, but its authorisation file and the Computer's Landlock rules (it needs to create
  its socket in `/tmp/.X11-unix`) are not yet wired up. Not measured as a working configuration.

## 5. The one decision for the owner

Is Qt 5 on native Wayland an accessibility requirement for this product?

- **Yes:** the fix is outside this repository. It needs a Qt 5 bridge patch (a backport of the Qt 6 behaviour,
  or a synchronous connect), built and shipped as a Qt 5 package. Until then the Qt 5 Wayland scenario fails
  here, as the matrix says it should.
- **No:** Qt 5 runs as an XWayland client, configured by us. That needs the Computer's Landlock rules to allow
  Xwayland's socket and its authorisation file, and a Computer-side Xwayland start. Estimated as a small
  backend change, not yet built.

The restart loop (`computer_session::a11y::exec_until_registered`) does not help: 1 of 10 Computers recovered
after restarts in the last loaded run, and no single start in this document registered. It stays in place
only because the matrix test is built on it. Recommendation: remove it together with whichever option is
chosen, so the failure is reported once, not five times.

## Reproduce

    flock /home/user/target-computers.lock env RCA_N=12 RCA_OUT=/tmp/rca cargo test -p computer-a11y \
        --test qt5_rca -- --ignored --nocapture

Options: `RCA_LOAD=1` (CPUs busy), `RCA_NOUID=1`, `RCA_TRACE=1` (strace of the app and the daemons),
`RCA_EXPORT='export AT_SPI_BUS_ADDRESS=@BUS@;'`, `RCA_ARGS='--show-in-loop'`, `RCA_NONAME=1`.
