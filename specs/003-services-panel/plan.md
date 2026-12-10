# Implementation plan: Services control panel

Spec: `spec.md`. Baseline: `baseline/10-services.xml`. Package: `luci-app-svcpanel/`.

The owner extended the scope on 2026-12-10:
- strategy choice and logs on zapret2's page;
- options and logs on the Telegram proxy's page;
- an internet monitor that shows at which stage the internet fails and offers a full traffic dump.

## Technical context

- OpenWrt 25.12.6, LuCI client-side views. Backend: an rpcd ucode object, `luci.svcpanel`.
- No build step. `install.sh` copies the files and installs `tcpdump-mini` and `curl`.
- Tests: Playwright from a computer (`tests/ui`).

## Structure

| Part | Files |
|---|---|
| Feature descriptions (FR-010) | `root/usr/share/svcpanel/features.d/*.json` |
| States, switches, logs | `root/usr/share/ucode/svcpanel/features.uc` |
| zapret2 strategies | `root/usr/share/ucode/svcpanel/zapret2.uc`, `root/usr/share/svcpanel/zapret2-strategies.json` |
| Internet monitor | `root/usr/share/ucode/svcpanel/netmon.uc`, `root/usr/libexec/netmon`, `root/etc/init.d/netmon`, `root/etc/config/netmon` |
| RPC and ACL | `root/usr/share/rpcd/ucode/svcpanel`, `root/usr/share/rpcd/acl.d/luci-app-svcpanel.json` |
| Pages | `htdocs/luci-static/resources/view/svcpanel/{overview,zapret2,netmon}.js`, `svcpanel/common.js` (LuCI markup helpers, switch, log window), `svcpanel/icons.js`, `svcpanel/svcpanel.css` |
| Menu | `root/usr/share/luci/menu.d/luci-app-svcpanel.json`: Overview (order 1, so "Services" lands on it), zapret2, Internet monitor; the Telegram proxy keeps its own entry |

## Decisions

The decisions are recorded in `baseline/10-services.xml`: D-SVC-PANEL, D-SVC-STRATEGIES and D-SVC-MONITOR.

- **Switch.** Off runs `stop` then `disable`; on runs `enable` then `start`. The choice survives reboots, and `keep.d` keeps it across upgrades (FR-004, FR-006).
- **State.** The state comes from procd's `service list`. Memory and CPU are summed over each feature's process tree from `/proc` (FR-003).
- **Menu click.** In the Outline top bar, clicking "Services" opens the overview instead of only showing the dropdown. This takes a one-line guard in the theme (F-SVC-MENU).
- **Look (owner, 2026-12-10).** Cards like Dawnline's and the Devices page: the whole card opens the service, and the theme's own switch sits in its corner. The pages are built from LuCI's own markup, not custom panels, so they look like the rest of LuCI. Each page ends with a log window: a filter, levels where the service has them, live updates, and the newest line at the bottom.
- **Telegram proxy.** Its card opens the proxy's own LuCI page, which already has settings, status and a log. The panel adds no second page for it.
- **Dump download.** The page asks the router to build one merged pcap in `/tmp/netmon/export`. It then downloads the file through LuCI's `cgi-download`, which the ACL allows for that folder only.
