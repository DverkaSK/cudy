# Feature Specification: Services control panel

**Feature Branch**: `003-services-panel`

**Created**: 2026-12-10

**Status**: Draft

**Input**: User description: "Services control panel in LuCI, styled like a cheat-client panel. Clicking the
top-level "Services" menu opens an overview page with a tile for every installed feature of this router setup
(zapret2, tg-ws-proxy-rs, later the VPN, ad blocking, QoS and others): each tile shows the feature's name, icon,
state (running, stopped, failed) and resource use, has a one-click on/off switch that applies live without a
reboot and persists, and a link into that feature's own settings page. The Services dropdown keeps its
per-service entries. Core system services (dnsmasq, firewall, network, dropbear, uhttpd and the like) are not on
the panel and stay in System → Startup so the owner cannot cut off the router by mistake."

Baseline items this feature relies on: the control panel idea in `07-ideas.xml#SEC-IDEAS` (which this feature
takes up), `00-overview.xml#D-LOWMAINT`, `06-luci-and-upgrades.xml#D-LUCI-APP`, `#D-SURVIVE-UPGRADE` and
`#D-THEME`, `02-zapret2.xml#SEC-TROUBLESHOOT` (stopping zapret2 is the first troubleshooting step),
`04-tg-ws-proxy.xml#D-RS` and `#D-SERVICE`, `05-telegram-transparent.xml#D-TRANSPARENT`, `08-vpn.xml` (a future
tile). Sibling feature: `specs/002-device-control` (the top-level Devices section). The owner's wording: "an
admin panel like a cheat client, where I pick which services are on and off with one button".

## User Scenarios & Testing *(mandatory)*

### User Story 1 - See all features and their state at a glance (Priority: P1)

The owner clicks "Services" in the admin menu and lands on one page with a tile per feature of the router
setup: DPI bypass (zapret2), Telegram proxy, and later VPN, ad blocking, QoS. Each tile shows the name, an
icon, whether the feature is on and working, off, or broken, and how much memory and processor it uses. The
look is a compact, dark "control panel" of switches rather than a long settings form.

**Why this priority**: The owner's first question when something does not work is "what is on right now".
The page answers it in one look and is the base for the switches.

**Independent Test**: With zapret2 running and the Telegram proxy stopped, click "Services": both tiles appear,
the first marked as working with its memory use, the second as off.

**Acceptance Scenarios**:

1. **Given** zapret2 and the Telegram proxy are installed, **When** the owner clicks "Services", **Then** the
   overview opens with one tile for each, without first opening any submenu entry.
2. **Given** a feature is running, **Then** its tile shows "on", its memory use and its processor use.
3. **Given** a feature is switched on but its program has crashed or failed to start, **Then** its tile shows
   "failed" in a warning colour, with a short reason and a way to see its recent log lines.
4. **Given** the page is open, **When** a feature changes state (for example it crashes), **Then** the tile
   reflects it within 10 seconds without reloading the page.
5. **Given** a feature is not installed, **Then** it has no tile.

---

### User Story 2 - Switch a feature on or off with one click (Priority: P1)

Each tile has a switch. Turning it off stops the feature completely, so traffic flows as if the feature were not
installed; turning it on starts it again with its saved settings. The choice holds after a reboot and after a
firmware upgrade.

**Why this priority**: This is what the owner asked for. It also makes the documented troubleshooting step
"stop zapret2 and try the site again" a single click.

**Independent Test**: With a blocked site open through zapret2, switch zapret2 off: the site stops opening
within 5 seconds; switch it on: it opens again. Reboot with zapret2 off: it stays off.

**Acceptance Scenarios**:

1. **Given** a feature is on, **When** the owner switches it off, **Then** within 5 seconds it no longer
   affects any traffic and uses no memory, and it stays off after a reboot.
2. **Given** a feature is off, **When** the owner switches it on, **Then** within 10 seconds it works again with
   the settings it had, and it starts by itself after a reboot.
3. **Given** the owner switches the Telegram proxy off, **Then** Telegram on home devices falls back to its
   normal direct connection and nothing is left redirected to the stopped proxy.
4. **Given** a switch is pressed, **Then** the tile shows that the change is in progress, then the result; if
   the change fails, the tile says so and the switch returns to the real state.
5. **Given** the router is upgraded, **Then** each feature is on or off exactly as before the upgrade.

---

### User Story 3 - Go from a tile into the feature's own page (Priority: P2)

Each tile has a way into that feature's own settings page, where its detailed options live. The Services
dropdown in the menu still lists each feature's page directly, so the owner can skip the overview.

