'use strict';
'require view';
'require rpc';
'require ui';
'require dom';
'require poll';
'require svcpanel.common as sp';

/* Internet monitor: where along the path the internet fails, 24-hour history,
   failures with their traffic dumps, the rolling WAN capture and the log. */

const callStatus = rpc.declare({ object: 'luci.svcpanel', method: 'nm_status', expect: { '': {} } });
const callHistory = rpc.declare({ object: 'luci.svcpanel', method: 'nm_history', expect: { '': {} } });
const callCheck = rpc.declare({ object: 'luci.svcpanel', method: 'nm_check', expect: { '': {} } });
const callExport = rpc.declare({ object: 'luci.svcpanel', method: 'nm_export', params: [ 'what', 'minutes' ], expect: { '': {} } });
const callSet = rpc.declare({ object: 'luci.svcpanel', method: 'nm_set', params: [ 'capture', 'snaplen' ], expect: { '': {} } });

const BUCKET = 900, BUCKETS = 96;

return view.extend({
	load() {
		return Promise.all([ sp.callStates(), callStatus(), callHistory(), sp.callLogs('netmon', 300) ]);
	},

	accept(r) {
		this.f = ((r[0] && r[0].features) || []).find((f) => f.id == 'netmon') ||
			{ id: 'netmon', title: 'netmon', name: 'netmon', icon: 'activity', state: 'off' };
		this.st = r[1] || {};
		this.hist = r[2] || {};
		this.logs = r[3] || {};
		/* the router's clock, which the history uses; the browser's may differ */
		this.skew = this.st.now ? this.st.now - Date.now() / 1000 : 0;
	},

	now() {
		return Math.floor(Date.now() / 1000 + (this.skew || 0));
	},

	render(r) {
		this.accept(r);
		this.root = E('div');
		this.log = sp.logView(this.logs.syslog || [], {
			fetch: () => sp.callLogs('netmon', 300).then((x) => (x && x.syslog) || [])
		});
		this.draw();
		poll.add(() => this.load().then((x) => {
			this.accept(x);
			/* keep settings being edited */
			if (!this.dirty)
				this.draw();
		}), 15);
		sp.freshMenu();
		return E([], [ sp.css(), this.root ]);
	},

	reload() {
		return this.load().then((x) => { this.accept(x); this.draw(); });
	},

	stage(id) {
		return (this.st.stages || []).find((s) => s.id == id) || { id: id, title: id };
	},

	draw() {
		this.dirty = false;
		this.log.setLines(this.logs.syslog || []);
		dom.content(this.root, sp.page('netmon', this.f.description || '', [
			sp.statusSection(this.f, () => this.reload()),
			this.nowSection(),
			this.timelineSection(),
			this.incidentSection(),
			this.captureSection(),
			E('div', { 'class': 'cbi-section sp-logsection' }, [
				E('h3', {}, _('Log')),
				E('div', { 'class': 'cbi-section-descr' }, _('Failures and recoveries the monitor wrote to the system log.')),
				this.log
			])
		]));
	},

	nowSection() {
		const last = this.st.last;
		if (!last)
			return sp.section(_('Internet now'), [ sp.wide(E('em', {}, _('No check yet. The first runs within 30 seconds after the monitor starts.'))) ]);
		const failed = last.failed ? this.stage(last.failed) : null;
		const res = last.results || [];
		const age = Math.max(0, this.now() - last.t);
		const check = () => callCheck().then(() => this.reload());
		const banner = failed
			? E('div', { 'class': 'alert-message warning sp-banner' }, [
				E('strong', {}, _('Problem at stage "%s"').format(failed.title)),
				E('div', {}, [ failed.hint || '', ' ', _('The stages after it depend on it.') ])
			])
			: E('div', { 'class': 'alert-message success sp-banner' }, [
				E('strong', {}, _('Internet works')),
				E('div', {}, _('All %d stages pass.').format(res.filter((x) => x.status == 0).length) +
					(res.some((x) => x.status == 2) ? ' ' + _('Skipped stages belong to services that are off.') : ''))
			]);
		return sp.section(_('Internet now'), [
			sp.wide([
				banner,
				E('ol', { 'class': 'sp-chain' }, res.map((x, i) => {
					const s = this.stage(x.id);
					const cls = x.status == 0 ? 'ok' : x.status == 1 ? 'bad' : 'skip';
					return E('li', { 'class': 'sp-stage ' + cls, 'title': (s.hint || '') + (x.detail ? '\n' + x.detail : '') }, [
						E('span', { 'class': 'sp-stage-n' }, String(i + 1)),
						E('span', { 'class': 'sp-stage-name' }, s.title),
						E('small', {}, x.status == 0 ? (x.ms ? '%d ms'.format(x.ms) : _('ok')) : x.status == 1 ? _('fails') : _('skipped'))
					]);
				}))
			]),
			sp.row(_('Last check'), [
				E('button', { 'class': 'cbi-button cbi-button-action', 'name': 'check-now', 'type': 'button', 'click': ui.createHandlerFn(this, check) }, _('Check now'))
			], _('%s ago; the monitor checks every %d s, from the home network out to Telegram. The first failing stage shows where the problem is.').format(sp.duration(age), this.st.interval || 30))
		]);
	},

	/* 24 hours in 15-minute cells per stage: ok / some failures / mostly failing / skipped / no data */
	timelineSection() {
		const ids = this.hist.stages || [];
		const rows = this.hist.history || [];
		const now = this.now();
		const start = now - BUCKETS * BUCKET;
		const cells = ids.map(() => Array.from({ length: BUCKETS }, () => [ 0, 0, 0 ]));
		rows.forEach((h) => {
			const b = Math.floor((h.t - start) / BUCKET);
			if (b < 0 || b >= BUCKETS)
				return;
			(h.s || []).forEach((v, i) => { if (cells[i]) cells[i][b][v]++; });
		});
		const tip = E('div', { 'class': 'sp-tl-tip', 'role': 'status' }, _('Point at a cell to see its checks.'));
		const time = (b) => new Date((start + b * BUCKET - (this.skew || 0)) * 1000).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
		const grid = E('div', { 'class': 'sp-tl' }, ids.map((id, i) => E('div', { 'class': 'sp-tl-row' }, [
			E('span', { 'class': 'sp-tl-name' }, this.stage(id).title),
			E('div', { 'class': 'sp-tl-cells' }, cells[i].map((c, b) => {
				const n = c[0] + c[1];
				const cls = c[1] == 0 && c[0] == 0 ? (c[2] ? 'skip' : 'none') : c[1] == 0 ? 'ok' : c[1] / n < 0.5 ? 'warn' : 'bad';
				const text = '%s, %s–%s: '.format(this.stage(id).title, time(b), time(b + 1)) +
					(cls == 'none' ? _('no data') : cls == 'skip' ? _('skipped') : _('%d of %d checks failed').format(c[1], n));
				const el = E('i', { 'class': 'sp-tl-cell ' + cls, 'tabindex': '0', 'aria-label': text });
				const show = () => { tip.textContent = text; };
				el.addEventListener('mouseenter', show);
				el.addEventListener('focus', show);
				return el;
			}))
		])));
		const key = (cls, text) => E('span', {}, [ E('i', { 'class': 'sp-tl-cell ' + cls }), text ]);
		return sp.section(_('Last 24 hours'), [
			sp.wide([
				E('div', { 'class': 'sp-legend' }, [
					key('ok', _('works')), key('warn', _('some checks failed')), key('bad', _('mostly failing')),
					key('skip', _('skipped')), key('none', _('no data'))
				]),
				grid,
				E('div', { 'class': 'sp-tl-axis' }, [ E('span', {}, time(0)), E('span', {}, time(BUCKETS / 2)), E('span', {}, _('now')) ]),
				tip
			])
		]);
	},

	incidentSection() {
		const list = this.st.incidents || [];
		const now = this.now();
		const get = (inc) => callExport(String(inc.id), 0).then((r) => {
			if (r.error)
				return ui.addNotification(null, E('p', r.message || r.error), 'danger');
			sp.download(r.path, r.name);
			return this.reload();
		});
		return sp.section(_('Failures'), [
			sp.wide(list.length ? E('div', { 'class': 'sp-servers' }, sp.table([ _('Started'), _('Lasted'), _('Where it failed'), _('Traffic dump') ], list.map((inc) => ({
				cls: inc.end ? '' : 'sp-ongoing',
				cells: [
					sp.time(inc.start, this.skew),
					inc.end ? sp.duration(inc.end - inc.start) : E('span', { 'class': 'label warning' }, _('ongoing, %s').format(sp.duration(now - inc.start))),
					[ E('strong', {}, this.stage(inc.worst || inc.stage).title), inc.detail ? E('div', { 'class': 'sp-muted' }, inc.detail) : '' ],
					inc.dump ? E('button', { 'class': 'cbi-button', 'name': 'incident-dump', 'type': 'button', 'click': ui.createHandlerFn(this, () => get(inc)) },
						_('Download (%s)').format(sp.bytes(inc.dump_size)))
						: E('span', { 'class': 'sp-muted' }, inc.dump_taken ? _('downloaded, removed') : inc.dump_gone ? _('removed') : inc.end ? _('none') : _('saved 2 min after the start'))
				]
			})), { 'class': 'table sp-incidents' })) : E('em', {}, _('No failures recorded.')))
		], _('The newest 100 failures are kept (a few KiB on flash). Traffic dumps take memory: a downloaded dump is removed at once, only the newest ones fitting in %d MiB stay, and none survive a reboot.').format(Math.round(((this.st.capture || {}).limit || 16777216) / 1048576)));
	},

	captureSection() {
		const c = this.st.capture || {};
		const recent = (min) => callExport('recent', min).then((r) => {
			if (r.error)
				return ui.addNotification(null, E('p', r.message || r.error), 'danger');
			sp.download(r.path, r.name);
		});
		const on = sp.checkbox(c.enabled, { 'name': 'capture-on' });
		const full = sp.checkbox(c.snaplen >= 65535, { 'name': 'full-packets' });
		[ on, full ].forEach((x) => x.input.addEventListener('change', () => { this.dirty = true; }));
		const save = () => callSet(on.input.checked, full.input.checked ? 65535 : 256).then((r) => {
			if (r.error)
				return ui.addNotification(null, E('p', r.message || r.error), 'danger');
			ui.addTimeLimitedNotification(null, E('p', _('Capture settings saved; a new dump started.')), 3000, 'info');
			return new Promise((res) => window.setTimeout(res, 1500)).then(() => this.reload());
		});
		const span = c.since ? this.now() - c.since : 0;
		const btn = (name, text, min) => E('button', { 'class': 'cbi-button', 'name': name, 'type': 'button', 'click': ui.createHandlerFn(this, () => recent(min)) }, text);
		return sp.section(_('Traffic dump'), [
			sp.row(_('State'), c.running ? [ E('span', { 'class': 'label success' }, _('RECORDING')), ' ', E('code', {}, c.iface) ]
				: E('span', { 'class': 'label' }, c.enabled ? _('NOT RUNNING') : _('OFF'))),
			sp.row(_('In memory'), '%s / %s'.format(sp.bytes(c.bytes), sp.bytes(c.limit)),
				c.since ? _('Covers the last %s. Under heavy downloads the ring covers less time.').format(sp.duration(span)) : ''),
			sp.row(_('Download'), [ btn('dump-5', _('Last 5 min'), 5), ' ', btn('dump-15', _('Last 15 min'), 15), ' ', btn('dump-all', _('Everything'), 1440) ],
				_('A .pcap file of the WAN port for Wireshark.')),
			sp.row(_('Record the dump'), on, _('Keeps the newest WAN traffic in a %s ring in memory.').format(sp.bytes(c.limit))),
			sp.row(_('Whole packets'), full, _('Off: the first 256 bytes of each packet, enough for connections, DNS and TLS handshakes. On: everything, but the ring fills much faster.')),
			sp.row('', E('button', { 'class': 'cbi-button cbi-button-save', 'name': 'save-capture', 'type': 'button', 'click': ui.createHandlerFn(this, save) }, _('Save')))
		]);
	},

	handleSave: null,
	handleSaveApply: null,
	handleReset: null
});
