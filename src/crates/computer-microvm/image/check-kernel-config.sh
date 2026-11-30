#!/bin/sh
# Usage: check-kernel-config.sh KERNEL_DOT_CONFIG [kernel.config]
# Every "CONFIG_X=y" line of the requirements must appear in the built .config; every
# "# CONFIG_X is not set" line must be unset or absent there. Exits non-zero listing the misses.
set -eu
built="$1"
req="${2:-$(dirname "$0")/kernel.config}"
bad=0
while IFS= read -r line; do
  case "$line" in
    CONFIG_*=*)
      grep -qx -- "$line" "$built" || { echo "missing: $line"; bad=1; } ;;
    "# CONFIG_"*" is not set")
      name=${line#\# }; name=${name%% *}
      if grep -q "^$name=" "$built"; then echo "must not be set: $name"; bad=1; fi ;;
  esac
done < "$req"
[ "$bad" = 0 ] && echo "kernel config satisfies $req"
exit "$bad"
