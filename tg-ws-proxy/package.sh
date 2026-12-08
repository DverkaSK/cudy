#!/bin/sh
# Builds static binaries in Docker and packs the OpenWrt archive.
#   ./package.sh            aarch64 (Cudy WR3000U and other Filogic routers)
#   ./package.sh x86_64     for an x86 OpenWrt (VM, test container)
# Result: dist/tg-ws-proxy-<arch>.tar.gz
set -eu

ARCH="${1:-aarch64}"
case "$ARCH" in
	aarch64) IMAGE=messense/rust-musl-cross:aarch64-musl ;;
	x86_64) IMAGE=messense/rust-musl-cross:x86_64-musl ;;
	*) echo "unsupported arch: $ARCH" >&2; exit 1 ;;
esac
TARGET="$ARCH-unknown-linux-musl"

cd "$(dirname "$0")"
SRC="$(pwd)"
# Git Bash on Windows: give Docker a Windows path and stop path mangling.
if command -v cygpath >/dev/null 2>&1; then
	SRC="$(cygpath -w "$SRC")"
	export MSYS_NO_PATHCONV=1
fi

docker run --rm \
	-v "$SRC:/src" \
	-v "tgws-registry:/root/.cargo/registry" \
	-v "tgws-target-$ARCH:/target" \
	-e CARGO_TARGET_DIR=/target \
	-w /src "$IMAGE" \
	sh -c "cargo build --release --locked --target $TARGET && \
		mkdir -p /src/dist/bin-$ARCH && \
		cp /target/$TARGET/release/tg-ws-proxy /target/$TARGET/release/tg-probe /src/dist/bin-$ARCH/"

OUT="dist/tg-ws-proxy-$ARCH"
rm -rf "$OUT"
mkdir -p "$OUT/files/usr/bin"
cp -R openwrt/files/. "$OUT/files/"
cp "dist/bin-$ARCH/tg-ws-proxy" "dist/bin-$ARCH/tg-probe" "$OUT/files/usr/bin/"
cp openwrt/install.sh "$OUT/install.sh"
echo "$ARCH" > "$OUT/ARCH"
chmod 0755 "$OUT/install.sh" "$OUT/files/usr/bin/"* "$OUT/files/etc/init.d/tg-ws-proxy"
tar -C dist -czf "dist/tg-ws-proxy-$ARCH.tar.gz" "tg-ws-proxy-$ARCH"
ls -l "dist/tg-ws-proxy-$ARCH.tar.gz"
