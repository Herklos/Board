import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { withWorld } from './world';

await withWorld('solo-day', async world => {
  const dir = join(import.meta.dir, '../.work/z6');
  await mkdir(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const phone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const page = await phone.newPage();
    const link = world.pairLink('Phone device');
    const confirmation = await page.goto(link);
    const referrerPolicy = confirmation?.headers()['referrer-policy'];
    const posted = page.waitForResponse(response =>
      new URL(response.url()).pathname === '/pair' && response.request().method() === 'POST', { timeout: 7500 });
    await page.getByRole('button', { name: 'Pair', exact: true }).click();
    const result = await posted;
    const origin = await result.request().headerValue('origin');
    const sentOrigin = origin === null ? 'absent' : origin === 'null' ? 'null' : origin === world.url ? 'same origin' : 'different origin';
    if (result.status() !== 303) {
      const problem = await result.json().catch(() => ({}));
      console.log(JSON.stringify({ scenario: 'native pairing form', status: result.status(), sentOrigin,
        referrerPolicy, errorCode: problem.error?.code }));
      await page.screenshot({ path: join(dir, 'native-pairing-refused.png') });
      assert.equal(result.status(), 303, 'The daemon refused its own native pairing form');
    }
    await page.waitForURL(url => url.pathname === '/app/', { timeout: 7500 });
    await page.getByTestId('inbox-list').waitFor({ timeout: 7500 });
    console.log(JSON.stringify({ scenario: 'native pairing form', status: result.status(), sentOrigin, referrerPolicy }));
  } finally {
    await browser.close();
  }
});
