import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

await withWorld('empty', async world => {
  const server = await chromium.launchServer({ executablePath: process.env.CHROME, headless: true });
  console.log(JSON.stringify({ world: world.url, daemonPid: world.daemonPid, chromePid: server.process().pid,
    chromeControlPort: new URL(server.wsEndpoint()).port }));
  try {
    const browser = await chromium.connect(server.wsEndpoint());
    const context = await browser.newContext({ permissions: ['clipboard-read', 'clipboard-write'] });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Runner display fixture'));
    const hostile = `<x-runner>'"; touch unwanted\n${'x'.repeat(1024)}`;
    const methods = new Set<string>();
    context.on('request', request => methods.add(request.method()));
    await page.route(/\/v1\/agents\?/, async route => {
      const response = await route.fetch();
      const json = await response.json();
      json.roles = [
        { name: 'manual', runner: { mode: 'attach', state: 'active' } },
        { name: hostile, runner: { mode: 'driven', adapter_instance: 't3', state: 'active', limits: { daily_starts: 2 } } },
        { name: 'other', runner: { mode: 'driven', adapter_instance: 'opencode', state: 'stopped' } },
        { name: 'fixture', runner: { mode: 'driven', adapter_instance: 'fake' } },
        { name: 'unreported' },
      ];
      await route.fulfill({ response, json });
    });
    await page.goto(world.url + '/app/agents?project=default');
    for (const value of ['Mode: Attach', 'Mode: Adapter-driven · t3', 'Mode: Adapter-driven · opencode',
      'Mode: Adapter-driven · fake', 'Mode: Unknown', 'Runner: active', 'Runner: stopped',
      'Runner: unknown', 'Runner limits: 2 starts/day']) {
      await page.getByText(value, { exact: true }).first().waitFor({ timeout: 5000 });
    }
    await page.getByText(`<x-runner>'"; touch unwanted`, { exact: false }).first().waitFor();
    assert.equal(await page.locator('x-runner').count(), 0);
    assert.deepEqual(await page.getByTestId('runner-start-command').allTextContents(),
      Array(3).fill('hboard runner run'));
    for (const width of [160, 320, 768]) {
      await page.setViewportSize({ width, height: 900 });
      await page.waitForFunction(() => document.documentElement.scrollWidth <= innerWidth + 1,
        undefined, { timeout: 3000 }).catch(() => assert.fail(`page overflow at ${width}px`));
    }
    const copy = page.getByRole('button', { name: 'Copy start command' }).first();
    await copy.focus();
    await copy.press('Enter');
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), 'hboard runner run');
    console.log(JSON.stringify({ world: world.url, methods: [...methods] }));
    assert.deepEqual([...methods], ['GET']);
  } finally {
    await server.close();
  }
});
