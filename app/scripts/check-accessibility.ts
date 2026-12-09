import { checkCredentials } from './credential-scan';
import assert from 'node:assert/strict';
import type { Browser, Page } from '../.exact/node_modules/playwright-core';

async function nextStop(page: Page): Promise<string> {
  await page.keyboard.press('Tab');
  return page.evaluate(() => {
    const active = document.activeElement;
    if (active instanceof HTMLAnchorElement) return new URL(active.href).pathname;
    return active?.getAttribute('aria-label') || active?.textContent?.trim() || '';
  });
}

async function expectStops(page: Page, expected: string[]) {
  const observed = [];
  for (const _ of expected) observed.push(await nextStop(page));
  assert.deepEqual(observed, expected, new URL(page.url()).pathname);
}

export async function checkAccessibility(browser: Browser, origin: string | URL) {
  const signedOut = await browser.newContext({ viewport: { width: 320, height: 900 }, reducedMotion: 'reduce' });
  const signIn = await signedOut.newPage();
  await signIn.goto(new URL('/app/signin', origin).href);
  await signIn.getByLabel('UI secret').waitFor();
  await expectStops(signIn, ['UI secret']);
  await signIn.getByLabel('UI secret').fill('fake-for-tab-test');
  await expectStops(signIn, ['Sign in']);
  assert(await signIn.evaluate(() => document.documentElement.scrollWidth <= 320));
  const loaded = await signIn.evaluate(async () => {
    const fonts = await document.fonts.load('600 15px "IBM Plex Sans"');
    return fonts.length > 0 && fonts.every(font => font.status === 'loaded');
  });
  assert(loaded, 'Packaged IBM Plex did not load');
  await signedOut.close();

  const signedIn = await browser.newContext({ viewport: { width: 1280, height: 900 }, reducedMotion: 'reduce' });
  await signedIn.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
  const nav = ['/app/', '/app/board', '/app/agents', '/app/domains', '/app/settings/account'];
  const domainControls = ['Domain', 'Retry domains'];
  const sections = [
    '/app/settings/account', '/app/settings/devices', '/app/settings/projects',
    '/app/settings/network', '/app/settings/timing', '/app/settings/about',
  ];
  // The two passed questions count toward All and follow the decision cards.
  const inboxControls = [
    '/app/new', 'All 7', 'Approvals 4', 'Holds 1', 'Questions 2', 'Stuck 0',
    '/app/needs/approval%3Aa0', '/app/needs/approval%3Aa1', '/app/needs/approval%3Aa2',
    '/app/needs/approval%3Aa3', '/app/needs/hold%3Adefault%23r1',
    '/app/needs/question%3Aq-0', '/app/needs/question%3Aq-1',
  ];
  const screens = [
    ['/app/', ['/app/new', '/app/', '/app/', ...inboxControls.slice(1)], 'All 7'],
    ['/app/needs/approval%3Aa0', [...inboxControls, 'Reject', 'Approve'], 'Approve'],
    ['/app/board', ['/app/new', '/app/board', '/app/roadmap', '/app/releases', 'Tag', 'All statuses', 'Open', 'In progress', 'Done', 'fixture unknown', '/app/board/r0', '/app/board/r1', '/app/board/r2', '/app/board/r3'], 'All statuses'],
    ['/app/board/r1', ['/app/board'], 'Back to Board'],
    ['/app/new', ['Title', 'Criterion', 'More options', 'Tag', 'Add tag', 'Search by title', 'Publish the release notes', 'Check the timeout fallback', 'Approve the test plan', 'Confirm the deployment window', 'New record title', 'Search by title', 'Publish the release notes', 'Check the timeout fallback', 'Approve the test plan', 'Confirm the deployment window', 'New record title', 'Create item'], 'Create item'],
    ['/app/agents', [], 'Roles'],
    ['/app/settings/account', [...sections, 'Sign out'], 'This browser is signed in. The daemon does not say which device this is.'],
    ['/app/settings/devices', [...sections, 'Revoke', 'Pair another device'], 'Fixture device'],
    ['/app/settings/timing', [...sections, 'Build lease (minutes)', 'Review lease (minutes)', 'Inactivity (minutes)',
      'Leases per harness (leases)', 'Approval reminder (hours)', 'Idle device (days)', 'Reset to file values'], 'Build lease'],
  ] as const;
  for (const [path, controls, ready] of screens) {
    const page = await signedIn.newPage();
    await page.goto(new URL(path, origin).href);
    await page.getByText(ready, { exact: true }).waitFor();
    const hasDomainFilter = path === '/app/' || path.startsWith('/app/needs/') || path === '/app/board';
    if (hasDomainFilter) {
      await page.getByRole('button', { name: 'Retry domains', exact: true }).waitFor();
    }
    if (path === '/app/new') {
      await page.waitForFunction(() => Array.from(document.querySelectorAll('button'))
        .some(button => button.textContent?.trim() === 'Create item' && !button.disabled));
    }
    await expectStops(page, ['Skip to content', 'Project', ...(hasDomainFilter ? domainControls : []), ...nav, ...controls]);
    await page.setViewportSize({ width: 320, height: 900 });
    await page.getByTestId('mobile-tabs').waitFor();
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= 320), path + ' overflows at 320px');
    await page.close();
  }
  await signedIn.close();
  console.log('Keyboard order and 320px checks passed for sign-in and signed-in routes.');
  const hostile = await browser.newContext({
    extraHTTPHeaders: { 'X-HBoard-Fixture-World': 'hostile' }, reducedMotion: 'reduce',
  });
  try {
    await hostile.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
    const page = await hostile.newPage();
    for (const width of [160, 320, 768, 1280]) {
      await page.setViewportSize({ width, height: 900 });
      for (const [path, ready] of [
        ['/app/settings/projects', 'roles-library'],
        ['/app/needs/approval%3Aa0', 'inheritance-impact'],
        ['/app/product/document/persona-fixture', 'inheritance-impact'],
        ['/app/agents', 'agents-body'],
      ]) {
        await page.goto(new URL(path, origin).href);
        const content = page.getByTestId(ready);
        await content.waitFor({ timeout: 7500 });
        await content.getByText(/builder|canary/).first().waitFor({ timeout: 7500 });
        assert.match(await content.innerText(), /builder|canary/);
        assert.equal(await page.locator('img[onerror]').count(), 0);
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
          path + ' overflows at ' + width);
        if (ready === 'inheritance-impact' && path.includes('/needs/')) {
          await page.getByText('Summary fingerprint fixture-hash', { exact: true }).waitFor();
          const secrets = ['fake-ui-secret', 'fake-session'];
          checkCredentials(await page.content(), secrets);
          if (width === 160) {
            await page.evaluate(() => {
              const canary = document.createElement('span');
              canary.id = 'credential-canary';
              canary.textContent = 'hb-builder-0123456789abcdef0123456789abcdef';
              document.body.append(canary);
            });
            const planted = await page.content();
            assert.throws(() => checkCredentials(planted, secrets), /DOM contains an agent token/);
            await page.locator('#credential-canary').evaluate(element => element.remove());
            checkCredentials(await page.content(), secrets);
            console.log('Approval fingerprint passed; planted DOM agent token rejected.');
          }
        }
        if (path.endsWith('/projects')) {
          const link = page.getByRole('link', { name: /onerror="canary"/ }).locator('visible=true');
          await link.focus();
          assert(await link.evaluate(element => element === document.activeElement && element.matches(':focus-visible')));
        }
      }
    }
    console.log('Hostile organization screens passed at 160, 320, 768 and 1280px.');
  } finally {
    await hostile.close();
  }

  const aggregate = await browser.newContext({
    extraHTTPHeaders: { 'X-HBoard-Fixture-World': 'many-projects' }, reducedMotion: 'reduce',
  });
  try {
    await aggregate.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
    for (const width of [160, 320, 768, 1280]) {
      const page = await aggregate.newPage();
      await page.setViewportSize({ width, height: 900 });
      await page.goto(new URL('/app/?project=default&inbox=all', origin).href);
      await page.getByTestId('inbox-all').waitFor();
      await page.getByTestId('inbox-all-totals').waitFor();
      await page.getByTestId('inbox-project-error').getByText('scratch: Count unknown (store_error)', { exact: true }).waitFor();
      const row = page.getByTestId('inbox-all-item').first();
      await row.focus();
      assert(await row.evaluate(node => node === document.activeElement), 'Aggregate item is not keyboard-focusable');
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1),
        'Aggregate inbox overflows at ' + width);
      assert(!(await page.content()).includes('fake-ui-secret'));
      assert(!(await page.content()).includes('fake-session'));
      await page.close();
    }
    console.log('Aggregate inbox accessibility passed at 160, 320, 768 and 1280px.');
  } finally {
    await aggregate.close();
  }

}

