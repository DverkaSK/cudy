# cudy

Notes and specs for my home router: a Cudy WR3000U on OpenWrt running
[zapret2](https://github.com/bol-van/zapret2) for DPI bypass and
[tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) for Telegram, as our Rust port in `tg-ws-proxy/`.

Nothing is installed on the router yet. This repo records what was researched and
decided before the setup, and it is where the setup work will be planned.

## Layout

- `tg-ws-proxy/`: the Telegram proxy for the router, ready to build and install (see its README)
- `luci-theme-outline/`: link (git submodule) to [tickcount/luci-theme-outline](https://github.com/tickcount/luci-theme-outline), the LuCI theme to install after flashing (`06-luci-and-upgrades.xml` D-THEME)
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
