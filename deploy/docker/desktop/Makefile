.PHONY: check test fmt clippy msrv deny \
        docker-alpine docker-debian \
        smoke-alpine smoke-debian \
        shell-alpine shell-debian \
        clean

check:
	cargo check --workspace --all-targets

test:
	cargo test --workspace

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

# The declared rust-version in Cargo.toml must really build: the pinned toolchain (rust-toolchain.toml)
# is newer, so nothing else would catch a dependency or a new language feature that raises the floor.
msrv:
	cargo +$$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml).0 check --workspace --all-targets --locked

deny:
	cargo deny check

docker-alpine:
	docker build -f deploy/docker/desktop/Dockerfile.alpine -t atspi-kbm:alpine .

docker-debian:
	docker build -f deploy/docker/desktop/Dockerfile.debian -t atspi-kbm:debian .

# Smoke tests do not need /dev/uinput because the binary's input synthesis is
# stubbed; only AT-SPI bus connection and JSON-RPC framing are exercised here.
smoke-alpine: docker-alpine
	docker run --rm atspi-kbm:alpine

smoke-debian: docker-debian
	docker run --rm atspi-kbm:debian

# Interactive shells with the test environment already booted (Xvfb, dbus,
# fixture app). Useful for poking at AT-SPI manually with `accerciser` or
# `busctl --user`.
shell-alpine: docker-alpine
	docker run --rm -it atspi-kbm:alpine /bin/bash

shell-debian: docker-debian
	docker run --rm -it atspi-kbm:debian /bin/bash

clean:
	cargo clean
	docker image rm -f atspi-kbm:alpine atspi-kbm:debian 2>/dev/null || true
