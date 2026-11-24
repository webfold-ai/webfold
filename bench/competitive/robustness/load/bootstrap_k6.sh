#!/usr/bin/env bash
# Fetch one official, pinned k6 release into this task-local directory.
set -euo pipefail
version=v1.7.1
case "$(uname -m)" in
  x86_64) asset="k6-$version-linux-amd64.tar.gz" ;;
  aarch64) asset="k6-$version-linux-arm64.tar.gz" ;;
  *) printf 'unsupported architecture\n' >&2; exit 64 ;;
esac
dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/vendor
mkdir -p "$dir"
if [[ -x "$dir/k6" ]]; then "$dir/k6" version; exit 0; fi
cd "$dir"
curl --fail --location --proto '=https' --tlsv1.2 --output "k6-$version-checksums.txt" "https://github.com/grafana/k6/releases/download/$version/k6-$version-checksums.txt"
curl --fail --location --proto '=https' --tlsv1.2 --output "$asset" "https://github.com/grafana/k6/releases/download/$version/$asset"
grep " $asset$" "k6-$version-checksums.txt" | sha256sum --check --status
tar -xzf "$asset"
mv "${asset%.tar.gz}/k6" k6
rmdir "${asset%.tar.gz}"
[[ $(du -sb . | awk '{print $1}') -le 209715200 ]] || { printf 'k6 vendor directory exceeds 200 MiB\n' >&2; exit 1; }
./k6 version
