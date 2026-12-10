#!/bin/sh
# Install luci-app-devicectl on the router. Run as root from the unpacked app
# directory: sh install.sh   (uninstall: sh install.sh remove)
set -eu
cd "$(dirname "$0")"

ICON_DIR=/www/luci-static/outline/icons

# LuCI versions every script URL with the package database's mtime
# (luci.js?v=…-<mtime>), so browsers fetch changed files only after a package
# change. This installer copies files without one: touch the database so
# browsers load the new page and the patched theme menu instead of cached copies.
bust_cache() {
	rm -rf /tmp/luci-indexcache* /tmp/luci-modulecache
	for db in /lib/apk/db/installed /usr/lib/opkg/status; do
		[ -f "$db" ] && touch "$db" && break
	done
	return 0
}
MENU_JS=/www/luci-static/resources/menu-outline.js

if [ "${1:-}" = remove ]; then
	/etc/init.d/devicectl stop 2>/dev/null || true
	/etc/init.d/devicectl disable 2>/dev/null || true
	while read -r f; do
		case "$f" in
			/etc/config/*|/etc/devicectl/|/etc/rc.d/*) ;;
			*/) rm -rf "$f" ;;
			*) rm -f "$f" ;;
		esac
	done < root/lib/upgrade/keep.d/devicectl
	bust_cache
	/etc/init.d/rpcd reload
	echo "removed (settings kept in /etc/config/devicectl and /etc/devicectl)"
	exit 0
fi

# Blocks need nft's netdev family, limits tc with HTB, flower, CAKE and ifb
# (research R1, R2). Installing them does not touch the running network.
PKGS="kmod-nft-netdev kmod-sched-core kmod-sched-flower kmod-sched-cake kmod-ifb tc-tiny"
missing=""
for p in $PKGS; do
	apk info -e "$p" >/dev/null 2>&1 || missing="$missing $p"
done
[ -z "$missing" ] || apk add $missing

# Files. The config is installed only once: the owner's settings live there.
[ -f /etc/config/devicectl ] || cp root/etc/config/devicectl /etc/config/devicectl
( cd root && find . -type f ! -path ./etc/config/devicectl ) | while read -r f; do
	mkdir -p "/$(dirname "$f")"
	cp "root/$f" "/$f"
done
chmod 755 /etc/init.d/devicectl /etc/hotplug.d/dhcp/50-devicectl /etc/hotplug.d/iface/50-devicectl /usr/libexec/devicectl
mkdir -p /www/luci-static/resources
cp -r htdocs/luci-static/resources/. /www/luci-static/resources/

# Outline theme: menu icon for the top-level "Devices" entry (research R5).
if [ -d "$ICON_DIR" ] && [ -f "$MENU_JS" ]; then
	cp theme/monitor-smartphone.svg "$ICON_DIR/"
	grep -q 'devices:"monitor-smartphone"' "$MENU_JS" ||
		sed -i 's/statistics:"chart-bar"/statistics:"chart-bar",devices:"monitor-smartphone"/' "$MENU_JS"
	grep -q 'devices:"monitor-smartphone"' "$MENU_JS" || echo "note: could not add the menu icon to $MENU_JS"
fi

/etc/init.d/devicectl enable
/etc/init.d/devicectl stop >/dev/null 2>&1 || true
/etc/init.d/devicectl start
bust_cache
/etc/init.d/rpcd reload
echo "installed: open LuCI → Devices"
