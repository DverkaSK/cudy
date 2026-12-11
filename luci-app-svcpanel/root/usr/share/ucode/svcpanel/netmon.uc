// Internet monitor (specs/003-services-panel, monitor page).
//
// Every interval the router checks the path to the internet stage by stage,
// from the home network to Telegram. The first stage that fails tells where a
// failure is: the router, the cable, the ISP's DHCP, the ISP's network, DNS,
// or only blocked sites or Telegram. Results go to a 24-hour history; a
// failure opens an incident, logged to syslog and kept on flash.
//
// The capture keeps a rolling dump of the WAN traffic in RAM (tcpdump ring
// files). When an incident starts, the dump from 5 minutes before to 2 minutes
// after (or until recovery) is saved as one pcap for that incident.

'use strict';

import { readfile, writefile, rename, popen, access, mkdir, lsdir, stat, lstat, unlink } from 'fs';
import { cursor } from 'uci';
import { connect } from 'ubus';

export const RUN = '/tmp/netmon';
export const RING = `${RUN}/ring`;
export const SNAP = `${RUN}/incidents`;
export const EXPORT = `${RUN}/export`;
const SAVE = '/etc/netmon';
const HISTORY = `${RUN}/history.jsonl`;
const KEEP = 2880;
const KEEP_SNAPSHOTS = 3;
/* a prepared download is deleted this many seconds after it was made */
const EXPORT_TTL = 120;

export const STAGES = [
	{ id: 'lan', title: 'Home network', hint: 'The router\'s own LAN bridge.' },
	{ id: 'wan_link', title: 'Cable to the ISP', hint: 'Link on the WAN port.' },
	{ id: 'wan_ip', title: 'ISP address', hint: 'The ISP gave the router an address (DHCP).' },
	{ id: 'gateway', title: 'ISP gateway', hint: 'The first router of the ISP answers ping.' },
	{ id: 'internet', title: 'Internet', hint: 'Public addresses answer ping (1.1.1.1, 8.8.8.8, 77.88.8.8).' },
	{ id: 'dns_isp', title: 'ISP DNS', hint: 'The ISP\'s DNS servers resolve a name.' },
	{ id: 'dns_router', title: 'Router DNS', hint: 'The router\'s own DNS (dnsmasq) answers home devices.' },
	{ id: 'web', title: 'Websites', hint: 'An ordinary HTTPS site opens.' },
	{ id: 'bypass', title: 'Blocked sites', hint: 'A blocked site opens through zapret2. Skipped while zapret2 is off.' },
	{ id: 'telegram', title: 'Telegram', hint: 'Telegram\'s WebSocket servers answer, as the Telegram proxy uses them. Skipped while the proxy is off.' }
];
const OK = 0, FAIL = 1, SKIP = 2;

function sh(cmd) {
	const fd = popen(`${cmd} 2>&1`);
	const out = fd ? fd.read('all') : '';
	const rc = fd ? fd.close() : 1;
	return { rc: rc, out: out };
}

function now_ms() {
	const t = clock();
	return t[0] * 1000 + int(t[1] / 1000000);
}

export function config() {
	const c = cursor();
	const g = (k, d) => c.get('netmon', 'main', k) ?? d;
	return {
		enabled: g('enabled', '1') == '1',
		interval: max(10, +g('interval', '30')),
		capture: g('capture', '1') == '1',
		capture_iface: g('capture_iface', 'wan'),
		snaplen: max(64, min(65535, +g('snaplen', '256'))),
		ring_files: max(2, min(20, +g('ring_files', '4'))),
		ring_mb: max(1, min(64, +g('ring_mb', '4'))),
		ping_hosts: split(g('ping_hosts', '1.1.1.1 8.8.8.8 77.88.8.8'), /\s+/),
		dns_name: g('dns_name', 'ya.ru'),
		web_url: g('web_url', 'https://ya.ru/'),
		bypass_url: g('bypass_url', 'https://www.youtube.com/')
	};
};

function service_running(name) {
	const bus = connect();
	const svc = bus?.call('service', 'list', { name: name })?.[name];
	bus?.disconnect();
	let n = 0;
	for (let k, i in svc?.instances ?? {})
		if (i.running)
			n++;
	return n > 0;
}

function ping(host) {
	if (!match(host, /^[0-9a-fA-F.:]+$/))
		return null;
	const r = sh(`ping -c 1 -W 2 ${host}`);
	const m = match(r.out, /time=([0-9.]+) ms/);
	return (r.rc == 0 && m) ? int(+m[1] + 0.5) : null;
}

