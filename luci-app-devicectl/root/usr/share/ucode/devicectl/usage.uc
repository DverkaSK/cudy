// Per-device traffic totals (specs/002-device-control data-model.md, usage record).
//
// collect() runs every minute: it reads the live byte counters of the nft sets
// (devicectl.apply read_counters) and adds what grew since the last sample to
// today's, this month's and the 30-day totals in /tmp/devicectl/usage.json.
// A counter lower than the last sample (reboot, table reload) is taken as a
// restart from zero. The service copies the file to flash hourly and at stop.

'use strict';

import { read_counters } from 'devicectl.apply';
import { read_json, write_json } from 'devicectl.discover';

const FILE = 'usage.json';
const DAYS = 30;

function today() {
	const t = localtime(time());
	return sprintf('%04d-%02d-%02d', t.year, t.mon, t.mday);
}

function days_between(a, b) {
	const ta = timelocal({ year: +substr(a, 0, 4), mon: +substr(a, 5, 2), mday: +substr(a, 8, 2), hour: 12 });
	const tb = timelocal({ year: +substr(b, 0, 4), mon: +substr(b, 5, 2), mday: +substr(b, 8, 2), hour: 12 });
	return int((tb - ta + 43200) / 86400);
}

function load() {
	const u = read_json(FILE);
	if (type(u) != 'object' || type(u.dev) != 'object')
		return { day: today(), month: substr(today(), 0, 7), dev: {}, last: {} };
	u.last ??= {};
	return u;
}

/* Moves the totals to the given day ('YYYY-MM-DD') and its month. */
export function roll(u, day) {
	const month = substr(day, 0, 7);
	if (u.day && u.day != day) {
		const shift = min(DAYS, max(1, days_between(u.day ?? day, day)));
		for (let mac, d in u.dev) {
			d.days ??= [];
			/* days[0] is today; older days follow */
			for (let i = 0; i < shift; i++)
				unshift(d.days, [ 0, 0 ]);
			d.days = slice(d.days, 0, DAYS);
			d.dd = 0;
			d.du = 0;
		}
	}
	u.day = day;
	if (u.month && u.month != month) {
		for (let mac, d in u.dev) {
			d.md = 0;
			d.mu = 0;
		}
	}
	u.month = month;
};

/* Adds the growth of the live counters { mac: [down, up] } since the last
   sample to the totals of the given day. Pure: tests/usage.uc calls it. */
export function add(u, now, day) {
	u.dev ??= {};
	u.last ??= {};
	roll(u, day);
	for (let mac, c in now) {
		const last = u.last[mac] ?? [ 0, 0 ];
		const dd = c[0] >= last[0] ? c[0] - last[0] : c[0];
		const du = c[1] >= last[1] ? c[1] - last[1] : c[1];
		u.last[mac] = c;
		if (!dd && !du)
			continue;
		const d = (u.dev[mac] ??= { md: 0, mu: 0, dd: 0, du: 0, days: [ [ 0, 0 ] ] });
		d.days ??= [ [ 0, 0 ] ];
		if (!length(d.days))
			push(d.days, [ 0, 0 ]);
		d.dd += dd; d.du += du;
		d.md += dd; d.mu += du;
		d.days[0][0] += dd; d.days[0][1] += du;
	}
	/* counters that vanished (table reloaded) restart from zero */
	for (let mac in keys(u.last))
		if (!now[mac])
			delete u.last[mac];
	return u;
};

export function collect() {
	write_json(FILE, add(load(), read_counters(), today()));
};

/* { mac: { today: [down, up], month: [down, up], days: [[down, up], …] } } */
export function usage_of() {
	const u = load();
	roll(u, today());
	const out = {};
	for (let mac, d in u.dev)
		out[mac] = { today: [ d.dd ?? 0, d.du ?? 0 ], month: [ d.md ?? 0, d.mu ?? 0 ], days: d.days ?? [] };
	return out;
};

export function forget(mac) {
	const u = load();
	if (!u.dev[mac] && !u.last[mac])
		return;
	delete u.dev[mac];
	delete u.last[mac];
	write_json(FILE, u);
};
