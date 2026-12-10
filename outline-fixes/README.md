# outline-fixes

Small CSS fixes for LuCI's own pages in the Outline theme (`luci-theme-outline/`, upstream tickcount/luci-theme-outline). `install.sh` appends `fixes.css` to the theme's `main.css` between markers, replacing an earlier copy:

```sh
tar cf - fixes.css install.sh | ssh cudy 'mkdir -p /tmp/of && cd /tmp/of && tar xf - && sh install.sh'
```

To undo, run `sh install.sh remove`. A theme update replaces `main.css`, so run the installer again after one. Each fix is a candidate for the upstream theme.

- **Associated Stations** (Status → Overview, Network → Wireless). The "RX Rate / TX Rate" column was squeezed until "Mbit/s" split in the middle, and the table ran past its card. Now each column keeps a sensible width, and the long host address (IPv4 and IPv6) is what wraps. Checked with Playwright at 1000, 1366 and 390 px on 2026-12-10.
