import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium, type Response } from '../.exact/node_modules/playwright-core/index.mjs';
import { nativeForm, nativePair } from './native-pair';
import { withWorld } from './world';

const comparison = process.argv.includes('--before-w9-1');

await withWorld('solo-day', async world => {
  const dir = join(import.meta.dir, '../.work/z6', comparison ? 'before-w9-1' : 'after-w9-1');
  await mkdir(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    async function record(scenario: string, response: Response, policy?: string) {
      const provided = await response.request().headerValue('origin');
      const sentOrigin = provided === null ? 'absent' : provided === 'null' ? 'null' : provided === world.url ? 'same origin' : 'different origin';
      const location = response.headers().location;
      const errorCode = response.status() >= 400 ? (await response.json().catch(() => ({}))).error?.code : undefined;
      const evidence = { scenario, status: response.status(), sentOrigin, referrerPolicy: policy, location, errorCode };
      console.log(JSON.stringify(evidence));
      if (!comparison) {
        assert.equal(evidence.status, 303, scenario + ' failed');
        assert.equal(evidence.sentOrigin, 'same origin');
      }
      return evidence;
    }

    const phone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const mobile = await phone.newPage();
    const pair = await nativePair(mobile, world.pairLink('Phone device'));
    const paired = await record('native pairing form', pair.result, pair.referrerPolicy);
    if (paired.status === 303) {
      assert.equal(paired.location, '/app/');
      await mobile.waitForURL(url => url.pathname === '/app/');
      await mobile.getByTestId('inbox-list').waitFor();
    } else {
      await mobile.screenshot({ path: join(dir, 'native-pairing-refused.png') });
    }

    const desktop = await browser.newContext();
    const page = await desktop.newPage();
    const secret = (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim();
    const login = await page.goto(world.url + '/login');
    await page.getByPlaceholder('UI secret').fill(secret);
    const loggedIn = await record('native login form', await nativeForm(page, '/login', () =>
      page.getByRole('button', { name: 'Log in', exact: true }).click()), login?.headers()['referrer-policy']);
    if (loggedIn.status === 303) {
      assert.equal(loggedIn.location, '/app/');
      await page.waitForURL(url => url.pathname === '/app/');
    } else {
      assert(comparison);
      // Diagnostic setup for the pre-fix board only. Pairing itself always
      // uses the native form. This obtains a session to test independent forms.
      const owner = await desktop.request.post(world.url + '/login', {
        headers: { Origin: world.url }, data: { secret }, maxRedirects: 0,
      });
      assert.equal(owner.status(), 200);
    }

    for (const decision of ['Approve', 'Decline']) {
      const board = await page.goto(world.url + '/legacy');
      const form = page.locator("form[action*='/v1/approvals/']").first();
      const action = new URL((await form.getAttribute('action'))!, world.url);
      const approval = decodeURIComponent(action.pathname.split('/')[3]);
      if (decision === 'Decline') await form.getByPlaceholder('note').fill('Review again');
      const outcome = await record('native legacy ' + decision.toLowerCase(), await nativeForm(page, action.pathname,
        () => form.getByRole('button', { name: decision, exact: true }).click()), board?.headers()['referrer-policy']);
      if (outcome.status === 303) {
        assert.equal(new URL(outcome.location!, world.url).pathname, '/legacy');
        await page.waitForURL(url => url.pathname === '/legacy');
        const { approvals } = await world.owner('/v1/needs-you');
        assert(!approvals.some((item: { id: string }) => item.id === approval));
      }
    }
  } finally {
    await browser.close();
  }
});
