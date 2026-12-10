# Research: Device control page

Facts gathered on the router (OpenWrt 25.12.6, kernel 6.12.112) on 2026-12-10 unless marked otherwise.

## R1. Where limits are applied

- **Decision**: shape on the LAN bridge with `tc`: HTB on `br-lan` egress for download, and HTB on an `ifb`
  device fed from `br-lan` ingress for upload. Each limited device gets its own class, chosen by a `flower`
  filter on its hardware address (`dst_mac` on egress, `src_mac` on ingress). The class's leaf is CAKE with
  `bandwidth <limit> split-gso besteffort`; it does the limiting, and the HTB class itself is not rate-bound.
  Unclassified traffic goes through the HTB root directly (no `default` class), so devices without a limit
  are not shaped at all (FR-012, SC-005).
- **Rationale**:
  - On `br-lan` every packet between a device and the internet is seen, whatever handled it on the router:
    plain forwarding, zapret2 (NFQUEUE in forward/postrouting) or tg-ws-proxy-rs (TPROXY: the device talks to a
    local socket, and the replies leave `br-lan` with the Telegram address as source). That covers FR-009
    without touching those services.
  - Matching by hardware address covers IPv4 and IPv6 at once; the phone has several IPv6 ULA addresses that
    change.
  - Traffic between two home devices is bridged between ports and never passes the `br-lan` device queue, so it
    is not limited (spec assumption). Router-to-device traffic (admin page, DNS) is excluded with a filter on the
    LAN prefix before the per-device filters.
  - Measured on the router (2026-12-10, see `baseline/09-devices.xml` F-DEV-SHAPE-TEST): an HTB rate with a
    `fq_codel` leaf gave 0.07 MiB/s for a 0.50 limit and 0.001 for 0.01. With GRO the router forwards
    superpackets of up to 64 KB; at 84 kbit/s one takes seconds to send, TCP times out and backs off. CAKE's
    `split-gso` cuts them back into packets: 0.509 for 0.50, 0.0102 for 0.01, 0.200 for 0.20 upload.
- **Alternatives considered**:
  - nftables `limit rate over … drop`: policing, not shaping; TCP at very low rates oscillates far outside ±10%.
  - Shaping on `wan`: misses TPROXY traffic, which never leaves through `wan` as the device's own flow, and
    cannot tell devices apart after NAT.
  - `nft-qos`, `luci-app-eqos`: not in the 25.12 package feed (checked with `apk search`, 2026-12-10).
  - SQM: per-link, not per-device.
- **Constraint**: hardware flow offloading must stay off (it is off now: `firewall.@defaults[0].flow_offloading`
  is unset). Offloaded flows skip the host and so skip the shaper and the counters. Software offloading keeps
  working because it still transmits through the device queue.
- **Packages**: `kmod-sched-core`, `kmod-sched-flower`, `kmod-sched-cake`, `kmod-ifb` and `tc-tiny`, which
  carries `htb`, `flower`, `mirred`, `matchall` and `cake` (checked on a test `ifb` device, 2026-12-10).

## R2. How a block works

- **Decision**: an nftables `netdev` table `devicectl` with an `ingress` chain and an `egress` chain on `br-lan`.
  A set `blocked` of hardware addresses; in ingress, drop packets from a blocked address unless the destination
  is the LAN prefix or the router's LAN address; in egress, drop packets to a blocked address unless the source
  is on the LAN.
