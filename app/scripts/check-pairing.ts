import assert from 'node:assert/strict';
import { join } from 'node:path';
import type { Browser } from '../.exact/node_modules/playwright-core';

export async function checkPairing(browser: Browser, origin: string, daemon: string, binary: string, demo: string) {
  function cli(args: string[]) {
    const result = Bun.spawnSync({
      cmd: [binary, ...args, '--url', daemon], cwd: join(demo, 'project'),
      env: { ...process.env, HOME: join(demo, 'home'), HBOARD_URL: daemon },
      stdout: 'pipe', stderr: 'pipe', stdin: 'ignore',
    });
    assert.equal(result.exitCode, 0, 'Fixture CLI failed: ' + args[0]);
    return result.stdout.toString();
  }

  const label = 'UI demo phone';
  const output = cli(['pair', '--no-qr', '--label', label]);
  const link = /^open on the other device: (\S+)$/m.exec(output)?.[1];
  assert(Boolean(link), 'The CLI did not print a pairing link');
  const pair = new URL(link!);
  assert(pair.origin === new URL(daemon).origin && pair.pathname === '/pair', 'Unexpected pairing URL');
  const code = pair.searchParams.get('code');
  assert(Boolean(code), 'The CLI link did not contain a pairing code');

  const context = await browser.newContext();
  try {
    const entry = await context.request.get(new URL(pair.pathname + pair.search, origin).href);
    assert.equal(entry.status(), 200);
    assert((await entry.text()).includes('Pair this device'));
    const form = await context.request.post(new URL('/pair', origin).href, {
      form: { code: code! }, headers: { Origin: new URL(origin).origin }, maxRedirects: 0,
    });
    assert.equal(form.status(), 303);
    assert(new URL(form.headers().location, origin).pathname === '/app/', 'Unexpected pairing redirect');
    assert((await context.cookies(origin)).some(cookie => cookie.name === 'hboard_ui' && cookie.httpOnly));

    const page = await context.newPage();
    page.setDefaultTimeout(7000);
    await page.goto(new URL(form.headers().location, origin).href);
    await page.getByRole('link', { name: 'Board', exact: true }).click();
    await page.getByTestId('board-groups').getByText('Approve the demo item', { exact: true }).waitFor();
    await page.getByRole('link', { name: 'Devices', exact: true }).click();
    await page.getByText(label, { exact: true }).waitFor();
    const response = await context.request.get(new URL('/v1/owner/devices', origin).href);
    assert.equal(response.status(), 200);
    const device = (await response.json()).result.find((row: { label: string }) => row.label === label);
    assert(typeof device?.id === 'string', 'The paired device did not appear in the device API');
    cli(['devices', 'revoke', device.id]);

    await page.getByRole('link', { name: 'Board', exact: true }).click();
    await page.waitForURL(url => url.pathname === '/app/signin');
    await page.getByRole('heading', { name: 'Sign in', exact: true }).waitFor();
    await page.getByText(/device session has ended/i).waitFor();
    console.log('CLI pairing, device-cookie Board and Devices access, and CLI revocation passed.');
  } finally {
    await context.close();
  }
}