export async function checkLoopAccessibility(browser: Browser, origin: string | URL, hostile: boolean) {
  const context = await browser.newContext({ reducedMotion: 'reduce' });
  try {
    await context.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
    for (const width of [160, 320, 768, 1280]) {
      const page = await context.newPage();
      await page.setViewportSize({ width, height: 900 });
      await page.goto(new URL('/app/agents', origin).href);
      for (const state of ['Working', 'Waiting for work (1 min 35 sec so far)',
        hostile ? 'Stopped: javascript:canary' : 'Stopped: queue empty', 'Stopped: no progress']) {
        await page.getByText(state, { exact: true }).waitFor();
      }
      await page.getByText('0 submitted, 3 rounds without progress', { exact: true }).waitFor();
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
      await page.goto(new URL('/app/', origin).href);
      await page.getByTestId('stuck-sessions').getByRole('link').first().click();
      const section = page.getByTestId('inbox-detail');
      await section.getByRole('link', { name: 'Open in Agents', exact: true }).waitFor();
      const record = section.getByRole('link', { name: 'Record r0', exact: true });
      await record.focus();
      assert(await record.evaluate(node => node === document.activeElement));
      assert.equal(await section.getByRole('button').count(), 0);
      assert.equal(await page.getByTestId('stuck-sessions-unknown').count(), 0, 'A readable stuck list showed the unknown notice');
      if (hostile) {
        await section.getByText('<script>canary evidence</script>', { exact: true }).waitFor();
        assert.equal(await section.locator('script,img[onerror]').count(), 0);
      }
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
      assert(!(await page.content()).includes('fake-ui-secret'));
      console.log(JSON.stringify({ width, hostile, loopStates: 4, stuckSections: 1 }));
      await page.close();
    }
  } finally {
    await context.close();
  }
}

