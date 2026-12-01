import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { serveApp } from './app-static';

const directory = process.argv[2];
const checks: string[] = [];
const server = Bun.serve({
  hostname: '127.0.0.1',
  port: 0,
  async fetch(request) {
    const app = await serveApp(request, directory);
    if (app) return app;
    switch (new URL(request.url).pathname) {
      case '/probe/error':
        assert.equal(request.method, 'GET');
        checks.push('status 409 and JSON error body');
        return Response.json({ error: { code: 'summary_changed' } }, { status: 409 });
      case '/probe/json':
        assert.equal(request.method, 'POST');
        assert.equal(request.headers.get('Idempotency-Key'), 'fixture-key');
        assert.deepEqual(await request.json(), { fixture: 42 });
        checks.push('POST JSON and Idempotency-Key');
        return Response.json({}, { status: 201, headers: {
          'Set-Cookie': 'hboard_ui=fake-probe; Path=/; SameSite=Strict; HttpOnly',
        } });
      case '/probe/form':
        assert.equal(request.method, 'POST');
        assert.equal(request.headers.get('Cookie'), 'hboard_ui=fake-probe');
        assert.equal(new URLSearchParams(await request.text()).get('fixture'), '42');
        checks.push('POST form and HttpOnly cookie');
        return Response.json({});
      case '/probe/slow':
        checks.push('75 ms timeout');
        await Bun.sleep(200);
        return new Response();
      default:
        return new Response(null, { status: 404 });
    }
  },
});
let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  const page = await browser.newPage();
  await page.goto(new URL('/app/board/r12', server.url).href);
  await page.waitForFunction(() => document.body.innerText.includes('Q4 passed'), undefined, { timeout: 5000 });
  assert.equal(checks.length, 4);
  console.log('Chrome', browser.version(), await page.locator('body').innerText());
  console.log(checks.join('\n'));
} finally {
  await browser?.close();
  await server.stop(true);
}