function resolve(name, server) {
	if (!match(name, /^[a-zA-Z0-9.-]+$/) || !match(server, /^[0-9a-fA-F.:]+$/))
		return null;
	const t = now_ms();
	const r = sh(`nslookup -timeout=3 -retry=1 ${name} ${server}`);
	return (r.rc == 0 && index(r.out, 'Name:') >= 0) ? now_ms() - t : null;
}

function fetch(url, resolve) {
	if (!match(url, /^https?:\/\/[a-zA-Z0-9.:\/_-]+$/))
		return null;
	const res = (resolve && match(resolve, /^[a-zA-Z0-9.-]+:443:[0-9.]+$/)) ? `--resolve ${resolve} ` : '';
	const r = sh(`curl -so /dev/null -m 8 ${res}-w '%{http_code} %{time_total}' '${url}'`);
	const m = match(r.out, /^([0-9]{3}) ([0-9.]+)$/);
	return (m && m[1] != '000') ? int(+m[2] * 1000) : null;
}

/* One round of checks: [{ id, status, ms, detail }] */
export function check() {
	const cfg = config();
	const res = {};
	const put = (id, ms, detail) => { res[id] = { status: ms == null ? FAIL : OK, ms: ms, detail: detail }; };
	const skip = (id, detail) => { res[id] = { status: SKIP, ms: null, detail: detail }; };

	put('lan', trim(readfile('/sys/class/net/br-lan/operstate') ?? '') == 'up' ? 0 : null, null);

	const bus = connect();
	const wan = bus?.call('network.interface.wan', 'status', {}) ?? {};
	bus?.disconnect();
	const dev = wan.l3_device ?? wan.device ?? 'wan';
	const carrier = trim(readfile(`/sys/class/net/${replace(dev, /[^a-zA-Z0-9_.-]/g, '')}/carrier`) ?? '0');
	put('wan_link', carrier == '1' ? 0 : null, dev);

	const addr = wan['ipv4-address']?.[0]?.address;
	put('wan_ip', (wan.up && addr) ? 0 : null, addr ?? 'no address');

	let gw = null;
	for (let r in wan.route ?? [])
		if (r.target == '0.0.0.0' && r.mask == 0)
			gw = r.nexthop;
	put('gateway', gw ? ping(gw) : null, gw ?? 'no default route');

	let best = null, who = null;
	for (let h in cfg.ping_hosts) {
		const ms = ping(h);
		if (ms != null) {
			best = ms;
			who = h;
			break;
		}
	}
	put('internet', best, who);

	let dms = null, dsrv = null;
	for (let s in wan['dns-server'] ?? []) {
		dms = resolve(cfg.dns_name, s);
		dsrv = s;
		if (dms != null)
			break;
	}
	put('dns_isp', dms, dsrv);
	put('dns_router', resolve(cfg.dns_name, '127.0.0.1'), 'dnsmasq');

	put('web', fetch(cfg.web_url), cfg.web_url);

	if (service_running('zapret2'))
		put('bypass', fetch(cfg.bypass_url), cfg.bypass_url);
	else
		skip('bypass', 'zapret2 is off');

	if (service_running('tg-ws-proxy-rs')) {
		/* the proxy reaches kwsN.web.telegram.org at the address in its
		   dc_ip option, not through DNS: check the same way */
		let dc = cursor().get('tg-ws-proxy-rs', 'main', 'dc_ip');
		dc = type(dc) == 'array' ? dc[0] : dc;
		const m = match(dc ?? '', /^([0-9]+):([0-9.]+)$/);
		const host = m ? `kws${m[1]}.web.telegram.org` : 'kws2.web.telegram.org';
		const url = `https://${host}/apiws`;
		put('telegram', fetch(url, m ? `${host}:443:${m[2]}` : null), m ? `${host} via ${m[2]}` : host);
	}
	else
		skip('telegram', 'Telegram proxy is off');

	return map(STAGES, (s) => ({ id: s.id, ...res[s.id] }));
};

/* first failing stage, or null */
export function diagnose(results) {
	for (let r in results)
		if (r.status == FAIL)
			return r.id;
	return null;
};

function ensure_dirs() {
	for (let d in [ RUN, RING, SNAP, EXPORT, SAVE ])
		if (!access(d))
			mkdir(d, 0700);
}

function read_state() {
	return json(readfile(`${RUN}/state.json`) || readfile(`${SAVE}/state.json`) || 'null') ?? { incidents: [], open: null };
}

