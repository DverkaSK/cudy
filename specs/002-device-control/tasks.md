---

description: "Tasks for the device control page"
---

# Tasks: Device control page

**Input**: Design documents from `specs/002-device-control/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/rpc.md, quickstart.md

**Tests**: every page change is checked with the Playwright tests in `luci-app-devicectl/tests/ui/` (dark and light, desktop and phone, screenshots looked at) before it goes to the owner. plan.md also asks for unit tests of the kind guess and the usage roll-over (ucode, fixtures in
`luci-app-devicectl/tests/`, run in the OpenWrt 25.12 container), plus the router checks in quickstart.md.
No other test tasks.

**Organization**: by user story (spec.md US1–US4), so each can be built and checked on its own.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: can run in parallel (different files, no dependency on an unfinished task)
- **[Story]**: US1–US4 from spec.md
- All source paths are under `luci-app-devicectl/` (plan.md, Project Structure)

---

## Phase 1: Setup

**Purpose**: the app skeleton and the router packages.

- [x] T001 Create the directory tree from plan.md (Project Structure) under `luci-app-devicectl/`, keeping the existing `theme/monitor-smartphone.svg`
- [x] T002 [P] Write `luci-app-devicectl/root/etc/config/devicectl` with only `config devicectl 'main'` / `option enabled '1'` (data-model.md, UCI)
- [x] T003 [P] Write `luci-app-devicectl/root/usr/share/luci/menu.d/luci-app-devicectl.json`: node `admin/devices`, title "Devices", order 15, view `devicectl/devices`, ACL `luci-app-devicectl` (contracts/rpc.md Menu, FR-015)
- [x] T004 [P] Write `luci-app-devicectl/root/usr/share/rpcd/acl.d/luci-app-devicectl.json`: read `luci.devicectl` `list`, `counters`; write `set`, `forget`; read/write UCI `devicectl` (contracts/rpc.md)
- [x] T005 [P] Write `luci-app-devicectl/root/lib/upgrade/keep.d/devicectl` listing every installed file of the app plus `/etc/devicectl/` (research R6, FR-010)
- [x] T006 On the router, check which of `tc-tiny`/`tc-full` carries `htb` and `flower` (`apk info`, then `tc qdisc add … htb` and `tc filter add … flower` on a dummy device) and record the choice in `baseline/09-devices.xml` (F-DEV-PKGS) and research R1

---

## Phase 2: Foundational

**Purpose**: the pieces every story needs: device discovery, the rpcd object skeleton, the init script and the installer. No story starts before this phase is done.

- [x] T007 Write `luci-app-devicectl/root/usr/share/ucode/devicectl/kind.uc`: export `guess(dev)` returning one of the kinds in data-model.md `Device.kind`, from `vendor_class`, hostname patterns and `link` in the order of research R4, and `random_mac(mac)` (data-model.md `Device.random_mac`)
- [x] T008 [P] Write `luci-app-devicectl/tests/kind.uc` with fixtures for at least: `android-dhcp-14`, `MSFT 5.0`, `DESKTOP-ABC123`, `iPhone`, `S25-…`, a TV hostname, an empty record (→ `unknown`), and random/non-random addresses (`92:…` vs `00:…`); runner `luci-app-devicectl/tests/run.sh` executes every `tests/*.uc` with `ucode` and fails on any mismatch
- [x] T009 Write `luci-app-devicectl/root/etc/hotplug.d/dhcp/50-devicectl`: on `add`/`update` events store `first`, `last`, `host`, `vendor` (`DNSMASQ_VENDOR_CLASS`) for the lease's address in `/tmp/devicectl/seen.json`, seeded from `/etc/devicectl/seen.json` when missing (data-model.md Seen record; research R4 source 4)
- [x] T010 Write `luci-app-devicectl/root/usr/share/ucode/devicectl/discover.uc`: export `devices()` that merges UCI sections, `/tmp/dhcp.leases`, `ip -j neigh show dev br-lan`, `hostapd.*` `get_clients` over ubus and the seen record into the Device fields of data-model.md (`mac`, `name`, `kind`, `kind_guessed`, `ipv4`, `ipv6`, `link`, `signal`, `online`, `online_since`, `last_seen`, `first_seen`, `random_mac`, `vendor_class`, `blocked`, `limit_down`, `limit_up`), using `kind.uc`
- [x] T011 Write the skeleton of `luci-app-devicectl/root/usr/share/rpcd/ucode/devicectl.uc` exposing object `luci.devicectl` with `list` (from `discover.uc`) and stubs for `counters`, `set`, `forget` returning `{ error: "bad_value" }`; error format per contracts/rpc.md
- [x] T012 Write `luci-app-devicectl/root/etc/init.d/devicectl` (procd, `START=95`): `start`/`reload` create `/tmp/devicectl/` and copy `/etc/devicectl/*.json` there if missing; `stop` and the extra command `backup` copy them back to `/etc/devicectl/`; placeholders for the nft and tc steps filled in US2–US4
- [x] T013 Write `luci-app-devicectl/install.sh`: run on the router as root; copy `root/` and `htdocs/` into place, install `kmod-nft-netdev` if missing, enable and start the service, reload rpcd, clear the LuCI index cache; copy `theme/monitor-smartphone.svg` to `/www/luci-static/outline/icons/` and add `devices:"monitor-smartphone"` to the installed `menu-outline.js` once (idempotent, research R5)
- [x] T014 Write the page shell `luci-app-devicectl/htdocs/luci-static/resources/view/devicectl/devices.js` (LuCI `view`, `rpc`, `ui`) and `luci-app-devicectl/htdocs/luci-static/resources/devicectl/devicectl.css` on the Outline variables `--surface`, `--accent`, `--radius-base` (research R5): load data with `list`, render nothing yet but the summary line

**Checkpoint**: after `install.sh`, "Devices" sits between Status and System with its icon, and `ubus call luci.devicectl list` returns the merged device list (quickstart step 1).

---

## Phase 3: User Story 1 — See every device at home (P1) 🎯 MVP

**Goal**: one page lists every device, online and offline, with kind, name, address, connection and state; the owner renames and re-kinds devices.

**Independent test**: quickstart steps 1–3.

- [x] T015 [US1] Implement `set` for `name` and `kind` and implement `forget` in `luci-app-devicectl/root/usr/share/rpcd/ucode/devicectl.uc`: validate `mac` (`bad_mac`), `Device.name` and `Device.kind` per data-model.md (`bad_value`), create the UCI section on first change, commit; `forget` refuses online devices with `online` and removes the UCI section and the seen and usage entries (contracts/rpc.md `set`, `forget`; FR-003, FR-004)
- [x] T016 [US1] Render the list in `luci-app-devicectl/htdocs/luci-static/resources/view/devicectl/devices.js` per spec Design Reference: summary "N devices · M online", search by name/MAC/address, filter chips (online, blocked, limited), sections New (no UCI `name` or `kind`), Online, Offline, Blocked; one card per device with kind icon, name, "online for …"/"offline for …", address, link and signal, random-address marker (FR-001, FR-005); refresh `list` every 30 s
- [x] T017 [P] [US1] Add the card grid styles to `luci-app-devicectl/htdocs/luci-static/resources/devicectl/devicectl.css`: three columns on wide screens, one on a phone, dimmed blocked cards, light and dark through the Outline variables
- [x] T018 [US1] Add the device page to `devices.js`: opens from a card, Back returns to the same scroll position; header with kind selector, editable name, MAC, addresses, link; Forget button for offline devices; saves through `set`/`forget` and shows errors from contracts/rpc.md
- [x] T019 [P] [US1] Add kind icons for the kinds in data-model.md `Device.kind` as inline Lucide SVGs (ISC) in `luci-app-devicectl/htdocs/luci-static/resources/devicectl/icons.js`, and the credit in `luci-app-devicectl/README.md`
- [ ] T020 [US1] On the router: install, run quickstart steps 1–3, and record the results in `baseline/09-devices.xml` (tasks T-DEV-*); check the kind guess against SC-006 on the household devices

**Checkpoint**: US1 works on its own: the list and renaming, no blocking or limits yet.

---

> **As built (2026-12-10)**: the nft and tc parts live in one module, `root/usr/share/ucode/devicectl/apply.uc`
> (`apply_all`, `clear_all`, `read_counters`), which rebuilds the whole table and qdiscs on each change instead of
> separate `set_blocked`/`set_limit` calls. Leaves are CAKE, not `fq_codel` (research R1). Usage lives in
> `usage.uc`; the service runs the minute collector and the hourly save itself (procd instance), not cron.
> `/usr/libexec/devicectl apply|collect|clear` is the shell entry point; a `hotplug.d/iface` hook re-applies when
> the LAN comes up. The block switch and limits are on the device page; cards show the live speed, today's
> traffic and "no internet" / limit marks. Still open in T037: the small line graph and 7-day bars on cards.

## Phase 4: User Story 2 — Cut a device off the internet (P2)

**Goal**: one switch blocks and unblocks a device's internet within 5 s; the home network and the admin stay reachable.

**Independent test**: quickstart step 4.

- [x] T021 [US2] Write `luci-app-devicectl/root/usr/share/ucode/devicectl/nft.uc`: build and apply the `netdev` table `devicectl` on `br-lan` per research R2: set `blocked` of MACs; ingress drops from a blocked MAC unless the destination is the LAN prefix or the router; egress drops to a blocked MAC unless the source is on the LAN; read the LAN prefix from `network.lan`; export `apply_all(devices)` and `set_blocked(mac, on)` (atomic set add/delete)
- [x] T022 [US2] Call `nft.uc` from `luci-app-devicectl/root/etc/init.d/devicectl` `start`/`reload` with every UCI device whose `blocked` is `1`, and delete the table on `stop`
- [x] T023 [US2] Implement `blocked` in `set` in `devicectl.uc`: apply through `set_blocked`, then commit UCI; on failure roll UCI back and return `apply_failed` (contracts/rpc.md, data-model.md `Device.blocked`; FR-006, FR-006a)
- [x] T024 [US2] Add the "Internet" switch to the card menu and the device page in `devices.js`; blocked cards move to the Blocked section and are dimmed (acceptance 2.4)
- [ ] T025 [US2] On the router: quickstart step 4 (video stops within 5 s, Telegram offline, LuCI still opens from the blocked phone, unblock restores), reboot and recheck; record in `baseline/09-devices.xml`, set D-DEV-BLOCK to accepted if it passes

**Checkpoint**: US1 and US2 work together and on their own.

---

## Phase 5: User Story 3 — Set a speed limit per device (P3)

**Goal**: separate download and upload limits per device from 0.01 MiB/s, held within 10%, without slowing other devices.

**Independent test**: quickstart steps 5–6 and 9.

- [x] T026 [US3] Write `luci-app-devicectl/root/usr/share/ucode/devicectl/tc.uc` per research R1: HTB root on `br-lan` egress (download) and on `ifb-devicectl` fed from `br-lan` ingress (upload), no default class; a first filter that passes router-to-device and device-to-router traffic unshaped; per limited device a class with rate from data-model.md `Device.limit_down`/`Device.limit_up` (hundredths of MiB/s → bit/s), explicit `quantum` and small `burst`, leaf `fq_codel`, and a `flower` filter on `dst_mac`/`src_mac`; export `apply_all(devices)` and `set_limit(mac, down, up)`; class ids derived stably from the MAC
- [x] T027 [US3] Call `tc.uc` from the init script `start`/`reload` and tear the qdiscs and `ifb-devicectl` down on `stop` in `luci-app-devicectl/root/etc/init.d/devicectl`; add `kmod-sched-core`, `kmod-sched-flower`, `kmod-ifb` and the tc package chosen in T006 to `install.sh`
- [x] T028 [US3] Implement `limit_down`/`limit_up` in `set` in `devicectl.uc`: validate per data-model.md `Device.limit_down`, `Device.limit_up` (0 or absent clears), apply through `set_limit`, commit or roll back with `apply_failed` (FR-007, FR-008)
- [x] T029 [US3] Add the download and upload limit fields to the device page and a "Limit…" item to the card menu in `devices.js`: input in MiB/s with 0.01 steps, Mbit/s shown alongside, empty = no limit, refuse zero or negative with a message (spec edge cases); show "↓ 0.5 MiB/s" style markers on limited cards
- [ ] T030 [US3] On the router: quickstart steps 5, 6 and 9 (0.01 MiB/s → 9–11 KiB/s; 0.50 up; Telegram media on a limited phone is slowed; unlimited speed within 5% with the feature on and off; hardware offload off); record the CPU cost and results in `baseline/09-devices.xml` (RK-DEV-CPU, R-DEV-UNLIMITED-FAST), set D-DEV-SHAPE to accepted if it passes

**Checkpoint**: US1–US3 work; limits survive a reboot.

---

## Phase 6: User Story 4 — See how much each device uses (P4)

**Goal**: live download and upload speed per device every 2 s, and today's and this month's totals that survive a reboot.

**Independent test**: quickstart step 7.

- [x] T031 [US4] Extend `nft.uc` with the counting part of research R3: dynamic sets with counters keyed by source MAC in ingress (upload) and destination MAC in egress (download), skipping LAN-to-router traffic; export `read_counters()` returning `{ <mac>: [down, up] }`
- [x] T032 [US4] Implement `counters` in `devicectl.uc` from `read_counters()` (contracts/rpc.md)
- [x] T033 [US4] Write `luci-app-devicectl/root/usr/share/ucode/devicectl/collect.uc`: read counters, add deltas to `/tmp/devicectl/usage.json` per data-model.md Usage record (`md`, `mu`, `dd`, `du`, `days`), roll the day and month over, treat a counter lower than the last sample as a restart from zero; with `--save` copy usage and seen files to `/etc/devicectl/`
- [x] T034 [P] [US4] Write `luci-app-devicectl/tests/usage.uc`: fixtures for a normal delta, a counter reset, a new day (shift `days`, zero `dd/du`) and a new month (zero `md/mu`); runs with `tests/run.sh`
- [x] T035 [US4] Add the cron lines (every minute `collect.uc`, hourly `collect.uc --save`) to `install.sh`, idempotently, and remove them in an uninstall section; make the init script `stop` run `collect.uc --save`
- [x] T036 [US4] Extend `list` in `devicectl.uc` with `today_down/up`, `month_down/up` and `days` from the usage file (data-model.md Device)
- [ ] T037 [US4] In `devices.js` poll `counters` every 2 s, compute rates from two samples, and show on each card the current speed with a small line graph and 7- and 30-day traffic with a small bar chart; on the device page the 7 days, 30 days, total and now, download and upload apart (FR-014, spec Design Reference)
- [ ] T038 [US4] On the router: quickstart step 7 (card speed within 10% of the browser's, updates within 5 s, today grows, month kept after `backup` and reboot); record in `baseline/09-devices.xml`

**Checkpoint**: all four stories work.

---

## Phase 7: Polish and cross-cutting

- [x] T039 [P] Write `luci-app-devicectl/README.md`: what it does, install and uninstall, the credits (Dawnline layout, Lucide icons), and that it needs hardware flow offloading off
- [ ] T040 Run quickstart step 8 after the next sysupgrade test (`06-luci-and-upgrades.xml` T-UPGRADE-TEST) and record the result
- [ ] T041 [P] Prepare a pull request to `tickcount/luci-theme-outline` adding the `monitor-smartphone` icon and the `devices` map entry (research R5, principle IV); show it to the owner before sending
- [ ] T042 Update `baseline/09-devices.xml` task statuses and `README.md` layout, run `python tools/validate.py`, commit

---

## Dependencies and execution order

- Phase 1 → Phase 2 → stories. T006 must finish before T027.
- US1 (Phase 3) needs only Phase 2. US2, US3, US4 each need Phase 2 and use the page from US1 (T016, T018) for their controls; their back ends (T021–T023, T026–T028, T031–T036) can be built before US1 is done.
- US4's counting (T031) extends `nft.uc` from US2 (T021).
- Polish after the stories it documents.

## Parallel opportunities

- Phase 1: T002–T005 together.
- Phase 2: T008 alongside T009–T014 once T007 exists.
- US1: T017 and T019 alongside T016/T018.
- After Phase 2: the back ends of US2 (T021–T023) and US3 (T026–T028) can be written in parallel; T034 alongside T033.

## Implementation strategy

1. **MVP**: Phases 1–3 (US1). Install, check quickstart 1–3, show the owner.
2. Add US2 (block), check, show.
3. Add US3 (limits); this is the riskiest part (CPU and accuracy), checked on the router before going on.
4. Add US4 (usage).
5. Polish, upstream icon PR, upgrade check.

Each router step that changes the firewall or the LAN queues can drop connections for a moment: warn the owner
before running it.
