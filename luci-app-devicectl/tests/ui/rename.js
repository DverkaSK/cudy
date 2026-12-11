// Functional check: rename and re-kind a device through the page, verify, then revert.
const { chromium } = require('playwright');
const [sid, out] = process.argv.slice(2);
(async () => {
  const errors = [];
  const browser = await chromium.launch({ executablePath: process.env.PW_CHROMIUM });
  const ctx = await browser.newContext({ viewport: { width: 1366, height: 860 }, colorScheme: 'dark' });
  await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
  const page = await ctx.newPage();
  page.on('pageerror', e => errors.push(`pageerror: ${e.message}`));
  page.on('console', m => { if (m.type() === 'error') errors.push(`console: ${m.text()}`); });
  const url = 'http://192.168.1.1/cgi-bin/luci/admin/devices';
  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.dc-card');
  const card = page.locator('.dc-card.online').first();
  const mac = await card.getAttribute('data-mac');
  const before = (await card.locator('strong').textContent()).trim();
  await card.click();
  await page.waitForSelector('.dc-device');
  const kindBefore = await page.locator('.dc-panel select').inputValue();
  await page.fill('.dc-panel input', 'PW test device');
  await page.selectOption('.dc-panel select', 'tv');
  await page.click('.dc-panel .cbi-button-save');
  await page.waitForTimeout(1500);
  await page.screenshot({ path: `${out}/flow-saved.png`, fullPage: true });
  // reload: values must persist
  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.dc-card');
  const saved = page.locator(`.dc-card[data-mac="${mac}"]`);
  const name = (await saved.locator('strong').textContent()).trim();
  if (name !== 'PW test device') errors.push(`name after reload: ${name}`);
  const groupTitle = await saved.evaluate(c => c.closest('.dc-group').querySelector('h3').textContent);
  if (!/^Online/.test(groupTitle)) errors.push(`named device is in group "${groupTitle}", want Online`);
  await page.screenshot({ path: `${out}/flow-list.png`, fullPage: true });
  // revert through the page: empty name falls back to hostname, kind back to the guess
  await saved.click();
  await page.waitForSelector('.dc-device');
  if (await page.locator('.dc-panel select').inputValue() !== 'tv') errors.push('kind not kept');
  await page.fill('.dc-panel input', '');
  await page.selectOption('.dc-panel select', kindBefore);
  await page.click('.dc-panel .cbi-button-save');
  await page.waitForTimeout(1500);
  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.dc-card');
  const back = (await page.locator(`.dc-card[data-mac="${mac}"] strong`).textContent()).trim();
  if (back !== before) errors.push(`name after revert: ${back}, want ${before}`);
  await browser.close();
  console.log(errors.length ? errors.join('\n') : 'FLOW OK');
})();
