import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium, type Page, type Response } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';
import { traceBrowser } from './trace-browser';

const detail = (page: Page) => page.getByTestId('inbox-detail');
const responseFor = (page: Page, path: string) => page.waitForResponse(response =>
  new URL(response.url()).pathname === path && response.request().method() === 'POST');
async function reply(response: Response) {
  return { status: response.status(), ...(await response.json()) };
}

await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const phone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const desktop = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const pages = [await phone.newPage(), await desktop.newPage()];
    await traceBrowser(browser, pages, world.url);
    await Promise.all([pairForTest(pages[0], world.pairLink('Phone fixture')), pairForTest(pages[1], world.pairLink('Desktop fixture'))]);
    for (const page of pages) page.setDefaultTimeout(7500);
    const inbox = await world.owner('/v1/needs-you');

    async function open(key: string) {
      await Promise.all(pages.map(async page => {
        await page.goto(new URL('/app/needs/' + encodeURIComponent(key), world.url).href);
        await detail(page).getByRole('heading').waitFor();
      }));
    }

    async function reconcileDesktop() {
      const current = await world.owner('/v1/needs-you');
      const expected = [...current.approvals.map((row: { id: string }) => 'inbox-approval:' + row.id),
        ...current.holds.map((row: { target: string }) => 'inbox-hold:' + row.target),
        ...current.questions.map((row: { id: string }) => 'inbox-question:' + row.id)];
      const list = pages[1].getByTestId('inbox-list').getByRole('link');
      let shown: (string | null)[] = [];
      for (let attempt = 0; attempt < 20; attempt++) {
        shown = await list.evaluateAll(items => items.map(item => item.getAttribute('data-testid')));
        if (JSON.stringify(shown) === JSON.stringify(expected)) break;
        await Bun.sleep(350);
      }
      assert.deepEqual(shown, expected, 'The desktop inbox must match daemon rows and their order');
    }

    async function race(approval: { id: string; step_id: string }, verb: 'Approve' | 'Reject') {
      await open('approval:' + approval.id);
      if (verb === 'Reject') {
        await Promise.all(pages.map(async page => {
          await detail(page).getByRole('button', { name: 'Reject', exact: true }).click();
          await detail(page).getByRole('textbox').fill('Review again: 非ラテン 👩🏽‍💻');
        }));
      } else {
        await Promise.all(pages.map(page => detail(page).getByRole('button', { name: 'Approve', exact: true }).click()));
      }
      const path = '/v1/approvals/' + encodeURIComponent(approval.id) + '/decide';
      const pending = pages.map(page => responseFor(page, path));
      const button = verb === 'Approve' ? 'Confirm approval' : 'Send rejection';
      await Promise.all(pages.map(page => detail(page).getByRole('button', { name: button, exact: true }).click()));
      const result = await Promise.all((await Promise.all(pending)).map(reply));
      assert.deepEqual(result.map(row => row.status).sort(), [200, 409]);
      const conflict = result.findIndex(row => row.status === 409);
      const winner = result.find(row => row.status === 200);
      assert.equal(winner.approval_id, approval.id, 'The daemon acknowledged the displayed approval');
      assert.equal(result[conflict].error?.code, 'already_decided');
      await pages[conflict].getByText('This item has already been decided.', { exact: true }).waitFor();
      const current = await world.owner('/v1/needs-you');
      assert(!current.approvals.some((row: { id: string }) => row.id === approval.id));
      for (const page of pages) {
        const list = page.getByTestId('inbox-list');
        if (await list.isVisible()) await list.getByTestId('inbox-approval:' + approval.id).waitFor({ state: 'detached' });
      }
      const { events } = await world.owner('/v1/events?since=0');
      const decisions = events.filter((event: { result_json: string | null; kind: string }) =>
        /decision|decide/.test(event.kind) && JSON.parse(event.result_json || '{}').approval_id === approval.id);
      assert.equal(decisions.length, 1, 'The daemon must record exactly one decision');
      await reconcileDesktop();
      console.log(JSON.stringify({ scenario: 'paired race', verb, status: result.map(r => r.status), decisions: decisions.length }));
    }

    const first = inbox.approvals[0];
    const page = pages[0];
    const panel = detail(page);
    const criterion = panel.getByTestId('approval-criterion');
    const unavailable = panel.getByText('Criterion unavailable.', { exact: true });
    const approveButton = panel.getByRole('button', { name: 'Approve', exact: true });
    const recordRead = (url: URL) => url.pathname === '/v1/records/' + encodeURIComponent(first.record.id);
    let release = () => {};
    const held = new Promise<void>(resolve => { release = resolve; });
    await page.route(recordRead, async route => {
      await held;
      await route.continue();
    });
    try {
      await Promise.all([
        page.waitForRequest(request => recordRead(new URL(request.url()))),
        page.goto(new URL('/app/needs/approval:' + encodeURIComponent(first.id), world.url).href),
      ]);
      await approveButton.waitFor();
      assert.equal(await unavailable.count(), 0, 'Criterion unavailable must not render while the record request is held');
      await criterion.getByText('Loading criterion and evidence…', { exact: true }).waitFor();
      assert.equal(await criterion.getAttribute('aria-busy'), 'true');
      assert(await approveButton.isDisabled());
    } finally {
      release();
    }
    const loaded = criterion.getByText('The world verification passes', { exact: true });
    await loaded.waitFor();
    assert.equal(await unavailable.count(), 0);
    assert(await approveButton.isEnabled());
    await page.unroute(recordRead);
    await page.route(recordRead, route => route.fulfill({ status: 503, json: {} }), { times: 1 });
    await page.reload();
    await unavailable.waitFor();
    await panel.getByRole('button', { name: 'Retry', exact: true }).click();
    await loaded.waitFor();
    assert.equal(await unavailable.count(), 0);
    console.log(JSON.stringify({ scenario: 'approval criterion', loading: true, retry: true }));

    await race(first, 'Approve');
    await race(inbox.approvals[1], 'Reject');

    const item = inbox.approvals[2];
    await open('approval:' + item.id);
    await pages[0].reload();
    const approve = detail(pages[0]).getByRole('button', { name: 'Approve', exact: true });
    const path = '/v1/approvals/' + encodeURIComponent(item.id) + '/decide';
    let sends = 0;
    pages[0].on('request', request => {
      if (new URL(request.url()).pathname === path && request.method() === 'POST') sends += 1;
    });
    const approved = responseFor(pages[0], path);
    await approve.click();
    await detail(pages[0]).getByRole('button', { name: 'Confirm approval', exact: true }).evaluate((element: HTMLButtonElement) => { element.click(); element.click(); });
    assert.equal((await approved).status(), 200);
    await pages[0].getByText('Approved. The run moves to its next step.', { exact: true }).waitFor();
    assert.equal(sends, 1);
    console.log(JSON.stringify({ scenario: 'reload and repeated activation', sends }));

    const long = inbox.approvals[3];
    await open('approval:' + long.id);
    await detail(pages[0]).getByRole('button', { name: 'Reject', exact: true }).click();
    const unicode = 'é 👩🏽‍💻 日本語 ';
    const note = unicode + 'a'.repeat(16_384 - Buffer.byteLength(unicode));
    await detail(pages[0]).getByRole('textbox').fill(note);
    const rejected = responseFor(pages[0], '/v1/approvals/' + encodeURIComponent(long.id) + '/decide');
    await detail(pages[0]).getByRole('button', { name: 'Send rejection', exact: true }).click();
    assert.equal((await rejected).status(), 200);
    console.log(JSON.stringify({ scenario: 'Unicode rejection at the text limit', bytes: Buffer.byteLength(note) }));

    const stale = inbox.approvals[4];
    const staleUrl = new URL('/v1/approvals/' + encodeURIComponent(stale.id) + '/decide', world.url).href;
    const staleReply = await phone.request.post(staleUrl, {
      data: { decision: 'approve', summary_hash: 'stale-fixture-hash' }, headers: { Origin: world.url },
    });
    assert.equal(staleReply.status(), 409);
    assert.equal((await staleReply.json()).error.code, 'summary_changed');
    assert((await world.owner('/v1/needs-you')).approvals.some((row: { id: string }) => row.id === stale.id));
    console.log(JSON.stringify({ scenario: 'stale hash', status: 409, stillPending: true }));
    await open('approval:' + stale.id);
    const newSummary = 'Updated fixture evidence after the page opened';
    const newHash = createHash('sha256').update(newSummary).digest('hex');
    let activation;
    if (process.env.HBOARD_E2E_TRACE === '1') {
      activation = pages[0].waitForEvent('console', {
        predicate: message => message.text().startsWith('decision-activation '),
      });
      await pages[0].evaluate(({ original, replacement, oldPrefix, newPrefix }) => {
        const capture = (event: MouseEvent) => {
          if (!(event.target instanceof Element) || !event.target.closest('[data-testid="approve"]')) return;
          document.removeEventListener('click', capture, true);
          const text = document.querySelector<HTMLElement>('[data-testid="inbox-detail"]')?.innerText ?? '';
          console.log('decision-activation ' + JSON.stringify({
            originalVisible: text.includes(original),
            replacementVisible: text.includes(replacement),
            displayedFingerprint: text.includes(newPrefix) ? 'replacement' : text.includes(oldPrefix) ? 'original' : 'absent',
          }));
        };
        document.addEventListener('click', capture, true);
      }, { original: stale.summary, replacement: newSummary,
        oldPrefix: stale.summary_hash.slice(0, 12), newPrefix: newHash.slice(0, 12) });
    }
    assert.match(stale.id, /^appr-[0-9a-f]+$/);
    // Keep the already-rendered summary stable until the stale click receives
    // its real daemon response. Then let the conflict refresh fetch live data.
    await detail(pages[0]).getByText(stale.summary, { exact: true }).waitFor();
    const inboxRead = (url: URL) => url.pathname === '/v1/needs-you';
    const refresh = Promise.withResolvers<void>();
    await pages[0].route(inboxRead, async route => {
      await refresh.promise;
      await route.continue();
    });
    let replacementResponse: Response;
    let staleSends = 0;
    try {
      const changed = Bun.spawnSync(['sqlite3', '-cmd', '.timeout 3000', join(world.folder, 'default/board.db'),
        `UPDATE approvals SET summary='${newSummary}', summary_hash='${newHash}' WHERE id='${stale.id}'; SELECT changes();`],
      { stdout: 'pipe', stderr: 'pipe' });
      assert.equal(changed.exitCode, 0, 'Fixture summary replacement failed');
      assert.equal(changed.stdout.toString().trim(), '1');
      const changedPath = new URL(staleUrl).pathname;
      pages[0].on('request', request => {
        if (new URL(request.url()).pathname === changedPath && request.method() === 'POST') staleSends++;
      });
      const replaced = responseFor(pages[0], changedPath);
      await detail(pages[0]).getByRole('button', { name: 'Approve', exact: true }).click();
      await detail(pages[0]).getByRole('button', { name: 'Confirm approval', exact: true }).click();
      replacementResponse = await replaced;
    } finally {
      refresh.resolve();
      await pages[0].unrouteAll({ behavior: 'wait' });
    }
    const conflict = await reply(replacementResponse);
    if (activation) {
      const sentHash = replacementResponse.request().postDataJSON().summary_hash;
      console.log(JSON.stringify({
        scenario: 'live summary replacement',
        status: conflict.status,
        ...JSON.parse((await activation).text().slice('decision-activation '.length)),
        sentHash: sentHash === newHash ? 'replacement' : sentHash === stale.summary_hash ? 'original' : 'other',
      }));
    }
    if (conflict.status === 200) {
      world.retainFixture = true;
      throw new Error('P0: accepted a stale decision while replacement text was still absent');
    }
    assert.equal(conflict.status, 409);
    assert.equal(conflict.error?.code, 'summary_changed');
    await pages[0].getByText('This changed while you were reading it.', { exact: true }).waitFor();
    await detail(pages[0]).getByText(newSummary, { exact: true }).waitFor();
    assert.equal(staleSends, 1, 'The browser must not resubmit a decision after a stale conflict');
    assert((await world.owner('/v1/needs-you')).approvals.some((row: { id: string }) => row.id === stale.id));
    console.log(JSON.stringify({ scenario: 'live summary replacement', status: conflict.status, staleSends, newTextVisible: true }));

    const keyboard = inbox.approvals[5];
    await open('approval:' + keyboard.id);
    const keyboardPath = '/v1/approvals/' + encodeURIComponent(keyboard.id) + '/decide';
    let keyboardSends = 0;
    pages[1].on('request', request => {
      if (new URL(request.url()).pathname === keyboardPath && request.method() === 'POST') keyboardSends++;
    });
    const done = responseFor(pages[1], keyboardPath);
    await detail(pages[1]).getByRole('button', { name: 'Approve', exact: true }).focus();
    await pages[1].keyboard.press('Enter');
    const cancel = detail(pages[1]).getByRole('button', { name: 'Cancel', exact: true });
    assert.equal(await cancel.evaluate(el => el === document.activeElement), true);
    assert.equal(keyboardSends, 0);
    await pages[1].keyboard.press('Tab');
    await pages[1].keyboard.down('Enter');
    await pages[1].keyboard.down('Enter');
    await pages[1].keyboard.up('Enter');
    assert.equal((await done).status(), 200);
    await reconcileDesktop();
    assert.equal(keyboardSends, 1);
    console.log(JSON.stringify({ scenario: 'keyboard Enter repeat', keyboardSends }));

    for (const [index, action] of ['release', 'reopen', 'withdraw'].entries()) {
      const hold = inbox.holds[index];
      await open('hold:' + hold.target);
      const actionPath = '/v1/holds/' + encodeURIComponent(hold.target) + '/' + action;
      if (action !== 'release') {
        await Promise.all(pages.map(async page => {
          const label = action === 'reopen' ? 'Reopen' : 'Withdraw item';
          await detail(page).getByRole('button', { name: label, exact: true }).click();
          await detail(page).getByRole('textbox').fill('Review from two paired contexts');
          if (action === 'withdraw') {
            await detail(page).getByRole('button', { name: label, exact: true }).click();
          }
        }));
      }
      const pending = pages.map(page => responseFor(page, actionPath));
      const button = action === 'release' ? 'Release hold' : action === 'reopen' ? 'Reopen' : 'Confirm withdrawal';
      await Promise.all(pages.map(page => detail(page).getByRole('button', { name: button, exact: true }).click()));
      const result = await Promise.all((await Promise.all(pending)).map(reply));
      assert(result.some(row => row.status === 200));
      const { events } = await world.owner('/v1/events?since=0');
      const edits = events.filter((event: { kind: string; result_json: string | null; record_id: string }) =>
        event.kind === action && (event.record_id === hold.target || event.result_json?.includes(hold.target)));
      const remainsHeld = ((await world.owner('/v1/needs-you')).holds as { target: string }[])
        .some(row => row.target === hold.target);
      const record = (await world.owner('/v1/records/' + encodeURIComponent(hold.target))).record;
      if (remainsHeld) {
        const evidence = join(import.meta.dir, '../.work/z3');
        await mkdir(evidence, { recursive: true });
        await pages[result.findIndex(row => row.status === 200)].screenshot({ path: join(evidence, action + '-hold.png') });
      }
      assert.equal(edits.length, 1, 'Expected one ' + action + ' event from the pair');
      await reconcileDesktop();
      console.log(JSON.stringify({ scenario: 'hold race', action, statuses: result.map(r => r.status), changes: edits.length, remainsHeld, recordStatus: record.status }));
    }
  } finally {
    await browser.close();
  }
});
