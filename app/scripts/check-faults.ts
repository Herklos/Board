import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { forwardToDaemon } from './dev-proxy';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

type Fault = (request: Request) => Response | Promise<Response>;
const jsonError = (status: number, code: string, headers?: HeadersInit): Response => Response.json({
  ok: false, error: { code, rule: 'The fixture request failed.', next: 'Try again after the connection recovers.' },
}, { status, headers });

await withWorld('solo-day', async world => {
  const events: { path: string; at: number }[] = [];
  let active: Fault | undefined;
  let target = '/v1/needs-you';
  const proxy = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      events.push({ path, at: Date.now() });
      try {
        return active && (path === target || (target === '/v1/approvals/' && path.startsWith(target)))
          ? await active(request)
          : await forwardToDaemon(request, new URL(world.url));
      } catch {
        return jsonError(502, 'bad_gateway');
      }
    },
  });
  const dir = join(import.meta.dir, '../.work/z4');
  await mkdir(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true }).catch(error => {
    proxy.stop(true);
    throw error;
  });
  const origin = proxy.url.origin;
  const forward = (request: Request) => forwardToDaemon(request, new URL(world.url));
  const scenarios: [string, Fault][] = [
    ['latency-3s', async request => { await Bun.sleep(3000); return forward(request); }],
    ['latency-15s', async request => { await Bun.sleep(15_000); return forward(request); }],
    ['disconnect', () => new Response(new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(new TextEncoder().encode('{"approvals":'));
        setTimeout(() => controller.error(new Error('Fixture stream disconnected')), 100);
      },
    }), { headers: { 'Content-Type': 'application/json' } })],
    ['truncated-json', () => new Response('{"approvals":', { headers: { 'Content-Type': 'application/json' } })],
    ['empty-200', () => new Response('')],
    ['html-200', () => new Response('<p>Fixture unavailable</p>', { headers: { 'Content-Type': 'text/html' } })],
    ['wrong-content-type', async request => {
      const response = await forward(request);
      return new Response(response.body, { headers: { 'Content-Type': 'text/plain' } });
    }],
    ['500', () => jsonError(500, 'fixture_error')],
    ['502', () => jsonError(502, 'bad_gateway')],
    ['503', () => jsonError(503, 'unavailable')],
    ['401', () => jsonError(401, 'no_ui_cookie')],
    ['device-expired', () => jsonError(403, 'device_expired')],
    ['source-not-allowed', () => jsonError(403, 'source_not_allowed')],
    ['rate-limited', () => jsonError(429, 'rate_limited', { 'Retry-After': '12' })],
  ];
  try {
    const login = await browser.newContext();
    await pairForTest(await login.newPage(), world.pairLink('Fault test'), origin);
    const state = await login.storageState();
    await login.close();

    for (const [name, fault] of scenarios) {
      const ctx = await browser.newContext({ viewport: { width: 360, height: 800 }, storageState: state });
      const page = await ctx.newPage();
      const pageErrors: string[] = [];
      page.on('pageerror', error => pageErrors.push(error.name));
      const from = events.length;
      active = fault;
      await page.goto(origin + '/app/');
      const outcome = await Promise.race([
        page.getByTestId('inbox-list').waitFor({ timeout: 9500 }).then(() => 'list', () => 'no list'),
        page.getByRole('button', { name: 'Retry', exact: true }).waitFor({ timeout: 9500 }).then(() => 'retry', () => 'no retry'),
        page.getByRole('heading', { name: 'Sign in', exact: true }).waitFor({ timeout: 9500 }).then(() => 'sign-in', () => 'no sign-in'),
      ]);
      await page.screenshot({ path: join(dir, name + '.png') });
      const text = (await page.locator('main').innerText()).slice(0, 360);
      active = undefined;
      const autoRecovered = await page.getByTestId('inbox-list').waitFor({ timeout: 2200 }).then(() => true, () => false);
      const manualRetry = !autoRecovered && await page.getByRole('button', { name: 'Retry', exact: true }).isVisible();
      if (manualRetry) {
        await page.getByRole('button', { name: 'Retry', exact: true }).click();
        await page.getByTestId('inbox-list').waitFor({ timeout: 7000 });
      }
      const elapsed = events.slice(from).filter(entry => entry.path === target || entry.path === '/v1/events');
      console.log(JSON.stringify({ scenario: name, outcome, text, pageErrors, requests: elapsed.length,
        sampleMs: (elapsed.at(-1)?.at ?? Date.now()) - (elapsed[0]?.at ?? Date.now()), autoRecovered, manualRetry }));
      await ctx.close();
    }

    const ctx = await browser.newContext({ viewport: { width: 360, height: 800 }, storageState: state });
    const page = await ctx.newPage();
    const { approvals } = await world.owner('/v1/needs-you');
    const approval = approvals[0];
    await page.goto(origin + '/app/needs/' + encodeURIComponent('approval:' + approval.id));
    const approve = page.getByRole('button', { name: 'Approve', exact: true });
    await approve.waitFor();
    target = '/v1/approvals/';
    active = () => jsonError(503, 'unavailable');
    const failed = page.waitForResponse(response => response.status() === 503 && new URL(response.url()).pathname.includes('/decide'));
    await approve.click();
    await page.getByRole('button', { name: 'Confirm approval', exact: true }).click();
    await failed;
    assert((await world.owner('/v1/needs-you')).approvals.some((row: { id: string }) => row.id === approval.id));
    assert.equal(await page.getByText('Approved. The run moves to its next step.').isVisible(), false);
    active = undefined;
    const succeeded = page.waitForResponse(response => response.status() === 200 && new URL(response.url()).pathname.includes('/decide'));
    await page.getByRole('button', { name: 'Retry', exact: true }).click();
    await succeeded;
    assert(!(await world.owner('/v1/needs-you')).approvals.some((row: { id: string }) => row.id === approval.id));
    console.log(JSON.stringify({ scenario: 'failed approval and retry', confirmedByDaemon: true }));

    if (process.argv.includes('--restart')) {
      await page.goto(origin + '/app/');
      const inbox = page.getByTestId('inbox-list');
      await inbox.waitFor();
      const outage = page.waitForResponse(response => response.status() === 502 &&
        new URL(response.url()).pathname === '/v1/events', { timeout: 15_000 });
      const began = Date.now();
      await world.stop();
      await outage;
      await world.start();
      const { record_id } = (await world.owner('/v1/records', {
        title: 'After restart', criterion: 'Daemon came back', workflow: 'world-review',
      })).result;
      const { step_id } = await world.agent('claim_next', { record_id });
      const { approval_id } = await world.agent('request_approval', { step_id, summary: 'A new event causes recovery' });
      const recovered = await inbox.getByTestId('inbox-approval:' + approval_id).waitFor({ timeout: 28_000 })
        .then(() => true, () => false);
      const recoveryMs = Date.now() - began;
      await Bun.sleep(Math.max(0, 60_000 - (Date.now() - began)));
      const minute = events.filter(event => event.at >= began && event.at < began + 60_000);
      console.log(JSON.stringify({ scenario: 'daemon stopped and restarted with the inbox open', recovered, recoveryMs,
        requestsInMinute: minute.length, pollRequestsInMinute: minute.filter(event => event.path === '/v1/events').length }));
      assert(recovered, 'The inbox did not recover after the daemon restarted');
    }

    await ctx.setOffline(true);
    await page.goto(origin + '/app/').catch(() => undefined);
    await ctx.setOffline(false);
    await page.goto(origin + '/app/');
    await page.getByTestId('inbox-list').waitFor({ timeout: 7500 });
    console.log(JSON.stringify({ scenario: 'network offline and back', recoveredAfterNavigation: true }));
  } finally {
    await browser.close();
    await proxy.stop(true);
  }
});
