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

function list(v) {
	return type(v) == 'array' ? v : (v != null ? [ v ] : []);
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
		for (let mac in list(s.mac))
			push(out, { mac: lc(mac), ...(names[lc(mac)] ?? {}) });
		for (let ip in list(s.ip))
			push(out, { ip: ip });
	});
	return out;
}

/* the access-control section the panel manages: the first one that proxies */
function acl_section(c) {
	let sid = null;
	c.foreach('nikki', 'lan_access_control', (s) => {
		if (!sid && s.enabled != '0' && s.proxy != '0')
			sid = s['.name'];
	});
	if (!sid) {
		sid = c.add('nikki', 'lan_access_control');
		c.set('nikki', sid, 'enabled', '1');
		c.set('nikki', sid, 'dns', '1');
		c.set('nikki', sid, 'proxy', '1');
	}
	return sid;
}

/* MAC addresses whose traffic goes through the VPN */
function vpn_macs() {
	const on = {};
	cursor().foreach('nikki', 'lan_access_control', (s) => {
		if (s.enabled != '0' && s.proxy != '0')
			for (let m in list(s.mac))
				on[lc(m)] = true;
	});
	return on;
}

/* Every device the router knows (devicectl's history, DHCP leases, the VPN
   list), one entry per device name: a phone has its own random address on
   each home network, and both must follow the same switch. */
export function known_devices() {
	const c = cursor();
	const seen = json(readfile('/etc/devicectl/seen.json') || '{}') ?? {};
	const label = {}, kind = {};
	c.foreach('devicectl', 'device', (s) => {
		if (s.mac) {
			label[lc(s.mac)] = s.name;
			kind[lc(s.mac)] = s.kind;
		}
	});
	const lease = {};
	for (let l in split(readfile('/tmp/dhcp.leases') ?? '', '\n')) {
		const f = split(l, ' ');
		if (length(f) >= 4)
			lease[lc(f[1])] = { ip: f[2], host: f[3] != '*' ? f[3] : null };
	}
	const on = vpn_macs();
	const macs = {};
	for (let m in keys(seen)) macs[lc(m)] = true;
	for (let m in keys(lease)) macs[lc(m)] = true;
	for (let m in keys(on)) macs[m] = true;
	const groups = {}, order = [];
	for (let m in keys(macs)) {
		if (!match(m, /^[0-9a-f]{2}(:[0-9a-f]{2}){5}$/))
			continue;
		const s = seen[m] ?? {};
		const host = lease[m]?.host ?? s.host;
		const key = host ? `h:${lc(host)}` : `m:${m}`;
		if (!groups[key]) {
			groups[key] = { key: key, name: null, host: host, kind: null, addrs: [] };
			push(order, key);
		}
		const g = groups[key];
		g.name ??= label[m];
		g.kind ??= kind[m];
		push(g.addrs, {
			mac: m,
			ip: lease[m]?.ip,
			online: !!s.online,
			link: s.link,
			last: s.last,
			/* locally administered bit: the device made this address up */
			random: (hex(substr(m, 0, 2)) & 2) != 0,
			vpn: !!on[m]
		});
	}
	const out = map(order, (k) => {
		const g = groups[k];
		const n = length(filter(g.addrs, (a) => a.vpn));
		g.vpn = n == 0 ? 'off' : n == length(g.addrs) ? 'on' : 'partial';
		g.online = length(filter(g.addrs, (a) => a.online)) > 0;
		return g;
	});
	const n = (x) => x ? 1 : 0;
	return sort(out, (a, b) => n(b.vpn != 'off') - n(a.vpn != 'off') || n(b.online) - n(a.online) ||
		((a.name ?? a.host ?? 'zz') < (b.name ?? b.host ?? 'zz') ? -1 : 1));
};

/* Re-create Nikki's firewall table from its UCI, in one transaction: open
   connections are not cut and the core keeps running. */
function apply_nft() {
	if (!access('/etc/nikki/ucode/hijack.ut') || system('nft list table inet nikki >/dev/null 2>&1') != 0)
		return null;
	const r = sh(`(echo 'table inet nikki'; echo 'delete table inet nikki'; utpl -S /etc/nikki/ucode/hijack.ut) > ${RUN_DIR}/nikki.nft && nft -f ${RUN_DIR}/nikki.nft && echo ok`);
	unlink(`${RUN_DIR}/nikki.nft`);
	return match(r.out, /ok/) ? null : 'could not apply the firewall rules';
}

/* Put devices on the VPN list or take them off: macs is a list of addresses. */
export function set_devices(macs, on) {
	const c = cursor();
	const sid = acl_section(c);
	const cur = {};
	for (let m in list(c.get('nikki', sid, 'mac')))
		cur[lc(m)] = true;
	for (let m in macs ?? []) {
		m = lc(`${m}`);
		if (!match(m, /^[0-9a-f]{2}(:[0-9a-f]{2}){5}$/))
			return `not a MAC address: ${m}`;
		if (on)
			cur[m] = true;
		else
			delete cur[m];
	}
	/* other sections must not keep a device on the list we just took it off */
	if (!on)
		c.foreach('nikki', 'lan_access_control', (s) => {
			if (s['.name'] != sid && s.proxy != '0')
				c.set('nikki', s['.name'], 'mac', filter(list(s.mac), (m) => index(macs, lc(m)) < 0));
		});
	const l = sort(keys(cur));
	if (length(l))
		c.set('nikki', sid, 'mac', l);
	else
		c.delete('nikki', sid, 'mac');
	c.commit('nikki');
	mkdir(RUN_DIR);
	return apply_nft();
};

export const PROFILE = '/etc/nikki/profiles/home.yaml';

export function killswitch() {
	return cursor().get('svcpanel', 'vpn', 'killswitch') == '1';
};

/* Write the panel's options into the profile: with the kill switch the
   automatic group has no DIRECT, so foreign sites wait instead of leaving
   without the VPN (R-KILLSWITCH). Returns true when the profile changed. */
export function apply_profile() {
	if (!access(PROFILE))
		return false;
	const want = killswitch() ? '["EU","LTE"]' : '["EU","LTE","DIRECT"]';
	const have = trim(sh(`yq -o json -I0 '.proxy-groups[] | select(.name == "AUTO") | .proxies' ${PROFILE}`).out);
	if (have == want)
		return false;
	sh(`yq -i '(.proxy-groups[] | select(.name == "AUTO")).proxies = ${want}' ${PROFILE}`);
	return true;
};

export function set_killswitch(on) {
	const c = cursor();
	c.set('svcpanel', 'vpn', 'killswitch', on ? '1' : '0');
	c.commit('svcpanel');
	if (apply_profile() && system('pidof mihomo >/dev/null') == 0)
		system('/etc/init.d/nikki restart >/dev/null 2>&1');
	return null;
};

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
		killswitch: killswitch(),
		running: false
	};
	if (!brief)
		out.known = known_devices();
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
	/* how many entries each routing list holds */
	out.lists = {};
	for (let name, p in api('GET', '/providers/rules', null, 10, ctl).data?.providers ?? {})
		out.lists[name] = p.ruleCount;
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
