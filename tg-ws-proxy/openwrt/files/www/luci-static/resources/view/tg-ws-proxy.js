'use strict';
'require view';
'require form';
'require fs';
'require rpc';
'require poll';

var callServiceList = rpc.declare({
	object: 'service',
	method: 'list',
	params: ['name'],
	expect: { '': {} }
});

function isRunning(res) {
	try {
		var inst = res['tg-ws-proxy'].instances;
		for (var k in inst)
			if (inst[k].running)
				return true;
	} catch (e) {}
	return false;
}

function renderStatus(running, link) {
	var status = E('p', {}, [
		E('strong', {}, _('Status') + ': '),
		running
			? E('span', { 'style': 'color:green' }, _('running'))
			: E('span', { 'style': 'color:red' }, _('stopped'))
	]);
	var linkRow = E('p', {}, [
		E('strong', {}, _('Link for Telegram') + ': '),
		link ? E('a', { 'href': link }, link) : E('em', {}, _('appears after the first start'))
	]);
	var hint = E('p', { 'class': 'cbi-value-description' },
		_('Open the link on a device in this network, or in Telegram: Settings → Data and Storage → Proxy → Add Proxy → MTProto, with the server, port and secret from the link.'));
	return E('div', { 'id': 'tgws-status', 'class': 'cbi-section' }, [status, linkRow, hint]);
}

function loadStatus() {
	return Promise.all([
		L.resolveDefault(callServiceList('tg-ws-proxy'), {}),
		L.resolveDefault(fs.exec('/etc/init.d/tg-ws-proxy', ['link']), null)
	]).then(function(r) {
		var link = (r[1] && r[1].code === 0) ? r[1].stdout.trim() : null;
		return renderStatus(isRunning(r[0]), link);
	});
}

return view.extend({
	load: function() {
		return loadStatus();
	},

	render: function(statusNode) {
		var m, s, o;

		m = new form.Map('tg-ws-proxy', _('Telegram proxy'),
			_('tg-ws-proxy carries Telegram traffic over WebSocket, the way Telegram Web connects. Devices in the LAN use the router as an MTProto proxy.'));

		s = m.section(form.NamedSection, 'main', 'tg-ws-proxy', _('Settings'));
		s.addremove = false;

		o = s.option(form.Flag, 'enabled', _('Enabled'));
		o.rmempty = false;
		o.default = '1';

		o = s.option(form.Value, 'listen', _('Listen address'),
			_('Empty: the LAN address of the router.'));
		o.datatype = 'ip4addr';
		o.placeholder = _('LAN address');

		o = s.option(form.Value, 'port', _('Port'));
		o.datatype = 'port';
		o.placeholder = '1443';

		o = s.option(form.Value, 'secret', _('Secret'),
			_('32 hex characters. Empty: a new one is generated. Changing it breaks the proxy on every device until they get the new link.'));
		o.password = true;
		o.validate = function(section_id, value) {
			if (value === '' || /^[0-9a-fA-F]{32}$/.test(value))
				return true;
			return _('Expecting 32 hex characters');
		};

		o = s.option(form.Flag, 'cfproxy', _('Cloudflare fallback'),
			_('DC1, DC3 and DC5 have no direct WebSocket address and go through Cloudflare-proxied domains.'));
		o.default = '1';
		o.rmempty = false;

		o = s.option(form.Flag, 'h2_media', _('Media over HTTP/2'),
			_('Photos and videos for DC1, DC3 and DC5 go over HTTP/2 to the Cloudflare domains, many on one connection. Off: WebSocket only.'));
		o.default = '1';
		o.rmempty = false;
		o.depends('cfproxy', '1');

		o = s.option(form.DynamicList, 'cfproxy_domain', _('Own Cloudflare domains'),
			_('Cloudflare-proxied domains set up as in upstream tg-ws-proxy. Empty: the upstream list, refreshed hourly.'));
		o.datatype = 'hostname';
		o.depends('cfproxy', '1');

		o = s.option(form.DynamicList, 'cfproxy_worker_domain', _('Cloudflare Worker'),
			_('Domain of your own Cloudflare Worker (upstream docs/RU/CfWorker.md). Tried before every other fallback.'));
		o.datatype = 'hostname';

		o = s.option(form.Flag, 'tcp_fallback', _('Plain TCP fallback'),
			_('Last resort when no WebSocket works. Helps only where MTProto itself is not blocked.'));
		o.default = '1';
		o.rmempty = false;

		o = s.option(form.Value, 'fake_tls_domain', _('Fake TLS domain'),
			_('Clients connect with an ee link and their traffic looks like TLS to this site. Old dd links stop working: give every device the new link. Not needed inside the LAN.'));
		o.datatype = 'hostname';
		o.placeholder = _('off');

		o = s.option(form.Flag, 'transparent', _('Transparent mode'),
			_('Experimental. LAN devices reach Telegram through the proxy without any proxy settings. IPv4 only.'));
		o.default = '0';
		o.rmempty = false;

		o = s.option(form.Value, 'transparent_port', _('Transparent port'));
		o.datatype = 'port';
		o.placeholder = '1444';
		o.depends('transparent', '1');

		o = s.option(form.Flag, 'block_ipv6', _('Block Telegram over IPv6'),
			_('Makes devices use IPv4 for Telegram, so transparent mode sees it.'));
		o.default = '1';
		o.rmempty = false;
		o.depends('transparent', '1');

		o = s.option(form.DynamicList, 'dc_ip', _('WebSocket targets'),
			_('DC:IP pairs. Empty: 2:149.154.167.220 and 4:149.154.167.220.'));
		o.placeholder = '2:149.154.167.220';

		o = s.option(form.Value, 'pool_size', _('Pool size'),
			_('Pre-opened WebSockets per DC.'));
		o.datatype = 'range(0,16)';
		o.placeholder = '4';

		o = s.option(form.Flag, 'verbose', _('Debug log'));
		o.default = '0';

		return m.render().then(function(formNode) {
			poll.add(function() {
				return loadStatus().then(function(node) {
					var old = document.getElementById('tgws-status');
					if (old)
						old.replaceWith(node);
				});
			}, 10);
			var first = formNode.querySelector('.cbi-section');
			formNode.insertBefore(statusNode, first);
			return formNode;
		});
	}
});
