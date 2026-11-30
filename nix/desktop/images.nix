# Lean desktop images for AT-SPI2-cua: a headless wlroots (sway) session with AT-SPI, a virtual
# keyboard and pointer, and the three static-free Nix-built faces. Replaces the 24 GB third-party
# cua-xfce image for our own testing.
#
#   cua-desktop       runtime: compositor + AT-SPI + faces              (no GTK, no Python)
#   cua-desktop-test  runtime + the GTK fixture window the live tests drive
#
# Why this does not use lib/oci.nix: that file is vendored unchanged from hosting-runtime and has no
# way to set env, a writable runtime directory or a non-root user with a passwd entry, all of which a
# desktop session needs. The reproducibility rules are kept: fixed `created` (nixpkgs default is the
# epoch, never "now"), sorted layers, no package manager, non-root user.
{
  pkgs,
  lib,
  repo,
  bins,
}:
let
  # sway without Xwayland: that dependency chain (xwayland -> libdecor -> gtk3 -> icu, iso-codes,
  # librsvg) is ~200 MB and unused here, because X11 tests use Xvfb directly.
  # Also without systemd support (tray / logind, ~85 MB): the session has no logind or tray.
  #
  # libinput's Python debug tools (measure, analyze, replay, ...) are never run by a compositor, but
  # their shebangs drag a Python env (~150 MB) into the closure of wlroots and sway. They are removed;
  # the library and the `libinput` binary are unchanged.
  libinput = pkgs.libinput.overrideAttrs (old: {
    postFixup = (old.postFixup or "") + ''
      grep -rl python "$bin/libexec" | xargs -r rm -f
    '';
  });
  # seatd (a libseat backend wlroots links) pulls full systemd (~85 MB) for logind support; the
  # headless backend opens no seat. sway also references swaybg (a wallpaper client, with librsvg and
  # libjxl, ~30 MB) in its default config; the session uses its own config and sets no wallpaper.
  seatd = pkgs.seatd.override { systemdSupport = false; };
  noSwaybg = pkgs.runCommand "no-swaybg" { } "mkdir -p $out/bin";
  sway = pkgs.sway-unwrapped.override {
    inherit libinput;
    swaybg = noSwaybg;
    wlroots_0_20 = pkgs.wlroots_0_20.override { inherit libinput seatd; };
    enableXWayland = false;
    systemdSupport = false;
  };

  # Neither the session bus nor AT-SPI needs systemd here; with it, systemd (~85 MB) is in the image.
  dbus = pkgs.dbus.override { enableSystemd = false; };
  atspi = pkgs.at-spi2-core.override { systemdSupport = false; };

  # vinput keeps a virtual keyboard and pointer on the seat; vtype types through the same protocol.
  # Built from the protocol XML vendored under deploy/docker/desktop/wayland/protocols (no network).
  wayland-input = pkgs.stdenv.mkDerivation {
    pname = "wayland-input";
    version = "0.1.0";
    src = repo + "/docker/wayland";
    nativeBuildInputs = [
      pkgs.wayland-scanner
      pkgs.pkg-config
    ];
    buildInputs = [
      pkgs.wayland
      pkgs.libxkbcommon
    ];
    buildPhase = ''
      for x in virtual-keyboard-unstable-v1 wlr-virtual-pointer-unstable-v1; do
        wayland-scanner client-header protocols/$x.xml $x-client-protocol.h
        wayland-scanner private-code protocols/$x.xml $x-protocol.c
      done
      cc -O2 -Wall -o vinput vinput.c virtual-keyboard-unstable-v1-protocol.c \
        wlr-virtual-pointer-unstable-v1-protocol.c $(pkg-config --cflags --libs wayland-client xkbcommon)
      cc -O2 -Wall -o vtype vtype.c virtual-keyboard-unstable-v1-protocol.c \
        $(pkg-config --cflags --libs wayland-client xkbcommon)
    '';
    installPhase = "install -Dm755 vinput vtype -t $out/bin";
  };

  swayConfig = pkgs.writeText "sway-config" "output HEADLESS-1 resolution 1024x768\n";

  # The session: bus, AT-SPI, compositor, virtual input. Same order and checks as
  # deploy/docker/desktop/wayland/setup.sh, which this replaces inside the image. Anything after `--` is run once the
  # session is up; with no command the container stays up.
  session = pkgs.writeShellScriptBin "cua-desktop-up" ''
    set -eu
    export PATH=${
      lib.makeBinPath [
        pkgs.coreutils
        pkgs.gnugrep
        dbus
        sway
        wayland-input
      ]
    }:$PATH
    uid=$(id -u)
    export XDG_RUNTIME_DIR=/run/user/$uid
    export HOME=''${HOME:-/tmp/home}
    mkdir -p "$XDG_RUNTIME_DIR" "$HOME"
    chmod 700 "$XDG_RUNTIME_DIR"
    wait_for() { n=$1; shift; while [ "$n" -gt 0 ]; do "$@" >/dev/null 2>&1 && return 0; n=$((n-1)); sleep 1; done; return 1; }

    export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
    dbus-daemon --config-file=${dbus}/share/dbus-1/session.conf --address="$DBUS_SESSION_BUS_ADDRESS" --nofork --nopidfile &
    wait_for 15 test -S "$XDG_RUNTIME_DIR/bus" || { echo "session bus did not start" >&2; exit 1; }

    ${atspi}/libexec/at-spi-bus-launcher --launch-immediately &
    wait_for 15 test -S "$XDG_RUNTIME_DIR/at-spi/bus" || { echo "AT-SPI bus did not start" >&2; exit 1; }
    export AT_SPI_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/at-spi/bus
    ${atspi}/libexec/at-spi2-registryd --use-gnome-session &

    export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman WLR_RENDERER_ALLOW_SOFTWARE=1
    sway -c ${swayConfig} >"$XDG_RUNTIME_DIR/sway.log" 2>&1 &
    wait_for 20 test -S "$XDG_RUNTIME_DIR/wayland-1" || { echo "sway did not start" >&2; cat "$XDG_RUNTIME_DIR/sway.log" >&2; exit 1; }
    export WAYLAND_DISPLAY=wayland-1

    vinput >"$XDG_RUNTIME_DIR/vinput.log" 2>&1 &
    wait_for 10 grep -q attached "$XDG_RUNTIME_DIR/vinput.log" || { echo "vinput did not attach" >&2; cat "$XDG_RUNTIME_DIR/vinput.log" >&2; exit 1; }

    cat >"$XDG_RUNTIME_DIR/session.env" <<ENV
    export XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR
    export WAYLAND_DISPLAY=$WAYLAND_DISPLAY
    export DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS
    export AT_SPI_BUS_ADDRESS=$AT_SPI_BUS_ADDRESS
    ENV
    echo "cua-desktop: session up (wayland-1, AT-SPI, virtual input)"
    if [ "''${1:-}" = "--" ]; then shift; exec "$@"; fi
    wait
  '';

  # The GTK fixture the live tests drive, with the AT-SPI bridge enabled.
  fixture =
    let
      typelibs = lib.makeSearchPath "lib/girepository-1.0" (
        map lib.getLib [
          pkgs.gtk3
          pkgs.glib
          pkgs.pango
          pkgs.harfbuzz
          pkgs.gdk-pixbuf
          pkgs.cairo
          pkgs.at-spi2-core
          pkgs.gobject-introspection
        ]
      );
      fonts = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };
    in
    pkgs.writeShellScriptBin "cua-fixture" ''
      export GDK_BACKEND=wayland GTK_MODULES=atk-bridge GNOME_ACCESSIBILITY=1 XDG_CACHE_HOME=/tmp/cache
      export GI_TYPELIB_PATH=${typelibs} FONTCONFIG_FILE=${fonts}
      export XDG_DATA_DIRS=${pkgs.gtk3}/share/gsettings-schemas/${pkgs.gtk3.name}:${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}
      exec ${pkgs.python3.withPackages (p: [ p.pygobject3 ])}/bin/python3 -u \
        ${repo + "/crates/atspi-perception/tests/fixture/fixture_window.py"}
    '';

  common = [
    bins.cua-adapter
    bins.atspi-ego-lite
    bins.atspi-kbm-mcp
    wayland-input
    sway
    atspi
    dbus
    pkgs.xkeyboard-config
    pkgs.bashInteractive
    pkgs.coreutils
    pkgs.dockerTools.fakeNss
    session
  ];

  mkImage =
    { name, contents }:
    let
      archive = pkgs.dockerTools.buildLayeredImage {
        inherit name contents;
        tag = "nix";
        maxLayers = 12;
        # /tmp and /run/user are world-writable so the non-root session user can create its own
        # runtime directory; nothing else is writable.
        extraCommands = ''
          mkdir -p tmp run/user
          chmod 1777 tmp run/user
          # at-spi-bus-launcher has the NixOS path of dbus-daemon compiled in.
          mkdir -p run/current-system/sw/bin
          ln -s ${dbus}/bin/dbus-daemon run/current-system/sw/bin/dbus-daemon
        '';
        config = {
          Entrypoint = [ "/bin/cua-desktop-up" ];
          User = "65534:65534";
          Env = [
            "XKB_CONFIG_ROOT=${pkgs.xkeyboard-config}/share/X11/xkb"
            "PATH=/bin"
          ];
          Labels = {
            "org.opencontainers.image.title" = name;
            "cloud.tasmanian.build" = "tas-nix-build";
          };
        };
      };
    in
    {
      inherit archive;
    };
in
{
  inherit wayland-input sway;
  desktop = mkImage {
    name = "cua-desktop";
    contents = common;
  };
  desktop-test = mkImage {
    name = "cua-desktop-test";
    contents = common ++ [ fixture ];
  };
}
