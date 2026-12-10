// Features on the Services panel (specs/003-services-panel FR-002, FR-010).
// Each feature is one JSON file in /usr/share/svcpanel/features.d/; a feature
// whose init script is not installed has no tile.

'use strict';

import { readfile, lsdir, access, popen } from 'fs';
import { connect } from 'ubus';

export const FEATURE_DIR = '/usr/share/svcpanel/features.d';

function sh(cmd) {
	const fd = popen(`${cmd} 2>&1`);
	const out = fd ? fd.read('all') : '';
	const rc = fd ? fd.close() : 1;
	return { rc: rc, out: out };
}

export function features() {
	const out = [];
	for (let f in lsdir(FEATURE_DIR) ?? []) {
		if (!match(f, /\.json$/))
			continue;
		const d = json(readfile(`${FEATURE_DIR}/${f}`) || 'null');
		if (type(d) == 'object' && d.id && d.init && access(`/etc/init.d/${d.init}`))
			push(out, d);
	}
	return sort(out, (a, b) => (a.order ?? 99) - (b.order ?? 99));
};

export function find(id) {
	for (let f in features())
		if (f.id == id)
			return f;
	return null;
};

function enabled(init) {
	for (let f in lsdir('/etc/rc.d') ?? [])
		if (match(f, /^S[0-9]+/) && replace(f, /^S[0-9]+/, '') == init)
			return true;
	return false;
}

/* pid -> [ppid, ticks, rss_kb, start ticks after boot] for every process */
function processes() {
	const out = {};
	for (let p in lsdir('/proc') ?? []) {
		if (!match(p, /^[0-9]+$/))
			continue;
		const stat = readfile(`/proc/${p}/stat`);
		if (!stat)
			continue;
		/* fields after the ") " that ends the command name */
		const f = split(substr(stat, rindex(stat, ')') + 2), ' ');
		/* f[1] ppid, f[11] utime, f[12] stime, f[19] starttime, f[21] rss pages */
		out[p] = [ f[1], +f[11] + +f[12], +f[21] * 4, +f[19] ];
	}
	return out;
}

function tree_usage(procs, roots) {
	const seen = {};
	let todo = [ ...roots ], ticks = 0, rss = 0, n = 0;
	while (length(todo)) {
		const p = shift(todo);
		if (seen[p] || !procs[p])
			continue;
		seen[p] = true;
		ticks += procs[p][1];
		rss += procs[p][2];
		n++;
		for (let c, v in procs)
			if (v[0] == p)
				push(todo, c);
	}
	return { ticks: ticks, rss_kb: rss, procs: n };
}

/* boot time (epoch), to turn a process start time into a date; 100 ticks a second */
function boot_time() {
	const m = match(readfile('/proc/stat') ?? '', /btime ([0-9]+)/);
	return m ? +m[1] : 0;
}

function total_ticks() {
	const l = split(readfile('/proc/stat') ?? '', '\n')[0];
	let t = 0;
	for (let v in slice(split(trim(l), /\s+/), 1))
		t += +v;
	return t;
}

/* State of every feature: on (running), starting, failed (enabled but not
   running, or crashed), off. ticks/total let the page compute CPU %. */
export function states() {
	const bus = connect();
	const procs = processes();
	const btime = boot_time();
	const list = [];
	for (let f in features()) {
		const svc = bus?.call('service', 'list', { name: f.init })?.[f.init];
		const pids = [];
		let running = 0, instances = 0, exit_code = null;
		for (let name, inst in svc?.instances ?? {}) {
			instances++;
			if (inst.running) {
				running++;
				push(pids, `${inst.pid}`);
			}
			else if (inst.exit_code != null)
				exit_code = inst.exit_code;
		}
		const on = enabled(f.init);
		let state = 'off', reason = null;
		if (running && running == instances)
			state = 'on';
		else if (running)
			state = 'failed', reason = `${instances - running} of ${instances} processes stopped`;
		else if (on || instances)
			state = 'failed', reason = exit_code != null ? `stopped with exit code ${exit_code}` : 'not running';
		const u = tree_usage(procs, pids);
		/* running since: the earliest start among the service's main processes */
		let since = null;
		for (let p in pids)
			if (procs[p] && (since == null || btime + int(procs[p][3] / 100) < since))
				since = btime + int(procs[p][3] / 100);
		push(list, {
			id: f.id, name: f.name, title: f.title, description: f.description, icon: f.icon,
			page: f.page, off_warning: f.off_warning, enabled: on, state: state, reason: reason,
			rss_kb: u.rss_kb, ticks: u.ticks, procs: u.procs, since: state == 'on' ? since : null
		});
	}
	bus?.disconnect();
	return { now: time(), features: list, total_ticks: total_ticks(), cpus: length(filter(split(readfile('/proc/stat') ?? '', '\n'), (l) => match(l, /^cpu[0-9]/))) };
};

/* Switch a feature fully on (enable + start) or off (stop + disable). */
export function toggle(id, on) {
	const f = find(id);
	if (!f)
		return 'unknown feature';
	const init = `/etc/init.d/${f.init}`;
	const r = on ? sh(`${init} enable; ${init} start`) : sh(`${init} stop; ${init} disable`);
	return r.rc ? trim(r.out) || `exit ${r.rc}` : null;
};

export function restart(id) {
	const f = find(id);
	if (!f)
		return 'unknown feature';
	const r = sh(`/etc/init.d/${f.init} restart`);
	return r.rc ? trim(r.out) || `exit ${r.rc}` : null;
};

/* Recent log lines of a feature: syslog lines with its tags, and the tail of
   its own log files. */
export function logs(id, lines) {
	const f = find(id);
	if (!f)
		return null;
	lines = min(max(+lines || 200, 10), 2000);
	const out = { syslog: [], files: {} };
	const tags = join('|', map(f.log_tags ?? [], (t) => replace(t, /[^a-zA-Z0-9_.-]/g, '')));
	if (length(tags)) {
		const r = sh(`logread | grep -E ' (${tags})(\\[[0-9]+\\])?: ' | tail -n ${lines}`);
		out.syslog = filter(split(r.out, '\n'), length);
	}
	for (let p in f.log_files ?? []) {
		if (!access(p))
			continue;
		const r = sh(`tail -n ${lines} '${replace(p, /'/g, '')}'`);
		out.files[p] = filter(split(r.out, '\n'), length);
	}
	return out;
};
