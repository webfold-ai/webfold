#!/bin/sh
# Lexbench re-run setup for Orca item 544 (js-coroutines on for the CLI binaries).
# Runs inside an ephemeral Proxmox container (Debian 13, 4 cores, 6,144 MB), driven by
# node-root `pct exec`; nothing is built on a workstation. The console of this setup is
# setup.log; the two runs' consoles are chrome/run.log and webfold/run.log.
set -eu
export DEBIAN_FRONTEND=noninteractive
export CARGO_NET_GIT_FETCH_WITH_CLI=true
export CARGO_INCREMENTAL=0

ROOT=$HOME/webfold
LEX=$ROOT/bench/tests/lexbench

# 1. Toolchain and Chrome's shared libraries.
apt-get update -qq
apt-get install -y -qq build-essential git curl ca-certificates pkg-config libssl-dev \
  unzip xz-utils zip python3-venv python3-pip nodejs npm golang-go ruby ruby-dev \
  libnss3 libatk-bridge2.0-0t64 libcups2t64 libgbm1 libgtk-3-0t64 libasound2t64 \
  fonts-liberation fontconfig libxss1 libdrm2 libxkbcommon0 libxcomposite1 libxdamage1 \
  libxfixes3 libxrandr2 libpango-1.0-0 libcairo2
curl -sSf https://sh.rustup.rs -o "$HOME/rustup.sh"
sh "$HOME/rustup.sh" -y --default-toolchain 1.97.0 --profile minimal
. "$HOME/.cargo/env"

# 2. The Lexbench source, pinned in bench/SOURCES.toml.
cd "$ROOT/bench"
cargo run -q -p bench-fetch -- fetch lexbench

# 3. Drivers: node, python, ruby, go and the chromiumoxide adapter.
cd "$LEX"
npm ci
python3 -m venv "$HOME/venv"
. "$HOME/venv/bin/activate"
pip install -q -e '.[drivers,dev]'
pip install -q cdp-use==1.4.5
gem install ferrum -v 0.17.2 --no-document
(cd runner/scripts/adapters/chromedp_adapter && go build ./...)
(cd runner/scripts/adapters/rod_adapter && go build ./...)
# The adapter is not a member of bench's workspace; give it its own empty [workspace].
(cd runner/scripts/adapters/chromiumoxide_adapter && printf '\n[workspace]\n' >> Cargo.toml && cargo build)

# 4. Chrome for Testing and ChromeDriver, the runner's own pins, downloaded by their
#    version manifests and verified by sha256; installed as real files (never symlinks).
mkdir -p "$HOME/dl" && cd "$HOME/dl"
curl -sSL -o chrome-linux64.zip \
  https://storage.googleapis.com/chrome-for-testing-public/151.0.7922.47/linux64/chrome-linux64.zip
curl -sSL -o chromedriver-linux64.zip \
  https://storage.googleapis.com/chrome-for-testing-public/150.0.7871.49/linux64/chromedriver-linux64.zip
echo "14ac03a67e154e3f8bbc57e03ef03315fda8fedff8e045eee8b31500283a33f4  chrome-linux64.zip" | sha256sum -c -
echo "e0c00050b3cf48c359517bbbd060839099720049f628142caa6d3a079c165977  chromedriver-linux64.zip" | sha256sum -c -
unzip -q -o chrome-linux64.zip
unzip -q -o chromedriver-linux64.zip
mkdir -p "$LEX/build_artifacts/chrome-for-testing/bin" "$LEX/build_artifacts/chromedriver/bin"
cp -a chrome-linux64/. "$LEX/build_artifacts/chrome-for-testing/bin/"
install -m 0755 chromedriver-linux64/chromedriver "$LEX/build_artifacts/chromedriver/bin/chromedriver"
# ENGINE_DEFS chrome pin 3b0be9872ea9...; harness_pins chromedriver pin 3969c40b8e13...
sha256sum "$LEX/build_artifacts/chrome-for-testing/bin/chrome" \
          "$LEX/build_artifacts/chromedriver/bin/chromedriver"

# 5. The webfold binaries (the package default now includes js-coroutines), and the
#    library's no-default proof.
cd "$ROOT"
cargo build --release --bin webfold --bin webfold-mcp --bin webfold-api --bin flaresolverr
mkdir -p "$LEX/build_artifacts/webfold/bin"
install -m 0755 target/release/webfold "$LEX/build_artifacts/webfold/bin/webfold"
cargo check -p webfold --no-default-features
test "$(cargo tree -p webfold --no-default-features -e normal | grep -c corosensei || true)" -eq 0

# active-set.json declares the local engine's identity to the runner.
S=$(sha256sum "$LEX/build_artifacts/webfold/bin/webfold" | cut -d' ' -f1)
cat > "$LEX/build_artifacts/active-set.json" <<EOF
{
  "engines": {
    "webfold": {
      "binary": "$LEX/build_artifacts/webfold/bin/webfold",
      "version": "webfold v0.2.0",
      "sha256": "$S",
      "sha256_12": "$(echo "$S" | cut -c1-12)"
    }
  }
}
EOF

# 6. The two passes. (doctor/validate were run during the pass but their console was not
# preserved, so this receipt does not claim them.)
cd "$LEX"
export PATH="$HOME/.cargo/bin:$PATH"
python3 -m runner.run run --engines chrome --score-mode independent \
  --chrome-baseline best_effort --seed official20260709 --k 1 --jobs 4 \
  --host-telemetry on --run-id item544-chrome-full --provenance-level minimal \
  --no-progress --color never
WEBFOLD_ALLOW_LOOPBACK=1 python3 -m runner.run run --engines webfold \
  --score-mode independent --chrome-baseline best_effort --seed official20260709 \
  --k 1 --jobs 4 --host-telemetry on --run-id item544-webfold-full \
  --provenance-level minimal --no-progress --color never
