# tg-ws-proxy for OpenWrt

> **Superseded.** The router will run [valnesfjord/tg-ws-proxy-rs](https://github.com/valnesfjord/tg-ws-proxy-rs), a maintained Rust port that does more. This port stays as the yardstick for the comparison on the router and as the source of pull requests to it (fake TLS hardening, keeping the binary across sysupgrade). See `baseline/04-tg-ws-proxy.xml` D-RS.

Telegram for every device at home, set up once on the router.

This is a Rust port of [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy),
packaged for OpenWrt. The router runs an MTProto proxy. Phones and computers on the home
network connect to it, and the router talks to Telegram over a TLS WebSocket, the same way
Telegram Web does. DPI that breaks plain MTProto connections does not see MTProto there.

What you get on the router:

- `tg-ws-proxy`: one static binary, under 3 MB, with no Python or other packages needed.
- A procd service. It starts at boot, restarts if it crashes, and listens on the LAN address only.
- A settings page in LuCI under Services → Telegram proxy, with the status and the link for clients.
- Transparent mode (experimental). Devices need no proxy setting at all.
- Files kept across firmware upgrades (sysupgrade).
- `tg-probe`, a check that Telegram really answers through the proxy.

Made for the Cudy WR3000U (MediaTek MT7981B, `aarch64_cortex-a53`). It works the same on any
64-bit ARM or x86_64 OpenWrt router.

## How traffic goes

| Telegram DC | Route, in the order tried |
|---|---|
| 2, 4 | WebSocket straight to Telegram (`kws2/kws4.web.telegram.org` at 149.154.167.220) |
| any, if you set one | your own Cloudflare Worker (`cfproxy_worker_domain`) |
| 1, 3, 5, 203, media | HTTP/2 to the Cloudflare-proxied domains, many connections on one |
| 1, 3, 5, 203 | WebSocket through the Cloudflare-proxied domains (upstream's list, refreshed hourly) |
| any, if the above fail | plain TCP to the DC (helps only where MTProto itself is not blocked) |

Media over HTTP/2 is upstream's default for photos and videos: every packet goes as one HTTP
request to `kws{N}.<domain>/api`, and all media connections to a domain share one TLS
connection. If HTTP/2 fails, the same connection goes over WebSocket instead.

For DC2 and DC4 the proxy keeps a few WebSockets open in advance, so a new connection starts
without a TLS handshake. If the telegram.org name in TLS is filtered, it retries with a
neutral SNI and still checks Telegram's certificate.

Messages stay end-to-end between the app and Telegram. The proxy only removes and re-adds the
outer transport obfuscation. It never has the keys to read messages.

Calls do not go through an MTProto proxy (Telegram sends calls only through SOCKS5).

## Install on the router

You need Docker on the computer for the build, and SSH access to the router.

### 1. Build

```sh
./package.sh            # dist/tg-ws-proxy-aarch64.tar.gz (Cudy WR3000U)
./package.sh x86_64     # dist/tg-ws-proxy-x86_64.tar.gz
```

On Windows, run it from Git Bash. The build runs in a Docker image with the musl
cross-compiler, so nothing else needs to be installed.

### 2. Copy and install

```sh
scp -O dist/tg-ws-proxy-aarch64.tar.gz root@192.168.1.1:/tmp/
ssh root@192.168.1.1 "cd /tmp && tar xzf tg-ws-proxy-aarch64.tar.gz && sh tg-ws-proxy-aarch64/install.sh"
```

`-O` is needed because OpenWrt's SSH server has no SFTP. The installer checks that the binary
matches the router, puts the files in place, enables and starts the service and prints the link:

```
tg://proxy?server=192.168.1.1&port=1443&secret=dd<32 hex characters>
```

Running the installer again updates the program and keeps your settings and secret.

### 3. Connect Telegram

Send the link to yourself in Saved Messages on each device and tap it, then tap Connect.
Or add the proxy by hand:

- Android: Settings → Data and Storage → Proxy Settings → Add Proxy → MTProto
- iOS: Settings → Data and Storage → Proxy → Add Proxy → MTProto
- Desktop: Settings → Advanced → Connection type → Use custom proxy → MTProto

Server is the router's LAN address, port `1443`, secret `dd` followed by the 32 hex characters.
The link is also on the LuCI page, and `/etc/init.d/tg-ws-proxy link` prints it.

Away from home the proxy is unreachable. Turn it off with the shield icon at the top of the chat
list, or use transparent mode, which needs no setting on the device.

## Settings

In LuCI (Services → Telegram proxy) or in `/etc/config/tg-ws-proxy`:

| Option | Default | Meaning |
|---|---|---|
| `enabled` | `1` | `0` stops the service |
| `listen` | LAN address | address clients connect to |
| `port` | `1443` | port clients connect to |
| `secret` | generated once | 32 hex characters; changing it means updating every device |
| `pool_size` | `4` | pre-opened WebSockets per DC |
| `cfproxy` | `1` | Cloudflare route for DC1, DC3, DC5 |
| `cfproxy_domain` | upstream list | your own Cloudflare-proxied domains (list) |
| `h2_media` | `1` | media for DC1, DC3, DC5 over HTTP/2 (needs `cfproxy`) |
| `cfproxy_worker_domain` | none | your own Cloudflare Worker (list), tried before the other fallbacks |
| `fake_tls_domain` | empty | fake TLS: clients use an `ee` link, see below |
| `tcp_fallback` | `1` | plain TCP as the last resort |
| `dc_ip` | `2:149.154.167.220`, `4:149.154.167.220` | direct WebSocket targets, `DC:IP` (list) |
| `transparent` | `0` | transparent mode |
| `transparent_port` | `1444` | internal port for transparent mode |
| `block_ipv6` | `1` | with transparent mode, refuse Telegram over IPv6 so devices use IPv4 |
| `verbose` | `0` | debug log |

After editing the file: `/etc/init.d/tg-ws-proxy restart`. LuCI applies changes itself.

If photos and videos do not load, upstream advises keeping only `4:149.154.167.220` in `dc_ip`,
or clearing it.

## Your own Cloudflare Worker

Upstream describes how to deploy a free Cloudflare Worker that relays to Telegram
([docs/RU/CfWorker.md](https://github.com/Flowseal/tg-ws-proxy/blob/main/docs/RU/CfWorker.md)).
Put its domain in `cfproxy_worker_domain` (or `--cfproxy-worker-domain`). The proxy then tries it
first for every DC, keeps one ready connection for DC1, DC3, DC5 and DC203, and stops using it:

- until 00:00 UTC after HTTP 429, which is how the free plan reports its daily limit;
- for 60 seconds after a timeout, a network error or HTTP 5xx.

## Fake TLS

With `fake_tls_domain` set (for example `example.com`), clients connect with an `ee` link and their
traffic looks like TLS to that site. Connections without the secret are passed to the real site, so
a scanner sees an ordinary web server; plain HTTP gets a redirect to it.

- `dd` links stop working while fake TLS is on. Give every device the new link: the LuCI page and
  `/etc/init.d/tg-ws-proxy link` show it.
- Inside the home network there is no DPI between the phone and the router, so this is only useful
  if the proxy is reachable from outside.
- At start the proxy looks at the site's first encrypted record and makes its own the same size.

## Transparent mode

With `transparent` on, the router catches connections from the LAN to Telegram's networks
(the list at <https://core.telegram.org/resources/cidr.txt>, TCP ports 80, 443 and 5222) and sends
them through the proxy. Devices use Telegram as if nothing were set up.

- The proxy reads the DC from the connection header, or from the destination address if the header has none.
- Anything it cannot recognise goes to the original address unchanged.
- It handles IPv4 only. `block_ipv6` makes devices fall back from IPv6 to IPv4 for Telegram.
- The firewall rules live in their own nft table, `inet tgws`. It is created on start, removed on
  stop, and left alone by firewall reloads.

This mode was checked with `tg-probe` from a client on the LAN side of OpenWrt, not yet with the
Telegram apps themselves. That is why it is off by default.

## Check that it works

On the router:

```sh
logread -e tg-ws-proxy                 # one line per connection, with the route taken
tg-probe --server 192.168.1.1:1443 --secret "$(uci get tg-ws-proxy.main.secret)" --dc 2
tg-probe --server 192.168.1.1:1443 --secret "$(uci get tg-ws-proxy.main.secret)" --dc 1
```

`tg-probe` connects the way a Telegram client does, sends the first request of a login and waits
for Telegram's answer. `OK: resPQ from DC2 ... in 70 ms` means the whole path works. `--dc -2`
checks a media connection; `--proto abridged|intermediate|padded` picks the transport.

Every 5 minutes the log also gets a line with counters: connections by route and traffic.

## Firmware upgrades

sysupgrade keeps `/etc/config`, so the settings and the secret survive. The program files are
listed in `/lib/upgrade/keep.d/tg-ws-proxy`, so they survive too. Nothing needs reinstalling after
an upgrade. Untick "Keep settings" only if you mean to reinstall.

## Remove

```sh
sh /tmp/tg-ws-proxy-aarch64/install.sh uninstall
```

This keeps `/etc/config/tg-ws-proxy`. Delete it by hand if you are done with the proxy.

## Running it elsewhere

The binary also runs on any Linux, Windows or macOS:

```sh
cargo build --release
./target/release/tg-ws-proxy --host 127.0.0.1 --port 1443 --secret <32 hex>
./target/release/tg-ws-proxy --help
```

Without `--secret` it makes a random one on every start. `--gen-secret` prints a new secret and
exits. Transparent mode needs Linux.

## Differences from upstream

Ported: the MTProto proxy with dd and ee (fake TLS) secrets on the abridged, intermediate and
padded transports, the WebSocket pool, packet splitting into WebSocket messages, domain fronting,
the Cloudflare route with the hourly domain list refresh, HTTP/2 for media over Cloudflare, the
Cloudflare Worker route with its pool and limits, the TCP fallback, and test DCs.

Simplified: HTTP/2 polling replays only the newest packet of a connection (upstream keeps the last 16)
and has no debug tracing.

Not ported: the PROXY protocol, which is for a proxy behind a load balancer.

Added: transparent mode, the OpenWrt service, the LuCI page and `tg-probe`.

## What was tested

- Unit tests: `cargo test`. Tests that need the internet: `cargo test -- --ignored`.
- Through the proxy, Telegram answered on DC1–5 and DC203, regular and media, on all three
  transports, and on test DC2. A wrong secret gets no answer.
- The aarch64 binary in an OpenWrt aarch64 container under qemu.
- On OpenWrt 25.12.6 (x86_64 container with procd):
  - install, the service and the generated secret;
  - a restart when the LAN comes back up;
  - transparent mode from a LAN client;
  - the port closed from WAN;
  - the LuCI page loading with its status and link;
  - the new options (`h2_media`, `cfproxy_worker_domain`, `fake_tls_domain`) reaching the command
    line, and `link` printing the `ee` link.
- HTTP/2 media: Telegram answered on DC1, DC3, DC5 and DC203 media over all three transports.
- Cloudflare Worker: against a local stand-in Worker, DC1, DC3, DC5 and DC203 answered through it,
  and after an HTTP 429 the proxy moved on to the Cloudflare domains until midnight UTC.
- Fake TLS: an `ee` client got answers; a `dd` client got none; a browser-like TLS client got the
  masking site's own page; plain HTTP got a redirect.
- Not yet tested: the real WR3000U, a real Cloudflare Worker, real Telegram apps in transparent
  mode and with fake TLS, and saving settings from LuCI.

## License

MIT, like upstream. See [LICENSE](LICENSE).
