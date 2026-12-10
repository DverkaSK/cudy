Title: OpenWrt: survive sysupgrade, keep the pool warm, harden inbound FakeTLS

## What

Three independent fixes found while running 2.8.2 on a Cudy WR3000U (OpenWrt 25.12.6, aarch64) in transparent mode. One commit each, plus one version bump with the release notes, so they can be read (or dropped) one at a time.

1. **`/lib/upgrade/keep.d/luci-app-tg-ws-proxy-rs`**. It lists the binary, the init script and its `rc.d` links, the jail capabilities and the LuCI files, so `sysupgrade` keeps the proxy and not only `/etc/config/tg-ws-proxy-rs`.
2. **Pool renewal**. A warm bucket schedules its own refill one second after its connections reach `pool_max_age`, instead of waiting for a client to take one.
3. **Inbound FakeTLS** (`--listen-faketls-domain`):
   - a ClientHello must be signed within ±120 s of the proxy's clock;
   - its client random must not have been seen in the last 241 s (a bounded cache of 65 536 entries);
   - a hello that fails any check (HMAC, SNI, time, replay) is relayed to the real site of the FakeTLS domain on port 443 through `OutboundConnector`, bytes already read included, instead of being closed.

## Why

1. After a sysupgrade the settings survived but the proxy did not, so Telegram stopped working until someone reinstalled it by hand.
2. After about a minute of idle, every pooled connection had expired, so the next request to a DC dialled from scratch. Measured on the router after 30 minutes idle: DC2 took 2435 ms on that cold dial, against 52–80 ms from the pool.
3. Before this, a FakeTLS listener accepted a replayed hello (as long as the HMAC matched), and it cut off anyone without the secret. That cut-off was an easy fingerprint for active probing.

## Checked on the router

| Fix | What I did | Result |
|---|---|---|
| 1 | Ran `sysupgrade -l` | All the files are listed. A real sysupgrade is not done yet. |
| 2 | Measured the first request to each DC after 150 s idle | Each was a `pool hit`: DC2 70 ms, DC4 55 ms, DC2 media 61 ms, DC4 media 62 ms. |
| 3 | Ran a second instance on `127.0.0.1:1550` with `--listen-faketls-domain ya.ru` | A valid `ee` client got `resPQ` from DC2 in 84 ms (stock build: 63 ms). `curl` to the proxy port got ya.ru's own certificate and its HTTP 302. A client with a wrong secret was handed over to ya.ru. |

Notes on the checks:
- **Fix 1:** the feed packages the service needs (`procd-ujail`; for transparent mode also `ip-full` and `kmod-nft-tproxy`) are still not kept. The release note says so.
- **Fix 3:** the time window and the replay cache are covered by unit tests only.

## Tests

`cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` are clean, and `openwrt/tests/run.sh` and `shellcheck` pass.

New tests:
- `openwrt/tests/test-package.sh`: the keep.d file is packaged.
- `src/pool/tests.rs`:
  - `a_warm_bucket_is_refilled_once_its_connections_expire`;
  - `a_pool_of_size_zero_is_never_renewed`.
- `tests/faketls.rs`:
  - the timestamp round trip;
  - the ±120 s window;
  - the replay cache window and its eviction;
  - masking, which relays both the hello and the rest of the stream to the site.

One existing test changed meaning. `inbound_faketls_rejects_a_client_hello_for_another_hostname` asserted that an SNI mismatch makes no outbound connection. It is now `inbound_faketls_masks_a_client_hello_for_another_hostname`: the only outbound connection goes to the configured FakeTLS domain, `CONNECT example.com:443`, never to Telegram.

`proxy::tests::a_pinned_ladder_re_probes_a_cooled_dc_ip_when_every_rung_fails` fails for me (Docker, `rust:1.98`, x86_64) on unmodified `main` too, so it is not from this PR.

## Costs

- **Fix 2:** one new WebSocket per pooled slot every 55 s while idle. Nothing is scheduled with `--pool-size 0`.
- **Fix 3:** a FakeTLS client whose clock is more than two minutes off can no longer connect, and every rejected hello costs one outbound connection.
