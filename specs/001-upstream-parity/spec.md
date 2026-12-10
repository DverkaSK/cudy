# Feature Specification: tg-ws-proxy upstream parity

> **Closed 2026-12-10.** The port this spec covered (`tg-ws-proxy/`) was removed: the router runs tg-ws-proxy-rs instead (`baseline/04-tg-ws-proxy.xml` D-RS). The code is in git history, last in commit 257f77d.

**Feature Branch**: `001-upstream-parity`

**Created**: 2026-12-09

**Status**: Superseded as the router's proxy by valnesfjord/tg-ws-proxy-rs (`baseline/04-tg-ws-proxy.xml#D-RS`); this port stays as the yardstick for the device comparison (T-RS-DEVICE) and the source of pull requests. Code complete, awaiting acceptance on the router (checked on a development machine and in an OpenWrt 25.12 x86-64 container only; the constitution counts router work as done only on the real device)

**Input**: User description: "Continue the tg-ws-proxy port by the specs: Cloudflare Worker and HTTP/2 media
routes, fake TLS (ee secrets), and everything else needed for the proxy to work in full. Bring the baseline in
line with what is already built."

Baseline items this feature relies on and changes: `04-tg-ws-proxy.xml#D-RUST` (the deferred alternative
"Port fake TLS, PROXY protocol, the Cloudflare Worker and HTTP/2 media fallbacks"), `04-tg-ws-proxy.xml#F-PORT-WORKS`,
`04-tg-ws-proxy.xml#D-SERVICE`, `05-telegram-transparent.xml#D-TRANSPARENT`, `06-luci-and-upgrades.xml#D-LUCI-APP`,
`06-luci-and-upgrades.xml#D-SURVIVE-UPGRADE`. Upstream reference: Flowseal/tg-ws-proxy `3fc8b9e`, which is
still the newest upstream commit on 2026-12-09.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Media keeps loading when Cloudflare WebSockets struggle (Priority: P1)

Photos, videos and files come from media connections. For DC1, DC3 and DC5 those already go through the
Cloudflare-proxied domains over WebSocket. Upstream also carries media over HTTP/2 to the same domains, many
media connections on one TLS connection, and prefers it for media. The port should do the same, so media
loads the way it does with upstream.

**Why this priority**: Media is the heaviest and most visible part of Telegram. The HTTP/2 route is
upstream's default for it.

**Independent Test**: Run the proxy with the default settings and send a media `req_pq_multi` for DC1 with
`tg-probe --dc -1`. The log shows the HTTP/2 route and `tg-probe` gets `resPQ`.

**Acceptance Scenarios**:

1. **Given** the default settings, **When** a client opens a media connection to DC1, DC3 or DC5, **Then**
   the proxy carries it over HTTP/2 to `kws{N}.<cf domain>/api` and Telegram answers.
2. **Given** HTTP/2 to every Cloudflare domain fails, **When** a media connection arrives, **Then** the proxy
   falls back to the Cloudflare WebSocket route, as before.
3. **Given** `--no-h2`, **When** a media connection arrives, **Then** HTTP/2 is not used.

---

### User Story 2 - Own Cloudflare Worker as a route (Priority: P2)

The owner can deploy a Cloudflare Worker (upstream `docs/RU/CfWorker.md`) and give its domain to the proxy.
The proxy then tries the Worker first for DCs without a direct WebSocket, before the shared Cloudflare
domains and TCP.

**Why this priority**: It is the owner's own route, independent of upstream's shared domains, and it is the
first fallback upstream tries.

**Independent Test**: With a deployed Worker, run the proxy with `--cfproxy-worker-domain` and send
`tg-probe --dc 1`. Without one, unit tests check the request the proxy builds and the failure cooldowns.

**Acceptance Scenarios**:

1. **Given** a Worker domain, **When** a client connects to a DC without a direct WebSocket, **Then** the proxy
   opens `wss://<worker>/apiws?dst=<DC IP>&dc=<N>` and relays through it.
2. **Given** the Worker answers HTTP 429 (daily limit of the free plan), **When** it is tried, **Then** it is
   skipped until the next UTC midnight and the other routes are used.
3. **Given** the Worker times out or answers 5xx, **Then** it is skipped for 60 seconds.

---

### User Story 3 - Fake TLS (ee secrets) (Priority: P3)

The owner can set a masking domain. Clients then use an `ee` link, and their connection to the router looks
like TLS to that domain. Connections that fail the check are passed to the real masking site, so a prober
sees an ordinary web server.

**Why this priority**: Not needed on the LAN, where no DPI sits between phone and router. It keeps parity with
upstream and makes the port usable when the proxy is reachable from outside.

**Independent Test**: Run the proxy with `--fake-tls-domain example.com` and send `tg-probe` with the `ee`
secret. It gets `resPQ`. A `dd` client and a plain HTTPS client are both sent to the masking site.

**Acceptance Scenarios**:

1. **Given** a masking domain, **When** a client sends a ClientHello signed with the secret, **Then** the proxy
   answers with a ServerHello the client accepts, and MTProto flows inside TLS records.
2. **Given** a masking domain, **When** a ClientHello fails the check or is replayed, **Then** the connection
   is relayed to the masking domain on port 443.
3. **Given** a masking domain, **When** the first byte is not a TLS handshake, **Then** the client gets an
   HTTP 301 to `https://<domain>/`.
4. **Given** a masking domain, **Then** the start log, `/etc/init.d/tg-ws-proxy link` and the LuCI page show
   the `ee` link.

---

### User Story 4 - Everything is set from LuCI and survives restarts (Priority: P2)

Each new option has a UCI setting, a field on the LuCI page and a flag passed by the init script.

