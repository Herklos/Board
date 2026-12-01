import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { checkPairing } from './check-pairing';
import { appHeaders } from './app-static';

const [origin, demo, daemon, binary] = process.argv.slice(2);
assert(origin && demo && daemon && binary);
const secret = (await Bun.file(join(demo, 'home/.hboard/ui-secret')).text()).trim();
const [approve, decline, release, reopen, dated] = await Bun.file(join(demo, 'fixture.json')).json();
const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
let phase = 'initial load';
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(7000);
  page.setDefaultNavigationTimeout(7000);
  const context = page.context();
  const violations: string[] = [];
  page.on('console', message => {
    if (message.type() === 'error' && /Content Security Policy/i.test(message.text())) {
      violations.push(message.text());
    }
  });
  async function get(path: string) {
    const response = await context.request.get(new URL(path, origin).href);
    assert(response.ok(), 'Owner read failed for ' + path + ' (' + response.status() + ')');
    return response.json();
  }
  async function status() {
    const body = await get('/v1/status');
    assert.equal(body.projects.length, 1);
    return body.projects[0];
  }

  const app = await page.goto(new URL('/app/', origin).href);
  assert(app?.ok(), 'App index was not served');
  for (const [name, value] of Object.entries(appHeaders)) {
    assert.equal(app.headers()[name.toLowerCase()], value, name);
  }
  phase = 'sign in';
  await page.waitForURL(url => url.pathname === '/app/signin' && url.searchParams.get('next') === '/');
  await page.getByLabel('UI secret').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
  const inbox = page.getByTestId('inbox-list');
  await inbox.waitFor();
  await page.getByRole('button', { name: 'Approvals 3' }).waitFor();
  await page.getByRole('button', { name: 'Holds 2' }).waitFor();
  const before = await status();
  assert.equal(before.open_approvals, 3);
  assert.equal(before.holds.length, 2);

  phase = 'approval context and age';
  const needsYou = '/v1/needs-you';
  const { approvals } = await get(needsYou);
  const expanded = approvals.find(row => row.id === dated.approval);
  assert(expanded?.created_at && Number.isFinite(Date.parse(expanded.created_at)));
  assert.equal(expanded.record.id, dated.record);
  assert.equal(expanded.step.id, expanded.step_id);
  const age = /^(Just now|\d+ min ago)$/;
  const datedRow = page.getByTestId('inbox-approval:' + dated.approval);
  await datedRow.getByText(dated.title, { exact: true }).waitFor();
  await datedRow.click();
  const detail = page.getByTestId('inbox-detail');
  await detail.getByText(expanded.step.name, { exact: true }).waitFor();
  await datedRow.getByText(age).waitFor();
  const undatedRow = page.getByTestId('inbox-approval:' + approve.approval);
  assert.equal(approvals.find(row => row.id === approve.approval).created_at, undefined);
  assert.equal(await undatedRow.getByText(age).count(), 0);

  const inboxRoute = /\/v1\/needs-you(?:\?|$)/;
  await page.route(inboxRoute, async route => {
    const response = await route.fetch();
    const data = await response.json();
    const row = data.approvals.find(item => item.id === dated.approval);
    delete row.record;
    delete row.step;
    delete row.created_at;
    await route.fulfill({ response, json: data });
  });
  await page.reload();
  await datedRow.getByText(expanded.summary, { exact: true }).waitFor();
  await detail.getByText(expanded.step_id, { exact: true }).waitFor();
  assert.equal(await datedRow.getByText(age).count(), 0);
  await page.unroute(inboxRoute);
  await page.reload();
  await datedRow.getByText(dated.title, { exact: true }).waitFor();
  console.log('Real approval titles, step names, ages and legacy fallbacks passed.');

  phase = 'approve';
  await page.getByTestId('inbox-approval:' + approve.approval).click();
  await page.getByRole('button', { name: 'Approve', exact: true }).click();
  await page.getByText('Approved. The run moves to its next step.').waitFor();
  assert.equal((await status()).open_approvals, 2);
  assert.equal((await get('/v1/records/' + encodeURIComponent(approve.record))).record.status, 'approved');

  phase = 'reject';
  await page.getByTestId('inbox-approval:' + decline.approval).click();
  await page.getByRole('button', { name: 'Reject', exact: true }).click();
  await page.getByLabel('Tell the agent what to change').fill('Revisit the test criterion');
  await page.getByRole('button', { name: 'Send rejection' }).click();
  await page.getByText('Rejected. The agent gets your reason.').waitFor();
  const rejected = await status();
  assert.equal(rejected.open_approvals, 1);
  assert.equal(rejected.holds.length, 3);

  phase = 'release';
  await page.getByTestId('inbox-hold:' + release.record).click();
  await page.getByRole('button', { name: 'Release hold', exact: true }).click();
  await page.getByText('Hold released.').waitFor();
  assert.equal((await status()).holds.length, 2);

  phase = 'reopen';
  const reopenedBefore = (await get('/v1/records/' + encodeURIComponent(reopen.record))).record.run_id;
  const hold = page.getByTestId('inbox-hold:' + reopen.record);
  await hold.click();
  const reopenButton = page.getByRole('button', { name: 'Reopen', exact: true });
  await reopenButton.click();
  await page.getByLabel('Reason', { exact: true }).fill('Start a fresh run');
  await reopenButton.click();
  await page.getByText('Item reopened.').waitFor();
  const recordURL = '/v1/records/' + encodeURIComponent(reopen.record);
  assert.notEqual((await get(recordURL)).record.run_id, reopenedBefore);

  phase = 'withdraw';
  await page.reload();
  const withdraw = page.getByRole('button', { name: 'Withdraw item', exact: true });
  await withdraw.click();
  await page.getByLabel('Reason', { exact: true }).fill('The fixture work is no longer needed');
  await withdraw.click();
  await page.getByRole('button', { name: 'Confirm withdrawal' }).click();
  await page.getByText('Item withdrawn.').waitFor();
  assert.equal((await get(recordURL)).record.status, 'withdrawn');

  phase = 'file';
  await page.getByRole('link', { name: 'New item', exact: true }).click();
  await page.getByLabel('Title', { exact: true }).fill('Filed through the UI integration test');
  await page.getByLabel('Criterion', { exact: true }).fill('The daemon reports the created record');
  await page.getByRole('button', { name: 'More options' }).click();
  await page.getByLabel('Workflow', { exact: true }).fill('coding-task');
  await page.getByRole('button', { name: 'Create item' }).click();
  await page.getByText('Item created.').waitFor();
  const { records } = await get('/v1/board');
  assert(records.some(row => JSON.parse(row.fields_json).title === 'Filed through the UI integration test'));

  phase = 'poll';
  const poll = page.waitForResponse(response => {
    const url = new URL(response.url());
    return url.pathname === '/v1/events' && url.searchParams.has('since') && response.ok();
  });
  await page.getByRole('link', { name: 'Needs you', exact: true }).click();
  assert((await poll).ok());
  const { events } = await get('/v1/events?since=0');
  assert(events.length > 0);
  for (const kind of ['gate_decision', 'release', 'reopen', 'withdraw']) {
    assert(events.some(event => event.kind === kind), 'Expected daemon event ' + kind);
  }
  assert.deepEqual(violations, []);
  phase = 'pairing and revocation';
  await checkPairing(browser, origin, daemon, binary, demo);
  console.log(`Chrome ${browser.version()}: real sign-in, inbox, approve, reject, release, reopen, withdraw, file and polling passed.`);
} catch (error) {
  console.error("Real UI check failed during " + phase + ".");
  throw error;
} finally {
  await browser.close();
}
