// Guess what kind of device a network client is (specs/002-device-control research R4).
// Order: DHCP vendor class, then hostname, then how it is connected. The owner's own
// choice is applied by the caller and always wins.

'use strict';

export const KINDS = [ 'computer', 'laptop', 'phone', 'tablet', 'tv', 'console', 'iot', 'router', 'unknown' ];

const VENDOR_RULES = [
	[ /^android-dhcp/i, 'phone' ],
	[ /^MSFT /, 'computer' ],
	[ /^dhcpcd.*Linux/i, 'computer' ],
	[ /^ubnt|^MikroTik|^Cisco|^OpenWrt/i, 'router' ],
	[ /Sony|Nintendo|Xbox|PlayStation/i, 'console' ],
	[ /^ESP|^espressif|^tasmota|^Shelly/i, 'iot' ]
];

const HOST_RULES = [
	[ /^(DESKTOP|PC|WORKSTATION)-|^DESKTOP|-PC$|-DESKTOP/i, 'computer' ],
	[ /^LAPTOP-|laptop|macbook|notebook|thinkpad/i, 'laptop' ],
	[ /iphone|android|galaxy|^S2[0-9]|^S1[0-9]|pixel|redmi|xiaomi|poco|oneplus|huawei|honor|realme|phone/i, 'phone' ],
	[ /ipad|tablet|galaxy-tab|^SM-T/i, 'tablet' ],
	[ /\btv\b|tv-|-tv|smarttv|bravia|webos|tizen|chromecast|androidtv|mibox|firetv|roku|appletv|apple-tv/i, 'tv' ],
	[ /playstation|^ps[345]|xbox|nintendo|switch|steamdeck/i, 'console' ],
	[ /^esp|tasmota|shelly|yeelight|tuya|^wlan0$|sonoff|camera|cam-|printer|^HP[0-9A-F]{6}|epson|brother/i, 'iot' ],
	[ /router|openwrt|keenetic|mikrotik|tp-link|archer|asus-rt/i, 'router' ]
];

function by_rules(rules, s) {
	if (!s)
		return null;
	for (let r in rules)
		if (match(s, r[0]))
			return r[1];
	return null;
}

/* dev: { vendor_class, hostname, link } -> one of KINDS */
export function guess(dev) {
	return by_rules(VENDOR_RULES, dev.vendor_class) || by_rules(HOST_RULES, dev.hostname) || 'unknown';
};

/* A locally administered address (bit 1 of the first byte): phones and laptops
   pick such random addresses per network for privacy. */
export function random_mac(mac) {
	if (!match(mac || '', /^[0-9a-fA-F]{2}:/))
		return false;
	return (hex(substr(mac, 0, 2)) & 2) == 2;
};
