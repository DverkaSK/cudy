// Layout of the Services pages: dark/light × desktop/phone, console errors,
// sideways scroll, children sticking out of cards and sections, screenshots.
// Usage: node layout.js <sid> <outdir>
const { chromium } = require('playwright');
const [sid, out] = process.argv.slice(2);
const BASE = 'http://192.168.1.1/cgi-bin/luci/admin/services/';
const PAGES = { overview: '.sp-card', 'svc-zapret2': '.sp-strategy', 'svc-netmon': '.sp-chain', 'svc-vpn': '.sp-server-table' };
(async () => {
  // PW_CHROMIUM: a cached browser when the bundled one is missing
  const browser = await chromium.launch({ executablePath: process.env.PW_CHROMIUM || undefined });
  const errors = [];
  for (const scheme of ['dark', 'light']) for (const [dev, vp] of [['desktop', { width: 1366, height: 860 }], ['phone', { width: 390, height: 844 }]]) {
    const ctx = await browser.newContext({ viewport: vp, colorScheme: scheme });
    await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
    for (const [path, sel] of Object.entries(PAGES)) {
      const name = `${scheme}-${dev}-${path}`;
      const page = await ctx.newPage();
      page.on('console', m => { if (m.type() === 'error') errors.push(`${name} console: ${m.text()}`); });
      page.on('pageerror', e => errors.push(`${name} pageerror: ${e.message}`));
      await page.goto(BASE + path, { waitUntil: 'networkidle' });
      await page.waitForSelector(sel, { timeout: 15000 }).catch(() => errors.push(`${name}: no ${sel}`));
      const bad = await page.$$eval('.sp-card, .sp-root .cbi-section-node', boxes => boxes.map((b, i) => {
        const r = b.getBoundingClientRect();
        const out = [...b.querySelectorAll('*')].filter(k => {
          if (k.closest('.sp-log')) return false;
          const x = k.getBoundingClientRect();
          return x.width && (x.left < r.left - 1 || x.right > r.right + 1);
        }).map(k => k.className || k.tagName).slice(0, 3);
        return out.length ? `box ${i}: ${out.join(', ')}` : null;
      }).filter(Boolean));
      bad.forEach(b => errors.push(`${name}: sticks out of ${b}`));
      const ow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      if (ow > 1) errors.push(`${name}: page scrolls sideways by ${ow}px`);
      const noIcon = await page.$$eval('.sp-icon svg', s => s.filter(x => x.getBoundingClientRect().width === 0 && x.closest('[hidden]') === null && x.offsetParent !== null).length);
      if (noIcon) errors.push(`${name}: ${noIcon} icons not drawn`);
      // the theme draws LuCI's checkboxes as switches; ours must be the same element
      const foreign = await page.$$eval('.sp-root input[type=checkbox]', l => l.filter(x => !x.parentElement.classList.contains('cbi-checkbox')).length);
      if (foreign) errors.push(`${name}: ${foreign} checkboxes outside LuCI's cbi-checkbox`);
      await page.screenshot({ path: `${out}/${name}.png`, fullPage: true });
      await page.close();
    }
    await ctx.close();
  }
  // the top-level "Services" menu entry must land on the overview
  const ctx = await browser.newContext({ viewport: { width: 1366, height: 860 } });
  await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
  const page = await ctx.newPage();
  await page.goto('http://192.168.1.1/cgi-bin/luci/admin/services', { waitUntil: 'networkidle' });
  if (!(await page.$('.sp-card'))) errors.push(`admin/services opens ${page.url()}, not the overview`);
  await page.goto('http://192.168.1.1/cgi-bin/luci/admin/status/overview', { waitUntil: 'networkidle' });
  const link = page.locator('a.sidebar-rail-item[href*="/admin/services"]').first();
  if (!(await link.count())) errors.push("no Services entry in the top menu");
  else {
    await link.click();
    const ok = await page.waitForSelector('.sp-card', { timeout: 10000 }).then(() => true, () => false);
    if (!ok) errors.push(`clicking Services in the menu opens ${page.url()}`);
  }
  const cards = await page.$$eval('.sp-card', t => t.map(x => x.getAttribute('data-id')));
  if (!cards.includes('zapret2') || !cards.includes('tg-ws-proxy-rs')) errors.push(`cards: ${cards.join(', ')}`);
  // a card opens its service's page: zapret2 and the monitor here, the Telegram proxy's own LuCI page
  for (const [id, url] of [['zapret2', /svc-zapret2$/], ['tg-ws-proxy-rs', /services\/tg-ws-proxy-rs$/], ['netmon', /svc-netmon$/], ['vpn', /svc-vpn$/]]) {
    await page.goto('http://192.168.1.1/cgi-bin/luci/admin/services/overview', { waitUntil: 'networkidle' });
    await page.click(`.sp-card[data-id="${id}"] .sp-inset`);
    await page.waitForURL(url, { timeout: 10000 }).catch(() => errors.push(`${id} card opens ${page.url()}`));
  }
  // keyboard: Enter on a focused card opens it too
  await page.goto('http://192.168.1.1/cgi-bin/luci/admin/services/overview', { waitUntil: 'networkidle' });
  await page.focus('.sp-card[data-id="netmon"]');
  await page.keyboard.press('Enter');
  await page.waitForURL(/svc-netmon$/, { timeout: 10000 }).catch(() => errors.push('Enter on a card does not open it'));
  await browser.close();
  console.log(errors.length ? errors.join('\n') : 'NO ISSUES');
})();
