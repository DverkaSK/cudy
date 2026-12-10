# Contract: `luci.devicectl` ubus object

Served by `/usr/share/rpcd/ucode/devicectl.uc`; allowed for the LuCI admin session through
`/usr/share/rpcd/acl.d/luci-app-devicectl.json` (read: `list`, `counters`; write: `set`, `forget`).

| Method | Arguments | Returns |
|---|---|---|
| `list` | none | `{ devices: [Device…], now }` — every field of the Device table in `data-model.md` |
| `counters` | none | `{ now, dev: { <mac>: [down_bytes, up_bytes] } }` — raw live counters; the page computes rates from two calls |
| `set` | `{ mac, name?, kind?, blocked?, limit_down?, limit_up? }` | `{ ok, device }` or `{ error }`; applies at once (nft set, `tc` class) and commits UCI |
| `forget` | `{ mac }` | `{ ok }`; refused with `{ error: "online" }` for an online device |

Errors: `{ error: "<code>", message }` with codes `bad_mac`, `bad_value`, `online`, `apply_failed`. On
`apply_failed` UCI is rolled back so the page and the router agree (spec edge case "change fails").

Boot and changes outside the page: `/etc/init.d/devicectl start|reload` builds the nft table and the `tc` tree
from UCI; `set` does the same for one device only.

## Menu

`/usr/share/luci/menu.d/luci-app-devicectl.json`: node `admin/devices`, title "Devices", order 15, view
`devicectl/devices`; ACL `luci-app-devicectl`.
