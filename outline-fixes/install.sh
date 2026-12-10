#!/bin/sh
# Append fixes.css to the Outline theme's main.css (replacing an earlier copy).
#   tar cf - fixes.css install.sh | ssh cudy 'cd /tmp && tar xf - && sh install.sh'
# Remove: sh install.sh remove. A theme update replaces main.css; run again then.
set -eu
CSS=/www/luci-static/outline/main.css
[ -f "$CSS" ] || { echo "Outline theme not installed"; exit 1; }
sed -i '/\/\* outline-fixes:begin \*\//,/\/\* outline-fixes:end \*\//d' "$CSS"
if [ "${1:-}" != remove ]; then
	{ echo '/* outline-fixes:begin */'; cat "$(dirname "$0")/fixes.css"; echo '/* outline-fixes:end */'; } >> "$CSS"
fi
# new ?v= for LuCI's static files, so browsers fetch the changed CSS
for db in /lib/apk/db/installed /usr/lib/opkg/status; do [ -f "$db" ] && touch "$db" && break; done
rm -rf /tmp/luci-indexcache* /tmp/luci-modulecache
echo "${1:-installed}"
