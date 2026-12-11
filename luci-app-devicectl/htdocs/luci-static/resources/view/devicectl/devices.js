'use strict';
'require view';
'require rpc';
'require ui';
'require poll';
'require dom';
'require devicectl.icons as icons';

/* Devices: every device on the home network (specs/002-device-control).
   Layout after the people and person views of tickcount/luci-app-dawnline (MIT). */

const callList = rpc.declare({ object: 'luci.devicectl', method: 'list', expect: { '': {} } });
const callSet = rpc.declare({ object: 'luci.devicectl', method: 'set',
	params: [ 'mac', 'name', 'kind', 'blocked', 'limit_down', 'limit_up' ], expect: { '': {} } });
const callCounters = rpc.declare({ object: 'luci.devicectl', method: 'counters', expect: { '': {} } });
const callForget = rpc.declare({ object: 'luci.devicectl', method: 'forget', params: [ 'mac' ], expect: { '': {} } });
/* the router's VPN, when luci-app-svcpanel and Nikki are installed (baseline/08-vpn.xml R-VPN-ALLOW) */
const callVpn = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_status', params: [ 'brief' ], expect: { '': {} } });
const callVpnSet = rpc.declare({ object: 'luci.svcpanel', method: 'vpn_devices', params: [ 'macs', 'on' ], expect: { '': {} } });

/* the device list, with the VPN list beside it when there is one */
function listAll() {
	return Promise.all([ callList(), callVpn(true).catch(() => null) ]).then((r) => {
		const res = r[0] || {};
		res.vpn = r[1] && !r[1].error && r[1].devices ? r[1] : null;
		return res;
	});
}

const KINDS = {
	computer: _('Computer'), laptop: _('Laptop'), phone: _('Phone'), tablet: _('Tablet'), tv: _('TV'),
	console: _('Game console'), iot: _('Smart device'), router: _('Router'), unknown: _('Unknown')
};
const LINKS = { wired: _('Cable'), 'wifi-2g': _('Wi-Fi 2.4 GHz'), 'wifi-5g': _('Wi-Fi 5 GHz') };

function icon(kind, online) {
	const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" ' +
		'stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
		(icons.paths[kind] || icons.paths.unknown) + '</svg>';
	const el = E('span', { 'class': 'dc-icon' + (online ? ' is-online' : '') });
	el.innerHTML = svg;
	return el;
}

function bytes(n) {
	n = +n || 0;
	if (n < 1024) return _('%d B').format(n);
	if (n < 1048576) return _('%.1f KiB').format(n / 1024);
	if (n < 1073741824) return _('%.1f MiB').format(n / 1048576);
	return _('%.2f GiB').format(n / 1073741824);
}

function rate(n) {
	n = +n || 0;
	if (n < 1024) return _('%d B/s').format(n);
	if (n < 1048576) return _('%.0f KiB/s').format(n / 1024);
	return _('%.2f MiB/s').format(n / 1048576);
}

/* MiB/s text <-> hundredths of MiB/s as stored (data-model.md Device.limit_*) */
function limitValue(text) {
	const t = String(text || '').trim().replace(',', '.');
	if (t == '')
		return 0;
	const v = Math.round(parseFloat(t) * 100);
	return (isFinite(v) && v >= 1 && v <= 100000 && /^[0-9]*\.?[0-9]*$/.test(t)) ? v : null;
}

/* slider stops, MiB/s; one more stop past the end means no limit */
const STOPS = [ 0.05, 0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 5, 7.5, 10, 15, 20, 30, 50, 75, 100 ];

function stopOf(v) {
	if (!(v > 0))
		return STOPS.length;
	let best = 0;
	STOPS.forEach((s, i) => { if (Math.abs(Math.log(s / v)) < Math.abs(Math.log(STOPS[best] / v))) best = i; });
	return best;
}

function speedText(v) {
	return v > 0 ? _('%s MiB/s').format(String(+v.toFixed(2))) : _('no limit');
}