function save_state(st, to_flash) {
	writefile(`${RUN}/.state.tmp`, sprintf('%J', st));
	rename(`${RUN}/.state.tmp`, `${RUN}/state.json`);
	if (to_flash) {
		writefile(`${SAVE}/.state.tmp`, sprintf('%J', st));
		rename(`${SAVE}/.state.tmp`, `${SAVE}/state.json`);
	}
}

function append_history(t, results) {
	const line = sprintf('%J\n', { t: t, s: map(results, (r) => r.status), ms: map(results, (r) => r.ms) });
	const old = readfile(HISTORY) ?? '';
	let lines = split(old + line, '\n');
	if (length(lines) > KEEP + 200) {
		lines = slice(filter(lines, length), -KEEP);
		writefile(`${HISTORY}.tmp`, join('\n', lines) + '\n');
		rename(`${HISTORY}.tmp`, HISTORY);
	}
	else
		writefile(HISTORY, old + line);
}

export function history() {
	const out = [];
	for (let l in split(readfile(HISTORY) ?? '', '\n'))
		if (length(l)) {
			const v = json(l);
			if (v)
				push(out, v);
		}
	return out;
};

/* ring files, oldest first: [{ path, mtime, size }] */
function ring_files() {
	const out = [];
	for (let f in lsdir(RING) ?? []) {
		if (!match(f, /\.pcap[0-9]*$/))
			continue;
		const s = stat(`${RING}/${f}`);
		if (s && s.size > 24)
			push(out, { path: `${RING}/${f}`, mtime: s.mtime, size: s.size });
	}
	return sort(out, (a, b) => a.mtime - b.mtime);
}

/* Files kept from earlier capture runs go first when over the ring limit. */
function trim_ring() {
	const cfg = config();
	const limit = cfg.ring_files * cfg.ring_mb * 1048576;
	const files = ring_files();
	let total = 0;
	for (let f in files)
		total += f.size;
	for (let f in files) {
		if (total <= limit)
			break;
		if (index(f.path, '/old-') < 0)
			continue;
		unlink(f.path);
		total -= f.size;
	}
}

/* Join pcap files into one: the first file's header, then every other file
   without its 24-byte header. All have the same link type and snaplen. */
function merge(files, dest) {
	if (!length(files))
		return 'no capture yet';
	let cmd = `{ cat '${files[0].path}'`;
	for (let f in slice(files, 1))
		cmd += `; tail -c +25 '${f.path}'`;
	cmd += `; } > '${dest}.tmp' && mv '${dest}.tmp' '${dest}'`;
	const r = sh(cmd);
	return r.rc ? trim(r.out) : null;
}

/* files that cover [from, to] (to = now when null) */
function files_since(from) {
	const all = ring_files();
	const out = [];
	for (let i = 0; i < length(all); i++)
		/* a file covers until its mtime; the next one starts there */
		if (all[i].mtime >= from)
			push(out, all[i]);
	return out;
}

function snapshot(inc) {
	const dest = `${SNAP}/${inc.id}.pcap`;
	const err = merge(files_since(inc.start - 300), dest);
	if (err)
		return err;
	inc.dump = dest;
	inc.dump_size = stat(dest)?.size ?? 0;
	/* keep the newest few snapshots, and no more bytes than the ring itself:
	   /tmp is RAM. The newest one always stays. */
	const cfg = config();
	const budget = cfg.ring_files * cfg.ring_mb * 1048576;
	const snaps = sort(filter(lsdir(SNAP) ?? [], (f) => match(f, /\.pcap$/)), (a, b) => +split(b, '.')[0] - +split(a, '.')[0]);
	let used = 0;
	for (let i = 0; i < length(snaps); i++) {
		used += stat(`${SNAP}/${snaps[i]}`)?.size ?? 0;
		if (i > 0 && (i >= KEEP_SNAPSHOTS || used > budget))
			unlink(`${SNAP}/${snaps[i]}`);
	}
	return null;
}

function stage_title(id) {
	for (let s in STAGES)
		if (s.id == id)
			return s.title;
	return id;
}

/* One monitoring round: check, record, open or close incidents, snapshot. */
/* Downloads are made in RAM for the browser to fetch; drop them soon after. */
function drop_old_exports() {
	const t = time();
	for (let f in lsdir(EXPORT) ?? []) {
		const st = lstat(`${EXPORT}/${f}`);
		if (!st || t - st.mtime > EXPORT_TTL)
			unlink(`${EXPORT}/${f}`);
	}
}