**Independent Test**: On OpenWrt, set the options in `/etc/config/tg-ws-proxy` and check `ps` and the log.

**Acceptance Scenarios**:

1. **Given** `list cfproxy_worker_domain`, `option h2_media '0'` or `option fake_tls_domain`, **When** the
   service starts, **Then** the matching flags are passed.

---

### Edge Cases

- HTTP/2 stream limit reached on a lane: new uploads wait, bounded by the request timeout.
- Telegram replies `-404` or the Cloudflare edge answers 403/404/429/444 on HTTP/2: the client gets the
  4-byte MTProto transport error, as with a direct connection.
- An HTTP/2 response is not a whole number of 4-byte words, is HTML, or exceeds 4 MiB: the channel closes.
- A media connection waits for server data and sends nothing (downloads after one request): the proxy polls
  by replaying the last encrypted packet, as upstream does, at most 3 times per packet and only within 30 s.
- Fake TLS ClientHello with a timestamp more than 120 s off: refused (sent to the masking site).
- The masking domain resolves to the proxy itself: the profile probe fails at start and random record sizes
  are used.
- Test DCs never use the Worker or HTTP/2, as upstream.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: WHEN a media connection to DC1-5 or DC203 has no direct WebSocket, and the Cloudflare route is
  on, TLS is allowed and HTTP/2 media is on, THE PROXY SHALL carry it over HTTP/2 POST requests to
  `https://kws{N}.<cf domain>/api`, one MTProto packet per request, before trying the Cloudflare WebSocket.
- **FR-002**: THE PROXY SHALL share one HTTP/2 connection per Cloudflare host among all media connections
  (at most 64 requests in flight per host and 8 per client connection) and check a new host with
  `HEAD /api` first.
- **FR-003**: IF an HTTP/2 host fails, THEN THE PROXY SHALL skip it for 30 s, and IF HTTP/2 setup for a DC
  takes more than 8 s, THEN THE PROXY SHALL use the WebSocket route for that DC for 30 s.
- **FR-004**: WHILE an HTTP/2 media connection has no request waiting for an answer, THE PROXY SHALL poll by
  replaying the last encrypted packet after 1 s of silence, up to 3 times per packet and for at most 30 s
  after it was sent.
- **FR-005**: WHERE Worker domains are configured, THE PROXY SHALL try them first for DCs with a known IP,
  through `/apiws?dst=<IP>&dc=<N>`, keep one ready WebSocket per DC without a direct target, and
  rest a Worker until the next UTC midnight after HTTP 429 and for 60 s after a timeout, a network error or 5xx.
- **FR-006**: WHERE a fake TLS domain is set, THE PROXY SHALL accept only ClientHellos whose random is the
  HMAC-SHA256 of the hello under the secret with a timestamp within 120 s, refuse replays for 241 s, answer
  with ServerHello + ChangeCipherSpec + one ApplicationData record signed the same way, and carry MTProto in
  TLS ApplicationData records.
- **FR-007**: WHERE a fake TLS domain is set, THE PROXY SHALL relay connections that fail the check to the
  domain on port 443 and answer non-TLS connections with HTTP 301 to the domain.
- **FR-008**: WHERE a fake TLS domain is set, THE PROXY SHALL size its ApplicationData record like the masking
  site's first encrypted record, measured once at start, or pick 64-160 bytes if that fails.
- **FR-009**: THE PROXY SHALL print the `ee<secret><domain hex>` link when fake TLS is on, and the `dd` link
  otherwise.
- **FR-010**: THE OpenWrt service SHALL expose `cfproxy_worker_domain` (list), `h2_media` (default 1) and
  `fake_tls_domain` (default empty) in UCI and LuCI, and the `link` command SHALL print the link clients need.
- **FR-011**: `tg-probe` SHALL accept `ee` secrets and speak fake TLS, so the whole path can be checked.
- **FR-012**: The baseline SHALL describe what is built: the Rust port, its service name `tg-ws-proxy`, its
  LuCI page, transparent mode and how they survive sysupgrade.

### Key Entities

- **H2 lane**: one HTTP/2 connection to a Cloudflare host `kws{N}.<domain>`, shared by media connections.
- **H2 channel**: one client media connection on a lane, with its in-flight requests and replay history.
- **Worker pool**: at most one ready Worker WebSocket per DC, replaced after 100 s.
- **Replay cache**: client randoms of accepted fake TLS hellos, kept 241 s, at most 65,536.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: `tg-probe --dc -1`, `--dc -3` and `--dc -5` get `resPQ` through the HTTP/2 route with default
  settings, on all three transports.
- **SC-002**: `tg-probe` with an `ee` secret gets `resPQ` through a proxy with fake TLS on; a `dd` probe to the
  same proxy gets no `resPQ`.
- **SC-003**: All earlier checks still pass: DC1-5 and DC203, regular and media, on all transports, with
  `--no-h2`.
- **SC-004**: `cargo test` passes, including new tests for HTTP/2 framing, the Worker request and cooldowns,
  and the fake TLS handshake in both directions.
- **SC-005**: `python tools/validate.py` passes.

## Assumptions

- PROXY protocol stays out of scope: it is for a proxy behind a load balancer, which the router is not. It
  remains a deferred alternative in `04-tg-ws-proxy.xml#D-RUST`.
- No Cloudflare Worker is deployed yet, so the Worker route is checked by unit tests and by a local stand-in
  server, not against Cloudflare.
- Fake TLS defaults to off: LAN clients keep using the `dd` link.
- Checks on the real WR3000U stay pending, as for the rest of the port (`04-tg-ws-proxy.xml#F-PORT-DEVICE`).
