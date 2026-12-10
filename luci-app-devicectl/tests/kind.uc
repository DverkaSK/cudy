// Kind guess and random-address fixtures. Run: tests/run.sh
'use strict';

import { guess, random_mac } from 'devicectl.kind';

const cases = [
	[ { vendor_class: 'android-dhcp-14' }, 'phone' ],
	[ { vendor_class: 'MSFT 5.0' }, 'computer' ],
	[ { hostname: 'DESKTOP-ABC1234' }, 'computer' ],
	[ { hostname: 'LAPTOP-XYZ' }, 'laptop' ],
	[ { hostname: 'iPhone' }, 'phone' ],
	[ { hostname: 'S25-example-owner' }, 'phone' ],
	[ { hostname: 'Living-Room-TV' }, 'tv' ],
	[ { hostname: 'Chromecast' }, 'tv' ],
	[ { hostname: 'iPad' }, 'tablet' ],
	[ { hostname: 'PS5-123' }, 'console' ],
	[ { hostname: 'ESP_3A1B2C' }, 'iot' ],
	[ { vendor_class: 'MSFT 5.0', hostname: 'iPhone' }, 'computer' ],
	[ {}, 'unknown' ],
	[ { hostname: '*' }, 'unknown' ]
];

let failed = 0;
for (let c in cases) {
	const got = guess(c[0]);
	if (got != c[1]) {
		warn(sprintf('kind: %J -> %s, want %s\n', c[0], got, c[1]));
		failed++;
	}
}

const macs = [ [ '92:00:00:00:00:01', true ], [ '02:00:00:00:00:01', true ], [ '00:11:22:33:44:55', false ],
	[ '2c:00:00:00:00:01', false ], [ '', false ] ];
for (let m in macs)
	if (random_mac(m[0]) != m[1]) {
		warn(sprintf('random_mac(%s) = %s, want %s\n', m[0], random_mac(m[0]), m[1]));
		failed++;
	}

if (failed)
	exit(1);
print('PASS: kind\n');
