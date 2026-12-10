#!/bin/sh
# Rebuild the zapret2 user hostlist from its upstream sources (03-hostlists.xml D-BASE,
# D-LIST-REFRESH) and trim the autolist debug log. Runs weekly from cron on the router.
# Any failed or suspicious download keeps the current list unchanged.
#
# Local additions go into zapret-hosts-user-extra.txt next to the list; they are merged in.

ZDIR=${ZDIR:-/opt/zapret2}
LIST="$ZDIR/ipset/zapret-hosts-user.txt"
EXTRA="$ZDIR/ipset/zapret-hosts-user-extra.txt"
DEBUGLOG="$ZDIR/ipset/zapret-hosts-auto-debug.log"
DEBUGLOG_KEEP=2000
MIN_DOMAINS=50

SOURCES="
https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/main/lists/list-general.txt
https://raw.githubusercontent.com/itdoginfo/allow-domains/main/Services/youtube.lst
https://raw.githubusercontent.com/itdoginfo/allow-domains/main/Services/discord.lst
https://raw.githubusercontent.com/itdoginfo/allow-domains/main/Services/twitter.lst
https://raw.githubusercontent.com/itdoginfo/allow-domains/main/Services/meta.lst
"

log() { logger -t zapret2-lists "$*"; echo "$*"; }

trim_debuglog() {
	[ -f "$DEBUGLOG" ] || return 0
	[ "$(wc -l < "$DEBUGLOG")" -gt "$DEBUGLOG_KEEP" ] || return 0
	tail -n "$DEBUGLOG_KEEP" "$DEBUGLOG" > "$DEBUGLOG.tmp" && cat "$DEBUGLOG.tmp" > "$DEBUGLOG"
	rm -f "$DEBUGLOG.tmp"
	log "debug log trimmed to $DEBUGLOG_KEEP lines"
}

# Domains, optionally prefixed with ^ (exact match). Anything else means a broken download.
clean() { tr -d '\r' | sed 's/[[:space:]]*$//; s/^[[:space:]]*//' | grep -v '^#' | grep -v '^$'; }
valid() { grep -Eqv '^\^?[a-z0-9.-]+\.[a-z0-9-]+$' "$1" && return 1; [ -s "$1" ]; }

update_list() {
	local tmp n=0 f count
	tmp=$(mktemp -d /tmp/zapret2-lists.XXXXXX) || return 1
	for url in $SOURCES; do
		n=$((n + 1))
		f="$tmp/$n.txt"
		if ! curl -fsSL --max-time 60 --retry 2 "$url" -o "$f.raw"; then
			log "download failed: $url; list kept"
			rm -rf "$tmp"; return 1
		fi
		clean < "$f.raw" > "$f"
		if ! valid "$f"; then
			log "unexpected content in $url; list kept"
			rm -rf "$tmp"; return 1
		fi
	done
	[ -f "$EXTRA" ] && clean < "$EXTRA" > "$tmp/extra.txt"
	{
		echo "# zapret2 user hostlist, rebuilt by update-hostlist.sh on $(date '+%Y-%m-%d')"
		echo "# Sources: 03-hostlists.xml D-BASE. Local additions: zapret-hosts-user-extra.txt"
		cat "$tmp"/*.txt | sort -u
	} > "$tmp/new"
	count=$(grep -vc '^#' "$tmp/new")
	if [ "$count" -lt "$MIN_DOMAINS" ]; then
		log "only $count domains after merge; list kept"
		rm -rf "$tmp"; return 1
	fi
	if [ -f "$LIST" ] && [ "$(grep -v '^#' "$LIST")" = "$(grep -v '^#' "$tmp/new")" ]; then
		log "list unchanged ($count domains)"
	else
		# nfqws2 re-reads a hostlist when the file changes; mv makes the switch atomic
		cp "$tmp/new" "$LIST.new" && mv "$LIST.new" "$LIST"
		log "list updated ($count domains)"
	fi
	rm -rf "$tmp"
}

update_list
trim_debuglog
exit 0
