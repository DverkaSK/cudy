# Data model: Device control page

## Device (merged at read time)

| Field | Source | Notes |
|---|---|---|
| `mac` | key everywhere | lower case, `aa:bb:cc:dd:ee:ff` |
| `name` | UCI `name`, else DHCP hostname, else `mac` | owner's value wins |
| `kind` | UCI `kind`, else guess (research R4) | `computer`, `laptop`, `phone`, `tablet`, `tv`, `console`, `iot`, `router`, `unknown` |
| `kind_guessed` | computed | true when `kind` is not set by the owner |
| `ipv4`, `ipv6[]` | leases, neighbour table | current addresses |
| `link` | hostapd clients | `wired`, `wifi-2g`, `wifi-5g` |
| `signal` | hostapd | dBm, Wi-Fi only |
| `online` | neighbour REACHABLE/DELAY/PROBE, or an AP client | |
| `online_since`, `last_seen`, `first_seen` | seen record | Unix time |
| `random_mac` | computed | locally administered bit (`first byte & 0x02`) |
| `vendor_class` | seen record | DHCP option 60, may be empty |
| `blocked` | UCI | |
| `limit_down`, `limit_up` | UCI | hundredths of MiB/s, integer; 0 or absent = no limit |
| `rate_down`, `rate_up` | live counters | bytes per second, from two samples |
| `today_down/up`, `month_down/up`, `days[30]` | usage file | bytes |

Validation: `limit_*` is an integer 1–100000 (0.01–1000 MiB/s); `name` up to 64 characters; `kind` one of the
list above. A device is "new" while it has no UCI section with a `name` or `kind`.

State: `online` ⇄ `offline` (from the sources); `allowed` ⇄ `blocked` (owner); `unlimited` ⇄ `limited` (owner).
"Forget" removes the UCI section and the seen and usage records; only allowed for offline devices.

## UCI `/etc/config/devicectl`

```text
config devicectl 'main'
	option enabled '1'

config device
	option mac 'aa:bb:cc:dd:ee:ff'
	option name 'Phone'
	option kind 'phone'
	option blocked '0'
	option limit_down '1'      # 0.01 MiB/s
	option limit_up '50'       # 0.50 MiB/s
```

Only devices the owner touched get a section. Example values only; no real addresses in git.

## Seen record `/etc/devicectl/seen.json`

`{ "<mac>": { "first": 0, "last": 0, "host": "", "vendor": "" } }`. Written by the DHCP hotplug handler into
`/tmp/devicectl/seen.json` and copied to flash by the hourly job and at shutdown.

## Usage record `/etc/devicectl/usage.json`

`{ "month": "2026-12", "day": "2026-12-10", "dev": { "<mac>": { "md": 0, "mu": 0, "dd": 0, "du": 0,
"days": [[d,u], … 30] } } }`. The minute collector adds counter deltas in `/tmp/devicectl/usage.json`; the
hourly job and shutdown copy it to flash. A new day shifts `days` and zeroes `dd/du`; a new month zeroes
`md/mu`. A counter lower than the last sample (reboot, table reload) is taken as a restart from zero.
