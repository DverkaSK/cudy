'use strict';
'require baseclass';
'require rpc';
'require ui';

/* Shared parts of the Services pages (specs/003-services-panel). They build
   LuCI's own markup (cbi-map, cbi-section, cbi-value rows, cbi-checkbox,
   label, table) so the installed theme draws them like every other page. */

const callStates = rpc.declare({ object: 'luci.svcpanel', method: 'states', expect: { '': {} } });
const callToggle = rpc.declare({ object: 'luci.svcpanel', method: 'toggle', params: [ 'id', 'on' ], expect: { '': {} } });
const callRestart = rpc.declare({ object: 'luci.svcpanel', method: 'restart', params: [ 'id' ], expect: { '': {} } });
const callLogs = rpc.declare({ object: 'luci.svcpanel', method: 'logs', params: [ 'id', 'lines' ], expect: { '': {} } });

const STATE = {
	on: [ 'success', _('RUNNING') ],
	off: [ '', _('STOPPED') ],
	failed: [ 'warning', _('FAILED') ],
	busy: [ 'important', _('SWITCHING…') ]
};

let uid = 0;

return baseclass.extend({
	callStates: callStates,
	callToggle: callToggle,
	callRestart: callRestart,
	callLogs: callLogs,

	css() {
		return E('link', { 'rel': 'stylesheet', 'href': L.resource('svcpanel/svcpanel.css') });
	},

	bytes(n) {
		n = +n || 0;
		if (n < 1024) return '%d B'.format(n);
		if (n < 1048576) return '%.1f KiB'.format(n / 1024);
		if (n < 1073741824) return '%.1f MiB'.format(n / 1048576);
		return '%.2f GiB'.format(n / 1073741824);
	},

	duration(s) {
		s = Math.max(0, Math.round(s));
		if (s < 60) return _('%d s').format(s);
		if (s < 3600) return _('%d min %d s').format(Math.floor(s / 60), s % 60);
		if (s < 86400) return _('%d h %d min').format(Math.floor(s / 3600), Math.floor(s % 3600 / 60));
		return _('%d d %d h').format(Math.floor(s / 86400), Math.floor(s % 86400 / 3600));
	},

	time(t, skew) {
		return t ? new Date((t - (skew || 0)) * 1000).toLocaleString(undefined,
			{ day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', second: '2-digit' }) : '—';
	},

	/* ---- LuCI markup ---- */

	page(title, descr, children) {
		return E('div', { 'class': 'cbi-map sp-root' }, [
			E('h2', {}, title),
			descr ? E('div', { 'class': 'cbi-map-descr' }, descr) : ''
		].concat(children));
	},

	section(title, rows, descr, attrs) {
		return E('div', Object.assign({ 'class': 'cbi-section' }, attrs || {}), [
			title ? E('h3', {}, title) : '',
			descr ? E('div', { 'class': 'cbi-section-descr' }, descr) : '',
			E('div', { 'class': 'cbi-section-node' }, rows)
		]);
	},

	row(title, field, description, attrs) {
		return E('div', Object.assign({ 'class': 'cbi-value' }, attrs || {}), [
			title != null ? E('label', { 'class': 'cbi-value-title' }, title) : '',
			E('div', { 'class': 'cbi-value-field' }, [
				/* one box, so the theme's grid keeps text, labels and buttons together */
				E('div', { 'class': 'sp-field' }, [].concat(field == null ? [] : field)),
				description ? E('div', { 'class': 'cbi-value-description' }, description) : ''
			])
		]);
	},

	/* a full-width row (no title) */
	wide(children, attrs) {
		return E('div', Object.assign({ 'class': 'cbi-value' }, attrs || {}), E('div', { 'class': 'cbi-value-field' }, children));
	},

	checkbox(checked, attrs) {
		const id = 'sp-cb-' + (++uid);
		const input = E('input', Object.assign({ 'type': 'checkbox', 'id': id, 'checked': checked ? '' : null }, attrs || {}));
		const el = E('div', { 'class': 'cbi-checkbox' }, [ input, E('label', { 'for': id }) ]);
		el.input = input;
		return el;
	},

	label(state) {
		const s = STATE[state] || [ '', state ];
		return E('span', { 'class': 'label' + (s[0] ? ' ' + s[0] : ''), 'data-state': state }, s[1]);
	},

	table(head, rows, attrs) {
		return E('table', Object.assign({ 'class': 'table' }, attrs || {}), [
			E('tr', { 'class': 'tr table-titles' }, head.map((h) => E('th', { 'class': 'th' }, h)))
		].concat(rows.map((r) => E('tr', { 'class': 'tr' + (r.cls ? ' ' + r.cls : '') }, r.cells.map((c) => E('td', { 'class': 'td' }, c))))));
	},

	tabs(items, onselect) {
		const ul = E('ul', { 'class': 'cbi-tabmenu' });
		const select = (id) => {
			ul.querySelectorAll('li').forEach((li) => li.className = li.getAttribute('data-tab') == id ? 'cbi-tab' : 'cbi-tab-disabled');
			onselect(id);
		};
		items.forEach((it, i) => {
			ul.appendChild(E('li', { 'class': i ? 'cbi-tab-disabled' : 'cbi-tab', 'data-tab': it[0] },
				E('a', { 'href': '#', 'click': (ev) => { ev.preventDefault(); select(it[0]); } }, it[1])));
		});
		return ul;
	},

	/* ---- behaviour ---- */

	/* LuCI keeps the menu in the browser for the whole login session, so one
	   loaded before a page was installed lacks it: the Services menu misses
	   the entry and the theme draws stray tabs. When the menu lacks the
	   current page or one of the given ones, drop it and reload, once. */
	freshMenu(paths) {
		const want = [ (L.env.requestpath || []).join('/') ].concat(paths || []).filter((p) => p);
		return ui.menu.load().then((m) => {
			const has = (p) => p.split('/').reduce((n, s) => n && n.children && n.children[s], m);
			if (want.every(has)) {
				window.sessionStorage.removeItem('sp-menu-flushed');
				return;
			}
			if (window.sessionStorage.getItem('sp-menu-flushed'))
				return;
			window.sessionStorage.setItem('sp-menu-flushed', '1');
			ui.menu.flushCache();
			window.location.reload();
		}).catch(() => {});
	},

	/* the feature's on/off switch: a LuCI checkbox (drawn as a switch by the theme) */
	switchEl(f, onchanged) {
		const cb = this.checkbox(f.state == 'on' || (f.state == 'failed' && f.enabled),
			{ 'name': 'switch-' + f.id, 'aria-label': _('Switch %s on or off').format(f.title) });
		cb.input.addEventListener('change', () => {
			const on = cb.input.checked;
			cb.input.disabled = true;
			this.setFeature(f, on).then((done) => {
				if (!done)
					cb.input.checked = !on;
				return onchanged && onchanged(done);
			}).finally(() => { cb.input.disabled = false; });
		});
		return cb;
	},

	/* Switch a feature, asking first when switching off. Resolves true when done. */
	setFeature(f, on) {
		const go = () => callToggle(f.id, on).then((r) => {
			if (r && r.error) {
				ui.addNotification(null, E('p', _('%s: %s').format(f.title, r.message || r.error)), 'danger');
				return false;
			}
			ui.addTimeLimitedNotification(null, E('p', on ? _('%s is on').format(f.title) : _('%s is off').format(f.title)), 3000, 'info');
			return true;
		});
		if (on)
			return go();
		return new Promise((resolve) => {
			ui.showModal(_('Switch off %s?').format(f.title), [
				E('p', {}, f.off_warning || ''),
				E('div', { 'class': 'right' }, [
					E('button', { 'class': 'cbi-button', 'name': 'cancel-off', 'click': () => { ui.hideModal(); resolve(false); } }, _('Cancel')),
					' ',
					E('button', { 'class': 'cbi-button cbi-button-negative', 'name': 'confirm-off',
						'click': () => { ui.hideModal(); go().then(resolve); } }, _('Switch off'))
				])
			]);
		});
	},

	/* "Service status" section of a feature page, like other LuCI apps have */
	/* extra: more rows, such as links to the service's own pages */
	statusSection(f, onchanged, extra) {
		const restart = E('button', { 'class': 'cbi-button cbi-button-action', 'name': 'restart', 'type': 'button',
			'click': ui.createHandlerFn(this, () => callRestart(f.id).then((r) => {
				if (r && r.error)
					ui.addNotification(null, E('p', r.message || r.error), 'danger');
				else
					ui.addTimeLimitedNotification(null, E('p', _('%s restarted').format(f.title)), 3000, 'info');
				return onchanged && onchanged();
			})) }, _('Restart'));
		return this.section(_('Service status'), [
			this.row(_('Enabled'), this.switchEl(f, onchanged), _('Off stops it now and at boot.')),
			this.row(_('State'), [
				this.label(f.state), ' ',
				f.state == 'on' ? E('span', { 'class': 'sp-muted' }, _('RAM %s').format(this.bytes(f.rss_kb * 1024))) : '',
				f.state == 'failed' && f.reason ? E('span', { 'class': 'sp-muted' }, f.reason) : ''
			]),
			f.state == 'on' ? this.row(_('Restart'), restart, _('Stop and start it with its current settings.')) : ''
		].concat(extra || []));
	},

	/* The log window of a feature page: a toolbar (filter, level, live
	   updates, refresh) over a scrolling monospace box; newest line last.
	   opts.fetch() resolves to new lines; opts.levels from most to least severe. */
	logView(lines, opts) {
		opts = opts || {};
		const levels = opts.levels || [];
		let query = '', minLevel = levels.length ? levels[levels.length - 1] : null, timer = null;
		const box = E('pre', { 'class': 'sp-log', 'tabindex': '0', 'aria-label': _('Log lines'), 'aria-live': 'off' });
		const count = E('span', { 'class': 'sp-count' });
		const rank = (l) => {
			for (let i = 0; i < levels.length; i++)
				if (l.indexOf(' ' + levels[i] + ' ') >= 0)
					return i;
			return -1;
		};
		const draw = () => {
			const q = query.toLowerCase(), max = levels.indexOf(minLevel);
			const stick = box.scrollTop + box.clientHeight >= box.scrollHeight - 8;
			const shown = lines.filter((l) => {
				const r = rank(l);
				return (r < 0 || max < 0 || r <= max) && (!q || l.toLowerCase().indexOf(q) >= 0);
			});
			box.textContent = '';
			shown.forEach((l) => {
				const r = rank(l);
				box.appendChild(E('span', { 'class': 'sp-line' + (r >= 0 ? ' lv-' + levels[r].toLowerCase() : '') }, l + '\n'));
			});
			if (!shown.length)
				box.appendChild(E('span', { 'class': 'sp-empty' }, lines.length ? _('No lines match the filter.') : _('No log lines yet.')));
			box.setAttribute('data-lines', shown.length);
			count.textContent = _('%d of %d lines').format(shown.length, lines.length);
			if (stick)
				box.scrollTop = box.scrollHeight;
		};
		const refresh = () => opts.fetch ? Promise.resolve(opts.fetch()).then((l) => { lines = l || []; draw(); }) : Promise.resolve();
		const search = E('input', { 'type': 'text', 'class': 'cbi-input-text', 'name': 'log-filter', 'placeholder': _('Filter lines') });
		search.addEventListener('input', () => { query = search.value; draw(); });
		const level = levels.length ? E('select', { 'class': 'cbi-input-select', 'name': 'log-level' },
			levels.map((lv) => E('option', { 'value': lv, 'selected': lv == minLevel ? '' : null },
				lv == levels[levels.length - 1] ? _('All levels') : _('%s and worse').format(lv)))) : '';
		if (level)
			level.addEventListener('change', () => { minLevel = level.value; draw(); });
		const live = this.checkbox(false, { 'name': 'log-live' });
		live.input.addEventListener('change', () => {
			if (timer)
				window.clearInterval(timer);
			timer = live.input.checked ? window.setInterval(() => { if (document.body.contains(box)) refresh(); else window.clearInterval(timer); }, 5000) : null;
		});
		const refreshBtn = E('button', { 'class': 'cbi-button', 'name': 'refresh-logs', 'type': 'button', 'click': ui.createHandlerFn(this, refresh) }, _('Refresh'));
		const wrap = E('div', { 'class': 'sp-logview' }, [
			E('div', { 'class': 'sp-logtools' }, [
				search, level,
				E('label', { 'class': 'sp-live' }, [ live, _('Live') ]),
				refreshBtn, count
			]),
			box
		]);
		wrap.setLines = (l) => { lines = l || []; draw(); };
		wrap.refresh = refresh;
		draw();
		window.requestAnimationFrame(() => { box.scrollTop = box.scrollHeight; });
		return wrap;
	},

	/* Download a file the router prepared, through LuCI's cgi-download. */
	download(path, name) {
		const form = E('form', { 'method': 'post', 'action': L.env.cgi_base + '/cgi-download', 'style': 'display:none' }, [
			E('input', { 'type': 'hidden', 'name': 'sessionid', 'value': rpc.getSessionID() }),
			E('input', { 'type': 'hidden', 'name': 'path', 'value': path }),
			E('input', { 'type': 'hidden', 'name': 'filename', 'value': name }),
			E('input', { 'type': 'hidden', 'name': 'mimetype', 'value': 'application/vnd.tcpdump.pcap' })
		]);
		document.body.appendChild(form);
		form.submit();
		window.setTimeout(() => form.remove(), 5000);
	}
});
