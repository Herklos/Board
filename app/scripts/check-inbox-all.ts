import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { serveApp } from './app-static';
import { mockDaemon } from './mock-daemon';
import { withWorld } from './world';

const directory = process.argv[2];
assert(directory && process.env.CHROME, 'Pass a bundle directory and set CHROME');
let aggregateRequests = 0;
const server = Bun.serve({
  hostname: '127.0.0.1',
  port: 0,
  async fetch(request) {
    if (new URL(request.url).pathname === '/v1/needs-you/all') aggregateRequests++;
    return await serveApp(request, directory) ?? mockDaemon(request, 'many-projects');
  },
});
const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
try {
  for (const width of [160, 320, 768, 1280]) {
    const context = await browser.newContext({ viewport: { width, height: 900 } });
    try {
      await context.addCookies([{ name: 'hboard_ui', value: 'fake-session', url: server.url.href }]);
      const page = await context.newPage();
      await page.goto(new URL('/app/?project=default&inbox=all', server.url).href);
      await page.getByTestId('inbox-project-error').getByText('scratch: store_error', { exact: true }).waitFor();
      const rows = page.getByTestId('inbox-all-item');
      assert.equal(await rows.count(), 3);
      assert.match(await rows.nth(1).getAttribute('href') ?? '', /[?&]project=secondary(?:&|$)/);
      assert.equal(await page.getByRole('status').filter({ hasText: 'scratch: store_error' }).count(), 1);
      await rows.nth(1).focus();
      assert(await rows.nth(1).evaluate(node => document.activeElement === node), 'Aggregate links must be keyboard-focusable');
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
      assert(!await page.locator('body').innerText().then(text => text.includes('fake-session')));
    } finally {
      await context.close();
    }
  }
  assert(aggregateRequests >= 4);
  const legacy = await browser.newContext();
  await legacy.addCookies([{ name: 'hboard_ui', value: 'fake-session', url: server.url.href }]);
  const legacyPage = await legacy.newPage();
  await legacyPage.route('**/v1/needs-you/all', route => route.fulfill({
    status: 404, json: { ok: false, error: { code: 'not_found' } },
  }));
  await legacyPage.goto(new URL('/app/?project=default&inbox=all', server.url).href);
  await legacyPage.getByTestId('inbox-all-fallback').waitFor();
  await legacy.close();
  if (process.argv.includes('--real')) {
    for (const worldName of ['many-projects', 'hostile', 'degraded'] as const) {
      await withWorld(worldName, async world => {
        const context = await browser.newContext();
        try {
          const secret = (await Bun.file(`${world.folder}/home/.hboard/ui-secret`).text()).trim();
          const login = await context.request.post(`${world.url}/login`, {
            headers: { Origin: world.url }, data: { secret },
          });
          assert.equal(login.status(), 200);
          const page = await context.newPage();
          if (worldName === 'many-projects') {
            const aggregate = page.waitForResponse(response => new URL(response.url()).pathname === '/v1/needs-you/all');
            await page.goto(`${world.url}/app/?project=default&inbox=all`);
            assert.equal((await aggregate).status(), 200);
            await page.getByTestId('inbox-all-totals').waitFor();
            assert(await page.getByTestId('inbox-project').count() >= 3);
          } else {
            await page.goto(`${world.url}/app/?project=default`);
            await page.getByTestId('page-title').waitFor();
            assert.equal(await page.getByTestId('inbox-all-link').count(), 0,
              worldName + ' is a single-project world and must not offer All projects');
          }
        } finally {
          await context.close();
        }
      });
    }
  }
} finally {
  await browser.close();
  await server.stop(true);
}
