# UI tests (Playwright)

Run before showing a page change to the owner.

```sh
npm install playwright            # once; uses the cached Chromium
SID=$(ssh root@192.168.1.1 sh -s < session.sh)
node layout.js "$SID" shots       # dark/light × desktop/phone: overlap, overflow, icons, console errors, screenshots
node rename.js "$SID" shots       # rename and re-kind a device, reload, revert
node control.js "$SID" shots      # block, limits and traffic chart on a throwaway test device; checks nft and tc over ssh
node rate.js "$SID" <this-pc-mac> # live speed on the card while this computer downloads
ssh root@192.168.1.1 "ubus call session destroy '{\"ubus_rpc_session\":\"$SID\"}'"
```

`rename.js` leaves a `config device` section with the original kind for the device it used; delete it
afterwards if the device should stay "new". Look at the screenshots in `shots/`, not only at the output.

`control.js` creates the device `02:00:5e:00:00:01`, which no real device uses, and removes it at the end, so
no real device loses its internet during the test.
