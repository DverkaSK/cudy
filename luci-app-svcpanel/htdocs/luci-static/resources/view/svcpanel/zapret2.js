'use strict';
'require view';
'require rpc';
'require ui';
'require dom';
'require poll';
'require svcpanel.common as sp';

/* zapret2: service status, HTTPS strategy, site check and logs, in LuCI's own markup. */

const callGet = rpc.declare({ object: 'luci.svcpanel', method: 'z2_get', expect: { '': {} } });
const callApply = rpc.declare({ object: 'luci.svcpanel', method: 'z2_apply', params: [ 'id', 'opt' ], expect: { '': {} } });
const callRevert = rpc.declare({ object: 'luci.svcpanel', method: 'z2_revert', expect: { '': {} } });
const callTest = rpc.declare({ object: 'luci.svcpanel', method: 'z2_test', expect: { '': {} } });

const fetchLogs = () => sp.callLogs('zapret2', 400);

return view.extend({
	load() {
		return Promise.all([ sp.callStates(), callGet(), fetchLogs() ]);
	},

	feature(s) {
		return ((s && s.features) || []).find((f) => f.id == 'zapret2') ||
			{ id: 'zapret2', title: _('DPI bypass'), name: 'zapret2', icon: 'shield', state: 'off' };
	},

	render(r) {
		this.accept(r);
		this.root = E('div');
		this.draw();
		poll.add(() => sp.callStates().then((s) => {
			const f = this.feature(s);
			if (f.state != this.f.state || f.enabled != this.f.enabled) {
				this.f = f;
				dom.content(this.statusBox, sp.statusSection(this.f, () => this.reload()));
			}
		}), 5);
		sp.freshMenu();
		return E([], [ sp.css(), this.root ]);
	},

	accept(r) {
		this.f = this.feature(r[0]);
		this.z = r[1] || {};
		this.logs = r[2] || {};
		this.selected = this.z.id;
	},

	reload() {
		return this.load().then((r) => { this.accept(r); this.draw(); });
	},

	draw() {
		this.statusBox = E('div', {}, sp.statusSection(this.f, () => this.reload()));
		dom.content(this.root, sp.page(_('DPI bypass (zapret2)'), this.f.description || '', [
			this.statusBox,
			this.strategySection(),
			this.testSection(),
			this.logSection()
		]));
	},

	strategySection() {
		const list = (this.z.strategies || []).concat([ { id: 'custom', name: _('Custom'),
			description: _('Edit every zapret2 profile by hand (NFQWS2_OPT): HTTP, HTTPS and QUIC.') } ]);
		const custom = E('textarea', { 'class': 'cbi-input-textarea sp-code', 'rows': 6, 'name': 'custom-opt', 'spellcheck': 'false', 'wrap': 'off' }, this.z.opt || '');
		const customRow = sp.wide([
			custom,
			E('div', { 'class': 'cbi-value-description' }, _('One profile per line; profiles end with --new. zapret2 fills in <HOSTLIST> and <HOSTLIST_NOAUTO>.'))
		], { 'class': 'cbi-value sp-custom', 'hidden': this.selected == 'custom' ? null : '' });

		const rows = list.map((s) => {
			const radio = E('input', { 'type': 'radio', 'name': 'strategy', 'value': s.id, 'id': 'sp-st-' + s.id, 'checked': s.id == this.selected ? '' : null });
			radio.addEventListener('change', () => {
				this.selected = s.id;
				customRow.hidden = s.id != 'custom';
			});
			return E('div', { 'class': 'cbi-value sp-strategy', 'data-id': s.id }, [
				E('label', { 'class': 'cbi-value-title', 'for': 'sp-st-' + s.id }, [
					s.name, s.id == this.z.id ? E('span', { 'class': 'label success' }, _('ACTIVE')) : ''
				]),
				E('div', { 'class': 'cbi-value-field' }, [
					E('span', { 'class': 'cbi-radio' }, [ radio, E('label', { 'for': 'sp-st-' + s.id }) ]),
					E('div', { 'class': 'cbi-value-description' }, [
						s.description,
						s.tls ? E('code', { 'class': 'sp-code-line' }, s.tls) : ''
					])
				])
			]);
		});

		const apply = () => {
			const id = this.selected;
			if (id == this.z.id && id != 'custom')
				return ui.addTimeLimitedNotification(null, E('p', _('This strategy is already active.')), 3000, 'info');
			return callApply(id, id == 'custom' ? custom.value : undefined).then((r) => {
				if (r.error)
					ui.addNotification(null, E('p', _('Not applied: %s').format(r.message || r.error)), 'danger');
				else
					ui.addTimeLimitedNotification(null, E('p', _('Strategy applied and zapret2 restarted. Check the sites below.')), 5000, 'info');
				return this.reload();
			});
		};
		const revert = () => callRevert().then((r) => {
			if (r.error)
				ui.addNotification(null, E('p', r.message || r.error), 'danger');
			else
				ui.addTimeLimitedNotification(null, E('p', _('The previous strategy is back.')), 3000, 'info');
			return this.reload();
		});

		return sp.section(_('HTTPS strategy'), rows.concat([
			customRow,
			sp.row(_('Apply'), [
				E('button', { 'class': 'cbi-button cbi-button-apply', 'name': 'apply-strategy', 'type': 'button', 'click': ui.createHandlerFn(this, apply) }, _('Apply strategy')),
				' ',
				this.z.has_prev ? E('button', { 'class': 'cbi-button', 'name': 'revert-strategy', 'type': 'button', 'click': ui.createHandlerFn(this, revert) }, _('Back to previous')) : ''
			], _('zapret2 restarts, so blocked sites pause for about 2 seconds. If it does not start with the new strategy, the previous one comes back by itself.'))
		]), _('How zapret2 changes the first packet of a blocked HTTPS site. Every preset worked on this ISP in blockcheck2 (2026-12-10).'));
	},

	testSection() {
		const body = E('div', { 'class': 'sp-test' }, E('em', {}, _('Not checked yet.')));
		const run = () => {
			dom.content(body, E('em', { 'class': 'spinning' }, _('Opening the sites…')));
			return callTest().then((r) => {
				dom.content(body, sp.table([ _('Site'), _('Result'), _('Time') ], ((r && r.results) || []).map((x) => ({
					cls: x.ok ? 'ok' : 'bad',
					cells: [
						E('code', {}, x.host),
						x.ok ? E('span', { 'class': 'label success' }, _('OPENS')) : [ E('span', { 'class': 'label warning' }, _('FAILS')), ' ', E('small', { 'class': 'sp-muted' }, x.error || '') ],
						x.ms != null ? '%d ms'.format(x.ms) : '—'
					]
				}))));
			});
		};
		return sp.section(_('Check sites'), [
			sp.row(_('Sites'), E('button', { 'class': 'cbi-button cbi-button-action', 'name': 'test-sites', 'type': 'button', 'click': ui.createHandlerFn(this, run) }, _('Check now')),
				_('Opens YouTube, a YouTube video server, Discord and ya.ru from the router, through zapret2.')),
			sp.wide(body)
		]);
	},

	logSection() {
		const fileLines = () => Object.values(this.logs.files || {})[0] || [];
		const auto = sp.logView(fileLines(), { fetch: () => fetchLogs().then((r) => { this.logs = r || {}; return fileLines(); }) });
		const sys = sp.logView(this.logs.syslog || [], { fetch: () => fetchLogs().then((r) => { this.logs = r || {}; return this.logs.syslog || []; }) });
		const box = E('div', {}, auto);
		const descr = E('div', { 'class': 'cbi-value-description' });
		const texts = {
			auto: _('Sites zapret2 noticed failing and added to its auto list, and when they work again.'),
			sys: _('zapret2\'s start and stop messages from the system log.')
		};
		descr.textContent = texts.auto;
		const tabs = sp.tabs([ [ 'auto', _('Auto list') ], [ 'sys', _('System log') ] ], (id) => {
			dom.content(box, id == 'auto' ? auto : sys);
			descr.textContent = texts[id];
			(id == 'auto' ? auto : sys).refresh();
		});
		return E('div', { 'class': 'cbi-section sp-logsection' }, [
			E('h3', {}, _('Log')),
			tabs,
			descr,
			box
		]);
	},

	handleSave: null,
	handleSaveApply: null,
	handleReset: null
});
