// VPN (baseline/08-vpn.xml): Nikki runs Mihomo with the profile
// /etc/nikki/profiles/home.yaml. This module reads Mihomo's controller API
// for the Services panel and starts /usr/libexec/vpn-refresh.

'use strict';

import { readfile, writefile, unlink, access, popen, mkdir } from 'fs';
import { cursor } from 'uci';
import { rand } from 'math';

export const STATE_DIR = '/etc/vpn';
export const STATE_FILE = '/etc/vpn/state.json';
export const RUN_DIR = '/tmp/vpn';
export const LOCK = '/tmp/vpn/lock';
export const PROVIDER = 'quattro';
export const PROVIDER_FILE = '/etc/nikki/run/providers/quattro.yaml';
export const TEST_URL = 'http://www.gstatic.com/generate_204';

/* group names in home.yaml: VPN (select) → AUTO (fallback) → EU / LTE (url-test) */
export const TOP = 'VPN', AUTO = 'AUTO';
const AUTO_GROUPS = [ 'EU', 'LTE' ];

function sh(cmd) {
	const fd = popen(`${cmd} 2>/dev/null`);
	const out = fd ? fd.read('all') : '';
	const rc = fd ? fd.close() : 1;
	return { rc: rc, out: out };
}

function q(s) {
	return `'${replace(`${s}`, /'/g, `'\\''`)}'`;
}

/* where the controller listens and its secret, from Nikki's UCI */
export function controller() {
	const c = cursor();
	let listen = c.get('nikki', 'mixin', 'api_listen') ?? '127.0.0.1:9090';
	const m = match(listen, /^(.*):([0-9]+)$/);
	let host = m ? m[1] : '127.0.0.1', port = m ? m[2] : '9090';
	if (host == '' || host == '[::]' || host == '0.0.0.0' || host == '::')
		host = '127.0.0.1';
	return { base: `http://${host}:${port}`, secret: c.get('nikki', 'mixin', 'api_secret') ?? '' };
};

/* Call Mihomo's API. Returns { code, data } (data parsed when JSON). */
export function api(method, path, body, timeout, ctl) {
	ctl ??= controller();
	mkdir(RUN_DIR);
	let bodyfile = null;
	let cmd = `curl -s -m ${timeout ?? 10} -X ${method} -w '\\n%{http_code}'`;
	if (length(ctl.secret))
		cmd += ` -H ${q('Authorization: Bearer ' + ctl.secret)}`;
	if (body != null) {
		bodyfile = sprintf('%s/body.%d', RUN_DIR, rand());
		writefile(bodyfile, sprintf('%J', body));
		cmd += ` -H 'Content-Type: application/json' --data-binary @${bodyfile}`;
	}
	const r = sh(`${cmd} ${q(ctl.base + path)}`);
	if (bodyfile)
		unlink(bodyfile);
	const nl = rindex(r.out, '\n');
	const code = nl >= 0 ? +substr(r.out, nl + 1) : 0;
	const text = nl >= 0 ? substr(r.out, 0, nl) : r.out;
	let data = null;
	if (length(text))
		try { data = json(text); } catch (e) { data = text; }
	return { code: code, data: data };
};

function last_delay(p) {
	const h = p?.history ?? [];
	return length(h) ? h[-1].delay : null;
}

function last_time(p) {
	const h = p?.history ?? [];
	return length(h) ? h[-1].time : null;
}

export function read_state() {
	return json(readfile(STATE_FILE) || '{}') ?? {};
};

export function write_state(patch) {
	mkdir(STATE_DIR);
	const s = { ...read_state(), ...patch };
	writefile(`${STATE_FILE}.tmp`, sprintf('%.J\n', s));
	sh(`mv ${STATE_FILE}.tmp ${STATE_FILE}`);
	return s;
};

/* what is running now: lock file holds "<what> <pid> <started>" */
export function busy() {
	const l = trim(readfile(LOCK) ?? '');
	if (!length(l))
		return null;
	const f = split(l, ' ');
	if (!access(`/proc/${f[1]}`)) {
		unlink(LOCK);
		return null;
	}
	return { what: f[0], since: +f[2] };
};

