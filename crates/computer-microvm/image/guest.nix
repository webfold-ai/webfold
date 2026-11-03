# The guest root file system (ext4), built reproducibly with Nix.
#
#   nix-build image/guest.nix --argstr agent /path/to/static/computer-guest-agent -o out/rootfs.ext4
#
# `agent` is the static musl build of the guest agent (see build.sh). Nothing in the result is a
# binary blob committed to the repository: every input is a pinned nixpkgs package or the agent
# built from this tree. NOT BUILT in the environment this was written in (no nixpkgs access there);
# the expression is syntax-checked only.
{ nixpkgs ? <nixpkgs>
, system ? "x86_64-linux"
, agent
, desktopUid ? 1000
}:
let
  pkgs = import nixpkgs { inherit system; };
  makeExt4 = import "${pkgs.path}/nixos/lib/make-ext4-fs.nix";
  passwd = pkgs.writeText "passwd" ''
    root:x:0:0:root:/root:/bin/sh
    computer:x:${toString desktopUid}:${toString desktopUid}:computer:/home/computer:/bin/sh
  '';
  group = pkgs.writeText "group" ''
    root:x:0:
    computer:x:${toString desktopUid}:
  '';
  xvfb = pkgs.xorg.xorgserver;
  tree = pkgs.runCommand "computer-guest-tree" { } ''
    mkdir -p $out/sbin $out/bin $out/usr/bin $out/etc $out/tmp $out/run $out/proc $out/sys $out/dev \
             $out/home/computer $out/root
    install -m755 ${agent} $out/sbin/computer-guest-agent
    ln -s ${pkgs.busybox}/bin/busybox $out/bin/sh
    for t in true false sleep cat ls cp id grep touch env; do ln -s ${pkgs.busybox}/bin/busybox $out/bin/$t; done
    ln -s ${xvfb}/bin/Xvfb $out/usr/bin/Xvfb
    ln -s ${pkgs.xorg.xkbcomp}/bin/xkbcomp $out/usr/bin/xkbcomp
    cp ${passwd} $out/etc/passwd
    cp ${group} $out/etc/group
    chmod 1777 $out/tmp
  '';
in
makeExt4 {
  inherit pkgs;
  storePaths = [ tree xvfb pkgs.busybox pkgs.xorg.xkbcomp pkgs.xkeyboard_config ];
  volumeLabel = "computer-root";
  populateImageCommands = ''
    cp -a ${tree}/. ./files/
  '';
}
