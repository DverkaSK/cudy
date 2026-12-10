# luci-app-devicectl

The **Devices** page for LuCI on OpenWrt 25.12 (spec: `specs/002-device-control`, baseline: `baseline/09-devices.xml`).

- Every device on the home network: name, kind, online state, address, Wi-Fi band and signal.
- Rename a device and set its kind; remove offline devices from the list.
- **Block internet** for a device. It stays on the home network and can still open the router's pages.
- **Speed limit** per device, download and upload apart, from 0.01 to 1000 MiB/s.
- Live speed on every card, and traffic for today, this month and the last 30 days.

## How it works

| Part | Where |
|---|---|
| Page | `htdocs/luci-static/resources/view/devicectl/devices.js`, `devicectl/*.js`, `devicectl/devicectl.css` |
| RPC object `luci.devicectl` (`list`, `counters`, `set`, `forget`) | `root/usr/share/rpcd/ucode/devicectl` |
| Device discovery, kind guess | `root/usr/share/ucode/devicectl/discover.uc`, `kind.uc` |
| Blocks, limits, counters (nft netdev table and tc on `br-lan`) | `root/usr/share/ucode/devicectl/apply.uc` |
| Traffic totals | `root/usr/share/ucode/devicectl/usage.uc` |
| Service: applies rules at boot, counts every minute, saves hourly | `root/etc/init.d/devicectl`, `root/usr/libexec/devicectl` |

Settings are in `/etc/config/devicectl`. The device records and totals are kept in `/tmp/devicectl` and saved to
`/etc/devicectl` hourly and at shutdown. Both survive a sysupgrade (`/lib/upgrade/keep.d/devicectl`).

Hardware flow offloading must stay off: offloaded traffic skips the shaper and the counters.

## Install

From a computer with SSH access to the router (`cudy` here):

```sh
tar cf - root htdocs theme install.sh | ssh cudy 'rm -rf /tmp/dc && mkdir /tmp/dc && cd /tmp/dc && tar xf - && sh install.sh'
```

The installer:

- adds `kmod-nft-netdev`, `kmod-sched-core`, `kmod-sched-flower`, `kmod-sched-cake`, `kmod-ifb` and `tc-tiny` if they are missing (this does not interrupt the network);
- copies the files;
- adds the menu icon to the Outline theme;
- starts the service.

To uninstall, run `sh install.sh remove`. Your settings are kept.

## Tests

- `tests/run.sh` (on the router): unit tests for the kind guess and the usage totals.
- `tests/ui/` (Playwright, from a computer): layout in dark and light themes on desktop and phone, plus the rename, block, limit and live-speed flows. See `tests/ui/README.md`.

## Credits

- The page layout follows the people and device views of [luci-app-dawnline](https://github.com/tickcount/luci-app-dawnline) (MIT).
- The icons are from [Lucide](https://lucide.dev) v1.16.0 (ISC).
