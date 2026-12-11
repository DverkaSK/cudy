'use strict';
'require view';
'require rpc';
'require ui';
'require dom';
'require poll';
'require svcpanel.common as sp';

/* VPN (baseline/08-vpn.xml): the server in use, how traffic is split, the
   subscription with its nightly refresh, every server with its last check,
   and the log. Nikki's own pages stay under Services → Nikki. */

const callStatus = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_status', expect: { '': {} } });
const callSelect = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_select', params: [ 'name' ], expect: { '': {} } });
const callRun = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_run', params: [ 'what' ], expect: { '': {} } });
const callDevices = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_devices', params: [ 'macs', 'on' ], expect: { '': {} } });
const callKill = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_killswitch', params: [ 'on' ], expect: { '': {} } });

const LINK = { 'wifi-2g': _('Wi-Fi 2.4 GHz'), 'wifi-5g': _('Wi-Fi 5 GHz'), 'wired': _('cable') };

const fetchLogs = () => sp.callLogs('vpn', 300);

const GROUP_TEXT = {
	VPN: _('your choice'),
	AUTO: _('automatic'),
	EU: _('fastest in Europe'),
	LTE: _('reserve via LTE'),
	DIRECT: _('direct, no VPN')
};

function iso(t) {
	const ms = Date.parse(t || '');
	return isNaN(ms) || ms < 86400000 ? 0 : ms / 1000;
}

