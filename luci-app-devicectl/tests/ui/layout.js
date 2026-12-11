// Usage: node shoot.js <sid> <outdir> [theme]
const { chromium } = require('playwright');
const [sid, out] = process.argv.slice(2);
(async () => {
  const browser = await chromium.launch({ executablePath: process.env.PW_CHROMIUM });
  const errors = [];
  for (const scheme of ['dark', 'light']) for (const [dev, vp] of [['desktop', { width: 1366, height: 860 }], ['phone', { width: 390, height: 844 }]]) {
    const name = `${scheme}-${dev}`;
    const ctx = await browser.newContext({ viewport: vp, deviceScaleFactor: 1, colorScheme: scheme });
    await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
    const page = await ctx.newPage();
    page.on('console', m => { if (m.type() === 'error' || m.type() === 'warning') errors.push(`${name} console ${m.type()}: ${m.text()}`); });
    page.on('pageerror', e => errors.push(`${name} pageerror: ${e.message}`));
    page.on('requestfailed', r => errors.push(`${name} requestfailed: ${r.url()}`));
    await page.goto('http://192.168.1.1/cgi-bin/luci/admin/devices', { waitUntil: 'networkidle' });
    await page.waitForSelector('.dc-card', { timeout: 15000 }).catch(() => errors.push(`${name}: no .dc-card`));
    await page.screenshot({ path: `${out}/${name}-list.png`, fullPage: true });
    // the menu entry must show the Devices icon, not the theme's letter fallback
    const menuIcons = await page.$$eval('a[href*="/admin/devices"] img, a[href*="/admin/devices"] svg', els => els.map(e => e.getAttribute('src') || 'inline-svg'));
    if (!menuIcons.length) errors.push(`${name}: no icon on the Devices menu entry`);
    else if (!menuIcons.some(s => s.includes('monitor-smartphone'))) errors.push(`${name}: Devices menu icon is ${menuIcons[0].slice(0, 60)}`);
    // geometry checks: cards must not overlap and must contain their children
    const geo = await page.$$eval('.dc-card', cards => cards.map(c => {
      const r = c.getBoundingClientRect();
      const kids = [...c.querySelectorAll('*')].map(k => k.getBoundingClientRect());
      const outside = kids.filter(k => k.width && (k.left < r.left - 1 || k.right > r.right + 1 || k.top < r.top - 1 || k.bottom > r.bottom + 1)).length;
      const icon = c.querySelector('.dc-icon svg');
      return { x: r.left, y: r.top, w: r.width, h: r.height, outside, icon: !!icon && icon.getBoundingClientRect().width > 0 };
    }));
    geo.forEach((g, i) => {
      if (g.outside) errors.push(`${name} card ${i}: ${g.outside} children outside the card`);
      if (!g.icon) errors.push(`${name} card ${i}: icon not drawn`);
      if (g.h < 60) errors.push(`${name} card ${i}: too short (${g.h}px)`);
    });
    for (let i = 0; i < geo.length; i++) for (let j = i + 1; j < geo.length; j++) {
      const a = geo[i], b = geo[j];
      if (a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h) errors.push(`${name}: cards ${i} and ${j} overlap`);
    }
    // overflow of the page horizontally
    const ow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (ow > 1) errors.push(`${name}: page scrolls sideways by ${ow}px`);
    // open first card, check device page, go back
    const cards = await page.$$('.dc-card');
    if (cards.length) {
      await cards[0].click();
      await page.waitForSelector('.dc-device', { timeout: 5000 }).catch(() => errors.push(`${name}: device page did not open`));
      await page.screenshot({ path: `${out}/${name}-device.png`, fullPage: true });
      await page.click('.dc-back');
      await page.waitForSelector('.dc-card', { timeout: 5000 }).catch(() => errors.push(`${name}: back did not return to the list`));
      // search filters
      await page.fill('.dc-search', 'zzzz-no-match');
      const empty = await page.$('.dc-empty');
      if (!empty) errors.push(`${name}: search for nothing shows no empty message`);
      await page.fill('.dc-search', '');
    }
    await ctx.close();
  }
  await browser.close();
  console.log(errors.length ? errors.join('\n') : 'NO ISSUES');
})();
