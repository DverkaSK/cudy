// Build the device list (specs/002-device-control research R4, data-model.md Device):
// UCI settings, DHCP leases, the neighbour table, Wi-Fi clients over ubus and the
// seen record kept by the DHCP hotplug handler.

'use strict';

import { readfile, writefile, rename, mkdir, access, popen, lsdir } from 'fs';
import { cursor } from 'uci';
import { connect } from 'ubus';
import { guess, random_mac } from 'devicectl.kind';

export const RUN_DIR = '/tmp/devicectl';
export const SAVE_DIR = '/etc/devicectl';
const SEEN = 'seen.json';
/* STALE is left out: a device that has gone keeps a STALE entry for minutes. */
const ONLINE_STATES = { REACHABLE: true, DELAY: true, PROBE: true };
/* A wired device whose address the bridge saw this recently counts as online. */
const FDB_FRESH = 60;

export function read_json(name) {
	let data = readfile(`${RUN_DIR}/${name}`);
	if (data == null)
		data = readfile(`${SAVE_DIR}/${name}`);
	const v = data ? json(data) : null;
	return type(v) == 'object' ? v : {};
};

export function write_json(name, value) {
	if (!access(RUN_DIR))
		mkdir(RUN_DIR, 0700);
	const tmp = `${RUN_DIR}/.${name}.tmp`;
	if (writefile(tmp, sprintf('%J', value)) == null)
		return false;
	return rename(tmp, `${RUN_DIR}/${name}`);
};

export function norm_mac(mac) {
	mac = lc(trim(mac ?? ''));
	return match(mac, /^[0-9a-f]{2}(:[0-9a-f]{2}){5}$/) ? mac : null;
};

function leases() {
	const out = {};
	for (let line in split(readfile('/tmp/dhcp.leases') ?? '', '\n')) {
		const f = split(line, ' ');
		const mac = norm_mac(f[1]);
		if (mac)
			out[mac] = { ipv4: f[2], hostname: (f[3] && f[3] != '*') ? f[3] : null };
	}
	return out;
}

function neighbours(lan) {
	const out = {};
	const fd = popen(`ip -j neigh show dev ${lan} 2>/dev/null`);
	const list = fd ? json(fd.read('all') || '[]') : [];
	if (fd)
		fd.close();
	for (let n in list) {
		const mac = norm_mac(n.lladdr);
		if (!mac)
			continue;
		const d = out[mac] ??= { ipv4: null, ipv6: [], online: false };
		if (index(n.dst, ':') >= 0) {
			if (!match(n.dst, /^fe80:/))
				push(d.ipv6, n.dst);
		}
		else if (!d.ipv4)
			d.ipv4 = n.dst;
		for (let s in n.state)
			if (ONLINE_STATES[s])
				d.online = true;
	}
	return out;
}

/* The bridge forwarding table, read from sysfs (no `bridge` tool on the
   router): which port each address was last seen on and how long ago.
   struct __fdb_entry: mac[6], port_no, is_local, ageing_timer (u32,
   centiseconds), port_hi, pad, unused[2] = 16 bytes. */
function bridge_ports(lan) {
	const ports = {};
	for (let ifc in lsdir(`/sys/class/net/${lan}/brif`) ?? []) {
		const no = +trim(readfile(`/sys/class/net/${lan}/brif/${ifc}/port_no`) ?? '');
		if (no == no)
			ports[no] = ifc;
	}
	const out = {};
	const raw = readfile(`/sys/class/net/${lan}/brforward`) ?? '';
	for (let i = 0; i + 16 <= length(raw); i += 16) {
		if (ord(raw, i + 7))
			continue;
		const mac = join(':', map([ 0, 1, 2, 3, 4, 5 ], (j) => sprintf('%02x', ord(raw, i + j))));
		const port = ord(raw, i + 6) | (ord(raw, i + 12) << 8);
		const age = (ord(raw, i + 8) | (ord(raw, i + 9) << 8) | (ord(raw, i + 10) << 16) | (ord(raw, i + 11) << 24)) / 100;
		out[mac] = { port: ports[port], age: age };
	}
	return out;
}

function wifi_clients(ubus) {
	const out = {};
	for (let obj in ubus.list()) {
		if (!match(obj, /^hostapd\./) || obj == 'hostapd')
			continue;
		const r = ubus.call(obj, 'get_clients');
		if (!r?.clients)
			continue;
		const link = (r.freq >= 4900) ? 'wifi-5g' : 'wifi-2g';
		for (let mac, c in r.clients) {
			mac = norm_mac(mac);
			if (mac)
				out[mac] = { link: link, signal: c.signal };
		}
	}
	return out;
}

function settings() {
	const out = {};
	const c = cursor();
	c.load('devicectl');
	c.foreach('devicectl', 'device', (s) => {
		const mac = norm_mac(s.mac);
		if (mac)
			out[mac] = { section: s['.name'], name: s.name, kind: s.kind, blocked: s.blocked == '1',
				limit_down: +(s.limit_down ?? 0) || 0, limit_up: +(s.limit_up ?? 0) || 0 };
	});
	return out;
}

/* All devices, merged. Also refreshes the seen record: last sight, link and
   the start of the current online period. */
export function devices() {
	const now = time();
	const ubus = connect();
	const lan = 'br-lan';
	const conf = settings(), lease = leases(), neigh = neighbours(lan), wifi = wifi_clients(ubus), fdb = bridge_ports(lan);
	const seen = read_json(SEEN);
	const macs = {};
	for (let src in [ conf, lease, neigh, wifi, seen ])
		for (let mac in src)
			macs[mac] = true;

	const list = [];
	for (let mac in macs) {
		const c = conf[mac] ?? {}, l = lease[mac] ?? {}, n = neigh[mac] ?? {}, w = wifi[mac];
		const s = seen[mac] ??= {};
		/* Wi-Fi devices count as online only while associated: their
		   neighbour entry lingers for minutes after they leave. */
		const f = fdb[mac];
		const on_wire = f?.port && !match(f.port, /^phy|^wlan/);
		const link = w ? w.link : (on_wire ? 'wired' : s.link);
		const online = w ? true : (link == 'wired' && (!!n.online || (on_wire && f.age < FDB_FRESH)));

		if (online) {
			if (!s.online)
				s.since = now;
			s.last = now;
			s.first ??= now;
			s.link = link;
		}
		s.online = online;
		if (l.hostname)
			s.host = l.hostname;

		const hostname = l.hostname ?? s.host;
		const guessed = guess({ vendor_class: s.vendor, hostname: hostname, link: link });
		push(list, {
			mac: mac,
			name: c.name ?? hostname ?? mac,
			hostname: hostname,
			kind: c.kind ?? guessed,
			kind_guessed: !c.kind,
			is_new: !c.name && !c.kind,
			ipv4: l.ipv4 ?? n.ipv4,
			ipv6: n.ipv6 ?? [],
			link: link,
			signal: w?.signal,
			online: online,
			online_since: online ? s.since : null,
			last_seen: s.last,
			first_seen: s.first,
			random_mac: random_mac(mac),
			vendor_class: s.vendor,
			blocked: !!c.blocked,
			limit_down: c.limit_down ?? 0,
			limit_up: c.limit_up ?? 0
		});
	}
	write_json(SEEN, seen);
	ubus.disconnect();
	return list;
};
