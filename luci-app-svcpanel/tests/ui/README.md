# UI tests (Playwright)

Run before showing a page change to the owner.

```sh
npm install playwright            # once; uses the cached Chromium
SID=$(ssh root@192.168.1.1 sh -s < session.sh)
node layout.js "$SID" shots       # three pages × dark/light × desktop/phone; the Services menu click
node flows.js "$SID" shots        # switches, strategy change and rollback, the log window, a simulated failure and dumps
ssh root@192.168.1.1 "ubus call session destroy '{\"ubus_rpc_session\":\"$SID\"}'"
```

`flows.js` affects live services:
- it switches zapret2 and the Telegram proxy off and on, which pauses blocked sites and Telegram for a few seconds each;
- it changes zapret2's strategy, then puts it back.

Warn the owner before running it. The simulated failure points the "Websites" check at an unreachable address, so the real internet is not touched. Afterwards, clear the test failures from `/tmp/netmon/state.json` and `/etc/netmon/state.json`.
