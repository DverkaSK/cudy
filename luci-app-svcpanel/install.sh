#!/bin/sh
# Install luci-app-svcpanel on the router. Run as root from the unpacked app
# directory: sh install.sh   (uninstall: sh install.sh remove)
set -eu
cd "$(dirname "$0")"

# LuCI versions script URLs with the package database's mtime; touch it so
# browsers load the new pages instead of cached copies.
bust_cache() {
	rm -rf /tmp/luci-indexcache* /tmp/luci-modulecache
	for db in /lib/apk/db/installed /usr/lib/opkg/status; do
		[ -f "$db" ] && touch "$db" && break
	done
	return 0
}

if [ "${1:-}" = remove ]; then
	/etc/init.d/netmon stop 2>/dev/null || true
	/etc/init.d/netmon disable 2>/dev/null || true
	while read -r f; do
		case "$f" in
			/etc/config/*|/etc/netmon/|/etc/rc.d/*|/opt/*) ;;
			*/) rm -rf "$f" ;;
			*) rm -f "$f" ;;
		esac
	done < root/lib/upgrade/keep.d/svcpanel
	rm -rf /tmp/netmon
	sed -i '/svcpanel-logclean/d' /etc/crontabs/root 2>/dev/null || true
	/etc/init.d/cron restart 2>/dev/null || true
	bust_cache
	/etc/init.d/rpcd reload
	echo "removed (settings kept in /etc/config/netmon and /etc/netmon)"
	exit 0
fi

# tcpdump-mini writes the rolling WAN dump; curl is used by the checks.
missing=""
for p in tcpdump-mini curl; do
	apk info -e "$p" >/dev/null 2>&1 || missing="$missing $p"
done
[ -z "$missing" ] || apk add $missing

[ -f /etc/config/netmon ] || cp root/etc/config/netmon /etc/config/netmon
[ -f /etc/config/svcpanel ] || cp root/etc/config/svcpanel /etc/config/svcpanel
( cd root && find . -type f ! -path ./etc/config/netmon ! -path ./etc/config/svcpanel ) | while read -r f; do
	mkdir -p "/$(dirname "$f")"
	cp "root/$f" "/$f"
done
chmod 755 /etc/init.d/netmon /usr/libexec/netmon /usr/libexec/svcpanel-logclean

# hourly cleanup of log files kept on flash (/etc/config/svcpanel, section logs)
mkdir -p /etc/crontabs
grep -q svcpanel-logclean /etc/crontabs/root 2>/dev/null ||
	echo '17 * * * * /usr/libexec/svcpanel-logclean >/dev/null 2>&1' >> /etc/crontabs/root
/etc/init.d/cron enable
/etc/init.d/cron restart
mkdir -p /www/luci-static/resources
rm -rf /www/luci-static/resources/svcpanel /www/luci-static/resources/view/svcpanel
cp -r htdocs/luci-static/resources/. /www/luci-static/resources/

# Outline theme: in the desktop top bar a click on "Services" only opens its
# dropdown. Make the click open the Services overview, as the owner expects;
# hovering still shows the dropdown, and the phone drawer is unchanged.
SIDEBAR_JS=/www/luci-static/resources/sidebar-outline.js
if [ -f "$SIDEBAR_JS" ] && ! grep -q 'svcpanel-click' "$SIDEBAR_JS"; then
	sed -i 's|if(document.querySelector(`.sidebar-accordion-item\[data-section="${r}"\]`)){if(e.preventDefault(),this._navbar())|if(/*svcpanel-click*/"services"===r\&\&this._navbar()\&\&!this._mobileQuery.matches)return;&|' "$SIDEBAR_JS"
	grep -q 'svcpanel-click' "$SIDEBAR_JS" || echo "note: could not make the Services menu entry open the overview"
fi

/etc/init.d/netmon enable
/etc/init.d/netmon stop >/dev/null 2>&1 || true
/etc/init.d/netmon start
bust_cache
/etc/init.d/rpcd reload
echo "installed: open LuCI → Services"
