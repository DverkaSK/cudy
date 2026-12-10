# Feature Specification: Device control page

**Feature Branch**: `002-device-control`

**Created**: 2026-12-10

**Status**: Draft

**Input**: User description: "Device control page in LuCI for the home router (Cudy WR3000U, OpenWrt 25.12.6).
The owner wants to see in the router admin: (1) a list of all devices on the home network, wired and Wi-Fi,
showing for each what kind of device it is (computer, laptop, phone, TV and so on), its name, address and
whether it is online; (2) a way to cut a single device off from the internet (block it) and let it back in;
(3) a per-device speed limit the owner can set to any value, down to very low values such as 0.01 MiB/s,
separately for each device. Changes apply without a reboot and survive reboots and firmware upgrades.
Controlled from LuCI, no SSH."

Baseline items this feature relies on: `00-overview.xml#D-LOWMAINT` (no routine chores),
`01-router.xml#R-NO-WAN-ADMIN` (admin only from the LAN), `06-luci-and-upgrades.xml#D-LUCI-APP` and
`#D-SURVIVE-UPGRADE` (LuCI pages, surviving sysupgrade), `02-zapret2.xml#R-SPEED` (only first packets go to
zapret2), `05-telegram-transparent.xml#D-TRANSPARENT` (Telegram traffic is intercepted on the router),
`08-vpn.xml#R-VPN-ALLOW` (a per-device VPN list will need the same device list), and the control panel idea in
`07-ideas.xml#SEC-IDEAS`. The feature adds a new baseline file for device control when it is planned.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - See every device at home (Priority: P1)

The owner opens one page in the router admin and sees every device that is or was recently on the home
network, wired or Wi-Fi: what kind of device it is (computer, laptop, phone, tablet, TV, game console, other),
its name, its address, how it is connected, and whether it is online now. The owner can give a device a
clear name and correct its kind when the router guessed wrong.

**Why this priority**: Blocking and limiting are only useful when the owner can tell which line is which
device. On its own the list already answers "who is on my network right now".

**Independent Test**: With a phone on Wi-Fi and a computer on a cable, open the page: both appear with a kind,
a name and "online"; switch the phone's Wi-Fi off and the phone shows "offline" within a minute.

**Acceptance Scenarios**:

1. **Given** a phone joins the Wi-Fi, **When** the owner opens the page, **Then** the phone is listed with a
   kind, a name, its address, "Wi-Fi" and "online".
2. **Given** a device was listed, **When** it leaves the network, **Then** it stays in the list marked
   "offline" with the time it was last seen.
3. **Given** the router guessed "computer" for a TV, **When** the owner sets the kind to "TV" and the name to
   "Living room TV", **Then** the list shows that from then on, also after a reboot.
4. **Given** a device uses a randomised address, **When** it is listed, **Then** the page marks it, since its
   rules may stop applying if it changes the address.

---

### User Story 2 - Cut a device off the internet (Priority: P2)

The owner presses one switch next to a device and that device loses internet access at once; pressing it
again gives it back. Nothing else on the network is affected.

**Why this priority**: The most direct control the owner asked for, and the simplest to rely on.

**Independent Test**: Block the phone while it plays a video: the video stops within seconds and no site
opens; unblock it and sites open again, with no reboot and no reconnecting to Wi-Fi.

**Acceptance Scenarios**:

1. **Given** a device is online, **When** the owner blocks it, **Then** within 5 seconds it can open no site,
   use no app over the internet and reach no Telegram, including connections that were already open.
2. **Given** a device is blocked, **When** the owner unblocks it, **Then** within 5 seconds it has internet
   again.
3. **Given** a device is blocked, **When** the router reboots or the device reconnects, **Then** it is still
   blocked.
4. **Given** a device is blocked, **When** the owner looks at the list, **Then** the device is clearly marked
   as blocked.
