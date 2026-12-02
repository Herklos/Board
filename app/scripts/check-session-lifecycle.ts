import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

await withWorld('solo-day', async world => {
  const expiry = process.argv.includes('--expiry');
  const dir = join(import.meta.dir, '../.work/z6-lifecycle');
  await mkdir(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const phone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const desktop = await browser.newContext();
    const guest = await browser.newContext();
    const delayedAt = Date.now();
    const expires = new URL(world.pairLink('Expiry fixture'));
    const mobile = await phone.newPage();
    const page = await desktop.newPage();
    const first = new URL(world.pairLink('Phone device'));
    const leakMatches: string[] = [];
    const secret = (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim();
    mobile.on('console', message => {
      if ([secret, first.searchParams.get('code')!].some(value => message.text().includes(value))) leakMatches.push(message.type());
    });
    await pairForTest(mobile, first.href);
    await mobile.getByTestId('inbox-list').waitFor();
    assert.equal(new URL(mobile.url()).searchParams.has('code'), false);
    await mobile.screenshot({ path: join(dir, 'after-pairing.png') });
    const cookie = (await phone.cookies(world.url)).find(item => item.name === 'hboard_ui');
    assert(cookie?.httpOnly && cookie.sameSite === 'Strict' && cookie.path === '/', 'Unexpected device cookie attributes');
    const pageState = await mobile.evaluate(() => ({
      sessionVisible: document.cookie.includes('hboard_ui='),
      values: [...Object.values(localStorage), ...Object.values(sessionStorage)],
      text: document.body.innerText,
    }));
    const presentInApp = [secret, cookie.value, first.searchParams.get('code')!]
      .some(credential => [pageState.text, ...pageState.values].some(value => value.includes(credential)));
    if (pageState.sessionVisible || presentInApp || leakMatches.length) {
      world.retainFixture = true;
      throw new Error('P0: a credential was reachable after pairing');
    }
    const cdp = await phone.newCDPSession(mobile);
    const history = await cdp.send('Page.getNavigationHistory');
    const hasSpentCode = history.entries.some((entry: { url: string }) => entry.url.includes(first.search));
    const reused = await guest.request.get(first.href);
    assert.equal(reused.status(), 403);
    await mobile.goBack();
    const backText = await mobile.locator('body').innerText();
    assert(backText.includes('This pairing link is incomplete.') && backText.includes('Open HBoard'));
    await mobile.goto(world.url);
    await mobile.waitForURL(url => url.pathname === '/app/');
    console.log(JSON.stringify({ scenario: 'pair, back, bare root and cookie', usedCode: reused.status(),
      hasSpentCodeInHistory: hasSpentCode, httpOnly: cookie.httpOnly, sameSite: cookie.sameSite,
      secureOnHttp: cookie.secure, credentialInApp: presentInApp, consoleLeaks: leakMatches.length }));

    const desktopLink = new URL(world.pairLink('Desktop device'));
    const spaced = await guest.request.get(world.url + '/pair?code=' + encodeURIComponent(' ' + desktopLink.searchParams.get('code') + ' '));
    assert.equal(spaced.status(), 403);
    await pairForTest(page, desktopLink.href);
    console.log(JSON.stringify({ scenario: 'whitespace in code', status: spaced.status(), exactCodeStillUsable: true }));

    const { approvals, holds } = await world.owner('/v1/needs-you');
    const record = (await world.owner('/v1/board')).records[0];
    const paths = [
      '/app/', '/app/board', '/app/new', '/app/devices', '/app/board/' + encodeURIComponent(record.id),
      '/app/needs/' + encodeURIComponent('approval:' + approvals[0].id),
      '/app/needs/' + encodeURIComponent('hold:' + holds[0].target),
    ];
    const signedOut = await guest.newPage();
    const guestPhone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const signedOutPhone = await guestPhone.newPage();
    for (const [index, path] of paths.entries()) {
      await page.goto(world.url + path);
      await page.getByTestId('page-title').waitFor({ timeout: 7500 });
      await page.reload();
      await page.getByTestId('page-title').waitFor({ timeout: 7500 });
      const landed = path === '/app/devices' ? '/app/settings/devices' : path;
      assert.equal(new URL(page.url()).pathname, landed);
      const context = index % 2 ? guestPhone : guest;
      const guestPage = index % 2 ? signedOutPhone : signedOut;
      await context.clearCookies();
      await guestPage.goto(world.url + path);
      await guestPage.waitForURL(url => url.pathname === '/app/signin', { timeout: 7500 });
      await guestPage.getByLabel('UI secret').fill(secret);
      await guestPage.getByRole('button', { name: 'Sign in', exact: true }).click();
      await guestPage.waitForURL(url => url.pathname === (path === '/app/devices' ? '/app/settings/devices' : path), { timeout: 7500 });
      await guestPage.getByTestId('page-title').waitFor({ timeout: 7500 });
    }
    console.log(JSON.stringify({ scenario: 'reload and sign-in return', paths: paths.length }));

    const tab = await desktop.newPage();
    await Promise.all([page.goto(world.url + '/app/board'), tab.goto(world.url + '/app/board')]);
    await page.getByRole('link', { name: 'Settings', exact: true }).click();
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await page.waitForURL(url => url.pathname === '/app/signin', { timeout: 7500 });
    await tab.reload();
    await tab.waitForURL(url => url.pathname === '/app/signin', { timeout: 7500 });
    await mobile.goto(world.url + '/app/board');
    await mobile.getByRole('heading', { name: 'Board', exact: true }).waitFor({ timeout: 7500 });
    console.log(JSON.stringify({ scenario: 'sign-out', sameDeviceTabSignedOut: true }));

    await pairForTest(page, world.pairLink('Device to keep'));
    const before = (await world.owner('/v1/owner/devices')).result;
    const revoked = before.find((item: { label: string }) => item.label === 'Phone device');
    assert(revoked?.id);
    world.command(['devices', 'revoke', revoked.id, '--url', world.url]);
    await mobile.goto(world.url + '/app/board');
    await mobile.waitForURL(url => url.pathname === '/app/signin', { timeout: 7500 });
    await mobile.getByText('Your device session has ended.', { exact: false }).waitFor({ timeout: 7500 });
    await page.goto(world.url + '/app/board');
    await page.getByRole('heading', { name: 'Board', exact: true }).waitFor({ timeout: 7500 });

    const backup = join(world.folder, 'z6-fixture-backup.db');
    await world.stop();
    world.command(['backup', '--project', 'default', '--out', backup]);
    await world.start();
    assert.equal((await desktop.request.get(world.url + '/v1/status')).status(), 200);
    await world.owner('/v1/records', { title: 'After backup', criterion: 'Remove on restore', workflow: 'world-review' });
    assert.equal((await world.owner('/v1/board')).records.length, 21);
    await world.stop();
    world.command(['restore', '--project', 'default', '--from', backup]);
    await world.start();
    assert.equal((await world.owner('/v1/board')).records.length, 20);
    assert.equal((await desktop.request.get(world.url + '/v1/status')).status(), 200);
    console.log(JSON.stringify({ scenario: 'CLI revoke, daemon restart and restore', preservedOtherDevice: true, restoredRecords: 20 }));

    if (expiry) {
      await Bun.sleep(Math.max(0, delayedAt + 306_000 - Date.now()));
      expires.host = new URL(world.url).host;
      const response = await guest.request.get(expires.href);
      assert.equal(response.status(), 403);
      console.log(JSON.stringify({ scenario: 'expired code', status: response.status() }));
    } else {
      console.log('NOT RUN: expiry wait; run lifecycle --expiry');
    }
  } finally {
    await browser.close();
  }
});
