// Live speed: while this computer downloads, its card must show a real rate.
// Usage: node rate.js <sid> <mac-of-this-computer>
const { chromium } = require('playwright');
const { spawn } = require('child_process');
const [sid, mac] = process.argv.slice(2);
(async () => {
  const browser = await chromium.launch({ executablePath: process.env.PW_CHROMIUM });
  const ctx = await browser.newContext({ viewport: { width: 1366, height: 860 } });
  await ctx.addCookies([{ name: 'sysauth_http', value: sid, domain: '192.168.1.1', path: '/' }]);
  const page = await ctx.newPage();
  await page.goto('http://192.168.1.1/cgi-bin/luci/admin/devices', { waitUntil: 'networkidle' });
  const sel = `[data-mac="${mac}"] [data-rate]`;
  const first = await page.textContent(sel);
  // one copy takes ~4 s at 10 MiB/s: fetch it six times in a row
  const url = 'http://mirror.yandex.ru/ubuntu/ls-lR.gz', nul = process.platform === 'win32' ? 'NUL' : '/dev/null';
  const dl = spawn('curl', ['-s', '-m', '30'].concat(...Array(6).fill([url, '-o', nul])));
  await page.waitForTimeout(9000);
  const during = await page.textContent(sel);
  dl.kill();
  await browser.close();
  const ok = /^↓ …/.test(first) && /↓ [0-9.]+ MiB\/s/.test(during);
  console.log(`before first reading: "${first}"\nduring download: "${during}"\n${ok ? 'RATE OK' : 'RATE FAIL'}`);
})();
