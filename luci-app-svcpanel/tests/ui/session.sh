#!/bin/sh
# Prints a temporary LuCI session id for the UI tests (1 h), made over SSH with
# rpcd's session API, so the tests never handle the router password.
#   SID=$(ssh root@192.168.1.1 sh -s < session.sh)
# Destroy it afterwards: ubus call session destroy '{"ubus_rpc_session":"<sid>"}'
set -eu
S=$(ubus call session create '{"timeout":3600}' | jsonfilter -e '@.ubus_rpc_session')
G=$(for f in /usr/share/rpcd/acl.d/*.json; do
	ucode -e 'import {readfile} from "fs"; print(join("\n", keys(json(readfile(ARGV[0])))), "\n");' "$f"
done | sort -u | awk '{printf "%s[\"%s\",\"read\"],[\"%s\",\"write\"]", (NR>1?",":""), $1, $1}')
ubus call session grant "{\"ubus_rpc_session\":\"$S\",\"scope\":\"access-group\",\"objects\":[$G]}"
ubus call session grant "{\"ubus_rpc_session\":\"$S\",\"scope\":\"ubus\",\"objects\":[[\"*\",\"*\"]]}"
ubus call session grant "{\"ubus_rpc_session\":\"$S\",\"scope\":\"uci\",\"objects\":[[\"*\",\"read\"],[\"*\",\"write\"]]}"
# file access as root has it (pages list and read files, e.g. the Status includes)
ubus call session grant "{\"ubus_rpc_session\":\"$S\",\"scope\":\"file\",\"objects\":[[\"*\",\"read\"],[\"*\",\"list\"],[\"*\",\"exec\"],[\"*\",\"write\"]]}"
# cgi-download (the traffic dumps) checks this scope, as a login session has it
ubus call session grant "{\"ubus_rpc_session\":\"$S\",\"scope\":\"cgi-io\",\"objects\":[[\"download\",\"read\"],[\"upload\",\"write\"],[\"exec\",\"read\"]]}"
T=$(hexdump -n16 -e '16/1 "%02x"' /dev/urandom)
ubus call session set "{\"ubus_rpc_session\":\"$S\",\"values\":{\"username\":\"root\",\"token\":\"$T\"}}"
echo "$S"