**Why this priority**: The overview is for switching and checking; details stay where they are.

**Independent Test**: Click the Telegram proxy tile's settings link: the Telegram proxy's settings page opens.
Open the Services dropdown: the same page is listed there.

**Acceptance Scenarios**:

1. **Given** a tile, **When** the owner clicks its settings link, **Then** that feature's own page opens.
2. **Given** a feature has no settings page yet (for example zapret2 today), **Then** its tile says so instead
   of offering a dead link.
3. **Given** the owner hovers or opens "Services" in the menu, **Then** the dropdown still lists every
   feature's own page, plus "Overview" first.

---

### Edge Cases

- A feature that other features rely on is switched off (later: the VPN with its kill switch on): the tile warns
  what else is affected before switching, and switching still works.
- The owner switches features quickly one after another: each change finishes in order and the final states
  match the switches.
- The router has just booted and a feature is still starting: the tile shows "starting", not "failed".
- A feature is switched off and the router is upgraded: it is still off and does not start by itself.
- The page is opened from a phone: tiles wrap into one column and switches stay easy to press.
- A new feature is installed later (VPN, ad blocking): it gets a tile without changes to the overview page.
- Core system services (DNS, firewall, network, SSH, web server) never appear as tiles, so the owner cannot lose
  access to the router from this page.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Clicking the top-level "Services" menu entry MUST open the overview page.
- **FR-002**: The overview MUST show one tile per installed feature of this router setup, and none for core
  system services (DNS, DHCP, firewall, network, SSH, web server, logging, time, package management).
- **FR-003**: Each tile MUST show the feature's name, icon, state (on, off, starting, failed), memory use and
  processor use, refreshed at least every 10 seconds without reloading the page.
- **FR-004**: Each tile MUST have one switch that turns the feature fully on or fully off, taking effect within
  5 seconds (off) or 10 seconds (on) with no reboot.
- **FR-005**: "Off" MUST leave no trace in traffic handling: no redirection, interception or packet changes
  from that feature remain.
- **FR-006**: The on/off choice MUST survive reboots and firmware upgrades.
- **FR-007**: A failed change or a crashed feature MUST be shown on its tile with a short reason and access to
  its recent log lines.
- **FR-008**: Each tile MUST lead to the feature's own settings page, or say that it has none.
- **FR-009**: The Services dropdown MUST keep listing each feature's own page, with "Overview" first.
- **FR-010**: Adding a new feature to the panel MUST need only a description of that feature (name, icon, how to
  tell its state, how to switch it, where its page is), not changes to the overview page itself.
- **FR-011**: Before switching off a feature others depend on, the page MUST say which ones are affected.
- **FR-012**: The page MUST follow the installed admin theme and work on a phone screen.
- **FR-013**: The page MUST be reachable only from the home network, like the rest of the admin.

### Key Entities

- **Feature**: one part of the router setup the owner can switch: name, icon, description, state, memory and
  processor use, whether it starts at boot, its settings page, and which other features depend on it.
- **Feature state**: on, off, starting or failed, with a short reason when failed.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: From any admin page the owner sees the state of every feature in one click.
- **SC-002**: The owner switches a feature off or on in one click; the change is in effect within 5 seconds
  (off) or 10 seconds (on).
- **SC-003**: Every switched state is unchanged after a reboot and after a firmware upgrade.
- **SC-004**: With a feature switched off, traffic behaves exactly as without that feature installed (checked for
  zapret2: blocked sites fail as on a router without it; for the Telegram proxy: Telegram connects directly).
- **SC-005**: A crashed feature is shown as failed within 10 seconds.
- **SC-006**: No action on the page can make the router unreachable from the home network.

## Assumptions

- "Features" are the parts this project adds: zapret2 and tg-ws-proxy-rs now; the VPN, ad blocking, QoS and
  others when they are installed. System services stay in System → Startup.
- Presets that switch several features at once ("Game", "Normal", "Safe" in `07-ideas.xml#SEC-IDEAS`) and the
  outage recorder are later additions to this page, not part of this feature.
- A feature's detailed settings stay on its own page; the panel only switches and shows state.
- The look follows the owner's "cheat client" wording: a compact grid of tiles with switches, in the admin's
  current theme (Outline). On 2026-12-10 the owner set it more precisely: cards like Dawnline's (as on the Devices
  page), the theme's own switch, the card opening the service's usual page, and a log window fitted into that page.
- One owner uses the admin; there are no per-user permissions.
