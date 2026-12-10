# Implementation Plan: Device control page

**Branch**: `002-device-control` | **Date**: 2026-12-10 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/002-device-control/spec.md`

## Summary

A LuCI app, `luci-app-devicectl`, adds a top-level "Devices" section (order 15, after Status). The page lists
every device from DHCP leases, the neighbour table and the Wi-Fi access points, guesses its kind, and lets the
owner rename it, block its internet access and set download and upload limits. Blocking and per-device byte
counting live in one nftables `netdev` table on `br-lan`; limits are `tc` HTB classes on `br-lan` (download) and
an `ifb` (upload), chosen by hardware address. A minute cron job keeps daily and monthly totals, saved to flash
hourly. Look: the Dawnline people and device views in the Outline theme's colours.

## Technical Context

**Language/Version**: JavaScript (LuCI client-side views), ucode (rpcd plugin, collector), POSIX sh (init and
hotplug scripts)

**Primary Dependencies**: LuCI 25.12 (`luci-base`, `rpcd-mod-ucode`), nftables (fw4 already installed),
`tc-tiny` or `tc-full`, `kmod-sched-core`, `kmod-sched-flower`, `kmod-ifb`

**Storage**: UCI `/etc/config/devicectl`; JSON `/etc/devicectl/{seen,usage}.json` with working copies in `/tmp`

**Testing**: `quickstart.md` on the router; unit tests of the kind guess and the usage roll-over in ucode with
fixtures (`tests/`), run in the OpenWrt 25.12 container used for tg-ws-proxy

**Target Platform**: OpenWrt 25.12.6, Cudy WR3000U (MT7981, 512 MB RAM, about 174 MB free flash)

**Project Type**: OpenWrt LuCI app (files plus a keep.d list)

**Performance Goals**: block and limit applied within 5 s; live speed refreshed every 2 s; unlimited devices
lose under 5% of download speed

**Constraints**: hardware flow offloading stays off; no new long-running daemon; flash writes at most hourly;
LAN-to-LAN traffic untouched

**Scale/Scope**: one household, up to about 50 devices, one owner

## Constitution Check

- **I. Baseline is the source of truth**: new `baseline/09-devices.xml` with the facts checked on the router,
  decisions D-DEV-PLACE, D-DEV-LOOK (accepted), D-DEV-SHAPE, D-DEV-BLOCK (proposed until built), requirements,
  risks and tasks; `00-overview.xml` lists it. `tools/validate.py` passes. Pass.
- **II. Honest confidence**: router facts are `verified` with the date; the shaping and counting design stays
  `proposed` and its unknowns (CPU cost, vendor class availability) are quickstart steps. Pass.
- **III. No routine maintenance**: nothing to clean or update by hand; totals roll over by themselves; the only
  scheduled job is the minute collector and the hourly save. Pass.
- **IV. Upstream first**: built from upstream parts (tc, nftables, LuCI, hostapd ubus); existing packages
  checked first (nft-qos and eqos absent, nlbwmon kept as fallback). The missing theme icon goes upstream as a
  pull request. Pass.
- **V. LAN only, no secrets in git**: the page is a normal LuCI page (LAN only per `01-router.xml`
  R-NO-WAN-ADMIN); examples use placeholder addresses. Pass.

Re-checked after design: no change.

## Project Structure

### Documentation (this feature)

```text
specs/002-device-control/
├── spec.md
├── plan.md
├── research.md          # R1 shaping, R2 block, R3 counting, R4 discovery and kind, R5 page, R6 upgrades
├── data-model.md
├── quickstart.md
├── contracts/rpc.md     # luci.devicectl ubus methods, menu node
└── checklists/requirements.md
```

### Source Code (repository root)

```text
luci-app-devicectl/
├── root/
│   ├── etc/config/devicectl
│   ├── etc/init.d/devicectl                      # start/reload/stop/backup: nft table, tc tree, saves
│   ├── etc/hotplug.d/dhcp/50-devicectl           # first/last seen, hostname, vendor class
│   ├── etc/crontabs snippet (installed by install.sh)  # minute collector, hourly save
│   ├── lib/upgrade/keep.d/devicectl
│   ├── usr/share/ucode/devicectl/{kind,discover,nft,tc,collect}.uc  # ucode modules: import "devicectl.kind"
│   ├── usr/share/rpcd/ucode/devicectl.uc         # contracts/rpc.md
│   ├── usr/share/rpcd/acl.d/luci-app-devicectl.json
│   └── usr/share/luci/menu.d/luci-app-devicectl.json
├── htdocs/luci-static/resources/
│   ├── view/devicectl/devices.js                 # list, device page, block and limit controls
│   └── devicectl/devicectl.css                   # Dawnline-style cards on Outline variables
├── theme/monitor-smartphone.svg                  # menu icon for Outline (Lucide, ISC), see research R5
├── tests/                                        # kind guess and usage roll-over fixtures
└── install.sh                                    # copies files, installs tc and kmods, adds the menu icon, enables the service
```

**Structure Decision**: one LuCI app directory at the repository root next to `tg-ws-proxy-rs/` and
`luci-theme-outline/`, installed with a script like the theme, and kept across upgrades with keep.d
(`06-luci-and-upgrades.xml` D-SURVIVE-UPGRADE).

## Complexity Tracking

No violations.
