# Implementation Plan: tg-ws-proxy upstream parity

**Branch**: `001-upstream-parity` | **Date**: 2026-12-09 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/001-upstream-parity/spec.md`

## Summary

Port the three upstream routes the Rust port still lacks: HTTP/2 media over the Cloudflare domains
(`proxy/cf_h2.py`, `proxy/h2_transport.py`), the Cloudflare Worker route (`proxy/pool.py` `_CfWorkerPool`,
`proxy/bridge.py` `_cfproxy_worker_fallback`) and fake TLS (`proxy/fake_tls.py`, `_read_client_init` in
`proxy/tg_ws_proxy.py`). Wire them into the OpenWrt service and LuCI page, teach `tg-probe` fake TLS, and
bring baseline files 04, 05 and 06 in line with what is built.

## Technical Context

**Language/Version**: Rust 2021, stable toolchain in Docker (`rust:1`, `messense/rust-musl-cross`)

**Primary Dependencies**: tokio, rustls 0.23 (ring), existing crates; new: `h2` 0.4 with `http` and `bytes`
for HTTP/2, `hmac` 0.12 for fake TLS

**Storage**: UCI `/etc/config/tg-ws-proxy`

**Testing**: `cargo test`, `cargo test -- --ignored` (internet), `tg-probe` against real Telegram, OpenWrt
25.12 container for the service

**Target Platform**: OpenWrt aarch64 (Cudy WR3000U), x86_64 for tests

**Project Type**: single binary (CLI daemon) plus OpenWrt service files

**Performance Goals**: no measurable change in the WebSocket path; HTTP/2 adds one TLS connection per
Cloudflare host, not per client connection

**Constraints**: static binary stays small (target: under 3 MB, was 2.2 MB); no new C dependencies

**Scale/Scope**: one household, tens of concurrent Telegram connections

## Constitution Check

- **I. Baseline is the source of truth**: this change updates `04-tg-ws-proxy.xml` (D-RUST, new facts,
  D-SERVICE, tasks), `05-telegram-transparent.xml` (D-TRANSPARENT accepted, tasks done) and
  `06-luci-and-upgrades.xml` (D-LUCI-APP and D-SURVIVE-UPGRADE accepted). `tools/validate.py` runs before
  the commit. Pass.
- **II. Honest confidence**: new facts measured with `tg-probe` are `verified` with the date; the Worker route
  without a deployed Worker and anything on the WR3000U stay `assumption`. Pass.
- **III. No routine maintenance**: no new chores. The Worker and HTTP/2 routes recover on their own
  (cooldowns, backoff). Pass.
- **IV. Upstream first**: the port exists under D-RUST with a recorded reason. This feature narrows the gap to
  upstream rather than widening the fork. Pass.
- **V. LAN only, no secrets in git**: no listener changes; examples use `YOUR_SECRET` and `example.com`.
  Pass.

## Project Structure

### Documentation (this feature)

```text
specs/001-upstream-parity/
├── spec.md
├── plan.md
└── tasks.md
```

### Source Code (repository root)

```text
tg-ws-proxy/
├── Cargo.toml                 # + h2, http, bytes, hmac
├── src/
│   ├── main.rs                # new flags, ee link, fake TLS profile at start
│   ├── relay.rs               # route order: worker -> h2 (media) -> cf ws -> tcp; generic client stream
│   ├── cfproxy.rs             # expose domain order and TLS preference to the h2 route
│   ├── cfworker.rs            # NEW: Worker route and its one-per-DC pool
│   ├── h2media.rs             # NEW: HTTP/2 lanes, channels, packet framing, polling replays
│   ├── faketls.rs             # NEW: ClientHello check, ServerHello, record stream, masking, profile probe
│   ├── net.rs                 # TLS with ALPN h2
│   ├── ws.rs                  # typed "upgrade refused" error with the HTTP status
│   └── bin/probe.rs           # ee secrets
└── openwrt/files/
    ├── etc/config/tg-ws-proxy           # new options
    ├── etc/init.d/tg-ws-proxy           # new flags, ee link
    └── www/luci-static/resources/view/tg-ws-proxy.js   # new fields, ee link
```

**Structure Decision**: keep one module per upstream concern, as the port already does.

## Research

- **HTTP/2 transport**: upstream sends each client packet, without transport framing, as the body of
  `POST /api` with `content-type: application/octet-stream`; the body of the 200 reply is one packet, which
  goes back to the client in the client's framing. This is Telegram's HTTP transport, reached through the
  Cloudflare domains. Polling replays exist because HTTP answers only requests: a replayed packet is a
  duplicate `msg_id` that Telegram ignores, but its reply carries waiting server messages. Unencrypted
  packets (auth key id 0) are never replayed.
- **Error mapping**: HTTP 403/404/429/444 and 4-byte negative bodies become a 4-byte transport error to the
  client, the same thing Telegram sends on a TCP connection.
- **Worker**: the Worker is a WebSocket endpoint that opens TCP to `dst` itself. Upstream relays through it
  without the packet splitter.
- **Fake TLS**: Telegram clients check only the HMAC over ServerHello + CCS + ApplicationData, so the key
  share can be random bytes (upstream does the same without `cryptography`). rustls can produce a real
  TLS 1.3 ClientHello for the profile probe without completing a handshake.
- **Alternatives rejected**: `hyper` for HTTP/2 (larger, and the lane logic needs raw stream control anyway);
  a real X25519 key share through `x25519-dalek` (the client never uses it).

## Complexity Tracking

No violations.
