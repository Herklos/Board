import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { traceBrowser } from './trace-browser';
import { withWorld } from './world';

await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const page = await browser.newPage();
    await traceBrowser(browser, [page], world.url);
    await pairForTest(page, world.pairLink('Live decision fixture'));
    page.setDefaultTimeout(7500);
    const { approvals } = await world.owner('/v1/needs-you');
    const item = approvals[0];
    assert.match(item.id, /^appr-[0-9a-f]+$/);
    const detail = page.getByTestId('inbox-detail');
    const fingerprint = (hash: string) =>
      detail.getByText('Summary fingerprint ' + hash.slice(0, 12), { exact: true });
    await page.goto(new URL('/app/needs/' + encodeURIComponent('approval:' + item.id), world.url).href);
    await detail.getByText(item.summary, { exact: true }).waitFor();
    await fingerprint(item.summary_hash).waitFor();

    const summary = 'Replacement evidence delivered live before approval';
    const hash = createHash('sha256').update(summary).digest('hex');
    assert.notEqual(hash.slice(0, 12), item.summary_hash.slice(0, 12));
    const changed = Bun.spawnSync(['sqlite3', '-cmd', '.timeout 3000', join(world.folder, 'default/board.db'),
      `UPDATE approvals SET summary='${summary}', summary_hash='${hash}' WHERE id='${item.id}'; SELECT changes();`],
    { stdout: 'pipe', stderr: 'pipe' });
    assert.equal(changed.exitCode, 0, changed.stderr.toString());
    assert.equal(changed.stdout.toString().trim(), '1');
    // The SQL fixture edit emits no event. Give the normal event poll a revision
    // to observe, without refreshing or navigating the open page.
    await world.owner('/v1/records', {
      title: 'Live refresh fixture', criterion: 'Advance the event cursor', workflow: 'world-review',
    });
    await detail.getByText(summary, { exact: true }).waitFor();
    await fingerprint(hash).waitFor();

    const path = '/v1/approvals/' + encodeURIComponent(item.id) + '/decide';
    const sent: string[] = [];
    page.on('request', request => {
      if (new URL(request.url()).pathname === path && request.method() === 'POST') {
        sent.push(request.postDataJSON().summary_hash);
      }
    });
    await detail.getByRole('button', { name: 'Approve', exact: true }).click();
    const [response] = await Promise.all([
      page.waitForResponse(response => new URL(response.url()).pathname === path && response.request().method() === 'POST'),
      detail.getByRole('button', { name: 'Confirm approval', exact: true }).click(),
    ]);
    const reply = await response.json();
    console.log(JSON.stringify({ scenario: 'live update before click', method: 'POST', status: response.status(),
      sentHash: sent[0] === hash ? 'replacement' : sent[0] === item.summary_hash ? 'original' : 'other',
      error: reply.error?.code }));
    assert.equal(sent[0], hash, 'Decision POST must send the displayed replacement hash');
    assert.equal(response.status(), 200);
    assert.equal(reply.approval_id, item.id);
    await page.getByText('Approved. The run moves to its next step.', { exact: true }).waitFor();
    const current = await world.owner('/v1/needs-you');
    assert(!current.approvals.some((row: { id: string }) => row.id === item.id), 'Approval must leave the pending inbox');
    const { events } = await world.owner('/v1/events?since=0');
    const decisions = events.filter((event: { result_json: string | null; kind: string }) =>
      /decision|decide/.test(event.kind) && JSON.parse(event.result_json || '{}').approval_id === item.id);
    assert.equal(decisions.length, 1, 'The daemon must record exactly one decision');
    assert.equal(sent.length, 1, 'The browser must send exactly one decision request');
    console.log(JSON.stringify({ requests: sent.length, decisions: decisions.length, stillPending: false }));
  } finally {
    await browser.close();
  }
});
