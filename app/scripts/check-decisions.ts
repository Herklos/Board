import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium, type BrowserContext, type Page, type Response } from '../.exact/node_modules/playwright-core/index.mjs';
import { withWorld } from './world';

async function pair(context: BrowserContext, link: string) {
  const url = new URL(link);
  const response = await context.request.post(new URL('/pair', url.origin).href, {
    form: { code: url.searchParams.get('code')! }, headers: { Origin: url.origin }, maxRedirects: 0,
  });
  assert.equal(response.status(), 303);
}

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
    await Promise.all([pair(phone, world.pairLink('Phone fixture')), pair(desktop, world.pairLink('Desktop fixture'))]);
    const pages = [await phone.newPage(), await desktop.newPage()];
    for (const page of pages) page.setDefaultTimeout(7500);
    const inbox = await world.owner('/v1/needs-you');

    async function open(key: string) {
      await Promise.all(pages.map(async page => {
        await page.goto(new URL('/app/needs/' + encodeURIComponent(key), world.url).href);
        await detail(page).getByRole('heading').waitFor();
      }));
    }

    async function race(approval: { id: string; step_id: string }, verb: 'Approve' | 'Reject') {
      await open('approval:' + approval.id);
      if (verb === 'Reject') {
        await Promise.all(pages.map(async page => {
          await detail(page).getByRole('button', { name: 'Reject', exact: true }).click();
          await detail(page).getByRole('textbox').fill('Review again: 非ラテン 👩🏽‍💻');
        }));
      }
      const path = '/v1/approvals/' + encodeURIComponent(approval.id) + '/decide';
      const pending = pages.map(page => responseFor(page, path));
      const button = verb === 'Approve' ? 'Approve' : 'Send rejection';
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
      console.log(JSON.stringify({ scenario: 'paired race', verb, status: result.map(r => r.status), decisions: decisions.length }));
    }

    await race(inbox.approvals[0], 'Approve');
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
    await approve.evaluate((element: HTMLButtonElement) => { element.click(); element.click(); });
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
    console.log('NOT RUN: live summary replacement through the public API');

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
      console.log(JSON.stringify({ scenario: 'hold race', action, statuses: result.map(r => r.status), changes: edits.length, remainsHeld, recordStatus: record.status }));
    }
  } finally {
    await browser.close();
  }
});
