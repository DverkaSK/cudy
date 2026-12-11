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
			/etc/config/*|/etc/netmon/|/etc/vpn/|/etc/rc.d/*|/opt/*) ;;
			*/) rm -rf "$f" ;;
			*) rm -f "$f" ;;
		esac
	done < root/lib/upgrade/keep.d/svcpanel
	rm -rf /tmp/netmon
	sed -i '/svcpanel-logclean/d; /vpn-refresh/d' /etc/crontabs/root 2>/dev/null || true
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
chmod 755 /etc/init.d/netmon /usr/libexec/netmon /usr/libexec/svcpanel-logclean /usr/libexec/vpn-refresh

# hourly cleanup of log files kept on flash (/etc/config/svcpanel, section logs)
mkdir -p /etc/crontabs
grep -q svcpanel-logclean /etc/crontabs/root 2>/dev/null ||
	echo '17 * * * * /usr/libexec/svcpanel-logclean >/dev/null 2>&1' >> /etc/crontabs/root

# VPN (baseline/08-vpn.xml): only where Nikki is installed. Our profile, the
# subscription section, and cron: the nightly refresh and the server check.
sed -i '/vpn-refresh/d' /etc/crontabs/root
if [ -x /etc/init.d/nikki ]; then
	uci -q get svcpanel.vpn >/dev/null || {
		uci set svcpanel.vpn=vpn
		uci set svcpanel.vpn.sub_url=''
		uci set svcpanel.vpn.refresh_at='03:00'
		uci set svcpanel.vpn.scan_every='60'
		uci set svcpanel.vpn.killswitch='0'
		uci commit svcpanel
	}
	mkdir -p /etc/nikki/profiles /etc/vpn
	profile_changed=0
	cmp -s root/usr/share/svcpanel/vpn/home.yaml /etc/nikki/profiles/home.yaml || profile_changed=1
	cp root/usr/share/svcpanel/vpn/home.yaml /etc/nikki/profiles/home.yaml
	# the panel's options (the kill switch) go into the fresh copy
	ucode -L /usr/share/ucode -e 'import { apply_profile } from "svcpanel.vpn"; apply_profile();'
	# the profile's file rule set must exist before Mihomo starts;
	# vpn-refresh keeps it current
	mkdir -p /etc/nikki/run/rules
	[ -s /etc/nikki/run/rules/ru-direct-domains.txt ] ||
		cp root/usr/share/svcpanel/vpn/ru-direct-domains.txt /etc/nikki/run/rules/ru-direct-domains.txt
	# Nikki settings this setup relies on (baseline/08-vpn.xml D-VPN-PROFILE):
	# the router's own traffic stays direct; the WAN has no IPv6, but phones
	# ask the router's IPv6 address for DNS first, so DNS over IPv6 is taken too;
	# Go keeps the heap of the hourly server check unless told to give it back
	for kv in config.profile=file:home.yaml proxy.router_proxy=0 proxy.ipv6_proxy=0 \
		proxy.ipv4_dns_hijack=1 proxy.ipv6_dns_hijack=1 mixin.ipv6=0 mixin.dns_ipv6=0 \
		mixin.dns_respect_rules=1 procd.env_go_mem_limit=128MiB; do
		[ "$(uci -q get nikki.${kv%%=*})" = "${kv#*=}" ] || { uci set nikki.$kv; profile_changed=1; }
	done
	# the sniffer may read a domain for the rules but must not rewrite where a
	# connection goes: a device's own VPN (VLESS Reality shows a borrowed SNI)
	# has to reach its real server
	i=0
	while uci -q get nikki.@sniff[$i] >/dev/null; do
		[ "$(uci -q get nikki.@sniff[$i].overwrite_destination)" = 0 ] || {
			uci set nikki.@sniff[$i].overwrite_destination=0
			profile_changed=1
		}
		i=$((i + 1))
	done
	# a device's own VPN wins: Nikki bypasses every real address except the
	# ranges the profile sends to the VPN; fake-IP addresses still reach it
	want=$(grep -v '^#' root/usr/share/svcpanel/vpn/direct-ipv4.txt)
	have=$(uci -q get nikki.proxy.reserved_ip)
	if [ "$(echo $want)" != "$(echo $have)" ]; then
		uci -q delete nikki.proxy.reserved_ip
		for n in $want; do uci add_list nikki.proxy.reserved_ip="$n"; done
		profile_changed=1
	fi
	uci commit nikki
	at=$(uci -q get svcpanel.vpn.refresh_at || echo 03:00)
	h=$(( ${at%%:*} + 0 )); m=$(( ${at##*:} + 0 ))
	every=$(uci -q get svcpanel.vpn.scan_every || echo 60)
	if [ "$every" -ge 60 ]; then scan_cron="30 */$(( every / 60 )) * * *"; else scan_cron="*/$every * * * *"; fi
	echo "$m $h * * * /usr/libexec/vpn-refresh sub >/dev/null 2>&1" >> /etc/crontabs/root
	echo "$scan_cron /usr/libexec/vpn-refresh scan >/dev/null 2>&1" >> /etc/crontabs/root
	if [ ! -s /etc/nikki/run/providers/quattro.yaml ]; then
		echo "note: no server list yet; set svcpanel.vpn.sub_url and run /usr/libexec/vpn-refresh sub"
	elif [ "$profile_changed" = 1 ] && pidof mihomo >/dev/null && [ "$(uci -q get nikki.config.profile)" = file:home.yaml ]; then
		/etc/init.d/nikki restart >/dev/null 2>&1 || true
	fi
fi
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