- **Rationale**: the netdev hooks run before routing, conntrack, zapret2 and TPROXY, so one rule cuts every path
  to the internet (FR-006, FR-009) and leaves the home network reachable (FR-006a). Dropping both directions
  kills open connections at once, with no need to flush conntrack (acceptance scenario "cuts open
  connections"). Changing the set is atomic and immediate (SC-003 within 5 s).
- **Alternatives considered**: fw4 rules in `/etc/config/firewall` (each change reloads the whole firewall, which
  also reloads zapret2's and the Telegram proxy's rules); DHCP deny (does not touch a device that already has an
  address or a static one); Wi-Fi MAC filter (would cut the home network too, against FR-006a).

## R3. Counting speed and traffic

- **Decision**: the same `netdev` table counts bytes per device in dynamic sets with counters: in ingress keyed
  by source hardware address (upload), in egress by destination hardware address (download), skipping
  LAN-to-router traffic as in R2. A small collector run by cron every minute adds the deltas to a usage file in
  `/tmp`; it writes it to flash once an hour and at shutdown. The page reads the live counters every 2 seconds
  and shows the rate from the difference.
- **Rationale**: one counting path for all devices, limited or not, that sees exactly what the shaper sees.
  Current speed within 5 s (FR-014) comes from the live counters, not from the minute collector. Hourly writes
  keep flash wear trivial and lose at most an hour of totals on a power cut (spec P4).
- **Alternatives considered**: `nlbwmon` (in the feed, maintained, keeps monthly totals itself): counts from
  conntrack per IP every 30 s, has no "today" and no live rate, and would be a second, slightly different count
  next to the live one. Kept as an alternative if the collector turns out to be fragile. `tc` class counters:
  exist only for limited devices.

## R4. Finding devices and guessing their kind

- **Decision**: merge four sources each time the page asks:
  1. DHCP leases (`/tmp/dhcp.leases`): address, hostname.
  2. The neighbour table (`ip neigh`): online state for IPv4 and IPv6 (REACHABLE, STALE, DELAY).
  3. Wi-Fi clients from `hostapd.*` over ubus (`get_clients`): band (`phy0` 2.4 GHz, `phy1` 5 GHz), signal,
     connected time. A device in the neighbour table but on no access point is wired.
  4. A record kept by a `hotplug.d/dhcp` handler. OpenWrt's `dhcp-script.sh` forwards every `DNSMASQ_*`
     variable (checked in the router's copy), so the handler can store the DHCP vendor class
     (`DNSMASQ_VENDOR_CLASS`, for example `android-dhcp-14`, `MSFT 5.0`) and the requested option list when
     present, plus the time of first and last sight.
  The kind comes from simple rules in order: the owner's choice; the vendor class; the hostname
  (`DESKTOP-`, `LAPTOP-`, `iPhone`, `Galaxy`, `S25`, `TV`, `Chromecast`, …); wired versus Wi-Fi; otherwise
  "unknown". The "random address" mark is the locally administered bit of the first byte (the phone
  `92:b0:…`: 0x92 has bit 1 set).
- **Rationale**: no new daemon, all sources already exist on the router (`ubus list` shows `hostapd.phy0-ap0`,
  `hostapd.phy1-ap0`, `luci-rpc`, `hotplug.dhcp`). SC-006 (right kind for 80% of devices) is reachable with the
  vendor class and hostname; the owner fixes the rest once.
- **Alternatives considered**: a full IEEE OUI database (about 5 MB, useless for random addresses, which modern
  phones use); mDNS/SSDP probing (a listener that runs all the time for a small gain); `luci-rpc getHostHints`
  alone (no vendor class, no band, no online state).

## R5. The page and its back end

- **Decision**: a LuCI app `luci-app-devicectl` with a client-side view (`view/devicectl/devices.js`, LuCI's
  `view`, `rpc`, `ui` modules) and a `ucode` rpcd plugin (`/usr/share/rpcd/ucode/devicectl.uc`) that reads the
  sources in R4 and the counters in R3 and changes the nft set and `tc` classes. Settings in UCI
  `/etc/config/devicectl`. Menu node `admin/devices` with `order: 15`, which places it between Status (10) and
  System (20), read from the router's `luci-base.json`.
- **Rationale**: the same structure as `luci-app-tg-ws-proxy-rs` and current LuCI apps; `ucode` and
  `rpcd-mod-ucode` are already part of 25.12 LuCI; no binary to build.
- **Look**: the layout in the spec's Design Reference (Dawnline people and device views), drawn with the Outline
  theme's own CSS variables (`--surface`, `--accent`, `--radius-base` in `_tokens.css`) so it follows light and
  dark mode. Outline maps top-level menu names to icons in `ICON_MAP` (`menu-outline.js`); `devices` is not in
  it and would draw a "D" monogram. The owner wants a real icon (2026-12-10), so:
  - **Now**: the app ships Lucide `monitor-smartphone` (`lucide-static` v1.16.0, ISC, the same set and version
    as the theme's own icons: a monitor with a phone beside it) and `install.sh` copies it to
    `/www/luci-static/outline/icons/` and adds `devices:"monitor-smartphone"` to the installed
    `menu-outline.js` (the minified map reads `…statistics:"chart-bar"…`). The patch is idempotent, so a
    reinstall after a manual theme update puts it back.
  - **Upstream**: a pull request to the theme with the icon and the map entry (principle IV); once released,
    the local patch is dropped.

## R6. Keeping it across upgrades

- **Decision**: install as files plus a `/lib/upgrade/keep.d/devicectl` list, like D-SURVIVE-UPGRADE does for
  tg-ws-proxy; settings in `/etc/config/devicectl` and totals in `/etc/devicectl/usage.json`, both kept by
  sysupgrade. A boot script loads the nft table and the `tc` setup from UCI. The `tc` and kernel module packages
  are reinstalled after an upgrade by the same procedure as the other packages (06 T-UPGRADE-TEST covers it).
- **Rationale**: matches the existing decision; no SDK needed.
- **Alternative**: an `.apk` package, deferred as in D-SURVIVE-UPGRADE.
