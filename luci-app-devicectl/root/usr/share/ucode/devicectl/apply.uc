// Apply blocks, speed limits and traffic counting on the LAN bridge
// (specs/002-device-control research R1, R2, R3).
//
// nftables: table netdev devicectl on br-lan. Its ingress hook sees what devices
// send to the router (routed to the internet, Telegram's TPROXY, zapret2), its
// egress hook what the router sends them; traffic between home devices is
// bridged port to port and passes neither. Packets to or from the LAN itself
// (the router's admin, DNS, DHCP) are never blocked or counted.
//
// tc: HTB on br-lan for downloads and on ifb-devicectl (fed by a redirect from
// br-lan ingress) for uploads sorts a limited device's traffic into its own class
// by MAC; the class's CAKE qdisc does the limiting. CAKE, not HTB with fq_codel:
// with GRO the router forwards up to 64 KB superpackets, and at 0.01 MiB/s one of
// them takes seconds to send, so TCP times out and the device gets next to
// nothing; CAKE's split-gso cuts them back into packets (measured on the router
// 2026-12-10: 0.0102 MiB/s for a 0.01 limit, 0.51 for 0.50). Unlimited devices
// match no filter and are not shaped; with no limits at all the qdiscs are removed.

'use strict';

import { popen, writefile, unlink } from 'fs';

export const LAN = 'br-lan';
export const IFB = 'ifb-devicectl';
const TABLE = 'devicectl';
const TMP = '/tmp/devicectl/.apply';

function sh(cmd) {
	const fd = popen(`${cmd} 2>&1; echo "rc=$?"`);
	const out = fd ? fd.read('all') : '';
	if (fd)
		fd.close();
	const m = match(out, /rc=([0-9]+)\n?$/);
	return { rc: m ? +m[1] : 1, out: replace(out, /rc=[0-9]+\n?$/, '') };
}

/* The LAN's own prefixes, read from the bridge. */
function lan_prefixes() {
	const fd = popen(`ip -j addr show dev ${LAN} 2>/dev/null`);
	const info = fd ? json(fd.read('all') || '[]') : [];
	if (fd)
		fd.close();
	const v4 = [], v6 = [ 'fe80::/10', 'ff00::/8' ];
	for (let a in info?.[0]?.addr_info ?? []) {
		if (a.family == 'inet') {
			const net = trim(sh(`ipcalc.sh ${a.local}/${a.prefixlen} | sed -n 's/^NETWORK=//p'`).out);
			push(v4, `${net || a.local}/${a.prefixlen}`);
		}
		else if (a.family == 'inet6' && a.scope == 'global')
			push(v6, `${a.local}/${a.prefixlen}`);
	}
	if (!length(v4))
		push(v4, '192.168.1.0/24');
	return { v4: v4, v6: v6 };
}

/* hundredths of MiB/s -> bit/s */
function bits(limit) {
	return int(limit * 0.01 * 1048576 * 8);
}

function shaped_class(dev, parent, c, limit) {
	return [
		`class add dev ${dev} parent ${parent} classid ${c} htb rate 1gbit quantum 1514`,
		`qdisc add dev ${dev} parent ${c} cake bandwidth ${bits(limit)}bit split-gso besteffort`
	];
}

function nft_script(lan, blocked) {
	const v4 = join(', ', lan.v4), v6 = join(', ', lan.v6);
	const set = length(blocked) ? `elements = { ${join(', ', blocked)} }` : '';
	return `table netdev ${TABLE}
delete table netdev ${TABLE}
table netdev ${TABLE} {
	set blocked { type ether_addr; ${set} }
	set up { type ether_addr; size 4096; flags dynamic; counter; }
	set down { type ether_addr; size 4096; flags dynamic; counter; }
	chain from_dev {
		type filter hook ingress device "${LAN}" priority -500; policy accept;
		meta protocol ip ip daddr { ${v4} } return
		meta protocol ip6 ip6 daddr { ${v6} } return
		meta protocol != { ip, ip6 } return
		ether saddr @blocked drop
		update @up { ether saddr }
	}
	chain to_dev {
		type filter hook egress device "${LAN}" priority -500; policy accept;
		meta protocol ip ip saddr { ${v4} } return
		meta protocol ip6 ip6 saddr { ${v6} } return
		meta protocol != { ip, ip6 } return
		ether daddr @blocked drop
		update @down { ether daddr }
	}
}
`;
}

