# Tasks: Services control panel (as built 2026-12-10)

- [x] T001 Feature descriptions for zapret2, tg-ws-proxy-rs and netmon in `luci-app-svcpanel/root/usr/share/svcpanel/features.d/`
- [x] T002 `features.uc`: list installed features, state from procd, memory and CPU of the process tree, switch, restart, logs
- [x] T003 `zapret2.uc` and `zapret2-strategies.json`: HTTPS strategies from blockcheck2, apply with automatic rollback, previous config, site check
- [x] T004 `netmon.uc`, `libexec/netmon`, `init.d/netmon`, `config/netmon`: ten-stage check every 30 s, 24-hour history, failures on flash, tcpdump ring with per-failure pcap, export
- [x] T005 rpcd object `luci.svcpanel`, ACL (read/write split, cgi-download for `/tmp/netmon/export/*` only), menu entries
- [x] T006 Pages: overview cards (Dawnline style) with the theme's switch and a warning before switching off; zapret2 and internet monitor pages in LuCI markup with a log window; the Telegram card opens the proxy's own page
- [x] T007 `install.sh`: packages, files, Outline click guard for "Services", cache bust; `remove`
- [x] T008 Playwright `tests/ui/layout.js` (three pages × dark/light × desktop/phone, menu click, card and keyboard navigation) and `tests/ui/flows.js` (switching, strategy change and rollback, log filters, simulated failure, dump downloads)
- [ ] T009 Reboot check: switched states and the failure list survive (needs an internet drop; ask the owner first)
- [ ] T010 VPN tile once the VPN exists (`baseline/08-vpn.xml`)
- [ ] T011 Upstream the Outline click guard and Devices icon (`baseline/10-services.xml` T-SVC-THEME)