5. **Given** a device is blocked, **When** it reaches other devices at home or the router's admin page,
   **Then** that still works: a block cuts the internet only (owner's answer, 2026-12-10), so a blocked
   computer can still open the admin and unblock itself.

---

### User Story 3 - Set a speed limit per device (Priority: P3)

The owner sets a speed for one device, anything from a very low value such as 0.01 MiB/s up to the full line,
and that device cannot go faster than that. Each device has its own limit; devices without a limit are not
slowed. The limit can be changed or removed at any time.

**Why this priority**: The finest control the owner asked for; it builds on the device list.

**Independent Test**: Set a phone to 0.5 MiB/s and run a speed test on it: it shows about 0.5 MiB/s while a
computer without a limit still gets the full line. Remove the limit and the phone gets the full line again.

**Acceptance Scenarios**:

1. **Given** a device without a limit, **When** the owner sets 0.01 MiB/s, **Then** within 5 seconds the
   device's internet traffic does not exceed 0.01 MiB/s (within 10%) in the limited direction(s).
2. **Given** limits on two devices, **When** both download at once, **Then** each is held to its own limit
   and a third, unlimited device is not slowed.
3. **Given** a limit is set, **When** the router reboots, **Then** the limit still applies.
4. **Given** a limit is set, **When** the owner removes it, **Then** within 5 seconds the device gets its
   normal speed back.
5. **Given** a limit, **When** the device uses Telegram through the router, the VPN or sites that zapret2
   handles, **Then** that traffic is limited too.
6. **Given** the owner sets a download limit and leaves the upload limit empty, **Then** only downloads are
   slowed: download and upload have separate limits, and an empty one means no limit (owner's answer,
   2026-12-10).

---

### User Story 4 - See how much each device uses (Priority: P4)

Next to each device the list shows how fast it is downloading and uploading right now, and how much it has
used today and this month (owner's answer, 2026-12-10). The owner sees at a glance who is filling the line
and whom to limit.

**Why this priority**: Helps decide whom to limit, but blocking and limiting work without it.

**Independent Test**: Start a large download on the phone: within a few seconds the phone's line shows a
download speed close to what the phone itself reports, and its "today" figure grows.

**Acceptance Scenarios**:

1. **Given** a device is downloading, **When** the owner looks at the list, **Then** it shows the device's
   current download and upload speed, refreshed at least every 5 seconds.
2. **Given** a device used traffic today, **Then** the list shows today's and this month's totals for it.
3. **Given** a reboot, **Then** this month's totals are kept, losing at most the last hour.
4. **Given** a new month starts, **Then** the month total starts again from zero.

---

### Edge Cases

- A device has both a cable and Wi-Fi connection, or moves between the 2.4 GHz and 5 GHz networks: it is one
  device in the list and its block or limit follows it.
- A phone uses a different randomised address on this network after a reset: it shows up as a new device
  without the old rules; the old entry stays until the owner removes it.
- The owner blocks the computer the admin page is open on: the page keeps working for unblocking, since the
  router itself stays reachable from home (subject to the User Story 2 clarification).
- A limit is set higher than the line speed: it has no visible effect and is accepted.
- A limit below what the field allows (zero or negative): the page refuses it with a message; "no internet"
  is the block switch, not a zero limit.
- A device was never given an address by the router (fixed address set on the device itself): it still
  appears once it sends traffic.
- Many devices at once (guests, smart home): the list stays usable with at least 50 devices.
- A firmware upgrade: names, kinds, blocks and limits are all still there afterwards.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The router MUST list every device seen on the home network (cable and both Wi-Fi networks),
  including devices that are offline now, with kind, name, address, connection type, online state and the time
  last seen.
- **FR-002**: The router MUST guess each device's kind from what the device reports about itself and from its
  maker, and show "unknown" when it cannot tell.
- **FR-003**: The owner MUST be able to set a device's name and kind; the owner's values always win over guesses.
- **FR-004**: The owner MUST be able to remove an offline device from the list.
- **FR-005**: The page MUST mark devices that use a randomised hardware address.
- **FR-006**: The owner MUST be able to block and unblock a single device's internet access with one action;
  the change MUST take effect within 5 seconds, cut connections already open, and need no reboot or
  reconnection.
- **FR-006a**: A block MUST cut only internet access; the blocked device keeps reaching other home devices
  and the router.
- **FR-007**: The owner MUST be able to set, change and remove separate download and upload speed limits per
  device, each with any value from 0.01 MiB/s upward in steps of 0.01 MiB/s, or empty for no limit; the page
  also shows the values in Mbit/s.
- **FR-008**: A limit MUST hold the device's internet traffic to the set value within 10%, without slowing
  other devices.
- **FR-009**: Blocks and limits MUST cover all of a device's internet traffic, including Telegram handled by the
  router's proxy, traffic that zapret2 alters and, once it exists, VPN traffic.
- **FR-010**: Names, kinds, blocks and limits MUST survive reboots and firmware upgrades.
- **FR-011**: All of this MUST be done from the router admin in a browser, with no command line.
- **FR-012**: Devices with no block and no limit MUST lose no speed compared with the router before this feature.
- **FR-013**: The page MUST be reachable only from the home network, like the rest of the admin.
- **FR-014**: The list MUST show each device's current download and upload speed (refreshed at least every
  5 seconds) and its traffic today and this month; monthly totals survive a reboot, losing at most the last hour.
- **FR-015**: The page MUST be its own top-level section of the admin menu, named "Devices", placed right after
  "Status" (Status, Devices, System, Services, Network), with the list, blocks, limits and usage on one page
  (owner's decision, 2026-12-10). It is not placed under Network, where Network → Interfaces → Devices already
  means the router's own network interfaces.

### Key Entities

- **Device**: one physical device at home. Identified by its hardware address; has a guessed kind, an
  owner-set name and kind, current address, connection type (cable, Wi-Fi 2.4 GHz, Wi-Fi 5 GHz), online state,
  last-seen time, and a flag for a randomised address.
- **Device rule**: what the owner set for a device: blocked or not, and optional download and upload limits.
- **Usage record**: a device's traffic, current speed and totals for today and this month.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A device that joins the network appears in the list within 1 minute; one that leaves shows as
  offline within 1 minute.
- **SC-002**: The owner blocks or limits a given device in under 30 seconds from opening the admin.
- **SC-003**: A block or limit takes effect within 5 seconds and is still in place after a reboot and after a
  firmware upgrade.
- **SC-004**: A device limited to 0.01 MiB/s measures between 0.009 and 0.011 MiB/s in a download test.
- **SC-005**: An unlimited device's download speed with other devices limited is within 5% of its speed with
  the feature switched off.
- **SC-006**: The router's kind guess is right for at least 8 of 10 household devices; the rest are corrected
  once by hand.
- **SC-007**: The speed the list shows for a downloading device is within 10% of what the device itself
  measures.

## Design Reference

The owner chose the people and device views of `tickcount/luci-app-dawnline` (MIT, by the author of the Outline
theme; screenshots `docs/screenshots/people.png` and `person.png`, read 2026-12-10) as the look to follow. Dawnline
itself is a remote-access VPN server and is not part of this feature; only its layout is borrowed, with credit.

- **List**: cards in a grid (three across on a wide screen, one on a phone), grouped into sections: new devices
  not yet named (like Dawnline's "Needs a decision"), online, everyone else (offline), blocked (dimmed, like
  "Paused"). Above them a summary ("N devices · M online"), a search by name, device or address, filter chips
  (online, blocked, limited) and an order menu.
- **Card**: an icon for the device kind, the name, "online for 4 h" in green or "offline for 2 h", the current
  speed with a small line graph, traffic for the last 7 and 30 days with a small bar chart, a marker for a
  randomised address and for a limit (for example "↓ 0.5 MiB/s"), and a "…" menu with block, limit and rename.
- **Device page** (opens from a card, Back returns to the same place in the list): on the left, traffic (last 7
  days, 30 days, total, now; download and upload apart) and a log of when it was online; on the right, access: an
  "Internet" switch (the block), the download and upload limits, and later a "Through VPN" switch
  (`08-vpn.xml#R-VPN-ALLOW`); at the top the kind, the editable name, hardware address, current address and
  connection.
- Not taken over: map and places, personal links and portals, access terms and data quotas.

## Assumptions

- One owner manages the router; household members do not get their own accounts.
- Devices are recognised by their hardware address. A device that changes it (privacy mode) becomes a new
  entry; the page warns about such devices rather than tracking them some other way.
- Only traffic between home devices and the internet is limited; traffic between devices at home (for
  example a phone casting to a TV) is not slowed.
- Units follow the owner's wording: MiB/s, with Mbit/s shown alongside.
- A guest Wi-Fi network (`08-vpn.xml#R-GUEST`) does not exist yet; when it does, its devices appear in the same
  list.
- Schedules (for example "no internet after 23:00") are out of scope for this feature and can follow later.
- Later features that work per device (the VPN allow list, `08-vpn.xml#R-VPN-ALLOW`) add columns or switches to
  this same Devices page rather than a list of their own.
- The feature lives in LuCI with the Outline theme already installed (`06-luci-and-upgrades.xml#D-THEME`) and
  will later become part of the control panel (`07-ideas.xml#SEC-IDEAS`).