function tc_script(lan, limited) {
	const down = filter(limited, (d) => d.limit_down > 0);
	const up = filter(limited, (d) => d.limit_up > 0);
	const cmds = [];
	if (length(down)) {
		push(cmds, `qdisc replace dev ${LAN} root handle 1: htb default 0 r2q 1`);
		/* traffic from the router itself (admin, DNS) is never shaped */
		for (let p in lan.v4)
			push(cmds, `filter add dev ${LAN} parent 1: protocol ip prio 1 flower src_ip ${p} action ok`);
		let id = 16;
		for (let d in down) {
			const c = sprintf('1:%x', id);
			push(cmds, ...shaped_class(LAN, '1:', c, d.limit_down));
			push(cmds, `filter add dev ${LAN} parent 1: protocol all prio 10 flower dst_mac ${d.mac} classid ${c}`);
			id++;
		}
	}
	if (length(up)) {
		push(cmds, `qdisc replace dev ${IFB} root handle 1: htb default 0 r2q 1`);
		push(cmds, `qdisc add dev ${LAN} handle ffff: ingress`);
		for (let p in lan.v4)
			push(cmds, `filter add dev ${LAN} parent ffff: protocol ip prio 1 flower dst_ip ${p} action ok`);
		let id = 16;
		for (let d in up) {
			const c = sprintf('1:%x', id);
			push(cmds, ...shaped_class(IFB, '1:', c, d.limit_up));
			push(cmds, `filter add dev ${IFB} parent 1: protocol all prio 10 flower src_mac ${d.mac} classid ${c}`);
			push(cmds, `filter add dev ${LAN} parent ffff: protocol all prio 10 flower src_mac ${d.mac} action mirred egress redirect dev ${IFB}`);
			id++;
		}
	}
	return cmds;
}

function tc_clear() {
	sh(`tc qdisc del dev ${LAN} root`);
	sh(`tc qdisc del dev ${LAN} ingress`);
	sh(`tc qdisc del dev ${IFB} root`);
}

/* devices: [{ mac, blocked, limit_down, limit_up }]. Rebuilds everything;
   returns null or an error text. */
export function apply_all(devices) {
	const lan = lan_prefixes();
	const blocked = map(filter(devices, (d) => d.blocked), (d) => d.mac);
	const limited = filter(devices, (d) => !d.blocked && (d.limit_down > 0 || d.limit_up > 0));

	sh(`mkdir -p /tmp/devicectl`);
	writefile(TMP, nft_script(lan, blocked));
	let r = sh(`nft -f ${TMP}`);
	unlink(TMP);
	if (r.rc)
		return `nft: ${r.out}`;

	tc_clear();
	const cmds = tc_script(lan, limited);
	/* no upload limits: the ifb device is not needed */
	if (!length(filter(limited, (d) => d.limit_up > 0)))
		sh(`ip link del ${IFB}`);
	if (length(cmds)) {
		if (index(cmds[0], IFB) >= 0 || length(filter(cmds, (c) => index(c, IFB) >= 0)))
			sh(`ip link show ${IFB} >/dev/null 2>&1 || ip link add ${IFB} type ifb; ip link set ${IFB} up`);
		writefile(TMP, join('\n', cmds) + '\n');
		r = sh(`tc -batch ${TMP}`);
		unlink(TMP);
		if (r.rc) {
			tc_clear();
			return `tc: ${r.out}`;
		}
	}
	return null;
};

export function clear_all() {
	tc_clear();
	sh(`ip link del ${IFB}`);
	sh(`nft delete table netdev ${TABLE}`);
};

/* Live byte counters: { mac: [down, up] } */
export function read_counters() {
	const out = {};
	for (let dir in [ 'down', 'up' ]) {
		const r = sh(`nft -j list set netdev ${TABLE} ${dir}`);
		if (r.rc)
			continue;
		const doc = json(r.out);
		for (let item in doc?.nftables ?? []) {
			for (let e in item?.set?.elem ?? []) {
				const mac = e?.elem?.val;
				const bytes = e?.elem?.counter?.bytes;
				if (type(mac) != 'string' || bytes == null)
					continue;
				out[mac] ??= [ 0, 0 ];
				out[mac][dir == 'down' ? 0 : 1] = bytes;
			}
		}
	}
	return out;
};