export function round() {
	ensure_dirs();
	trim_ring();
	drop_old_exports();
	const t = time();
	let results = check();
	/* a single failed check may be a blip (or a check cut short by a
	   restart): check again before recording a failure */
	if (diagnose(results)) {
		system('sleep 3');
		results = check();
	}
	append_history(t, results);
	const st = read_state();
	st.incidents ??= [];
	const failed = diagnose(results);
	let flash = false;

	if (failed && !st.open) {
		const inc = { id: t, start: t, end: null, stage: failed, title: stage_title(failed),
			detail: filter(results, (r) => r.id == failed)[0]?.detail, worst: failed };
		push(st.incidents, inc);
		st.open = t;
		flash = true;
		sh(`logger -t netmon 'failure at stage "${stage_title(failed)}"'`);
	}
	else if (st.open) {
		const inc = filter(st.incidents, (i) => i.id == st.open)[0];
		if (inc && failed) {
			/* the earliest stage that failed during the incident */
			let wi = 0, fi = 0;
			for (let i = 0; i < length(STAGES); i++) {
				if (STAGES[i].id == inc.worst) wi = i;
				if (STAGES[i].id == failed) fi = i;
			}
			if (fi < wi) {
				inc.worst = failed;
				inc.title = stage_title(failed);
			}
		}
		if (!failed) {
			if (inc) {
				inc.end = t;
				if (!inc.dump && config().capture)
					snapshot(inc);
				sh(`logger -t netmon 'recovered after ${t - inc.start} s (failure at stage "${inc.title}")'`);
			}
			st.open = null;
			flash = true;
		}
		else if (inc && !inc.dump && t - inc.start >= 120 && config().capture) {
			snapshot(inc);
			flash = true;
		}
	}
	st.incidents = slice(st.incidents, -100);
	st.last = { t: t, results: results, failed: failed };
	save_state(st, flash);
	return st.last;
};

export function status() {
	const st = read_state();
	const files = ring_files();
	let size = 0;
	for (let f in files)
		size += f.size;
	const cfg = config();
	return {
		now: time(), stages: STAGES, last: st.last, open: st.open,
		/* only the newest snapshots are kept: older incidents lose their dump */
		incidents: map(reverse(slice(st.incidents ?? [], -100)), (i) =>
			(i.dump && !access(i.dump)) ? { ...i, dump: null, dump_size: 0, dump_gone: true,
				dump_taken: !!access(`${SNAP}/${i.id}.taken`) } : i),
		capture: { enabled: cfg.capture, running: service_running('netmon') && length(files) > 0,
			iface: cfg.capture_iface, snaplen: cfg.snaplen, files: length(files), bytes: size,
			limit: cfg.ring_files * cfg.ring_mb * 1048576, since: length(files) ? files[0].mtime : null },
		interval: cfg.interval
	};
};

/* Make a pcap for download: "recent" (last `minutes`) or an incident id.
   Returns { path, name, size } in EXPORT, or { error }. */
export function export_dump(what, minutes) {
	ensure_dirs();
	for (let f in lsdir(EXPORT) ?? [])
		unlink(`${EXPORT}/${f}`);
	const stamp = (t) => {
		const l = localtime(t);
		return sprintf('%04d%02d%02d-%02d%02d%02d', l.year, l.mon, l.mday, l.hour, l.min, l.sec);
	};
	let src, name;
	if (what == 'recent') {
		minutes = max(1, min(1440, +minutes || 15));
		const dest = `${EXPORT}/wan-last-${minutes}min-${stamp(time())}.pcap`;
		const err = merge(files_since(time() - minutes * 60), dest);
		if (err)
			return { error: err };
		src = dest;
	}
	else {
		const st = read_state();
		const inc = filter(st.incidents ?? [], (i) => `${i.id}` == `${what}`)[0];
		if (!inc || !inc.dump || !access(inc.dump))
			return { error: 'no dump for this incident' };
		src = `${EXPORT}/incident-${stamp(inc.start)}-${inc.worst}.pcap`;
		/* the dump leaves memory once it is downloaded: move it out of the
		   snapshots, and the export clean-up drops it two minutes later (an
		   open download keeps reading the file) */
		sh(`mv '${inc.dump}' '${src}' && touch '${src}' '${SNAP}/${inc.id}.taken'`);
	}
	name = substr(src, rindex(src, '/') + 1);
	return { path: src, name: name, size: stat(src)?.size ?? 0 };
};
