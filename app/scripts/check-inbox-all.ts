import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { serveApp } from './app-static';
import { mockDaemon } from './mock-daemon';
import { withWorld, worlds, type WorldName } from './world';

const directory = process.argv[2];
assert(directory && process.env.CHROME, 'Pass a bundle directory and set CHROME');
const realOnly = process.argv.includes('--real');
const worldArg = process.argv.find(arg => !arg.startsWith('-') && arg !== directory
  && Object.hasOwn(worlds, arg)) as WorldName | undefined;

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
  if (!realOnly) {
    for (const width of [160, 320, 768, 1280]) {
      const context = await browser.newContext({ viewport: { width, height: 900 } });
      try {
        await context.addCookies([{ name: 'hboard_ui', value: 'fake-session', url: server.url.href }]);
        const page = await context.newPage();
        await page.goto(new URL('/app/?project=default&inbox=all', server.url).href);
        await page.getByTestId('inbox-project-error').getByText('scratch: Count unknown (store_error)', { exact: true }).waitFor();
        const rows = page.getByTestId('inbox-all-item');
        assert.equal(await rows.count(), 3);
        assert.match(await rows.nth(1).getAttribute('href') ?? '', /[?&]project=secondary(?:&|$)/);
        assert.equal(await page.getByRole('status').filter({ hasText: 'scratch: Count unknown (store_error)' }).count(), 1);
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
  }
  if (realOnly) {
    const names = (worldArg ? [worldArg] : ['many-projects', 'hostile-all', 'degraded-all']) as WorldName[];
    for (const worldName of names) {
      await withWorld(worldName, async world => {
        const context = await browser.newContext();
        try {
          const secret = (await Bun.file(`${world.folder}/home/.hboard/ui-secret`).text()).trim();
          const login = await context.request.post(`${world.url}/login`, {
            headers: { Origin: world.url }, data: { secret },
          });
          assert.equal(login.status(), 200);
          const page = await context.newPage();
          if (worldName === 'degraded-all') {
            // Real daemon sends null stuck_sessions only under the failpoint. Keep the
            // real store_error slot and inject null on one healthy slot (same pattern as
            // check-agents unreadable).
            const raw = await (await context.request.get(`${world.url}/v1/needs-you/all`)).json();
            assert(Array.isArray(raw.projects), 'degraded-all aggregate missing projects');
            const failing = raw.projects.find((slot: { error?: string }) => slot.error === 'store_error');
            assert(failing, 'degraded-all must include a store_error slot from the corrupt alpha db');
            const healthy = raw.projects.find((slot: { project?: string, error?: string }) =>
              slot.project === 'default' && !slot.error);
            assert(healthy, 'degraded-all missing the default project slot');
            await page.route('**/v1/needs-you/all', route => route.fulfill({
              json: {
                ...raw,
                projects: raw.projects.map((slot: { project?: string }) =>
                  slot.project === 'default' ? { ...slot, stuck_sessions: null } : slot),
              },
            }));
          }
          const aggregate = page.waitForResponse(response => new URL(response.url()).pathname === '/v1/needs-you/all');
          await page.goto(`${world.url}/app/?project=default&inbox=all`);
          assert.equal((await aggregate).status(), 200);
          await page.getByTestId('inbox-all-totals').waitFor();
          const groups = page.getByTestId('inbox-project');
          assert(await groups.count() >= 3, worldName + ' must render at least three project groups');

          if (worldName === 'hostile-all') {
            await page.setViewportSize({ width: 160, height: 900 });
            await page.getByTestId('inbox-all').waitFor();
            const inbox = page.getByTestId('inbox-all');
            assert.equal(await inbox.locator('script,img[onerror]').count(), 0, 'hostile markup executed in aggregate');
            const body = await inbox.innerText();
            assert(body.includes('<script>canary</script>'), 'hostile project name missing as plain text');
            assert(body.includes('onerror') || /<script>|javascript:/.test(body),
              'hostile item text missing as plain text');
            assert(!body.includes('fake-ui-secret') && !body.includes(secret));
            assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1),
              'hostile-all scrolls horizontally at 160px');
            console.log(JSON.stringify({
              world: worldName,
              seen: {
                groups: await groups.count(),
                hasScriptText: body.includes('<script>'),
                hasOnerrorText: body.includes('onerror'),
                markupNodes: await inbox.locator('script,img[onerror]').count(),
                scrollWidth: await page.evaluate(() => document.documentElement.scrollWidth),
                viewport: 160,
              },
            }));
          } else if (worldName === 'degraded-all') {
            await page.getByTestId('inbox-project-error').getByText('alpha: store_error', { exact: true }).waitFor();
            const unavailable = page.getByText('Stuck sessions unavailable', { exact: false });
            assert(await unavailable.count() >= 1, 'degraded-all must show unavailable stuck sessions');
            assert(await groups.count() >= 3, 'degraded-all lost healthy project groups');
            console.log(JSON.stringify({
              world: worldName,
              seen: {
                groups: await groups.count(),
                storeError: await page.getByTestId('inbox-project-error').innerText(),
                unavailable: await unavailable.first().innerText(),
                totals: await page.getByTestId('inbox-all-totals').innerText(),
              },
            }));
          } else {
            console.log(JSON.stringify({
              world: worldName,
              seen: {
                groups: await groups.count(),
                totals: await page.getByTestId('inbox-all-totals').innerText(),
              },
            }));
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