function globe() {
	const el = E('span', { 'class': 'dc-mark-icon' });
	el.innerHTML = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" ' +
		'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/>' +
		'<path d="M2 12h20"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>';
	return el;
}

/* chevron for the pill links */
function chevron(dir) {
	const el = E('span', { 'class': 'dc-chev' });
	el.innerHTML = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" ' +
		'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="' + (dir == 'left' ? 'M15 18l-6-6 6-6' : 'M9 18l6-6-6-6') + '"/></svg>';
	return el;
}

function ago(now, t) {
	if (!t)
		return '';
	const s = Math.max(0, now - t);
	if (s < 60) return _('%d s').format(s);
	if (s < 3600) return _('%d min').format(Math.floor(s / 60));
	if (s < 86400) return _('%d h').format(Math.floor(s / 3600));
	return _('%d d').format(Math.floor(s / 86400));
}

function stateLine(d, now) {
	if (d.online)
		return E('span', { 'class': 'dc-on' }, _('online for %s').format(ago(now, d.online_since)));
	if (d.last_seen)
		return E('span', { 'class': 'dc-off' }, _('offline for %s').format(ago(now, d.last_seen)));
	return E('span', { 'class': 'dc-off' }, _('offline'));
}

return view.extend({
	devices: [],
	now: 0,
	query: '',
	filter: null,
	current: null,
	scrollY: 0,
	rates: {},
	lastCounters: null,

	load() {
		return listAll();
	},

	accept(r) {
		this.devices = (r && r.devices) || [];
		this.vpn = r && r.vpn;
		this.vpnMacs = {};
		((this.vpn && this.vpn.devices) || []).forEach((x) => { if (x.mac) this.vpnMacs[x.mac.toLowerCase()] = true; });
		this.now = (r && r.now) || Math.floor(Date.now() / 1000);
	},

	render(r) {
		this.accept(r);
		this.root = E('div', { 'class': 'dc-root' });
		this.draw();
		poll.add(L.bind(function() {
			if (this.current)
				return;
			return listAll().then(L.bind(function(res) { this.accept(res); this.draw(); }, this));
		}, this), 30);
		poll.add(L.bind(this.pollRates, this), 3);
		return E([], [
			E('link', { 'rel': 'stylesheet', 'href': L.resource('devicectl/devicectl.css') }),
			this.root
		]);
	},

	/* Live speed from two counter readings (contracts/rpc.md counters). */
	pollRates() {
		return callCounters().then(L.bind(function(c) {
			const t = Date.now() / 1000, prev = this.lastCounters;
			this.lastCounters = { t: t, dev: (c && c.dev) || {} };
			if (!prev)
				return;
			const dt = Math.max(0.5, t - prev.t), rates = {};
			for (const mac in this.lastCounters.dev) {
				const now = this.lastCounters.dev[mac], was = prev.dev[mac] || [ 0, 0 ];
				rates[mac] = [ 0, 1 ].map((i) => now[i] >= was[i] ? (now[i] - was[i]) / dt : 0);
			}
			this.rates = rates;
			this.ratesReady = true;
			this.root.querySelectorAll('[data-rate]').forEach((el) => {
				const r = rates[el.getAttribute('data-rate')] || [ 0, 0 ];
				el.textContent = this.rateText(el.getAttribute('data-rate'));
			});
		}, this)).catch(() => {});
	},

	rateText(mac) {
		if (!this.ratesReady)
			return '↓ …  ↑ …';
		const r = this.rates[mac] || [ 0, 0 ];
		return '↓ ' + rate(r[0]) + '  ↑ ' + rate(r[1]);
	},

	refresh() {
		return listAll().then(L.bind(function(r) { this.accept(r); this.draw(); }, this));
	},

	draw() {
		const d = this.current && this.devices.find((x) => x.mac == this.current);
		dom.content(this.root, d ? this.renderDevice(d) : this.renderList());
	},

	matches(d) {
		const q = this.query.trim().toLowerCase();
		if (q && ![ d.name, d.hostname, d.mac, d.ipv4 ].concat(d.ipv6 || [])
			.some((v) => v && String(v).toLowerCase().indexOf(q) >= 0))
			return false;
		if (this.filter == 'online') return d.online;
		if (this.filter == 'blocked') return d.blocked;
		if (this.filter == 'limited') return d.limit_down > 0 || d.limit_up > 0;
		return true;
	},

	renderList() {
		const all = this.devices;
		const shown = all.filter((d) => this.matches(d))
			.sort((a, b) => (b.online - a.online) || String(a.name).localeCompare(String(b.name)));
		const groups = [
			[ _('New devices'), shown.filter((d) => d.is_new && !d.blocked) ],
			[ _('Online'), shown.filter((d) => !d.is_new && !d.blocked && d.online) ],
			[ _('Offline'), shown.filter((d) => !d.is_new && !d.blocked && !d.online) ],
			[ _('Blocked'), shown.filter((d) => d.blocked) ]
		];
		const online = all.filter((d) => d.online).length;

		const search = E('input', {
			'type': 'search', 'class': 'dc-search', 'placeholder': _('Search by name, address or MAC'),
			'value': this.query,
			'input': L.bind(function(ev) {
				this.query = ev.target.value;
				const pos = ev.target.selectionStart;
				this.draw();
				const el = this.root.querySelector('.dc-search');
				el.focus();
				el.setSelectionRange(pos, pos);
			}, this)
		});
		const chip = (id, label) => E('button', {
			'class': 'dc-chip' + (this.filter == id ? ' active' : ''),
			'click': L.bind(function() { this.filter = (this.filter == id) ? null : id; this.draw(); }, this)
		}, label);

		return E('div', {}, [
			E('h2', {}, _('Devices')),
			E('div', { 'class': 'dc-summary' },
				_('%d devices · %d online').format(all.length, online)),
			E('div', { 'class': 'dc-tools' }, [
				search,
				chip('online', _('Online')), chip('blocked', _('Blocked')), chip('limited', _('Limited'))
			]),
			E('div', {}, groups.filter((g) => g[1].length).map((g) => E('section', { 'class': 'dc-group' }, [
				E('h3', {}, [ g[0], ' ', E('span', { 'class': 'dc-count' }, String(g[1].length)) ]),
				E('div', { 'class': 'dc-grid' }, g[1].map((d) => this.renderCard(d)))
			]))),
			shown.length ? '' : E('p', { 'class': 'dc-empty' }, _('No devices match.'))
		]);
	},

	renderCard(d) {
		const marks = [];
		if (d.blocked)
			marks.push(E('span', { 'class': 'dc-mark dc-mark-blocked' }, _('no internet')));
		if (d.random_mac)
			marks.push(E('span', { 'class': 'dc-mark', 'title':
				_('Random hardware address: if the device changes it, it shows up as a new device without its settings.') },
				_('random MAC')));
		if (this.vpnMacs[d.mac.toLowerCase()])
			marks.unshift(E('span', { 'class': 'dc-mark dc-mark-vpn', 'title': _("Goes through the router's VPN") }, [ globe(), _('VPN') ]));
		if (d.limit_down > 0)
			marks.push(E('span', { 'class': 'dc-mark' }, '↓ %.2f MiB/s'.format(d.limit_down / 100)));
		if (d.limit_up > 0)
			marks.push(E('span', { 'class': 'dc-mark' }, '↑ %.2f MiB/s'.format(d.limit_up / 100)));

		const open = L.bind(function() { this.scrollY = window.scrollY; this.current = d.mac; this.draw(); window.scrollTo(0, 0); }, this);
		return E('div', {
			'class': 'dc-card' + (d.blocked ? ' blocked' : '') + (d.online ? ' online' : ''),
			'role': 'button', 'tabindex': '0', 'data-mac': d.mac,
			'click': open,
			'keydown': (ev) => { if (ev.key == 'Enter' || ev.key == ' ') { ev.preventDefault(); open(); } }
		}, [
			E('div', { 'class': 'dc-card-head' }, [
				icon(d.kind, d.online),
				E('div', { 'class': 'dc-card-title' }, [
					E('strong', {}, d.name),
					E('small', {}, stateLine(d, this.now))
				])
			]),
			E('div', { 'class': 'dc-card-meta' }, [
				E('span', {}, d.ipv4 || _('no IPv4')),
				LINKS[d.link] ? E('span', {}, LINKS[d.link]) : '',
				d.signal ? E('span', {}, '%d dBm'.format(d.signal)) : ''
			]),
			/* every card has the same rows, empty or not, so all are one size */
			E('div', { 'class': 'dc-card-rate' }, [
				d.online && !d.blocked ? E('span', { 'data-rate': d.mac }, this.rateText(d.mac)) : E('span', {}, ' '),
				d.usage && (d.usage.today[0] + d.usage.today[1]) > 0 ? E('span', { 'class': 'dc-today' }, _('today %s').format(bytes(d.usage.today[0] + d.usage.today[1]))) : ''
			]),
			E('div', { 'class': 'dc-marks' }, marks)
		]);
	},

	/* the same device on another home network has another random address and
	   the same hostname: the VPN switch covers all of them */
	vpnAddrs(d) {
		const h = (d.hostname || '').toLowerCase();
		const macs = h ? this.devices.filter((x) => (x.hostname || '').toLowerCase() == h).map((x) => x.mac.toLowerCase()) : [];
		return macs.length ? macs : [ d.mac.toLowerCase() ];
	},

	renderVpn(d) {
		if (!this.vpn)
			return '';
		const macs = this.vpnAddrs(d);
		const on = macs.filter((m) => this.vpnMacs[m]).length;
		const id = 'dc-vpn-' + d.mac.replace(/:/g, '');
		const input = E('input', { 'type': 'checkbox', 'id': id, 'name': 'vpn', 'checked': on ? '' : null });
		if (on && on < macs.length)
			input.indeterminate = true;
		input.addEventListener('change', () => {
			const want = input.checked;
			input.disabled = true;
			callVpnSet(macs, want).then((res) => {
				if (res && res.error) {
					input.checked = !want;
					return ui.addNotification(null, E('p', res.message || res.error), 'danger');
				}
				ui.addTimeLimitedNotification(null, E('p', want ? _('This device now goes through the VPN.') : _('This device now goes directly, without the VPN.')), 3000, 'info');
				return this.refresh();
			}).finally(() => { input.disabled = false; });
		});
		return E('section', { 'class': 'dc-panel' }, [
			E('h3', {}, _('VPN')),
			E('div', { 'class': 'dc-switch-row' }, [
				E('label', { 'for': id }, _("Through the router's VPN")),
				E('div', { 'class': 'cbi-checkbox' }, [ input, E('label', { 'for': id }) ])
			]),
			E('p', { 'class': 'dc-hint' }, on
				? _('Foreign sites go through the VPN; Russian sites go directly.')
				: _('Everything goes directly, with the DPI bypass and the Telegram proxy as before.')),
			macs.length > 1 ? E('small', { 'class': 'dc-hint' }, _('Applies to all %d addresses of this device (one per home network).').format(macs.length)) : '',
			on && on < macs.length ? E('small', { 'class': 'dc-hint' }, _('Only some of its addresses are on the VPN: switch it off and on to fix that.')) : '',
			E('div', {}, E('a', { 'class': 'dc-pill', 'href': L.url('admin/services/svc-vpn') }, [ _('VPN settings'), chevron('right') ]))
		]);
	},

	renderDevice(d) {
		const back = () => { this.current = null; this.draw(); window.scrollTo(0, this.scrollY); };
		const name = E('input', { 'class': 'cbi-input-text', 'value': d.name, 'maxlength': 64 });
		const kind = E('select', { 'class': 'cbi-input-select' }, Object.keys(KINDS).map((k) =>
			E('option', { 'value': k, 'selected': k == d.kind ? '' : null }, KINDS[k])));
		const save = () => {
			const n = name.value.trim();
			return callSet(d.mac, (n == d.hostname || n == d.mac) ? '' : n, kind.value).then(L.bind(function(res) {
				if (res.error)
					return ui.addNotification(null, E('p', res.message || res.error), 'danger');
				ui.addTimeLimitedNotification(null, E('p', _('Saved')), 3000, 'info');
				return listAll().then(L.bind(function(r) { this.accept(r); this.draw(); }, this));
			}, this));
		};
		const forget = () => callForget(d.mac).then(L.bind(function(res) {
			if (res.error)
				return ui.addNotification(null, E('p', res.message || res.error), 'danger');
			return listAll().then(L.bind(function(r) { this.accept(r); back(); }, this));
		}, this));

		const setRule = (args, done) => callSet(d.mac, undefined, undefined, args.blocked, args.limit_down, args.limit_up)
			.then(L.bind(function(res) {
				if (res.error)
					return ui.addNotification(null, E('p', res.message || res.error), 'danger');
				ui.addTimeLimitedNotification(null, E('p', done), 3000, 'info');
				return this.refresh();
			}, this));
		/* one direction: a slider for quick moves and a field for an exact number;
		   both apply as soon as they are let go of */
		const limits = { down: d.limit_down > 0 ? d.limit_down / 100 : 0, up: d.limit_up > 0 ? d.limit_up / 100 : 0 };
		const send = (what) => {
			const args = { limit_down: Math.round(limits.down * 100), limit_up: Math.round(limits.up * 100) };
			const v = limits[what];
			return setRule(args, v > 0
				? (what == 'down' ? _('Download limited to %s') : _('Upload limited to %s')).format(speedText(v))
				: (what == 'down' ? _('Download not limited') : _('Upload not limited')));
		};
		const speedRow = (what, label) => {
			const v = limits[what];
			const range = E('input', { 'type': 'range', 'class': 'dc-range', 'name': 'limit_' + what,
				'min': 0, 'max': STOPS.length, 'step': 1, 'value': stopOf(v), 'aria-label': label });
			const num = E('input', { 'class': 'cbi-input-text dc-num', 'type': 'text', 'inputmode': 'decimal', 'name': 'limit_' + what + '_num',
				'placeholder': '∞', 'value': v > 0 ? String(v) : '' });
			const shown = E('strong', { 'class': 'dc-speed' }, speedText(v));
			const paint = (pos) => range.style.setProperty('--p', (pos / STOPS.length * 100) + '%');
			paint(stopOf(v));
			range.addEventListener('input', () => {
				const pos = +range.value, nv = pos >= STOPS.length ? 0 : STOPS[pos];
				paint(pos);
				shown.textContent = speedText(nv);
				num.value = nv > 0 ? String(nv) : '';
			});
			range.addEventListener('change', () => {
				const pos = +range.value;
				limits[what] = pos >= STOPS.length ? 0 : STOPS[pos];
				send(what);
			});
			const typed = () => {
				const c = limitValue(num.value);
				if (c == null)
					return ui.addNotification(null, E('p', _('Enter a speed from 0.01 to 1000 MiB/s, or leave the field empty for no limit.')), 'danger');
				if (c / 100 == limits[what])
					return;
				limits[what] = c / 100;
				send(what);
			};
			num.addEventListener('change', typed);
			num.addEventListener('keydown', (ev) => { if (ev.key == 'Enter') { ev.preventDefault(); num.blur(); } });
			return E('div', { 'class': 'dc-speedrow' }, [
				E('div', { 'class': 'dc-speedhead' }, [ E('span', {}, label), shown ]),
				E('div', { 'class': 'dc-speedctl' }, [ range, E('label', { 'class': 'dc-numwrap' }, [ num, E('span', {}, _('MiB/s')) ]) ])
			]);
		};

		const row = (label, value) => E('div', { 'class': 'dc-row' }, [ E('span', {}, label), E('span', {}, value || '—') ]);

		return E('div', { 'class': 'dc-device' }, [
			E('a', { 'class': 'dc-pill dc-back', 'href': '#', 'click': (ev) => { ev.preventDefault(); back(); } }, [ chevron('left'), _('Devices') ]),
			E('div', { 'class': 'dc-device-head' }, [
				icon(d.kind, d.online),
				E('div', {}, [ E('h2', {}, d.name), E('small', {}, stateLine(d, this.now)) ])
			]),
			E('div', { 'class': 'dc-panels' }, [
				E('div', { 'class': 'dc-col' }, [ E('section', { 'class': 'dc-panel' }, [
					E('h3', {}, _('Device')),
					E('label', {}, [ _('Name'), name ]),
					E('label', {}, [ _('Kind'), kind ]),
					d.kind_guessed ? E('small', { 'class': 'dc-hint' }, _('Kind guessed by the router')) : '',
					E('div', { 'class': 'dc-actions' }, [
						E('button', { 'class': 'cbi-button cbi-button-save', 'click': ui.createHandlerFn(this, save) }, _('Save')),
						d.online ? '' : E('button', { 'class': 'cbi-button cbi-button-remove',
							'click': ui.createHandlerFn(this, forget) }, _('Remove from list'))
					])
				]), this.renderVpn(d) ]),
				E('section', { 'class': 'dc-panel' }, [
					E('h3', {}, _('Internet access')),
					d.blocked
						? E('p', { 'class': 'dc-state-blocked' }, _('Blocked. The device stays on the home network and can open this router\'s pages, but not the internet.'))
						: E('p', {}, _('Allowed.')),
					E('div', { 'class': 'dc-actions' }, [
						d.blocked
							? E('button', { 'class': 'cbi-button cbi-button-apply', 'name': 'unblock',
								'click': ui.createHandlerFn(this, () => setRule({ blocked: false }, _('Internet allowed'))) }, _('Allow internet'))
							: E('button', { 'class': 'cbi-button cbi-button-negative', 'name': 'block',
								'click': ui.createHandlerFn(this, () => setRule({ blocked: true }, _('Internet blocked'))) }, _('Block internet'))
					]),
					E('h3', {}, _('Speed limit')),
					d.online && !d.blocked ? E('div', { 'class': 'dc-row' }, [ E('span', {}, _('Speed now')), E('span', { 'data-rate': d.mac }, this.rateText(d.mac)) ]) : '',
					E('div', { 'class': 'dc-limits' }, [ speedRow('down', _('Download')), speedRow('up', _('Upload')) ]),
					E('small', { 'class': 'dc-hint' }, _('Drag to the right end for no limit. Applies when you let go. Copying inside the home network is not limited.')),
					(d.limit_down > 0 || d.limit_up > 0) ? E('div', { 'class': 'dc-actions' }, [
						E('button', { 'class': 'cbi-button', 'name': 'remove-limit',
							'click': ui.createHandlerFn(this, () => setRule({ limit_down: 0, limit_up: 0 }, _('Speed limit removed'))) }, _('Remove limit'))
					]) : ''
				]),
				this.renderUsage(d),
				E('section', { 'class': 'dc-panel' }, [
					E('h3', {}, _('Connection')),
					row(_('MAC address'), d.mac + (d.random_mac ? ' (' + _('random') + ')' : '')),
					row(_('IPv4 address'), d.ipv4),
					row(_('IPv6 addresses'), (d.ipv6 || []).join(', ')),
					row(_('Connection'), LINKS[d.link]),
					row(_('Signal'), d.signal ? '%d dBm'.format(d.signal) : null),
					row(_('Hostname'), d.hostname),
					row(_('DHCP vendor class'), d.vendor_class),
					row(_('First seen'), d.first_seen ? new Date(d.first_seen * 1000).toLocaleString() : null),
					row(_('Last seen'), d.last_seen ? new Date(d.last_seen * 1000).toLocaleString() : null)
				])
			])
		]);
	},

	/* Today, this month and a 30-day stacked bar chart (data-model.md usage record). */
	renderUsage(d) {
		const u = d.usage || { today: [ 0, 0 ], month: [ 0, 0 ], days: [] };
		const days = [];
		for (let i = 29; i >= 0; i--)
			days.push(u.days[i] || [ 0, 0 ]);
		const max = Math.max(1, ...days.map((x) => x[0] + x[1]));
		const label = (i) => {
			const t = new Date(Date.now() - (29 - i) * 86400000);
			return t.toLocaleDateString(undefined, { day: 'numeric', month: 'short' });
		};
		const tip = E('div', { 'class': 'dc-tip', 'role': 'status' }, '');
		const bars = days.map((x, i) => {
			const total = x[0] + x[1];
			const col = E('div', { 'class': 'dc-bar', 'tabindex': '0',
				'aria-label': '%s: ↓ %s, ↑ %s'.format(label(i), bytes(x[0]), bytes(x[1])) }, total ? [
				x[1] ? E('i', { 'class': 'dc-seg-up', 'style': 'height:' + (x[1] / max * 100) + '%' }) : '',
				x[0] ? E('i', { 'class': 'dc-seg-down', 'style': 'height:' + (x[0] / max * 100) + '%' }) : ''
			] : []);
			const show = () => {
				tip.textContent = '%s · ↓ %s · ↑ %s'.format(label(i), bytes(x[0]), bytes(x[1]));
				tip.classList.add('on');
			};
			col.addEventListener('mouseenter', show);
			col.addEventListener('focus', show);
			col.addEventListener('mouseleave', () => tip.classList.remove('on'));
			col.addEventListener('blur', () => tip.classList.remove('on'));
			return col;
		});
		const table = E('table', { 'class': 'dc-table', 'hidden': '' }, [
			E('tr', {}, [ E('th', {}, _('Day')), E('th', {}, _('Download')), E('th', {}, _('Upload')) ])
		].concat(days.map((x, i) => [ x, i ]).filter((p) => p[0][0] + p[0][1]).reverse().map((p) =>
			E('tr', {}, [ E('td', {}, label(p[1])), E('td', {}, bytes(p[0][0])), E('td', {}, bytes(p[0][1])) ]))));
		const toggle = E('button', { 'class': 'dc-chip', 'type': 'button', 'click': (ev) => {
			const hide = !table.hidden;
			table.hidden = hide;
			ev.target.textContent = hide ? _('Show table') : _('Hide table');
		} }, _('Show table'));

		return E('section', { 'class': 'dc-panel dc-usage' }, [
			E('h3', {}, _('Traffic')),
			E('div', { 'class': 'dc-totals' }, [
				E('div', {}, [ E('small', {}, _('Today')), E('strong', {}, bytes(u.today[0] + u.today[1])),
					E('span', {}, '↓ %s  ↑ %s'.format(bytes(u.today[0]), bytes(u.today[1]))) ]),
				E('div', {}, [ E('small', {}, _('This month')), E('strong', {}, bytes(u.month[0] + u.month[1])),
					E('span', {}, '↓ %s  ↑ %s'.format(bytes(u.month[0]), bytes(u.month[1]))) ])
			]),
			E('div', { 'class': 'dc-legend' }, [
				E('span', {}, [ E('i', { 'class': 'dc-seg-down' }), _('Download') ]),
				E('span', {}, [ E('i', { 'class': 'dc-seg-up' }), _('Upload') ]),
				E('span', { 'class': 'dc-max' }, _('max %s a day').format(bytes(max > 1 ? max : 0)))
			]),
			E('div', { 'class': 'dc-chart' }, bars),
			E('div', { 'class': 'dc-axis' }, [ E('span', {}, label(0)), E('span', {}, _('today')) ]),
			tip,
			toggle,
			table
		]);
	},

	handleSave: null,
	handleSaveApply: null,
	handleReset: null
});
