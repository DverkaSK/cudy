# tg-ws-proxy-rs with our patches

The router runs [valnesfjord/tg-ws-proxy-rs](https://github.com/valnesfjord/tg-ws-proxy-rs)
(`baseline/04-tg-ws-proxy.xml` D-RS). This folder holds the changes we need on top of its release, as
patches against the tag that `build.sh` names, so each one can become a pull request. The upstream source is the git submodule `upstream/`, pinned to that tag (`git submodule update --init` after cloning this repo).

| Patch | What it does |
|---|---|
| `0001` | `--redact-secrets` (`TG_REDACT_SECRETS`): the startup banner shows secrets and `tg://` links cut to `dd...1234`; the OpenWrt service turns it on, because its output goes to syslog, which LuCI shows. `--print-links` and the LuCI page still give the full link. |
| `0002` | `/lib/upgrade/keep.d/luci-app-tg-ws-proxy-rs`: sysupgrade keeps the binary, the service, its boot links, capabilities and the LuCI page. |
| `0003` | The WebSocket pool renews a warm bucket one second after its connections reach `--pool-max-age`, so the first client after an idle minute gets a pooled connection (DC2 70 ms) instead of a fresh dial (up to 2.4 s measured). |
| `0004` | FakeTLS inbound: a hello must be signed within ±120 s and its client random must be new (replay cache); a hello that fails any check goes to the real site of the FakeTLS domain instead of being cut off, so a prober sees that site. |

Build: `./build.sh` (needs Git and Docker), result in `dist/`. Install on the router: copy the binary to
`/usr/bin/tg-ws-proxy-rs` and `openwrt/luci-app/root/` files from `build/` over the installed ones, then
`/etc/init.d/tg-ws-proxy-rs restart`.

Patches 0002–0004 are offered upstream as one pull request (text in `PR.md`, branch built from upstream `main` with a version bump to 2.8.3). 0001 stays local: it adds a flag for a small gain, so it was left out.
