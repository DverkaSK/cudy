# Tasks: tg-ws-proxy upstream parity

**Input**: `specs/001-upstream-parity/spec.md`, `plan.md`

## Phase 1: Setup

- [x] T001 Add `h2`, `http`, `bytes`, `hmac` to `tg-ws-proxy/Cargo.toml` and refresh `Cargo.lock`
- [x] T002 [P] Typed WebSocket upgrade error with the HTTP status in `tg-ws-proxy/src/ws.rs`
- [x] T003 [P] TLS with ALPN `h2` in `tg-ws-proxy/src/net.rs`
- [x] T004 Generic client stream (TCP or fake TLS) in `tg-ws-proxy/src/relay.rs`

## Phase 2: User Story 1 - HTTP/2 media (P1)

- [x] T005 [US1] Packet reader and reply encoder for the three transports in `tg-ws-proxy/src/h2media.rs`, with tests
- [x] T006 [US1] Lane: one HTTP/2 connection per host, `HEAD /api` preflight, request limits, cooldown
- [x] T007 [US1] Channel: upload, download, transport errors, polling replays
- [x] T008 [US1] Route media through HTTP/2 before the Cloudflare WebSocket in `relay.rs`; `--no-h2`
- [x] T009 [US1] Check DC1, DC3, DC5 media with `tg-probe` on all transports (SC-001)

## Phase 3: User Story 2 - Cloudflare Worker (P2)

- [x] T010 [US2] Worker connect, cooldowns (429 until UTC midnight, 60 s otherwise) in `tg-ws-proxy/src/cfworker.rs`, with tests
- [x] T011 [US2] One ready Worker WebSocket per DC without a direct target, replaced after 100 s
- [x] T012 [US2] Try the Worker first in `relay.rs`; `--cfproxy-worker-domain`
- [x] T013 [US2] Check the route against a local stand-in Worker (no real Worker deployed yet)

## Phase 4: User Story 3 - Fake TLS (P3)

- [x] T014 [US3] ClientHello check, replay cache, ServerHello in `tg-ws-proxy/src/faketls.rs`, with tests
- [x] T015 [US3] TLS record stream (AsyncRead/AsyncWrite)
- [x] T016 [US3] Masking relay and HTTP 301; profile probe of the masking site
- [x] T017 [US3] `--fake-tls-domain` and the `ee` link in `main.rs`
- [x] T018 [US3] `ee` secrets in `tg-ws-proxy/src/bin/probe.rs`; check SC-002

## Phase 5: User Story 4 - OpenWrt and LuCI (P2)

- [x] T019 [US4] New UCI options and flags in `openwrt/files/etc/config/tg-ws-proxy` and `etc/init.d/tg-ws-proxy`; `ee` link in `link`
- [x] T020 [US4] New fields and `ee` link on the LuCI page
- [x] T021 [US4] Check install, flags and link in the OpenWrt 25.12 container

## Phase 6: Polish

- [x] T022 Regression: SC-003 with `--no-h2`, `cargo test`, aarch64 build size
- [x] T023 Update `tg-ws-proxy/README.md` (routes, settings, differences from upstream, what was tested)
- [x] T024 Update baseline 04, 05, 06 (FR-012) and run `python tools/validate.py`

## Dependencies

T001-T004 first. US1, US2 and US3 are independent of each other after that. US4 needs the flags from
T008, T012 and T017. Polish last.
