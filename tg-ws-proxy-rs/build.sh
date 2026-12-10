#!/bin/sh
# Builds tg-ws-proxy-rs for the router: the upstream release in the submodule
# upstream/ (pinned to the tag below) plus the patches in patches/, compiled in
# Docker into a static aarch64 binary.
#   ./build.sh            -> dist/tg-ws-proxy-rs.aarch64
# Patches are made with `git format-patch` against the tag and are meant to
# become pull requests upstream (04-tg-ws-proxy.xml T-RS-PR).
set -eu

TAG=v2.8.2
TARGET=aarch64-unknown-linux-musl
IMAGE=messense/rust-musl-cross:aarch64-musl

cd "$(dirname "$0")"
HERE="$(pwd)"
[ -e upstream/.git ] || git -C .. submodule update --init tg-ws-proxy-rs/upstream
[ "$(git -C upstream describe --tags --exact-match)" = "$TAG" ] || {
	echo "upstream/ is not at $TAG" >&2
	exit 1
}
rm -rf build
git clone -q upstream build
git -C build -c user.name=build -c user.email=build@localhost am -q "$HERE"/patches/*.patch

SRC="$HERE/build"
if command -v cygpath >/dev/null 2>&1; then
	SRC="$(cygpath -w "$SRC")"
	export MSYS_NO_PATHCONV=1
fi
docker run --rm \
	-v "$SRC:/src" \
	-v tgrs-registry-a64:/root/.cargo/registry \
	-v tgrs-target-a64:/target \
	-e CARGO_TARGET_DIR=/target \
	-w /src "$IMAGE" \
	sh -c "rustup target add $TARGET >/dev/null 2>&1; \
		cargo build --release --locked --target $TARGET && \
		cp /target/$TARGET/release/tg-ws-proxy /src/tg-ws-proxy-rs.aarch64"
mkdir -p dist
mv build/tg-ws-proxy-rs.aarch64 dist/
sha256sum dist/tg-ws-proxy-rs.aarch64
