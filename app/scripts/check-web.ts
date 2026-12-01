import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { appHeaders, serveApp } from './app-static';
import { mockDaemon } from './mock-daemon';

const directory = process.argv[2];
const chrome = process.env.CHROME;
assert(directory && chrome, 'Pass a bundle directory and set CHROME to the installed browser');
const remote = process.argv[3];
const server = remote ? undefined : Bun.serve({
  hostname: '127.0.0.1',
  port: 0,
  async fetch(request) {
    const staticResponse = await serveApp(request, directory);
    if (staticResponse) return staticResponse;
    return mockDaemon(request);
  },
});

let browser;
try {
  browser = await chromium.launch({ executablePath: chrome, headless: true });
  const context = await browser.newContext();
  await context.addInitScript(() => {
    const violations: string[] = [];
    Object.assign(window, { hboardViolations: violations });
    document.addEventListener('securitypolicyviolation', event => {
      violations.push(event.violatedDirective + ' ' + event.blockedURI);
    });
  });
  const root = remote ?? server!.url;
  const paths = [
    ['/app/', 'HBoard'],
    ['/app/board/r12', 'Record r12'],
  ];
  const failures: string[] = [];
  for (const [path, title] of paths) {
    const page = await context.newPage();
    const broken: string[] = [];
    page.on('pageerror', error => broken.push(error.message));
    page.on('requestfailed', request => broken.push('Request failed ' + new URL(request.url()).pathname));
    page.on('response', response => {
      if (response.status() >= 400 && new URL(response.url()).pathname !== '/v1/status') {
        broken.push(response.status() + ' ' + new URL(response.url()).pathname);
      }
    });
    try {
      const response = await page.goto(new URL(path, root).href);
      assert(response?.ok(), 'The app route did not return 200');
      for (const [name, value] of Object.entries(appHeaders)) {
        assert.equal(response.headers()[name.toLowerCase()], value, name);
      }
      if (path === '/app/') {
        for (const [name, value] of Object.entries(appHeaders)) console.log(name + ': ' + value);
      }
      await page.getByRole('heading', { name: title, exact: true }).waitFor({ timeout: 5000 });
      await page.getByText('signed out', { exact: true }).filter({ visible: true }).waitFor({ timeout: 5000 });
    } catch (error) {
      broken.push(String(error));
    }
    const violations = await page.evaluate(() => (window as Window & { hboardViolations: string[] }).hboardViolations);
    broken.push(...violations.map(item => 'CSP ' + item));
    console.log(JSON.stringify({ chrome: browser.version(), path, text: await page.locator('body').innerText(), broken }));
    failures.push(...broken.map(reason => path + ' ' + reason));
    await page.close();
  }
  assert.deepEqual(failures, []);
  const secret = process.argv[4] ? (await Bun.file(process.argv[4]).text()).trim() : 'fake-ui-secret';
  for (const json of [true, false]) {
    const signedIn = await browser.newContext();
    const login = await signedIn.request.post(new URL('/login', root).href, {
      headers: { Origin: new URL(root).origin },
      ...(json ? { data: { secret } } : { form: { secret } }),
    });
    assert.equal(login.status(), 200, json ? 'JSON login' : 'Form login');
    const page = await signedIn.newPage();
    await page.goto(new URL('/app/board/r12', root).href);
    const session = page.getByText('signed in', { exact: true }).filter({ visible: true });
    await session.waitFor({ timeout: 5000 });
    console.log(JSON.stringify({ encoding: json ? 'JSON' : 'form', text: await page.locator('body').innerText() }));
    await signedIn.close();
  }
} finally {
  await browser?.close();
  await server?.stop(true);
}
