import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { appHeaders, serveApp } from './app-static';
import { mockDaemon } from './mock-daemon';
import { checkAccessibility } from './check-accessibility';
import { checkPmDiff } from './check-pm-diff';
import { checkThemeCompare } from './check-theme-compare';
import { checkTiming } from './check-timing';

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
  const paths = ['/app/', '/app/board/r12'];
  const failures: string[] = [];
  for (const path of paths) {
    const page = await context.newPage();
    const broken: string[] = [];
    page.on('pageerror', error => broken.push(error.message));
    page.on('requestfailed', request => broken.push('Request failed ' + new URL(request.url()).pathname));
    let warmInboxRefusal = false;
    page.on('response', response => {
      const path = new URL(response.url()).pathname;
      // The entry script reads needs-you before it knows the session. One 401
      // on the signed-out shell is that read; a later refusal still fails.
      if (response.status() === 401 && path === '/v1/needs-you' && !warmInboxRefusal) {
        warmInboxRefusal = true;
        return;
      }
      if (response.status() >= 400 && path !== '/v1/status') {
        broken.push(response.status() + ' ' + path);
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
      await page.getByRole('heading', { name: 'Sign in', exact: true }).waitFor({ timeout: 5000 });
      await page.getByLabel('UI secret').waitFor({ timeout: 5000 });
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
  if (!remote) {
    const page = await context.newPage();
    await page.goto(new URL('/app/board/r12', root).href);
    await page.waitForURL(url => url.pathname === '/app/signin' && url.searchParams.get('next') === '/board/r12');
    const field = page.getByLabel('UI secret');
    const submit = page.getByRole('button', { name: 'Sign in' });
    const cases = [
      ['fake-wrong', 'That UI secret did not match.'],
      ['fake-pair_required', 'This device needs to be paired. Run hboard pair on the daemon host and open its link here.'],
      ['fake-source_not_allowed', 'HBoard cannot accept connections from this network. Connect from the daemon host or over your tailnet.'],
      ['fake-device_expired', 'Your device session has ended. Pair this device again from the daemon host.'],
      ['fake-foreign_origin', 'HBoard rejected the address this request came from. Open HBoard at the daemon’s address and try again.'],
      ['fake-rate_limited', 'Too many attempts. Try again in 12 seconds.'],
      ['fake-offline', 'Could not reach HBoard. Check the connection and try again.'],
    ];
    await page.route('**/login', async route => {
      if ((route.request().postDataJSON() as { secret?: string }).secret === 'fake-offline') {
        await route.abort('failed');
      } else {
        await route.continue();
      }
    });
    for (const [input, message] of cases) {
      await field.fill(input);
      await submit.click();
      await page.getByText(message, { exact: true }).waitFor({ timeout: 5000 });
      assert.equal(await field.inputValue(), '');
    }
    await field.fill('fake-ui-secret');
    await submit.click();
    try {
      await page.getByRole('heading', { name: 'Record r12', exact: true }).waitFor({ timeout: 5000 });
    } catch (error) {
      console.error(new URL(page.url()).pathname + new URL(page.url()).search, await page.locator('body').innerText());
      throw error;
    }
    assert.equal(new URL(page.url()).pathname, '/app/board/r12');
    await page.close();
    console.log('Eight sign-in form scenarios passed.');
  }
  if (!remote) {
    for (const width of [1280, 390]) {
      const signedIn = await browser.newContext({ viewport: { width, height: 900 } });
      await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
      const page = await signedIn.newPage();
      await page.goto(new URL('/app/?project=default', root).href);
      const list = page.getByTestId('inbox-list');
      await list.waitFor();
      const cards = list.locator('a[data-testid^="inbox-"]');
      assert.equal(await cards.count(), 7);
      await list.getByTestId('filter-questions').click();
      assert.equal(await cards.count(), 2);
      assert.equal(await list.locator('[data-testid^="inbox-question:"]').count(), 2);
      await list.getByTestId('filter-stuck').click();
      assert.equal(await cards.count(), 0);
      await page.getByRole('button', { name: 'Holds 1' }).click();
      assert.equal(await cards.count(), 1);
      await page.getByRole('button', { name: 'Approvals 4' }).click();
      assert.equal(await cards.count(), 4);
      const first = cards.first();
      await first.focus();
      await first.press('Enter');
      await page.getByRole('heading', { name: 'Publish the release notes' }).waitFor();
      const detail = page.getByTestId('inbox-detail');
      const detailBox = await detail.boundingBox();
      assert(detailBox);
      if (width > 1024) {
        const listBox = await list.boundingBox();
        assert(listBox && listBox.x < detailBox.x && Math.abs(listBox.y - detailBox.y) < 2);
      } else {
        assert.equal(await list.count(), 0);
        await page.getByRole('link', { name: 'Back to Needs you' }).waitFor();
      }
      await page.reload();
      await page.getByRole('heading', { name: 'Publish the release notes' }).waitFor();
      await signedIn.close();
      console.log(`Inbox checks passed at ${width}px.`);
    }
  }
  if (!remote) {
    const signedIn = await browser.newContext();
    await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
    const page = await signedIn.newPage();
    let fail = true;
    await page.route(/\/v1\/needs-you/, async route => {
      if (fail) {
        await route.fulfill({ status: 500, json: { ok: false, error: {
          code: 'server_error', rule: 'Fixture rule.', next: 'Fixture next.',
        } } });
      } else {
        await route.fulfill({ json: { approvals: [], holds: [], needs_check: [], waiting_spec_rows: [] } });
      }
    });
    await page.goto(new URL('/app/', root).href);
    await page.getByText('Fixture rule.', { exact: true }).waitFor();
    await page.getByText('Fixture next.', { exact: true }).waitFor();
    await page.locator('[data-testid="live-status"][aria-label="Live"]').waitFor();
    assert.equal(await page.getByText('Live', { exact: true }).count(), 0);
    fail = false;
    await page.getByRole('button', { name: 'Retry', exact: true }).click();
    await page.getByText('Nothing needs you right now.', { exact: true }).waitFor();
    assert.equal(await page.getByText('Select an item to see its details.', { exact: true }).count(), 0);
    await page.goto(new URL('/app/nosuchpage', root).href);
    await page.getByRole('heading', { name: 'Page not found', exact: true }).waitFor();
    await page.keyboard.press('Tab');
    assert.equal(await page.getByRole('link', { name: 'Skip to content', exact: true }).evaluate(el =>
      el === document.activeElement && getComputedStyle(el).opacity === '1'), true);
    await page.keyboard.press('Enter');
    assert.equal(await page.locator('#page-content').evaluate(el => el === document.activeElement), true);
    await page.setViewportSize({ width: 390, height: 700 });
    const shell = await page.evaluate(() => {
      const row = document.getElementById('page-content')?.parentElement;
      return {
        rowHeight: row ? getComputedStyle(row).height : '',
        inner: window.innerHeight,
        scrollHeight: document.documentElement.scrollHeight,
      };
    });
    console.log('narrow shell ' + JSON.stringify(shell));
    assert.ok(shell.scrollHeight <= shell.inner + 16, 'Narrow shell leaves a document band: ' + JSON.stringify(shell));
    await page.evaluate(() => {
      const content = document.getElementById('page-content');
      if (!content) throw new Error('missing page-content');
      const spacer = document.createElement('div');
      spacer.id = 'scroll-spacer';
      spacer.style.height = '2000px';
      content.appendChild(spacer);
      const probe = document.createElement('button');
      probe.id = 'scroll-probe';
      probe.textContent = 'Probe';
      content.appendChild(probe);
      content.scrollTop = 400;
    });
    await page.getByRole('link', { name: 'Skip to content', exact: true }).focus();
    await page.keyboard.press('Enter');
    assert.equal(await page.locator('#page-content').evaluate(el => el.scrollTop), 0, 'Skip to content scrolls page-content');
    await page.locator('#scroll-probe').focus();
    const probeVisible = await page.evaluate(() => {
      const content = document.getElementById('page-content');
      const probe = document.getElementById('scroll-probe');
      if (!content || !probe) return false;
      const box = content.getBoundingClientRect();
      const item = probe.getBoundingClientRect();
      return item.top >= box.top - 1 && item.bottom <= box.bottom + 1;
    });
    assert.equal(probeVisible, true, 'Programmatic focus scrolls page-content');
    await page.addStyleTag({ content: '#page-content::after{content:"";display:block;height:2000px;min-height:2000px;flex:0 0 2000px}' });
    await page.evaluate(() => {
      const el = document.getElementById('page-content');
      if (el && el.scrollHeight > el.clientHeight + 2) el.scrollTop = 240;
      else window.scrollTo(0, 240);
    });
    const placed = await page.evaluate(() => window.scrollY);
    await page.evaluate(() => {
      const probe = document.getElementById('scroll-probe');
      if (!(probe instanceof HTMLElement)) throw new Error('missing scroll probe');
      probe.click();
    });
    assert.equal(await page.evaluate(() => window.scrollY), placed, 'A click that stays on the route keeps the scroll position');
    await page.evaluate(() => {
      const link = [...document.querySelectorAll('a')].find(item => item.textContent === 'Back to Needs you');
      if (!(link instanceof HTMLElement)) throw new Error('missing back link');
      link.click();
    });
    await page.getByRole('heading', { name: 'Needs you', exact: true }).waitFor();
    console.log('arrive windowY ' + await page.evaluate(() => window.scrollY));
    await page.locator('#page-content').evaluate(el => { el.scrollTop = 80; });
    const beforeBack = await page.locator('#page-content').evaluate(el => ({
      scrollHeight: el.scrollHeight, clientHeight: el.clientHeight, scrollTop: el.scrollTop,
      after: getComputedStyle(el, '::after').height,
    }));
    console.log('before back ' + JSON.stringify(beforeBack));
    await page.goBack();
    await page.waitForURL(url => url.pathname === '/app/nosuchpage');
    await page.evaluate(() => new Promise(resolve => setTimeout(resolve, 120)));
    const restored = await page.locator('#page-content').evaluate(el => ({
      scrollHeight: el.scrollHeight, clientHeight: el.clientHeight, scrollTop: el.scrollTop,
    }));
    console.log('after back ' + JSON.stringify(restored));
    const windowY = await page.evaluate(() => window.scrollY);
    console.log('after back windowY ' + windowY + ' ' + JSON.stringify(restored));
    assert.equal(windowY, 240, 'Back restores the page scroll position (' + windowY + ' !== 240) ' + JSON.stringify(restored));
    await page.goForward();
    await page.waitForURL(url => url.pathname === '/app/' || url.pathname === '/app');
    await page.locator('[data-testid="live-status"][aria-label="Live"]').waitFor();
    await signedIn.close();
    console.log('Inbox error, retry, empty and Live checks passed.');
  }
  if (!remote) {
    const signedIn = await browser.newContext();
    await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
    const page = await signedIn.newPage();
    await page.goto(new URL('/app/board?project=default', root).href);
    const board = page.getByTestId('board-groups');
    const card = board.getByTestId('board-record-r0');
    await card.waitFor();
    assert.equal(await card.getByText('r0', { exact: true }).count(), 0);
    await page.locator('[data-testid="live-status"][aria-label="Live"]').waitFor();
    let offline = true;
    await page.route(/\/v1\/events/, route => offline ? route.abort() : route.continue());
    const banner = page.getByTestId('daemon-offline');
    await banner.waitFor();
    assert.match(await banner.innerText(), /^Daemon unreachable since \d\d:\d\d\. Displayed data is frozen\.$/);
    assert.equal(await banner.locator('..').getAttribute('aria-live'), 'polite');
    assert.equal(await card.isVisible(), true);
    offline = false;
    await banner.waitFor({ state: 'hidden' });
    await card.click();
    await page.getByText('Record ID: r0', { exact: true }).waitFor();
    await signedIn.close();
  }
  if (!remote) {
    const signedIn = await browser.newContext();
    await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
    const page = await signedIn.newPage();
    let writes = 0;
    let changed = false;
    await page.route(/\/v1\/approvals\/a0\/decide/, async route => {
      writes++;
      const body = route.request().postDataJSON();
      assert.deepEqual(body, { decision: 'approve', summary_hash: writes === 1 ? 'fixture-hash-0' : 'updated-hash' });
      await Bun.sleep(100);
      if (writes === 1) {
        changed = true;
        await route.fulfill({ status: 409, json: { ok: false, error: {
          code: 'summary_changed', rule: 'Fixture summary changed.', next: 'Review the new summary.',
        } } });
      } else {
        await route.fulfill({ json: { ok: true } });
      }
    });
    await page.route(/\/v1\/needs-you/, async route => {
      const response = await route.fetch();
      const inbox = await response.json();
      if (!changed) {
        inbox.needs_check = [{ id: 'check-1', name: 'Verify the notes' }];
        inbox.approvals[0].summary = JSON.stringify({ evidence: 'drafted', gate: 'human.approve', record_id: 'r0' });
        return route.fulfill({ response, json: inbox });
      }
      inbox.approvals[0].summary += '\nUpdated evidence.\n<script>alert(1)</script>\n# Heading\n[x](http://example.com)\u202e';
      inbox.approvals[0].summary_hash = 'updated-hash';
      await route.fulfill({ response, json: inbox });
    });
    await page.goto(new URL('/app/needs/approval%3Aa0?project=default', root).href);
    await page.getByTestId('inbox-approval:a0').getByText('The coding-task workflow requests approval for “Publish the release notes”.', { exact: true }).waitFor();
    await page.getByText('Fixture release criterion.', { exact: true }).waitFor();
    await page.getByText('Fixture release spec.', { exact: true }).waitFor();
    await page.getByText('drafted', { exact: true }).waitFor();
    await page.getByText('These steps and specs are waiting for checks before they are ready for a decision.', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Reject', exact: true }).click();
    const note = page.getByLabel('Tell the agent what to change');
    await note.fill('   ');
    await page.getByRole('button', { name: 'Send rejection' }).click();
    await page.getByText('Enter a reason before sending.').waitFor();
    assert.equal(writes, 0);
    await note.press('Escape');
    await note.waitFor({ state: 'hidden' });
    const approve = page.getByRole('button', { name: 'Approve', exact: true });
    const confirm = page.getByRole('button', { name: 'Confirm approval', exact: true });
    const cancel = page.getByRole('button', { name: 'Cancel', exact: true });
    await approve.press('Enter');
    await cancel.waitFor();
    assert.equal(await cancel.evaluate(el => el === document.activeElement), true);
    assert.equal(writes, 0);
    await cancel.press('Escape');
    assert.equal(await approve.evaluate(el => el === document.activeElement), true);
    await approve.click();
    await confirm.evaluate((element: HTMLButtonElement) => {
      element.click();
      element.click();
    });
    await page.getByText('This changed while you were reading it.').waitFor();
    const detail = page.getByTestId('inbox-detail');
    await detail.getByText(/Updated evidence/).waitFor();
    const rendered = await detail.innerText();
    assert(rendered.includes('<script>alert(1)</script>') && rendered.includes('[x](http://example.com)'));
    assert(!rendered.includes('\u202e'));
    assert.equal(await detail.locator('script, a[href*="example.com"]').count(), 0);
    assert.equal(writes, 1);
    await approve.click();
    await confirm.click();
    await page.getByText('Approved. The run moves to its next step.').waitFor();
    assert.equal(writes, 2);
    assert.equal(await page.locator('#decision-status').evaluate(el => el === document.activeElement), true);
    await page.getByRole('link', { name: 'Next item' }).click();
    await page.getByRole('heading', { name: 'Check the timeout fallback' }).waitFor();
    await signedIn.close();
    console.log('Approval validation, cancellation, conflict and next-item checks passed.');
  }
  if (!remote) {
    const signedIn = await browser.newContext();
    await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
    const page = await signedIn.newPage();
    let writes = 0;
    await page.route(/\/v1\/holds\//, async route => {
      writes++;
      assert.equal(new URL(route.request().url()).pathname, '/v1/holds/default%23r1/withdraw');
      assert.deepEqual(route.request().postDataJSON(), { reason: 'Release window changed' });
      await route.fulfill({ json: { ok: true } });
    });
    await page.goto(new URL('/app/needs/hold%3Adefault%23r1?project=default', root).href);
    await page.getByRole('button', { name: 'Withdraw item' }).click();
    await page.getByLabel('Reason', { exact: true }).fill(' Release window changed ');
    await page.getByRole('button', { name: 'Withdraw item' }).click();
    assert.equal(writes, 0);
    await page.getByRole('button', { name: 'Confirm withdrawal' }).click();
    await page.getByText('Item withdrawn.').waitFor();
    assert.equal(writes, 1);
    await signedIn.close();
    console.log('Hold withdrawal confirmation and request checks passed.');
  }
  if (!remote) {
    const signedIn = await browser.newContext({ viewport: { width: 390, height: 900 } });
    await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
    const page = await signedIn.newPage();
    await page.goto(new URL('/app/board?project=default', root).href);
    const groups = page.getByTestId('board-groups');
    await groups.waitFor();
    assert.deepEqual(await groups.getByRole('heading', { level: 2 }).evaluateAll(elements =>
      elements.map(element => element.getAttribute('aria-label'))),
      ['Open 1', 'In progress 1', 'Done 1', 'fixture unknown 1']);
    const inProgress = page.getByRole('button', { name: 'In progress', exact: true });
    assert.equal(await inProgress.getAttribute('aria-pressed'), 'false');
    await inProgress.click();
    assert.equal(await inProgress.getAttribute('aria-pressed'), 'true');
    assert.equal(await groups.getByRole('link').count(), 1);
    await groups.getByRole('link').click();
    await page.getByRole('heading', { name: 'Check the timeout fallback' }).waitFor();
    await page.goto(new URL('/app/board/does-not-exist', root).href);
    await page.getByText('This item was not found.').waitFor();
    const pagingRoute = /\/v1\/board\?/;
    let afterRequests = 0;
    await page.route(pagingRoute, async route => {
      const url = new URL(route.request().url());
      assert.equal(url.searchParams.get('limit'), '200');
      const after = url.searchParams.get('after');
      if (after) afterRequests += 1;
      url.searchParams.delete('after');
      const response = await route.fetch({ url: url.href });
      const fixture = (await response.json()).records[0];
      const offset = after ? 200 : 0;
      const records = Array.from({ length: 200 }, (_, index) => ({ ...fixture, id: 'bulk-' + (offset + index) }));
      await route.fulfill({ json: { records, next_after: after ? null : 'fixture-200' } });
    });
    await page.goto(new URL('/app/board?project=default', root).href);
    await groups.waitFor();
    assert.equal(await groups.getByRole('link').count(), 200);
    await page.getByRole('button', { name: 'Show more' }).click();
    await groups.getByTestId('board-record-bulk-399').waitFor();
    assert.equal(await groups.getByRole('link').count(), 400);
    assert.equal(afterRequests, 1);
    assert.equal(await page.getByRole('button', { name: 'Show more' }).count(), 0);

    await page.unroute(pagingRoute);
    await page.route(pagingRoute, async route => {
      const response = await route.fetch();
      const fixture = (await response.json()).records[0];
      await route.fulfill({ json: { records: Array.from({ length: 500 }, (_, index) => ({ ...fixture, id: 'bulk-' + index })) } });
    });
    await page.reload();
    await groups.waitFor();
    assert.equal(await groups.getByRole('link').count(), 200);
    await page.getByRole('button', { name: 'Show more' }).click();
    await groups.getByTestId('board-record-bulk-399').waitFor();
    assert.equal(await groups.getByRole('link').count(), 400);
    await signedIn.close();
    console.log('Board status order, mobile filter, missing record and paging checks passed.');
  }
  if (!remote) {
    const signedIn = await browser.newContext();
    await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
    const page = await signedIn.newPage();
    const keys: string[] = [];
    await page.route(/\/v1\/records\?/, async route => {
      if (route.request().method() !== 'POST') return route.continue();
      keys.push(route.request().headers()['idempotency-key']);
      if (keys.length <= 2) {
        assert.deepEqual(route.request().postDataJSON(), {
          title: 'Release notes', criterion: 'Publish an approved draft', kind: 'task', cited: 'r1,r2',
        });
      }
      await Bun.sleep(100);
      if (keys.length === 1) {
        await route.fulfill({ status: 409, json: { ok: false, error: {
          code: 'engine_error', rule: 'Fixture creation conflict.', next: 'Try the same form again.',
        } } });
      } else {
        await route.fulfill({ json: { ok: true, result: { id: 'r19' } } });
      }
    });
    await page.goto(new URL('/app/new?project=default', root).href);
    const title = page.getByLabel('Title', { exact: true });
    const criterion = page.getByLabel('Criterion', { exact: true });
    const create = page.getByRole('button', { name: 'Create item' });
    await create.click();
    await page.getByText('Enter a title and criterion.').waitFor();
    assert.equal(keys.length, 0);
    await title.fill('Release notes');
    await criterion.fill('Publish an approved draft');
    await page.getByRole('button', { name: 'More options' }).click();
    await page.getByLabel('Cited items').fill('r1, r2');
    await create.evaluate((button: HTMLButtonElement) => {
      button.click();
      button.click();
    });
    await page.getByText('Fixture creation conflict.').waitFor();
    assert.equal(keys.length, 1);
    assert.equal(await title.inputValue(), 'Release notes');
    assert.equal(await criterion.inputValue(), 'Publish an approved draft');
    await create.click();
    await page.getByRole('heading', { name: 'Board', exact: true }).waitFor();
    // A page-wide text match can also hit a highlighted Board row (UI-18), so read the status element.
    const createdStatus = page.getByTestId('created-status');
    await createdStatus.waitFor();
    assert.equal(await createdStatus.innerText(), 'Item created.');
    await page.getByRole('link', { name: 'New item' }).click();
    await title.fill('Second item');
    await criterion.fill('A new criterion');
    await create.click();
    await createdStatus.waitFor();
    assert.equal(await createdStatus.innerText(), 'Item created.');
    assert(keys[0] && keys[0] === keys[1] && keys[1] !== keys[2]);
    await signedIn.close();
    console.log('New item validation, conflict, duplicate submit and form key checks passed.');
  }
  if (!remote) {
    const signedIn = await browser.newContext();
    await signedIn.request.post(new URL('/login', root).href, { data: { secret: 'fake-ui-secret' } });
    const page = await signedIn.newPage();
    let revocations = 0;
    await page.route(/\/v1\/owner\/devices/, async route => {
      if (route.request().method() === 'POST') {
        assert(new URL(route.request().url()).pathname.endsWith('/d1/revoke'));
        revocations++;
        return route.fulfill({ json: { ok: true } });
      }
      const response = await route.fetch();
      const data = await response.json();
      if (revocations) data.result[0].revoked = '2026-12-01T08:18:00Z';
      return route.fulfill({ json: data });
    });
    await page.goto(new URL('/app/devices', root).href);
    await page.getByText('Fixture device').waitFor();
    await page.getByRole('button', { name: 'Revoke', exact: true }).click();
    assert.equal(revocations, 0);
    await page.getByRole('button', { name: 'Confirm revoke' }).click();
    await page.getByText('Revoked', { exact: true }).waitFor();
    assert.equal(revocations, 1);
    await page.getByRole('button', { name: 'Pair another device' }).click();
    await page.getByText('/pair?code=fake-pair-code', { exact: true }).waitFor();
    await page.getByText(/Expires in [1-9]\d+ s/).waitFor();
    assert(!page.url().includes('fake-pair-code'));
    await page.getByRole('navigation', { name: 'Main', exact: true }).getByRole('link', { name: 'Board', exact: true }).click();
    await page.getByRole('link', { name: 'Settings', exact: true }).click();
    await page.getByRole('link', { name: 'Devices', exact: true }).click();
    await page.getByRole('button', { name: 'Pair another device' }).waitFor();
    assert.equal(await page.getByText('/pair?code=fake-pair-code', { exact: true }).count(), 0);
    await page.unroute(/\/v1\/owner\/devices/);
    await page.route(/\/v1\/owner\/devices/, route => route.fulfill({ status: 404, json: { error: 'not found' } }));
    await page.reload();
    await page.getByText('Device management is unavailable.').waitFor();
    assert.equal(await page.getByRole('link', { name: 'Devices', exact: true }).count(), 0);
    await signedIn.close();
    console.log('Device feature detection, revoke confirmation and ephemeral pairing checks passed.');
  }
  if (!remote) await checkAccessibility(browser, root);
  if (!remote) await checkPmDiff(browser, root);
  if (!remote) await checkThemeCompare(browser, root);
  if (!remote) await checkTiming(browser, root);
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
    const session = page.getByRole('heading', { name: 'Record r12', exact: true });
    await session.waitFor({ timeout: 5000 });
    console.log(JSON.stringify({ encoding: json ? 'JSON' : 'form', text: await page.locator('body').innerText() }));
    await signedIn.close();
  }
} finally {
  await browser?.close();
  await server?.stop(true);
}