function host_of(url) {
	const m = match(url ?? '', /^[a-z]+:\/\/([^\/:?#]+)/);
	return m ? m[1] : null;
}

/* The chain from the top group down to the server in use. */
function chain(groups) {
	const out = [];
	let name = TOP;
	while (groups[name] && length(out) < 6) {
		push(out, name);
		name = groups[name].now;
	}
	if (name)
		push(out, name);
	return out;
}

/* Devices whose traffic Nikki takes (its LAN access control), with DHCP names. */
function devices() {
	const names = {};
	for (let l in split(readfile('/tmp/dhcp.leases') ?? '', '\n')) {
		const f = split(l, ' ');
		if (length(f) >= 4)
			names[lc(f[1])] = { ip: f[2], name: f[3] != '*' ? f[3] : null };
	}
	const out = [];
	cursor().foreach('nikki', 'lan_access_control', (s) => {
		if (s.enabled == '0' || s.proxy == '0')
			return;
		for (let mac in (type(s.mac) == 'array' ? s.mac : (s.mac ? [ s.mac ] : [])))
			push(out, { mac: lc(mac), ...(names[lc(mac)] ?? {}) });
		for (let ip in (type(s.ip) == 'array' ? s.ip : (s.ip ? [ s.ip ] : [])))
			push(out, { ip: ip });
	});
	return out;
}

/* Status for the page. brief: no server list (for the overview card). */
export function status(brief) {
	const c = cursor();
	const st = read_state();
	const out = {
		now: time(),
		sub_host: host_of(c.get('svcpanel', 'vpn', 'sub_url')),
		sub_set: length(c.get('svcpanel', 'vpn', 'sub_url') ?? '') > 0,
		refresh_at: c.get('svcpanel', 'vpn', 'refresh_at') ?? '03:00',
		scan_every: +(c.get('svcpanel', 'vpn', 'scan_every') ?? 60),
		state: st,
		busy: busy(),
		devices: devices(),
		running: false
	};
	const ctl = controller();
	const px = api('GET', '/proxies', null, 5, ctl);
	if (px.code != 200 || type(px.data) != 'object')
		return out;
	out.running = true;
	const all = px.data.proxies ?? {};
	const groups = {};
	for (let name, p in all)
		if (p.all && name != 'GLOBAL')
			groups[name] = { type: p.type, now: p.now, fixed: p.fixed, delay: last_delay(p), all: p.all };
	const ch = chain(groups);
	const server = ch[-1];
	out.chain = ch;
	out.mode = groups[TOP]?.now == AUTO ? 'auto' : 'manual';
	out.current = { name: server, delay: null, type: null };
	out.auto_groups = {};
	for (let g in AUTO_GROUPS)
		if (groups[g])
			out.auto_groups[g] = { now: groups[g].now, delay: groups[g].delay, size: length(groups[g].all) };
	if (brief) {
		/* delay of the group that holds the server is the server's own */
		const holder = ch[-2];
		out.current.delay = groups[holder]?.delay;
		return out;
	}
	const pv = api('GET', `/providers/proxies/${PROVIDER}`, null, 15, ctl);
	const member = {};
	for (let g in AUTO_GROUPS)
		for (let n in groups[g]?.all ?? [])
			member[n] = g;
	const servers = [];
	for (let p in pv.data?.proxies ?? []) {
		const s = {
			name: p.name,
			type: p.type,
			udp: p.udp,
			alive: p.alive,
			delay: last_delay(p),
			tested: last_time(p),
			group: member[p.name]
		};
		push(servers, s);
		if (p.name == server) {
			out.current.delay = s.delay;
			out.current.type = s.type;
		}
	}
	out.servers = servers;
	out.provider_updated = pv.data?.updatedAt;
	return out;
};

/* Use one server by hand (any from the subscription), or go back to automatic. */
export function select(name) {
	const r = api('PUT', `/proxies/${TOP}`, { name: name ?? AUTO }, 10);
	if (r.code != 204 && r.code != 200)
		return (type(r.data) == 'object' ? r.data.message : null) ?? `controller answered ${r.code}`;
	/* existing connections keep their server; new ones use the choice */
	return null;
};

/* Start vpn-refresh in the background: what is "sub" (download, test, swap)
   or "scan" (test every server of the current list). */
export function run(what) {
	if (what != 'sub' && what != 'scan')
		return 'unknown job';
	const b = busy();
	if (b)
		return `${b.what == 'sub' ? 'a subscription refresh' : 'a server check'} is already running`;
	system(`/usr/libexec/vpn-refresh ${what} </dev/null >/dev/null 2>&1 &`);
	return null;
};