// The mock's unreadable world sends `stuck_sessions: null` (DN-104) beside its approvals and hold.
export async function checkStuckUnknownAccessibility(browser: Browser, origin: string | URL) {
  const context = await browser.newContext({ reducedMotion: 'reduce' });
  try {
    await context.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
    for (const width of [160, 320, 768, 1280]) {
      const page = await context.newPage();
      let reads = 0;
      page.on('request', request => {
        if (new URL(request.url()).pathname === '/v1/needs-you') reads++;
      });
      await page.setViewportSize({ width, height: 900 });
      await page.goto(new URL('/app/', origin).href);
      const notice = page.getByRole('status').filter({ hasText: 'Could not load stuck sessions.' });
      await notice.waitFor();
      assert.equal(await notice.getAttribute('data-testid'), 'stuck-sessions-unknown');
      assert.equal((await notice.innerText()).trim(), 'Could not load stuck sessions.');
      assert(await notice.isVisible(), 'The unknown notice must be visible without hover');
      assert.equal(await page.getByText('Nothing needs you right now.', { exact: true }).count(), 0);
      assert.equal(await page.getByTestId('stuck-sessions').count(), 0);
      await page.getByTestId('inbox-approval:a0').waitFor();
      await page.getByTestId('inbox-hold:default#r1').waitFor();
      const retry = page.getByTestId('stuck-sessions-retry');
      assert.equal((await retry.innerText()).trim(), 'Retry');
      let tabs = 0;
      while (!(await retry.evaluate(node => node === document.activeElement)) && tabs++ < 40) await page.keyboard.press('Tab');
      assert(await retry.evaluate(node => node === document.activeElement), 'Retry is not reachable by keyboard');
      assert(await retry.evaluate(node => node.matches(':focus-visible')), 'Retry has no visible focus');
      const box = await retry.boundingBox();
      assert(box && box.width >= 44 && box.height >= 44, 'Retry target is smaller than 44px');
      const before = reads;
      const reread = page.waitForResponse(response => new URL(response.url()).pathname === '/v1/needs-you');
      await page.keyboard.press('Enter');
      await reread;
      assert(reads > before, 'Retry did not read Needs you again');
      await notice.waitFor();
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
      console.log(JSON.stringify({ width, stuckUnknown: true, retryReads: reads - before }));
      await page.close();
    }
  } finally {
    await context.close();
  }
}
