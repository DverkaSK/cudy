'use strict';
'require view';
'require poll';
'require dom';
'require ui';
'require rpc';
'require svcpanel.common as sp';
'require svcpanel.icons as icons';

/* Services overview: a card per feature, laid out like the people view of
   luci-app-dawnline (MIT): a header with the name, how long it has been
   running and its switch, then inset blocks with what the service is doing
   now. The card opens the service's page; the switch does not. */

const callZ2 = rpc.declare({ object: 'luci.svcpanel', method: 'z2_get', expect: { '': {} } });
const callNm = rpc.declare({ object: 'luci.svcpanel', method: 'nm_status', expect: { '': {} } });
const callVpn = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_status', params: [ 'brief' ], expect: { '': {} } });

const soft = (p) => p.catch(() => ({}));

function ago(s) {
	s = Math.max(0, Math.round(s));
	if (s < 60) return _('%ds').format(s);
	if (s < 3600) return _('%dm').format(Math.floor(s / 60));
	if (s < 86400) return _('%dh %dm').format(Math.floor(s / 3600), Math.floor(s % 3600 / 60));
	return _('%dd %dh').format(Math.floor(s / 86400), Math.floor(s % 86400 / 3600));
}

return view.extend({
	data: null,
	cpu: {},
	busy: {},

	load() {
		return Promise.all([ sp.callStates(), soft(callZ2()), soft(callNm()), soft(callVpn(true)) ]);
	},

	accept(r) {
		const st = r[0] || { features: [] };
		if (this.data && st) {
			const dt = st.total_ticks - this.data.total_ticks;
			(st.features || []).forEach((f) => {
				const was = (this.data.features || []).find((x) => x.id == f.id);
				if (was && dt > 0 && f.ticks >= was.ticks)
					this.cpu[f.id] = (f.ticks - was.ticks) / dt * 100;
			});
		}
		this.data = st;
		this.z2 = r[1] || {};
		this.nm = r[2] || {};
		this.vpn = r[3] || {};
	},

	refresh() {
		return this.load().then((r) => { this.accept(r); this.draw(); });
	},

	render(r) {
		this.accept(r);
		this.grid = E('div', { 'class': 'sp-grid' });
		this.summary = E('div', { 'class': 'sp-summary' });
		this.draw();
		poll.add(() => this.refresh(), 5);
		/* LuCI keeps the menu for the whole login session: one loaded before
		   this package was installed lacks its pages, so drop it once. */
		ui.menu.load().then((m) => {
			const svc = m && m.children && m.children.admin && m.children.admin.children && m.children.admin.children.services;
			if (svc && svc.children && !svc.children['svc-netmon'])
				ui.menu.flushCache();
		}).catch(() => {});
		return E([], [
			sp.css(),
			E('div', { 'class': 'cbi-map sp-root' }, [
				E('h2', {}, _('Services')),
				this.summary,
				this.grid
			])
		]);
	},

	draw() {
		const fs = this.data.features || [];
		const on = fs.filter((f) => f.state == 'on').length;
		const failed = fs.filter((f) => f.state == 'failed').length;
		dom.content(this.summary, [
			_('%d services').format(fs.length), ' · ', _('%d running').format(on),
			failed ? ' · ' : '',
			failed ? E('span', { 'class': 'sp-bad-text' }, _('%d failed').format(failed)) : ''
		]);
		dom.content(this.grid, fs.map((f) => this.card(f)));
	},

	stateLine(f) {
		if (this.busy[f.id])
			return E('span', { 'class': 'sp-busy-text' }, _('Switching…'));
		if (f.state == 'on')
			return E('span', { 'class': 'sp-on-text' }, f.since ? _('Running for %s').format(ago((this.data.now || f.since) - f.since)) : _('Running'));
		if (f.state == 'failed')
			return E('span', { 'class': 'sp-bad-text' }, _('Failed'));
		return E('span', { 'class': 'sp-off-text' }, _('Off'));
	},

	/* the first inset block: what the service is doing now [label, value, note] */
	now(f) {
		const stage = (id) => ((this.nm.last && this.nm.last.results) || []).find((x) => x.id == id);
		const stageTitle = (id) => (((this.nm.stages || []).find((s) => s.id == id)) || {}).title || id;
		if (f.id == 'zapret2') {
			const s = (this.z2.strategies || []).find((x) => x.id == this.z2.id);
			return [
				_('HTTPS strategy'),
				this.z2.id ? (s ? s.name : _('Custom')) : '—',
				this.z2.auto_hosts != null ? _('%d sites in the auto list').format(this.z2.auto_hosts) : ''
			];
		}
		if (f.id == 'tg-ws-proxy-rs') {
			const t = stage('telegram');
			return [
				_('Telegram from the router'),
				!t ? '—' : t.status == 0 ? (t.ms ? _('%d ms').format(t.ms) : _('answers')) : t.status == 1 ? E('span', { 'class': 'sp-bad-text' }, _('no answer')) : _('not checked'),
				t ? _('checked %s ago').format(ago((this.nm.now || 0) - this.nm.last.t)) : ''
			];
		}
		if (f.id == 'vpn') {
			const v = this.vpn, cur = v.current || {}, ls = (v.state || {}).last_scan;
			if (!v.running)
				return [ _('Server'), _('not running'), '' ];
			return [
				v.mode == 'manual' ? _('Server (chosen by hand)') : _('Server'),
				cur.name == 'DIRECT' ? E('span', { 'class': 'sp-bad-text' }, _('none: direct')) : (cur.name || '—'),
				[ cur.delay ? _('%d ms').format(cur.delay) : '', ls && ls.ok ? (cur.delay ? ' · ' : '') + _('%d of %d servers work').format(ls.working, ls.total) : '' ].join('')
			];
		}
		if (f.id == 'netmon') {
			const last = this.nm.last;
			if (!last)
				return [ _('Internet'), _('not checked yet'), '' ];
			const day = (this.nm.incidents || []).filter((i) => i.start > (this.nm.now || 0) - 86400).length;
			return [
				_('Internet'),
				last.failed ? E('span', { 'class': 'sp-bad-text' }, _('fails at %s').format(stageTitle(last.failed))) : E('span', { 'class': 'sp-on-text' }, _('works')),
				day == 1 ? _('1 failure in 24 h') : day ? _('%d failures in 24 h').format(day) : _('no failures in 24 h')
			];
		}
		return null;
	},

	card(f) {
		const open = () => { location.href = L.url(f.page); };
		const cpu = this.cpu[f.id];
		const sw = sp.switchEl(f, () => {
			this.busy[f.id] = false;
			return this.refresh();
		});
		sw.input.addEventListener('change', () => { this.busy[f.id] = true; this.draw(); });
		/* the switch sits inside the card: its clicks must not open the page */
		sw.addEventListener('click', (ev) => ev.stopPropagation());
		sw.addEventListener('keydown', (ev) => ev.stopPropagation());
		const now = f.state == 'on' ? this.now(f) : null;

		return E('div', {
			'class': 'sp-card is-' + f.state,
			'role': 'link', 'tabindex': '0', 'data-id': f.id, 'aria-label': _('Open %s').format(f.title),
			'title': f.description || '',
			'click': open,
			'keydown': (ev) => { if (ev.key == 'Enter') { ev.preventDefault(); open(); } }
		}, [
			E('div', { 'class': 'sp-card-head' }, [
				icons.el(f.icon, f.state),
				E('div', { 'class': 'sp-card-title' }, [
					E('strong', {}, f.title),
					E('small', {}, [ this.stateLine(f), f.name != f.title ? E('span', { 'class': 'sp-muted' }, ' · ' + f.name) : '' ])
				]),
				sw
			]),
			now ? E('div', { 'class': 'sp-inset sp-now' }, [
				E('div', {}, [ E('small', {}, now[0]), E('strong', {}, now[1]) ]),
				now[2] ? E('small', { 'class': 'sp-note' }, now[2]) : ''
			]) : '',
			f.state == 'on' ? E('div', { 'class': 'sp-inset sp-usage' }, [
				E('div', {}, [ E('small', {}, _('Memory')), E('span', {}, sp.bytes(f.rss_kb * 1024)) ]),
				E('div', {}, [ E('small', {}, _('CPU')), E('span', {}, cpu == null ? '…' : '%.1f %%'.format(cpu)) ])
			]) : E('div', { 'class': 'sp-inset sp-off' }, f.state == 'failed'
				? (f.reason || _('Not running'))
				: _('Does not start at boot'))
		]);
	},

	handleSave: null,
	handleSaveApply: null,
	handleReset: null
});
