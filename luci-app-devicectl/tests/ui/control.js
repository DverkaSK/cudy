// Functional check of blocking, speed limits and the traffic chart on a test
// device that exists only for this run (a locally administered MAC that no real
// device uses), so no real device loses its internet. Also checks the device
// page layout in dark/light × desktop/phone.
// Usage: node control.js <sid> <outdir>   (needs `ssh cudy` for setup and checks)
const { chromium } = require('playwright');
const { execFileSync } = require('child_process');
const [sid, out] = process.argv.slice(2);
const MAC = '02:00:5e:00:00:01';
const URL = 'http://192.168.1.1/cgi-bin/luci/admin/devices';
const ssh = (cmd) => execFileSync('ssh', ['-o', 'BatchMode=yes', 'cudy', cmd], { encoding: 'utf8' });

function setup() {
  ssh(`ubus call luci.devicectl set '{"mac":"${MAC}","name":"PW control test","kind":"laptop"}' >/dev/null
lock /var/lock/devicectl-usage
ucode -l fs -e '
let f = "/tmp/devicectl/usage.json", u = json(fs.readfile(f) || "{}");
u.dev ??= {}; u.day ??= null;
let days = []; for (let i = 0; i < 30; i++) push(days, [ (i % 7 + 1) * 52428800, (i % 3) * 10485760 ]);
u.dev["${MAC}"] = { dd: days[0][0], du: days[0][1], md: 3221225472, mu: 314572800, days: days };
fs.writefile(f, sprintf("%J", u));'
lock -u /var/lock/devicectl-usage`);
}

function cleanup() {
  try { ssh(`ubus call luci.devicectl forget '{"mac":"${MAC}"}' >/dev/null`); } catch (e) { console.log('cleanup failed: ' + e.message); }
}

