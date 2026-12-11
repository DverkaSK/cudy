# cudy

Notes and specs for my home router: a Cudy WR3000U on OpenWrt running
[zapret2](https://github.com/bol-van/zapret2) for DPI bypass and
[tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) for Telegram, through the community Rust port
[tg-ws-proxy-rs](https://github.com/valnesfjord/tg-ws-proxy-rs) with our patches in `tg-ws-proxy-rs/`,
and a VPN for foreign sites: [Nikki](https://github.com/nikkinikki-org/OpenWrt-nikki) with the
[Mihomo](https://github.com/MetaCubeX/mihomo) core and a VLESS subscription.

OpenWrt 25.12.6 and zapret2 v1.0.8 are installed on the router (2026-12-09), and tg-ws-proxy-rs
with our patches runs in transparent mode (2026-12-10); Nikki v1.26.2 with Mihomo v1.19.32 runs the VPN
for chosen devices (2026-12-11). This repo records what was researched and decided, and it is where the setup
work is planned.

## Layout

- `zapret2/`: link (git submodule) to [bol-van/zapret2](https://github.com/bol-van/zapret2) at v1.0.8, the version installed on the router (`02-zapret2.xml`)
- `config/zapret2/`: our files for it: the user hostlist installed on the router (`zapret-hosts-user.txt`) and `update-hostlist.sh`, which rebuilds it from its sources (`03-hostlists.xml`)
- `tg-ws-proxy-rs/`: link (git submodule) to [DverkaSK/tg-ws-proxy-rs](https://github.com/DverkaSK/tg-ws-proxy-rs), branch `cudy-router`: [valnesfjord/tg-ws-proxy-rs](https://github.com/valnesfjord/tg-ws-proxy-rs) v2.8.2, the Telegram proxy the router runs, plus our four fixes as commits. Build it for the router with `tools/build-tg-ws-proxy-rs.sh`. Three of the fixes are offered upstream as [pull request #195](https://github.com/valnesfjord/tg-ws-proxy-rs/pull/195) (`04-tg-ws-proxy.xml` D-RS, T-RS-PR)
- `luci-theme-outline/`: link (git submodule) to [tickcount/luci-theme-outline](https://github.com/tickcount/luci-theme-outline), the LuCI theme to install after flashing (`06-luci-and-upgrades.xml` D-THEME)
- `led-schedule/`: link (git submodule) to [lebvmikhail/cudy-wr3000u-led-schedule](https://github.com/lebvmikhail/cudy-wr3000u-led-schedule), a guide for turning this model's LEDs off at night. Kept as an idea for our own LED service (`07-ideas.xml`, `01-router.xml` F-LEDS)
- `nikki/`: link (git submodule) to [nikkinikki-org/OpenWrt-nikki](https://github.com/nikkinikki-org/OpenWrt-nikki) at v1.26.2, the OpenWrt package and LuCI app that run the VPN: settings, firewall rules and the start of Mihomo (`08-vpn.xml` D-VPN-ENGINE)
- `mihomo/`: link (git submodule, shallow) to [MetaCubeX/mihomo](https://github.com/MetaCubeX/mihomo) at v1.19.32, the proxy core Nikki starts: it connects to the VLESS servers, applies the rules (Russian sites directly, the rest through the VPN) and answers DNS. Our profile for it is `luci-app-svcpanel/root/usr/share/svcpanel/vpn/home.yaml` (`08-vpn.xml` D-VPN-PROFILE)
- `luci-app-devicectl/`: the Devices page: device list, blocking, per-device speed limits, the VPN switch and traffic (`09-devices.xml`, `specs/002-device-control`)
- `luci-app-svcpanel/`: the Services panel with on/off switches, the zapret2, Telegram proxy and VPN pages, and the internet monitor with traffic dumps (`10-services.xml`, `08-vpn.xml`, `specs/003-services-panel`)
- `outline-fixes/`: CSS fixes for LuCI pages in the Outline theme, appended to its `main.css` (stations table layout)
- `baseline/` holds what is known and decided, as XML checked against `baseline/spec.xsd`:
  - `00-overview.xml`: goals, the two kinds of blocking, top-level decisions
  - `01-router.xml`: hardware and OpenWrt
  - `02-zapret2.xml`: how zapret2 works and how it is set up
  - `03-hostlists.xml`: which domains go through zapret2
  - `04-tg-ws-proxy.xml`: Telegram proxy on the router
  - `05-telegram-transparent.xml`: proposed mode where Telegram needs no proxy setting
  - `06-luci-and-upgrades.xml`: web interface and firmware upgrades
  - `07-ideas.xml`: possible further software for the router, nothing decided
  - `08-vpn.xml`: foreign traffic through a VLESS subscription, failover and kill switch
- `.specify/` and `.claude/skills/` are [Spec Kit](https://github.com/github/spec-kit) 1.4.9.
  New work goes through it, and its feature specs land in `specs/`.
- `.specify/memory/constitution.md` lists the rules every piece of work follows.

## Spec format

Every fact has a status: `verified` (checked in source code or docs, or measured),
`reported` (from a third-party source, not checked on the device) or `assumption`.
Decisions keep the options that were rejected and why. Requirements are written in
EARS form ("WHEN ..., THE ROUTER SHALL ...").

Check the files:

```
pip install lxml
python tools/validate.py
```
