// zapret2 strategies (specs/003-services-panel, zapret2 page). The HTTPS
// strategy is the --filter-tcp=443 line of NFQWS2_OPT in /opt/zapret2/config;
// the HTTP and QUIC lines are left as they are. Every change keeps the previous
// config in config.svcpanel-prev and is rolled back if nfqws2 does not start.

'use strict';

import { readfile, writefile, rename, popen, access } from 'fs';
import { connect } from 'ubus';

export const CONFIG = '/opt/zapret2/config';
const PREV = '/opt/zapret2/config.svcpanel-prev';
const PRESETS = '/usr/share/svcpanel/zapret2-strategies.json';

function sh(cmd) {
	const fd = popen(`${cmd} 2>&1`);
	const out = fd ? fd.read('all') : '';
	const rc = fd ? fd.close() : 1;
	return { rc: rc, out: out };
}

export function presets() {
	return json(readfile(PRESETS) || '{}');
};

/* NFQWS2_OPT="..." block: [start, end, text] in the config text */
function opt_block(cfg) {
	const m = match(cfg, /\nNFQWS2_OPT="([^"]*)"/);
	if (!m)
		return null;
	const start = index(cfg, m[0]);
	return [ start, start + length(m[0]), m[1] ];
}

function tls_line(opt) {
	for (let l in split(opt, '\n'))
		if (index(l, '--filter-tcp=443') == 0)
			return l;
	return null;
}

/* the strategy part of a 443 line: after the hostlist marker, before --new */
function strategy_of(line) {
	let s = replace(line ?? '', /^--filter-tcp=443\s+(--filter-l7=tls\s+)?(<HOSTLIST[A-Z_]*>\s+)?/, '');
	s = replace(s, /\s*--new\s*$/, '');
	return trim(s);
}

export function current() {
	const cfg = readfile(CONFIG) ?? '';
	const b = opt_block(cfg);
	const opt = b ? b[2] : '';
	const tls = strategy_of(tls_line(opt));
	let id = 'custom';
	for (let p in presets().strategies ?? [])
		if (p.tls == tls)
			id = p.id;
	/* sites zapret2 found blocked by itself (auto list), one per line */
	const auto = readfile('/opt/zapret2/ipset/zapret-hosts-auto.txt') ?? '';
	const auto_hosts = length(filter(split(auto, '\n'), (l) => length(trim(l)) && substr(trim(l), 0, 1) != '#'));
	return { id: id, tls: tls, opt: trim(opt), has_prev: !!access(PREV), auto_hosts: auto_hosts };
};

function running() {
	const bus = connect();
	const svc = bus?.call('service', 'list', { name: 'zapret2' })?.zapret2;
	bus?.disconnect();
	for (let n, i in svc?.instances ?? {})
		if (!i.running)
			return false;
	return length(keys(svc?.instances ?? {})) > 0;
}

function write_opt(opt) {
	const cfg = readfile(CONFIG);
	const b = cfg ? opt_block(cfg) : null;
	if (!b)
		return 'NFQWS2_OPT not found in the zapret2 config';
	writefile(PREV, cfg);
	const next = substr(cfg, 0, b[0]) + `\nNFQWS2_OPT="\n${trim(opt)}\n"` + substr(cfg, b[1]);
	writefile(`${CONFIG}.tmp`, next);
	rename(`${CONFIG}.tmp`, CONFIG);
	return null;
}

function restart_checked() {
	const was_on = running();
	sh('/etc/init.d/zapret2 restart');
	if (!was_on)
		return null;
	sh('sleep 2');
	if (running())
		return null;
	/* roll back */
	const prev = readfile(PREV);
	if (prev) {
		writefile(CONFIG, prev);
		sh('/etc/init.d/zapret2 restart');
	}
	return 'nfqws2 did not start with this strategy; the previous one is back';
}

/* Apply a preset by id, or custom NFQWS2_OPT text. */
export function apply(id, custom) {
	const cur = current();
	let opt;
	if (id == 'custom') {
		if (type(custom) != 'string' || !length(trim(custom)) || length(custom) > 8192)
			return 'custom strategy text is empty or too long';
		if (index(custom, '"') >= 0 || index(custom, '`') >= 0 || index(custom, '$') >= 0)
			return 'quotes, backticks and $ are not allowed';
		opt = custom;
	}
	else {
		let p = null;
		for (let x in presets().strategies ?? [])
			if (x.id == id)
				p = x;
		if (!p)
			return 'unknown strategy';
		const lines = split(cur.opt, '\n');
		let found = false;
		for (let i = 0; i < length(lines); i++)
			if (index(lines[i], '--filter-tcp=443') == 0) {
				lines[i] = `--filter-tcp=443 --filter-l7=tls <HOSTLIST> ${p.tls} --new`;
				found = true;
			}
		if (!found)
			return 'no --filter-tcp=443 line in NFQWS2_OPT';
		/* the last profile must not end with --new */
		opt = replace(join('\n', lines), /\s*--new\s*$/, '');
	}
	const err = write_opt(opt);
	return err ?? restart_checked();
};

export function revert() {
	const prev = readfile(PREV);
	if (!prev)
		return 'no previous strategy saved';
	writefile(CONFIG, prev);
	sh('/etc/init.d/zapret2 restart');
	return null;
};

/* HTTPS check of the test hosts from the router; its own traffic passes
   zapret2's postrouting hook like the devices' traffic. */
export function test() {
	const out = [];
	for (let h in presets().test_hosts ?? []) {
		h = replace(h, /[^a-zA-Z0-9.-]/g, '');
		const r = sh(`curl -so /dev/null -m 6 -w '%{http_code} %{time_total}' https://${h}/`);
		const m = match(r.out, /^([0-9]{3}) ([0-9.]+)$/);
		const ok = !!m && m[1] != '000';
		push(out, { host: h, ok: ok, code: m ? +m[1] : 0, ms: ok ? int(+m[2] * 1000) : null,
			error: ok ? null : `no answer in 6 s (curl exit ${r.rc})` });
	}
	return out;
};