(async () => {
  const errors = [];
  setup();
  const browser = await chromium.launch({ executablePath: process.env.PW_CHROMIUM });
  try {
    // 1. layout of the device page in four modes
    for (const scheme of ['dark', 'light']) for (const [dev, vp] of [['desktop', { width: 1366, height: 860 }], ['phone', { width: 390, height: 844 }]]) {
      const name = `${scheme}-${dev}`;
      const ctx = await browser.newContext({ viewport: vp, colorScheme: scheme });
      await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
      const page = await ctx.newPage();
      page.on('pageerror', e => errors.push(`${name} pageerror: ${e.message}`));
      page.on('console', m => { if (m.type() === 'error') errors.push(`${name} console: ${m.text()}`); });
      await page.goto(URL, { waitUntil: 'networkidle' });
      await page.click(`.dc-card[data-mac="${MAC}"]`);
      await page.waitForSelector('.dc-usage');
      const bars = await page.$$eval('.dc-bar', b => b.length);
      if (bars !== 30) errors.push(`${name}: ${bars} bars, want 30`);
      const filled = await page.$$eval('.dc-bar i', s => s.filter(x => x.getBoundingClientRect().height >= 2).length);
      if (filled < 30) errors.push(`${name}: only ${filled} bar segments drawn`);
      const month = await page.textContent('.dc-totals > div:nth-child(2) strong');
      if (month.trim() !== '3.29 GiB') errors.push(`${name}: month total "${month}", want 3.29 GiB`);
      const geo = await page.$$eval('.dc-panel', ps => ps.map(p => {
        const r = p.getBoundingClientRect();
        return [...p.querySelectorAll('*')].filter(k => { const b = k.getBoundingClientRect(); return b.width && (b.left < r.left - 1 || b.right > r.right + 1); })
          .map(k => k.className || k.tagName).slice(0, 3);
      }));
      geo.forEach((g, i) => { if (g.length) errors.push(`${name} panel ${i}: children stick out: ${g.join(', ')}`); });
      const ow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      if (ow > 1) errors.push(`${name}: device page scrolls sideways by ${ow}px`);
      await page.hover('.dc-bar:last-child');
      const tip = await page.textContent('.dc-tip');
      if (!/↓ 50\.0 MiB/.test(tip)) errors.push(`${name}: tooltip for today is "${tip}"`);
      await page.screenshot({ path: `${out}/${name}-control.png`, fullPage: true });
      await ctx.close();
    }

    // 2. the flows, on the desktop dark page
    const ctx = await browser.newContext({ viewport: { width: 1366, height: 860 }, colorScheme: 'dark' });
    await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
    const page = await ctx.newPage();
    page.on('pageerror', e => errors.push(`flow pageerror: ${e.message}`));
    const open = async () => {
      await page.goto(URL, { waitUntil: 'networkidle' });
      await page.click(`.dc-card[data-mac="${MAC}"]`);
      await page.waitForSelector('.dc-usage');
    };
    await open();

    // table view
    await page.click('.dc-usage .dc-chip');
    const rows = await page.$$eval('.dc-table tr', r => r.length);
    if (rows !== 31) errors.push(`table has ${rows} rows, want 31`);

    // a bad limit is refused and changes nothing
    await page.fill('input[name=limit_down_num]', 'abc');
    await page.press('input[name=limit_down_num]', 'Enter');
    await page.waitForTimeout(800);
    if (!(await page.$('.alert-message.danger, .alert-message.error'))) errors.push('bad limit: no error shown');
    if (/dst_mac/.test(ssh('tc filter show dev br-lan 2>/dev/null'))) errors.push('bad limit: a filter was added');

    // 1 MiB/s down with the slider (stop 5), 1 MiB/s up typed in
    await page.locator('input[name=limit_down]').evaluate(el => { el.value = 5; el.dispatchEvent(new Event('input')); el.dispatchEvent(new Event('change')); });
    await page.waitForSelector('button[name=remove-limit]', { timeout: 8000 });
    await page.fill('input[name=limit_up_num]', '1');
    await page.press('input[name=limit_up_num]', 'Enter');
    await page.waitForTimeout(2000);
    await page.waitForSelector('button[name=remove-limit]', { timeout: 8000 }).catch(() => errors.push('limit: no Remove limit button after applying'));
    const tc = ssh('tc qdisc show dev br-lan; tc qdisc show dev ifb-devicectl');
    if (!/cake .*bandwidth 8388Kbit/.test(tc)) errors.push('limit: no 1 MiB/s CAKE on br-lan:\n' + tc);
    if ((tc.match(/bandwidth 8388Kbit/g) || []).length !== 2) errors.push('limit: want download and upload shapers');
    await page.screenshot({ path: `${out}/flow-limited.png`, fullPage: true });
    await page.click('.dc-back');
    const marks = await page.textContent(`.dc-card[data-mac="${MAC}"] .dc-marks`);
    if (!/↓ 1\.00 MiB\/s/.test(marks) || !/↑ 1\.00 MiB\/s/.test(marks)) errors.push(`card marks "${marks}"`);

    // block
    await page.click(`.dc-card[data-mac="${MAC}"]`);
    await page.click('button[name=block]');
    await page.waitForSelector('button[name=unblock]', { timeout: 8000 }).catch(() => errors.push('block: no Allow button'));
    if (!ssh('nft list set netdev devicectl blocked').includes(MAC)) errors.push('block: MAC not in the nft set');
    if (/bandwidth 8388Kbit/.test(ssh('tc qdisc show dev br-lan'))) errors.push('block: a blocked device is still shaped');
    await page.screenshot({ path: `${out}/flow-blocked.png`, fullPage: true });
    await page.click('.dc-back');
    const group = await page.$eval(`.dc-card[data-mac="${MAC}"]`, c => c.closest('.dc-group').querySelector('h3').textContent);
    if (!/^Blocked/.test(group)) errors.push(`blocked device in group "${group}"`);
    await page.screenshot({ path: `${out}/flow-blocked-list.png`, fullPage: true });

    // allow again: the limit comes back
    await page.click(`.dc-card[data-mac="${MAC}"]`);
    await page.click('button[name=unblock]');
    await page.waitForSelector('button[name=block]', { timeout: 8000 }).catch(() => errors.push('unblock: no Block button'));
    if (ssh('nft list set netdev devicectl blocked').includes(MAC)) errors.push('unblock: MAC still in the set');
    if (!/bandwidth 8388Kbit/.test(ssh('tc qdisc show dev br-lan'))) errors.push('unblock: the limit did not come back');

    // remove the limit
    await page.click('button[name=remove-limit]');
    await page.waitForSelector('button[name=remove-limit]', { state: 'detached', timeout: 8000 }).catch(() => errors.push('remove limit: button stayed'));
    if (/cake/.test(ssh('tc qdisc show dev br-lan'))) errors.push('remove limit: shaper still on br-lan');
    await ctx.close();
  } finally {
    await browser.close();
    cleanup();
  }
  console.log(errors.length ? errors.join('\n') : 'CONTROL OK');
})();
