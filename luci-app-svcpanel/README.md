# luci-app-svcpanel

The **Services** panel and the **Internet monitor** for LuCI on OpenWrt 25.12 (spec: `specs/003-services-panel`, baseline: `baseline/10-services.xml`).

- **Services:** a card for each feature of this router (zapret2, the Telegram proxy, the internet monitor), laid out like the Devices page. A card shows the state, memory and CPU, and has the theme's on/off switch, which also decides whether the feature starts at boot. Click the card to open the service's page.
- **zapret2:** HTTPS strategies that worked on this ISP, plus a custom editor. Applying one restarts zapret2, and it rolls back by itself if zapret2 does not start. There is a check of blocked sites from the router, and a log window (the auto list and the system log).
- **Telegram proxy:** the card opens the proxy's own page (`luci-app-tg-ws-proxy-rs`), with its settings and log.
- **VPN:** where Nikki (Mihomo) is installed. Shows the server in use and how it was chosen, the devices that use the VPN, the subscription (traffic, expiry, last refresh and check) and every server with its delay; "Use" picks a server by hand, "Back to automatic" undoes it. Details in `baseline/08-vpn.xml`.
- **netmon (internet monitor):** checks ten stages every 30 s, from the home network to Telegram, and names the first one that fails. It also shows a 24-hour history and a list of failures, each with a traffic dump. A rolling `.pcap` of the WAN port can be downloaded for the last 5 or 15 minutes, or all of it.

Core services (DNS, firewall, network, SSH, web server) are never on the panel.

## Logs

The owner does not want logs to pile up (2026-12-10):
- The system log is a 128 KiB ring in RAM. New lines push out the oldest, and a reboot clears it.
- netmon's history covers 24 hours, the dump ring is 16 MiB, it keeps 3 failure dumps, and a download is deleted after 2 minutes.
- Log files that services keep on flash are cleaned hourly by cron (`/usr/libexec/svcpanel-logclean`). Today that is zapret2's auto list log. Lines older than 3 days go, and at most 2000 lines stay; both limits are set in `/etc/config/svcpanel`, section `logs`. To see what would go without deleting anything, run `svcpanel-logclean -n`.

## Install

```sh
tar cf - root htdocs install.sh | ssh cudy 'rm -rf /tmp/sp && mkdir /tmp/sp && cd /tmp/sp && tar xf - && sh install.sh'
```

The installer:
- adds `tcpdump-mini` and `curl`;
- copies the files and starts `netmon`;
- patches the Outline theme so that clicking "Services" in the top bar opens the panel.

To uninstall, run `sh install.sh remove`.

## VPN

The installer copies the profile `root/usr/share/svcpanel/vpn/home.yaml` to `/etc/nikki/profiles/home.yaml` and adds two cron jobs:
- `vpn-refresh sub` at `svcpanel.vpn.refresh_at` (03:00): downloads the subscription, URL-tests every server in a temporary Mihomo, and swaps the list in only if some server answers;
- `vpn-refresh scan` every `svcpanel.vpn.scan_every` minutes (60): URL-tests every server of the live list.

The subscription link is a secret. Set it on the router only:

```sh
uci set svcpanel.vpn.sub_url='YOUR_SUBSCRIPTION_URL'; uci commit svcpanel
/usr/libexec/vpn-refresh sub
```

## Monitor settings

The settings are in `/etc/config/netmon`:
- interval;
- test addresses;
- the dump: the interface, bytes per packet (256 or 65535) and the ring size (4 × 4 MiB in RAM by default; downloads are deleted 2 minutes after they are made).

The dump stays in RAM and is lost on reboot. The failure list is kept in `/etc/netmon`.

## Tests

See `tests/ui/README.md`.