return view.extend({
	filter: '',
	onlyWorking: false,
	group: '',

	load() {
		return Promise.all([ sp.callStates(), callStatus(), fetchLogs() ]);
	},

	accept(r) {
		this.f = ((r[0] && r[0].features) || []).find((f) => f.id == 'vpn') ||
			{ id: 'vpn', title: 'VPN', name: 'nikki', icon: 'globe', state: 'off' };
		this.st = r[1] || {};
		this.logs = r[2] || {};
		this.skew = this.st.now ? this.st.now - Date.now() / 1000 : 0;
	},

	render(r) {
		this.accept(r);
		this.root = E('div');
		this.draw();
		poll.add(() => this.load().then((x) => { this.accept(x); this.draw(true); }), 10);
		sp.freshMenu();
		return E([], [ sp.css(), this.root ]);
	},

	reload() {
		return this.load().then((x) => { this.accept(x); this.draw(); });
	},

	/* polling redraws everything but the servers table and the log, so typing in the filter is not lost */
	draw(soft) {
		if (soft && this.parts) {
			dom.content(this.parts.status, sp.statusSection(this.f, () => this.reload(), this.linkRows()));
			dom.content(this.parts.conn, this.connSection());
			dom.content(this.parts.sub, this.subSection());
			if (!this.deviceBusy)
				dom.content(this.parts.devices, this.deviceSection());
			this.fillServers();
			return;
		}
		this.parts = {
			status: E('div', {}, sp.statusSection(this.f, () => this.reload(), this.linkRows())),
			conn: E('div', {}, this.connSection()),
			sub: E('div', {}, this.subSection())
		};
		dom.content(this.root, sp.page(_('VPN'), this.f.description || '', [
			this.parts.status,
			this.parts.conn,
			this.parts.sub,
			this.parts.devices = E('div', {}, this.deviceSection()),
			this.serverSection(),
			this.logSection()
		]));
	},

	delay(ms) {
		if (ms == null)
			return E('span', { 'class': 'sp-muted' }, _('not checked'));
		if (!ms)
			return E('span', { 'class': 'label warning' }, _('NO ANSWER'));
		return E('span', { 'class': ms < 300 ? 'sp-on-text' : 'sp-warn-text' }, _('%d ms').format(ms));
	},

	ago(t) {
		return t ? _('%s ago').format(sp.duration(this.st.now - t)) : '—';
	},

	/* Nikki's own pages and Mihomo's dashboard, for what this page does not show */
	linkRows() {
		const nikki = E('a', { 'class': 'cbi-button', 'href': L.url('admin/services/nikki') }, _('Nikki'));
		const dash = E('button', { 'class': 'cbi-button', 'type': 'button', 'name': 'vpn-dashboard',
			'disabled': this.st.running ? null : '',
			'click': ui.createHandlerFn(this, () => L.require('tools.nikki')
				.then((n) => n.openDashboard())
				.catch((e) => ui.addNotification(null, E('p', _('Could not open the dashboard: %s').format(e && e.message || e)), 'danger'))) },
			_('Mihomo dashboard'));
		return [ sp.row(_('More'), [ nikki, ' ', dash ],
			_('Nikki: its full settings and logs. Mihomo: live connections, traffic and rules in its own web panel.')) ];
	},

	connSection() {
		const st = this.st;
		if (!st.running)
			return sp.section(_('Connection'), [
				sp.row(_('Server'), E('span', { 'class': 'sp-muted' }, _('The VPN is not running: devices on the list go directly.')))
			]);
		const cur = st.current || {};
		const manual = st.mode == 'manual';
		const route = (st.chain || []).slice(0, -1).map((g) => E('span', { 'class': 'sp-hop' }, [ E('code', {}, g), ' ', E('small', { 'class': 'sp-muted' }, GROUP_TEXT[g] || ''), ' → ' ]));
		const back = E('button', { 'class': 'cbi-button cbi-button-action', 'name': 'vpn-auto', 'type': 'button',
			'click': ui.createHandlerFn(this, () => this.choose(null)) }, _('Back to automatic'));
		return sp.section(_('Connection'), [
			sp.row(_('Server'), [
				E('strong', { 'class': 'sp-vpn-current' }, cur.name == 'DIRECT' ? _('none: direct') : (cur.name || '—')), ' ',
				cur.name && cur.name != 'DIRECT' ? this.delay(cur.delay) : '', ' ',
				cur.type ? E('small', { 'class': 'sp-muted' }, cur.type) : ''
			], manual ? _('Chosen by hand; stays even if it stops working.')
				: _('The fastest working European server.')),
			sp.row(_('Mode'), manual ? [ E('span', { 'class': 'label warning' }, _('BY HAND')), ' ', back ] : E('span', { 'class': 'label success' }, _('AUTOMATIC'))),
			sp.row(_('Route'), [].concat(route, [ E('span', {}, cur.name || '—') ]),
				_('Europe, then LTE reserve, then directly.')),
			sp.row(_('Kill switch'), this.killEl(),
				_('No working server: foreign sites wait instead of going directly. Switching restarts the VPN for a few seconds.'))
		]);
	},

	subSection() {
		const st = this.st, s = st.state || {}, lr = s.last_refresh, ls = s.last_scan, info = s.sub_info;
		const busy = st.busy;
		const btn = (what, text) => E('button', { 'class': 'cbi-button cbi-button-action', 'name': 'vpn-' + what, 'type': 'button',
			'disabled': busy || !st.sub_set && what == 'sub' ? '' : null,
			'click': ui.createHandlerFn(this, () => this.run(what)) }, text);
		const running = (what) => busy && busy.what == what
			? [ E('span', { 'class': 'label important spinning' }, _('RUNNING')), ' ', E('small', { 'class': 'sp-muted' }, _('for %s').format(sp.duration(st.now - busy.since))) ] : [];
		const result = (x, okText) => !x ? E('span', { 'class': 'sp-muted' }, _('not yet')) : [
			E('span', { 'class': 'label ' + (x.ok ? 'success' : 'warning') }, x.ok ? _('OK') : _('FAILED')), ' ',
			sp.time(x.t, this.skew), ' ',
			E('small', { 'class': 'sp-muted' }, '(' + this.ago(x.t) + ')'), ' ',
			E('small', {}, x.ok ? okText(x) : (x.msg || ''))
		];
		const rows = [
			sp.row(_('Subscription'), st.sub_set ? E('code', {}, st.sub_host || '?') : E('span', { 'class': 'sp-warn-text' }, _('not set')),
				_('The link is kept only on the router (uci svcpanel.vpn.sub_url).'))
		];
		if (info && info.total)
			rows.push(sp.row(_('Traffic'), '%s / %s'.format(sp.bytes((info.download || 0) + (info.upload || 0)), sp.bytes(info.total)),
				info.expire ? _('Paid until %s').format(new Date(info.expire * 1000).toLocaleDateString()) : null));
		rows.push(
			sp.row(_('Refresh'), [].concat(result(lr, (x) => _('%d of %d servers work; %d new, %d gone').format(x.working, x.total, x.added || 0, x.removed || 0)), [ ' ' ], running('sub')),
				_('Nightly at %s; the new list is used only if some of its servers work.').format(st.refresh_at || '03:00')),
			sp.row(_('Server check'), [].concat(result(ls, (x) => _('%d of %d servers work').format(x.working, x.total)), [ ' ' ], running('scan')),
				st.scan_every >= 60 ? _('Every %d h.').format(Math.round(st.scan_every / 60))
					: _('Every %d min.').format(st.scan_every)),
			sp.row(_('Rules'), this.listsText()),
			sp.row(_('Now'), [ btn('sub', _('Refresh subscription')), ' ', btn('scan', _('Check all servers')) ],
				_('A full check of all servers takes a few minutes; traffic keeps flowing.'))
		);
		return sp.section(_('Subscription'), rows);
	},

	listsText() {
		const l = this.st.lists || {}, s = (this.st.state || {}).last_lists;
		const dom_ = (l['ru-direct-domains'] || 0) + (l['ru-whitelist'] || 0) + (l['ru-roscom'] || 0) + (l['ru-domains'] || 0);
		const net = (l['ru-direct-ip'] || 0) + (l['ru-ip'] || 0);
		if (!dom_ && !net)
			return E('span', { 'class': 'sp-muted' }, '—');
		return E('small', { 'class': 'sp-muted', 'title': _('Directly: .ru .su .рф .москва, Russian service domains (ru-direct, roscomvpn, category-ru) and Russian networks (RIPE, geoip RU). Always through the VPN: Instagram, Facebook, WhatsApp, TikTok, Telegram. Refreshed nightly.') }, [
			_('RU directly: %d domains, %d networks').format(dom_, net),
			s ? ' · ' + _('updated %s').format(this.ago(s.t)) : ''
		]);
	},

	killEl() {
		const cb = sp.checkbox(!!this.st.killswitch, { 'name': 'vpn-killswitch' });
		cb.input.addEventListener('change', () => {
			const on = cb.input.checked;
			cb.input.disabled = true;
			callKill(on).then((r) => {
				if (r && r.error) {
					cb.input.checked = !on;
					ui.addNotification(null, E('p', r.message || r.error), 'danger');
				}
				else
					ui.addTimeLimitedNotification(null, E('p', on ? _('Kill switch on.') : _('Kill switch off.')), 4000, 'info');
				return this.reload();
			}).finally(() => { cb.input.disabled = false; });
		});
		return cb;
	},

	/* the VPN switch of one device: all of its addresses follow it */
	deviceSwitch(d) {
		const cb = sp.checkbox(d.vpn != 'off', { 'name': 'vpn-device', 'aria-label': _('VPN for %s').format(d.name || d.host || d.addrs[0].mac) });
		if (d.vpn == 'partial')
			cb.input.indeterminate = true;
		cb.input.addEventListener('change', () => {
			const on = cb.input.checked;
			cb.input.disabled = true;
			this.deviceBusy = true;
			callDevices(d.addrs.map((a) => a.mac), on).then((r) => {
				if (r && r.error) {
					cb.input.checked = !on;
					ui.addNotification(null, E('p', r.message || r.error), 'danger');
				}
				else
					ui.addTimeLimitedNotification(null, E('p', (on ? _('%s now goes through the VPN.') : _('%s now goes directly.')).format(d.name || d.host || d.addrs[0].mac)), 4000, 'info');
			}).finally(() => {
				this.deviceBusy = false;
				cb.input.disabled = false;
				return this.reload();
			});
		});
		return cb;
	},

	deviceSection() {
		const list = this.st.known || [];
		const rows = list.map((d) => ({
			cls: d.vpn != 'off' ? 'sp-current' : '',
			cells: [
				E('div', {}, [
					E('strong', {}, d.name || d.host || _('Unknown device')),
					d.name && d.host && d.name.indexOf(d.host) < 0 ? E('small', { 'class': 'sp-muted' }, ' ' + d.host) : '',
					d.vpn == 'partial' ? [ ' ', E('span', { 'class': 'label warning' }, _('PARTLY')) ] : ''
				].flat()),
				E('div', { 'class': 'sp-addrs' }, d.addrs.map((a) => E('div', {}, [
					E('span', { 'class': 'sp-dot' + (a.online ? ' is-on' : '') }), ' ',
					E('code', {}, a.mac), ' ',
					a.ip ? E('small', { 'class': 'sp-muted' }, a.ip + ' ') : '',
					a.link ? E('small', { 'class': 'sp-muted' }, LINK[a.link] || a.link) : '',
					a.random ? [ ' ', E('span', { 'class': 'label', 'title': _('The device made this address up. It keeps it for this network, but forgetting the network or switching to a new random address takes it off the VPN list.') }, _('RANDOM MAC')) ] : '',
					d.vpn == 'partial' && !a.vpn ? [ ' ', E('small', { 'class': 'sp-warn-text' }, _('not on the VPN')) ] : ''
				].flat()))),
				this.deviceSwitch(d)
			]
		}));
		const n = list.filter((d) => d.vpn != 'off').length;
		return sp.section(_('Devices'), [
			sp.wide(rows.length ? sp.table([ _('Device'), _('Addresses'), _('VPN') ], rows, { 'class': 'table sp-device-table' })
				: E('em', { 'class': 'sp-muted' }, _('No devices seen yet.')))
		], _('%d of %d go through the VPN, the rest directly. Applies at once.').format(n, list.length));
	},

	serverSection() {
		const search = E('input', { 'type': 'text', 'class': 'cbi-input-text', 'name': 'server-filter', 'placeholder': _('Filter: country, city, protocol'), 'value': this.filter });
		search.addEventListener('input', () => { this.filter = search.value; this.fillServers(); });
		const only = sp.checkbox(this.onlyWorking, { 'name': 'only-working' });
		only.input.addEventListener('change', () => { this.onlyWorking = only.input.checked; this.fillServers(); });
		const grp = E('select', { 'class': 'cbi-input-select', 'name': 'server-group' }, [
			E('option', { 'value': '' }, _('All servers')),
			E('option', { 'value': 'EU' }, _('Automatic choice: Europe')),
			E('option', { 'value': 'LTE' }, _('Reserve: LTE')),
			E('option', { 'value': '-' }, _('Others (by hand only)'))
		]);
		grp.value = this.group;
		grp.addEventListener('change', () => { this.group = grp.value; this.fillServers(); });
		this.count = E('span', { 'class': 'sp-count' });
		this.tableBox = E('div', { 'class': 'sp-servers' });
		this.fillServers();
		return sp.section(_('Servers'), [
			sp.wide(E('div', { 'class': 'sp-logtools' }, [ search, grp, E('label', { 'class': 'sp-live' }, [ only, _('Only working') ]), this.count ])),
			sp.wide(this.tableBox)
		], _('Every server of the subscription with its last check. "Use" picks one by hand; automatic choice uses only the European and LTE groups.'));
	},

	fillServers() {
		if (!this.tableBox)
			return;
		const st = this.st, cur = (st.current || {}).name, manual = st.mode == 'manual';
		const q = this.filter.trim().toLowerCase();
		const all = st.servers || [];
		const rank = (s) => s.name == cur ? -1 : s.delay ? 0 : s.delay == null ? 1 : 2;
		const list = all.filter((s) =>
			(!q || (s.name + ' ' + s.type).toLowerCase().indexOf(q) >= 0) &&
			(!this.onlyWorking || s.delay > 0) &&
			(!this.group || (this.group == '-' ? !s.group : s.group == this.group))
		).sort((a, b) => rank(a) - rank(b) || (a.delay || 0) - (b.delay || 0) || a.name.localeCompare(b.name));
		const working = all.filter((s) => s.delay > 0).length;
		this.count.textContent = _('%d shown · %d of %d work').format(list.length, working, all.length);
		if (!st.running) {
			dom.content(this.tableBox, E('em', { 'class': 'sp-muted' }, _('The VPN is not running.')));
			return;
		}
		const rows = list.map((s) => ({
			cls: s.name == cur ? 'sp-current' : (s.delay === 0 ? 'bad' : ''),
			cells: [
				E('span', {}, [ s.name ].concat(s.name == cur ? [ ' ', E('span', { 'class': 'label success' }, manual ? _('IN USE · BY HAND') : _('IN USE')) ] : [])),
				E('small', {}, s.type + (s.udp ? '' : ' · ' + _('no UDP'))),
				this.delay(s.delay),
				s.group ? E('code', {}, s.group) : E('span', { 'class': 'sp-muted' }, '—'),
				iso(s.tested) ? E('small', { 'class': 'sp-muted' }, this.ago(iso(s.tested))) : E('small', { 'class': 'sp-muted' }, '—'),
				s.name == cur && manual ? '' : E('button', { 'class': 'cbi-button', 'name': 'use-server', 'type': 'button',
					'click': ui.createHandlerFn(this, () => this.choose(s.name)) }, _('Use'))
			]
		}));
		dom.content(this.tableBox, rows.length
			? sp.table([ _('Server'), _('Protocol'), _('Delay'), _('Group'), _('Checked'), '' ], rows, { 'class': 'table sp-server-table' })
			: E('em', { 'class': 'sp-muted' }, _('No servers match.')));
	},

	choose(name) {
		return callSelect(name || '').then((r) => {
			if (r && r.error)
				ui.addNotification(null, E('p', _('Not switched: %s').format(r.message || r.error)), 'danger');
			else
				ui.addTimeLimitedNotification(null, E('p', name ? _('New connections now go through %s.').format(name) : _('Back to automatic choice.')), 4000, 'info');
			return this.reload();
		});
	},

	run(what) {
		return callRun(what).then((r) => {
			if (r && r.error)
				ui.addNotification(null, E('p', r.message || r.error), 'danger');
			else
				ui.addTimeLimitedNotification(null, E('p', what == 'sub'
					? _('Refreshing the subscription: download, then a test of every server. This takes a few minutes.')
					: _('Checking every server. This takes a few minutes.')), 5000, 'info');
			return this.reload();
		});
	},

	logSection() {
		const files = () => this.logs.files || {};
		const ours = sp.logView(this.logs.syslog || [], { fetch: () => fetchLogs().then((r) => { this.logs = r || {}; return this.logs.syslog || []; }) });
		const app = sp.logView(files()['/var/log/nikki/app.log'] || [], { fetch: () => fetchLogs().then((r) => { this.logs = r || {}; return files()['/var/log/nikki/app.log'] || []; }) });
		const core = sp.logView(files()['/var/log/nikki/core.log'] || [], { fetch: () => fetchLogs().then((r) => { this.logs = r || {}; return files()['/var/log/nikki/core.log'] || []; }) });
		const views = { ours: ours, app: app, core: core };
		const texts = {
			ours: _('Subscription refreshes and server checks.'),
			app: _('Nikki: start, stop and the firewall rules.'),
			core: _('Mihomo, the VPN core: connection errors and warnings.')
		};
		const box = E('div', {}, ours);
		const descr = E('div', { 'class': 'cbi-value-description' }, texts.ours);
		const tabs = sp.tabs([ [ 'ours', _('Refresh and checks') ], [ 'app', _('Nikki') ], [ 'core', _('Mihomo') ] ], (id) => {
			dom.content(box, views[id]);
			descr.textContent = texts[id];
			views[id].refresh();
		});
		return E('div', { 'class': 'cbi-section sp-logsection' }, [ E('h3', {}, _('Log')), tabs, descr, box ]);
	},

	handleSave: null,
	handleSaveApply: null,
	handleReset: null
});
