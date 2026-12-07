import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { withWorld } from './world';

await withWorld('empty', async world => {
  console.log(JSON.stringify({ world: world.url, daemonPid: world.daemonPid }));
  const token = async (role: string) => {
    const reply = await world.owner('/v1/owner/tokens', {
      role, machine: 'runner-fixture', project: 'default', domains: ['code'],
    });
    assert.equal(typeof reply.result.token, 'string');
    return reply.result.token;
  };
  const runner = await token('runner');
  const credentials = new Map([
    ['builder', await token('builder')], ['reviewer', await token('reviewer')],
  ]);
  console.log('Fixture setup: POST /v1/owner/tokens');
  const methods = new Set<string>();
  const queueMethods = new Set<string>();
  const poll = async (role: string, instance: string, adapter: string, wait: number, extra: Record<string, string> = {}) => {
    const credential = credentials.get(role);
    assert(credential);
    const query = new URLSearchParams({ project: 'default', role, team: 'implementation',
      domains: 'code', model_family: 'anthropic', wait: String(wait) });
    const request = new Request(`${world.url}/v1/runner/queue?${query}`, {
      headers: {
        Authorization: 'Bearer ' + runner, 'x-hboard-runner-role-token': credential,
        'x-hboard-runner-adapter': adapter, 'x-hboard-runner-instance': instance,
        'x-hboard-runner-daily-starts': '2', 'x-hboard-runner-cooldown-seconds': '300',
        'x-hboard-runner-consecutive-failures': '3',
        ...(adapter === 'opencode' && { 'x-hboard-runner-daily-tokens': '1234' }),
        ...extra,
      },
      signal: AbortSignal.timeout(8000),
    });
    queueMethods.add(request.method);
    const response = await fetch(request);
    assert(response.ok, `Fixture queue GET returned ${response.status}: ${await response.text()}`);
  };
  await poll('reviewer', 'stale-fixture', 'fake', 0);
  const publish = (state: string, version: string) => poll('builder', 'active-fixture', 'opencode', 60, {
    'x-hboard-runner-server-state': state, 'x-hboard-runner-version': version,
  });
  await publish('up', '1.19.6');
  const server = await chromium.launchServer({ executablePath: process.env.CHROME, headless: true });
  try {
    console.log(JSON.stringify({ world: world.url, daemonPid: world.daemonPid, chromePid: server.process().pid,
      chromeControlPort: new URL(server.wsEndpoint()).port }));
    const browser = await chromium.connect(server.wsEndpoint());
    const context = await browser.newContext({ permissions: ['clipboard-read', 'clipboard-write'] });
    const authenticate = async () => context.addCookies([{ name: 'hboard_ui', url: world.url, httpOnly: true,
      value: (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim() }]);
    await authenticate();
    const page = await context.newPage();
    page.setDefaultTimeout(7500);
    context.on('request', request => {
      if (request.url().startsWith(world.url + '/')) methods.add(request.method());
    });
    const open = () => page.goto(world.url + '/app/agents?project=default');
    await open();
    const stopped = page.getByText('Runner: stopped', { exact: true }).first();
    const expiryDeadline = performance.now() + 7500;
    while (!await stopped.isVisible()) {
      assert(performance.now() < expiryDeadline, 'The fixture observation did not expire');
      await Bun.sleep(200);
      await open();
    }
    for (const value of ['Mode: Adapter-driven · active-fixture', 'Mode: Adapter-driven · stale-fixture',
      'Mode: Unknown', 'Runner: active', 'Runner: stopped', 'Runner: unknown',
      'Runner limits: 2 starts/day · 300 seconds cooldown · 3 consecutive failures · 1234 tokens/day']) {
      await page.getByText(value, { exact: true }).first().waitFor({ timeout: 5000 });
    }
    assert.deepEqual(await page.getByTestId('runner-start-command').allTextContents(),
      Array(2).fill('hboard runner run'));
    const status = page.getByTestId('runner-opencode-status');
    await page.getByText('OpenCode · Server: up · Version: 1.19.6', { exact: true }).waitFor();
    for (const width of [160, 320, 768]) {
      await page.setViewportSize({ width, height: 900 });
      await page.waitForFunction(() => document.documentElement.scrollWidth <= innerWidth + 1,
        undefined, { timeout: 3000 }).catch(async () => {
        const overflowing = await page.evaluate(() => Array.from(document.querySelectorAll('body *'))
          .filter(node => node.getBoundingClientRect().right > innerWidth + 1)
          .slice(0, 12).map(node => `${node.tagName}.${node.className}`));
        assert.fail(`page overflow at ${width}px: ${overflowing.join(', ')}`);
      });
    }
    const copy = page.getByRole('button', { name: 'Copy start command' }).first();
    await copy.focus();
    await copy.press('Enter');
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), 'hboard runner run');
    for (const [state, version, visible] of [
      ['idle', '1.19.6', 'idle · Version: 1.19.6'],
      ['down', '<img src=x onerror=alert(1)>', 'down · Version: inconnu'],
      ['<script>', '<script>', 'inconnu · Version: inconnu'],
    ]) {
      await publish(state, version);
      await open();
      await page.getByText(`OpenCode · Server: ${visible}`, { exact: true }).waitFor();
      assert.equal(await status.count(), 1);
    }
    await poll('reviewer', 'acp-fixture', 'acp', 60, { 'x-hboard-runner-version': '1.0.0' });
    await open();
    await page.getByText('ACP · Version: 1.0.0', { exact: true }).waitFor();
    assert.equal(await page.getByTestId('runner-acp-status').count(), 1);
    await world.stop();
    await world.start();
    console.log(JSON.stringify({ restarted: world.url, daemonPid: world.daemonPid }));
    await authenticate();
    await open();
    await page.getByText('Mode: Unknown', { exact: true }).first().waitFor();
    assert.equal(await page.getByTestId('runner-start-command').count(), 0);
    console.log(JSON.stringify({ world: world.url, browserMethods: [...methods], queueMethods: [...queueMethods] }));
    assert.deepEqual([...methods], ['GET']);
    assert.deepEqual([...queueMethods], ['GET']);
  } finally {
    await server.close();
  }
});
