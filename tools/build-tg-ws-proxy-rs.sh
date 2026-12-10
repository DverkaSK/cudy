#!/bin/sh
# Builds tg-ws-proxy-rs for the router from the submodule tg-ws-proxy-rs/:
# our fork's cudy-router branch, which is upstream v2.8.2 plus our fixes
# (baseline/04-tg-ws-proxy.xml F-RS-PATCHED-ON-ROUTER). Compiled in Docker into
# a static aarch64 binary:
#   tools/build-tg-ws-proxy-rs.sh   -> build/tg-ws-proxy-rs.aarch64
set -eu

TARGET=aarch64-unknown-linux-musl
IMAGE=messense/rust-musl-cross:aarch64-musl

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
[ -e tg-ws-proxy-rs/.git ] || git submodule update --init tg-ws-proxy-rs
mkdir -p build

SRC="$ROOT/tg-ws-proxy-rs"
OUT="$ROOT/build"
if command -v cygpath >/dev/null 2>&1; then
	SRC="$(cygpath -w "$SRC")"
	OUT="$(cygpath -w "$OUT")"
	export MSYS_NO_PATHCONV=1
fi
docker run --rm \
	-v "$SRC:/src:ro" \
	-v "$OUT:/out" \
	-v tgrs-registry-a64:/root/.cargo/registry \
	-v tgrs-target-a64:/target \
	-e CARGO_TARGET_DIR=/target \
	-w /src "$IMAGE" \
	sh -c "rustup target add $TARGET >/dev/null 2>&1; \
		cargo build --release --locked --target $TARGET && \
		cp /target/$TARGET/release/tg-ws-proxy /out/tg-ws-proxy-rs.aarch64"
sha256sum build/tg-ws-proxy-rs.aarch64
