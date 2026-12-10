# Quickstart: check the device control page

Run on the router after installing `luci-app-devicectl`. Use two devices: the PC (wired) and the phone (Wi-Fi).

1. **Menu** — open LuCI: "Devices" sits between Status and System; the page opens on click (FR-015).
2. **List** — both devices appear within 60 s of connecting, with kind, name, address, connection and online
   state; the phone carries the random-address mark (US1, SC-001, SC-006). Turn the phone's Wi-Fi off: within
   a few minutes it moves to the offline group with "last seen".
3. **Rename and kind** — rename the phone and set its kind; reload: kept. `reboot`: kept (FR-003, FR-010).
4. **Block** — block the phone: within 5 s an open YouTube video stops and Telegram goes offline; LuCI still
   opens from the phone (FR-006, FR-006a, SC-003). `nft list set netdev devicectl blocked` shows its address.
   Unblock: internet returns within 5 s.
5. **Limit** — set the PC to 0.01 MiB/s down: a large download shows 9–11 KiB/s (SC-004). Set 0.50 up: an
   upload measures 0.45–0.55 MiB/s. `tc -s class show dev br-lan` and `dev ifb-devicectl` show the classes.
   Telegram media on the phone with a limit is slowed the same (FR-009: TPROXY path).
6. **Unlimited speed** — remove limits: a speed test with the feature on and with `/etc/init.d/devicectl stop`
   differs by under 5% (FR-012, R-DEV-UNLIMITED-FAST, RK-DEV-CPU).
7. **Usage** — while downloading, the card's speed matches the browser's within 10% and updates within 5 s
   (FR-014, SC-007); today's total grows. Run `/etc/init.d/devicectl backup`, `reboot`: month totals are kept.
8. **Upgrade** — after a sysupgrade with the keep list, names, blocks, limits and totals are still there
   (FR-010).
9. **Offloading** — `uci get firewall.@defaults[0].flow_offloading_hw` is unset or 0 (R-DEV-NO-OFFLOAD).
