// Functional checks of the Services pages through the browser, verified on the
// router over ssh. Each service is off for a few seconds only and every change
// is put back. Usage: node flows.js <sid> <outdir>
const { chromium } = require('playwright');
const { execFileSync } = require('child_process');
const fs = require('fs');
const [sid, out] = process.argv.slice(2);
const BASE = 'http://192.168.1.1/cgi-bin/luci/admin/services/';
const ssh = (cmd) => { try { return execFileSync('ssh', ['-o', 'BatchMode=yes', 'cudy', cmd], { encoding: 'utf8' }); } catch (e) { return (e.stdout || '') + (e.stderr || ''); } };
const running = (svc) => /"running": true/.test(ssh(`ubus call service list '{"name":"${svc}"}'`));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  const errors = [];
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1366, height: 860 }, colorScheme: 'dark', acceptDownloads: true });
  await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
  const origStrategy = ssh("grep '^--filter-tcp=443' /opt/zapret2/config").trim();
  ssh('cp /opt/zapret2/config /tmp/z2-config.test-backup');
  try {
    // 1. overview: switch zapret2 off (with the warning) and on again
    const sw = (id) => `.sp-card[data-id="${id}"] .cbi-checkbox input`;
    const state = (id, cls) => `.sp-card[data-id="${id}"] .${cls}`;
    await page.goto(BASE + 'overview', { waitUntil: 'networkidle' });
    await page.click(sw('zapret2'));
    await page.waitForSelector('button[name=confirm-off]');
    if (!page.url().endsWith('/overview')) errors.push(`the switch opened ${page.url()} instead of staying on the overview`);
    const warn = await page.textContent('.modal');
    if (!/stop opening/.test(warn)) errors.push(`zapret2 off warning: "${warn}"`);
    await page.click('button[name=confirm-off]');
    await page.waitForSelector(state('zapret2', 'sp-off-text'), { timeout: 15000 }).catch(() => errors.push('zapret2 card did not show stopped'));
    if (running('zapret2')) errors.push('zapret2 still running after switching off');
    // zapret2 keeps its (empty) table and address sets for a fast start; no packet may still go to its queues
    if (/queue/.test(ssh('nft list table inet zapret2 2>/dev/null'))) errors.push('zapret2 queue rules left after switching off');
    if (/S\d+zapret2/.test(ssh('ls /etc/rc.d'))) errors.push('zapret2 still starts at boot after switching off');
    if (await page.isChecked(sw('zapret2'))) errors.push('zapret2 switch still on');
    await page.screenshot({ path: `${out}/flow-zapret-off.png` });
    await page.click(sw('zapret2'));
    await page.waitForSelector(state('zapret2', 'sp-on-text'), { timeout: 15000 }).catch(() => errors.push('zapret2 card did not show running'));
    if (!running('zapret2')) errors.push('zapret2 not running after switching on');
    if (!/S\d+zapret2/.test(ssh('ls /etc/rc.d'))) errors.push('zapret2 not enabled at boot after switching on');

    // cancel keeps it on, and the switch goes back
    await page.click(sw('tg-ws-proxy-rs'));
    await page.waitForSelector('button[name=confirm-off]');
    await page.click('button[name=cancel-off]');
    await sleep(1000);
    if (!running('tg-ws-proxy-rs')) errors.push('cancel switched the Telegram proxy off');
    if (!(await page.isChecked(sw('tg-ws-proxy-rs')))) errors.push('after cancel the Telegram switch shows off');

    // Telegram proxy off and on: its interception must go away
    await page.click(sw('tg-ws-proxy-rs'));
    await page.click('button[name=confirm-off]');
    await page.waitForSelector(state('tg-ws-proxy-rs', 'sp-off-text'), { timeout: 15000 }).catch(() => errors.push('tg card did not show stopped'));
    if (/tg_ws_proxy_rs/.test(ssh('nft list tables'))) errors.push('Telegram proxy nft table left after switching off');
    await page.click(sw('tg-ws-proxy-rs'));
    await page.waitForSelector(state('tg-ws-proxy-rs', 'sp-on-text'), { timeout: 20000 }).catch(() => errors.push('tg card did not show running'));
    if (!running('tg-ws-proxy-rs')) errors.push('Telegram proxy not running after switching on');

    // 2. zapret2: change strategy, check, go back
    const active = (id) => `.sp-strategy[data-id="${id}"] .label.success`;
    await page.goto(BASE + 'svc-zapret2', { waitUntil: 'networkidle' });
    await page.check('input[name=strategy][value="multidisorder"]');
    await page.click('button[name=apply-strategy]');
    await page.waitForSelector(active('multidisorder'), { timeout: 20000 }).catch(() => errors.push('multidisorder not shown as active'));
    if (!/multidisorder:pos=1,midsld --new/.test(ssh("grep '^--filter-tcp=443' /opt/zapret2/config"))) errors.push('config not changed to multidisorder');
    if (!/multidisorder:pos=1,midsld/.test(ssh(`ubus call service list '{"name":"zapret2"}'`))) errors.push('nfqws2 not restarted with multidisorder');
    await page.click('button[name=test-sites]');
    await page.waitForSelector('.sp-test table', { timeout: 60000 });
    const okSites = await page.$$eval('.sp-test tr.ok', (r) => r.length);
    if (okSites < 2) errors.push(`only ${okSites} sites open with multidisorder`);
    await page.screenshot({ path: `${out}/flow-zapret-strategy.png`, fullPage: true });
    await page.click('button[name=revert-strategy]');
    await page.waitForSelector(active('multisplit-seqovl'), { timeout: 20000 }).catch(() => errors.push('revert did not bring the old strategy back'));
    // a broken custom strategy is rolled back
    await page.check('input[name=strategy][value="custom"]');
    await page.fill('textarea[name=custom-opt]', '--filter-tcp=443 --lua-desync=no_such_function_xyz');
    await page.click('button[name=apply-strategy]');
    await page.waitForSelector('.alert-message.danger, .alert-message.error', { timeout: 30000 }).catch(() => errors.push('broken custom strategy: no error shown'));
    if (ssh("grep '^--filter-tcp=443' /opt/zapret2/config").trim() !== origStrategy) errors.push('broken custom strategy was not rolled back');
    if (!running('zapret2')) errors.push('zapret2 not running after the rollback');

    // 3. log window: lines, filter, tabs, refresh
    await page.goto(BASE + 'svc-zapret2', { waitUntil: 'networkidle' });
    const lines = () => page.$$eval('.sp-logsection .sp-log .sp-line', (l) => l.length);
    const autoLines = await lines();
    if (autoLines < 5) errors.push(`auto list log shows ${autoLines} lines`);
    const atEnd = await page.$eval('.sp-logsection .sp-log', (b) => b.scrollTop + b.clientHeight >= b.scrollHeight - 10);
    if (!atEnd) errors.push('the log does not open at its newest line');
    await page.fill('.sp-logsection input[name=log-filter]', 'fail counter');
    const filtered = await lines();
    if (!(filtered > 0 && filtered < autoLines)) errors.push(`log filter: ${autoLines} → ${filtered}`);
    await page.click('.sp-logsection .cbi-tabmenu li[data-tab=sys] a');
    const sysText = await page.textContent('.sp-logsection .sp-log');
    if (!/zapret|nfqws|No log lines/.test(sysText)) errors.push(`system log tab: "${sysText.slice(0, 80)}"`);
    await page.click('.sp-logsection button[name=refresh-logs]');

    // 4. monitor: a simulated failure (an unreachable test site, the real
    //    internet is untouched) opens an incident with a dump, then recovers
    ssh("uci set netmon.main.interval=10; uci set netmon.main.web_url='https://10.255.255.1/'; uci commit netmon; /etc/init.d/netmon restart");
    await sleep(25000);
    await page.goto(BASE + 'svc-netmon', { waitUntil: 'networkidle' });
    const banner = await page.textContent('.sp-banner');
    if (!/Websites/.test(banner)) errors.push(`banner during the failure: "${banner}"`);
    await page.screenshot({ path: `${out}/flow-netmon-failure.png`, fullPage: true });
    ssh("uci set netmon.main.web_url='https://ya.ru/'; uci commit netmon");
    await sleep(25000);
    await page.goto(BASE + 'svc-netmon', { waitUntil: 'networkidle' });
    const firstRow = await page.textContent('.sp-incidents tr:nth-child(2)');
    if (!/Websites/.test(firstRow)) errors.push(`newest failure row: "${firstRow}"`);
    const dumpBtn = page.locator('.sp-incidents tr:nth-child(2) button[name=incident-dump]');
    if (!(await dumpBtn.count())) errors.push('no dump for the simulated failure');
    else {
      const [dl] = await Promise.all([ page.waitForEvent('download', { timeout: 20000 }), dumpBtn.click() ]);
      const p = `${out}/${dl.suggestedFilename()}`;
      await dl.saveAs(p);
      const head = fs.readFileSync(p).subarray(0, 4).toString('hex');
      if (head !== 'd4c3b2a1' && head !== 'a1b2c3d4') errors.push(`incident dump is not a pcap (${head})`);
    }
    const [dl2] = await Promise.all([ page.waitForEvent('download', { timeout: 20000 }), page.click('button[name=dump-5]') ]);
    const p2 = `${out}/${dl2.suggestedFilename()}`;
    await dl2.saveAs(p2);
    if (fs.statSync(p2).size < 1000) errors.push('5-minute dump is nearly empty');
    await page.screenshot({ path: `${out}/flow-netmon-recovered.png`, fullPage: true });
  } finally {
    ssh("uci set netmon.main.interval=30; uci set netmon.main.web_url='https://ya.ru/'; uci commit netmon; /etc/init.d/netmon restart");
    if (ssh("grep '^--filter-tcp=443' /opt/zapret2/config").trim() !== origStrategy) {
      errors.push('zapret2 strategy differed at the end; restored from the backup');
      ssh('cp /tmp/z2-config.test-backup /opt/zapret2/config; /etc/init.d/zapret2 restart');
    }
    for (const s of [ 'zapret2', 'tg-ws-proxy-rs' ])
      if (!running(s)) { ssh(`/etc/init.d/${s} enable; /etc/init.d/${s} start`); errors.push(`${s} had to be restarted by the cleanup`); }
    await browser.close();
  }
  console.log(errors.length ? errors.join('\n') : 'FLOWS OK');
})();
