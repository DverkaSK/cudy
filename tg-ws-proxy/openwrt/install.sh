#!/bin/sh
# Installs tg-ws-proxy on OpenWrt from the unpacked release archive.
#   sh install.sh            install or update (keeps /etc/config/tg-ws-proxy)
#   sh install.sh uninstall  remove everything except the config
set -e

HERE="$(cd "$(dirname "$0")" && pwd)"
FILES="$HERE/files"

if [ "$1" = uninstall ]; then
	/etc/init.d/tg-ws-proxy stop 2>/dev/null || true
	/etc/init.d/tg-ws-proxy disable 2>/dev/null || true
	rm -f /usr/bin/tg-ws-proxy /usr/bin/tg-probe /etc/init.d/tg-ws-proxy \
		/lib/upgrade/keep.d/tg-ws-proxy \
		/www/luci-static/resources/view/tg-ws-proxy.js \
		/usr/share/luci/menu.d/luci-app-tg-ws-proxy.json \
		/usr/share/rpcd/acl.d/luci-app-tg-ws-proxy.json
	rm -f /tmp/luci-indexcache* 2>/dev/null || true
	/etc/init.d/rpcd reload 2>/dev/null || true
	echo "Removed. The settings stay in /etc/config/tg-ws-proxy."
	exit 0
fi

arch="$(uname -m)"
bin_arch="$(cat "$HERE/ARCH" 2>/dev/null || echo unknown)"
if [ "$arch" != "$bin_arch" ]; then
	echo "This archive is for $bin_arch, the router is $arch." >&2
	exit 1
fi

chmod 0755 "$FILES/usr/bin/tg-ws-proxy" "$FILES/usr/bin/tg-probe"
if ! "$FILES/usr/bin/tg-ws-proxy" --version >/dev/null 2>&1; then
	echo "The binary does not run on this router." >&2
	exit 1
fi

[ -x /etc/init.d/tg-ws-proxy ] && /etc/init.d/tg-ws-proxy stop 2>/dev/null || true

# OpenWrt's busybox has no `install`: copy, then set the mode.
put() {
	mkdir -p "$(dirname "$2")"
	cp "$FILES$2" "$2.new"
	chmod "$1" "$2.new"
	mv "$2.new" "$2"
}

put 0755 /usr/bin/tg-ws-proxy
put 0755 /usr/bin/tg-probe
put 0755 /etc/init.d/tg-ws-proxy
put 0644 /lib/upgrade/keep.d/tg-ws-proxy
put 0644 /www/luci-static/resources/view/tg-ws-proxy.js
put 0644 /usr/share/luci/menu.d/luci-app-tg-ws-proxy.json
put 0644 /usr/share/rpcd/acl.d/luci-app-tg-ws-proxy.json

# Never overwrite existing settings: the secret lives there.
if [ ! -f /etc/config/tg-ws-proxy ]; then
	put 0600 /etc/config/tg-ws-proxy
fi

rm -f /tmp/luci-indexcache* 2>/dev/null || true
/etc/init.d/rpcd reload 2>/dev/null || true

/etc/init.d/tg-ws-proxy enable
/etc/init.d/tg-ws-proxy start

sleep 2
echo
/usr/bin/tg-ws-proxy --version
echo "Link for Telegram (open it on a phone or computer in this network):"
/etc/init.d/tg-ws-proxy link
