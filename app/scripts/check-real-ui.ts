import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium, type Page } from '../.exact/node_modules/playwright-core/index.mjs';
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

  const eventRoute = /\/v1\/events\?/;
  await page.route(eventRoute, async route => {
    const url = new URL(route.request().url());
    assert(Number(url.searchParams.get('limit')) > 0);
    // Force the real daemon to issue a cursor with the small fixture.
    url.searchParams.set('limit', '1');
    await route.fulfill({ response: await route.fetch({ url: url.href }) });
  }, { times: 2 });
  const eventPage = page.waitForResponse(response => {
    const url = new URL(response.url());
    return url.pathname === '/v1/events' && url.searchParams.get('since') === '0' && url.searchParams.has('after');
  });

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

  assert((await eventPage).ok());
  phase = 'approval context and age';
  const needsYou = '/v1/needs-you';
  const { approvals } = await get(needsYou);
  const expanded = approvals.find(row => row.id === dated.approval);
  assert(expanded?.created_at && Number.isFinite(Date.parse(expanded.created_at)));
  const recordKeys = ['domains', 'id', 'kind', 'status', 'title', 'workflow'];
  const stepKeys = ['flow_index', 'id', 'name', 'role', 'state'];
  assert.deepEqual(Object.keys(expanded.record).sort(), recordKeys);
  assert.deepEqual(Object.keys(expanded.step).sort(), stepKeys);
  assert.equal(expanded.record.id, dated.record);
  assert.equal(expanded.record.title, dated.title);
  assert.equal(expanded.step.id, expanded.step_id);
  const age = /^(Just now|\d+ min ago)$/;
  const datedRow = page.getByTestId('inbox-approval:' + dated.approval);
  await datedRow.getByText(dated.title, { exact: true }).waitFor();
  await datedRow.click();
  const detail = page.getByTestId('inbox-detail');
  await detail.getByText(expanded.step.name, { exact: true }).waitFor();
  await datedRow.getByText(age).waitFor();
  const gate = approvals.find(row => row.id === approve.approval);
  assert(gate?.created_at && Number.isFinite(Date.parse(gate.created_at)));
  await page.getByTestId('inbox-approval:' + approve.approval).getByText(age).waitFor();
  const reread = await get(needsYou);
  for (const approval of approvals) {
    assert.equal(reread.approvals.find(row => row.id === approval.id).created_at, approval.created_at);
  }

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
  await page.unrouteAll({ behavior: 'wait' });
  await page.reload();
  await datedRow.getByText(dated.title, { exact: true }).waitFor();
  console.log('Real slim approval projections, stored ages and absent-field fallbacks passed.');

  phase = 'hold context and record steps';
  const holdRow = page.getByTestId('inbox-hold:' + release.record);
  const payload = await get(needsYou);
  const expandedHold = payload.holds.find(hold => hold.target === release.record);
  assert.deepEqual(Object.keys(expandedHold.record).sort(), recordKeys);
  assert.equal(expandedHold.record.id, release.record);
  assert.equal(expandedHold.record.title, release.title);
  await holdRow.getByText(release.title, { exact: true }).waitFor();
  await page.route(inboxRoute, async route => {
    const response = await route.fetch();
    const data = await response.json();
    for (const hold of data.holds) delete hold.record;
    await route.fulfill({ response, json: data });
  });
  const boardJoin = page.waitForResponse(response => new URL(response.url()).pathname === '/v1/board');
  await page.reload();
  assert((await boardJoin).ok());
  await holdRow.getByText(release.title, { exact: true }).waitFor();
  await page.unrouteAll({ behavior: 'wait' });

  const encodedRecord = encodeURIComponent(dated.record);
  const recordDetail = await get('/v1/records/' + encodedRecord);
  assert(recordDetail.steps.some(step => step.id === expanded.step.id));
  const detailUrl = new URL('/app/board/' + encodedRecord, origin).href;
  await page.goto(detailUrl);
  const stepsHeading = page.getByRole('heading', { name: 'Steps', exact: true });
  await stepsHeading.waitFor();
  await page.getByText(expanded.step.name, { exact: true }).waitFor();

  const recordRoute = '**/v1/records/**';
  await page.route(recordRoute, async route => {
    const response = await route.fetch();
    const data = await response.json();
    delete data.steps;
    await route.fulfill({ response, json: data });
  });
  await page.reload();
  await page.getByRole('heading', { name: dated.title, exact: true }).waitFor();
  assert.equal(await stepsHeading.count(), 0);
  await page.unrouteAll({ behavior: 'wait' });
  console.log('Real hold expansions and record steps passed, including absent-field fallbacks.');

  phase = 'Board cursors';
  const boardRoute = /\/v1\/board\?/;
  const boardCursors: string[] = [];
  await page.route(boardRoute, async route => {
    const url = new URL(route.request().url());
    assert(Number(url.searchParams.get('limit')) > 0);
    const after = url.searchParams.get('after');
    if (after) boardCursors.push(after);
    // Keep the real data small and force the daemon to issue cursors.
    url.searchParams.set('limit', '1');
    await route.fulfill({ response: await route.fetch({ url: url.href }) });
  });
  await page.getByRole('navigation', { name: 'Main', exact: true }).getByRole('link', { name: 'Board', exact: true }).click();
  const boardLinks = page.getByTestId('board-groups').getByRole('link');
  await page.getByTestId('board-record-' + dated.record).waitFor();
  assert.equal(await boardLinks.count(), 5);
  assert.equal(new Set(boardCursors).size, 4);
  await page.unrouteAll({ behavior: 'wait' });
  await page.getByRole('link', { name: 'Needs you', exact: true }).click();

  phase = 'approve';
  await page.getByTestId('inbox-approval:' + approve.approval).click();
  await page.getByRole('button', { name: 'Approve', exact: true }).click();
  await page.getByRole('button', { name: 'Confirm approval', exact: true }).click();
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
  const reopened = (await get('/v1/records/' + encodeURIComponent(reopen.record))).record;
  assert.notEqual(reopened.run_id, reopenedBefore);
  // W10-1 (DN-38): reopen closes the record's hold, so only the rejected item stays held.
  assert.equal(reopened.hold_json, null);
  assert.deepEqual((await get(needsYou)).holds.map(row => row.target), [decline.record]);

  phase = 'withdraw';
  await page.reload();
  await page.getByText('This item is no longer waiting.').waitFor();
  const withdraw = page.getByRole('button', { name: 'Withdraw item', exact: true });
  assert.equal(await withdraw.count(), 0);
  await page.getByTestId('inbox-hold:' + decline.record).click();
  await withdraw.click();
  await page.getByLabel('Reason', { exact: true }).fill('The fixture work is no longer needed');
  await withdraw.click();
  await page.getByRole('button', { name: 'Confirm withdrawal' }).click();
  await page.getByText('Item withdrawn.').waitFor();
  const withdrawn = (await get('/v1/records/' + encodeURIComponent(decline.record))).record;
  assert.equal(withdrawn.status, 'withdrawn');
  assert.equal(withdrawn.hold_json, null);
  assert.equal((await status()).holds.length, 0);

  phase = 'file';
  await page.getByRole('navigation', { name: 'Main', exact: true }).getByRole('link', { name: 'Board', exact: true }).click();
  await page.getByRole('link', { name: 'New item', exact: true }).click();
  await page.getByLabel('Title', { exact: true }).fill('Filed through the UI integration test');
  await page.getByLabel('Criterion', { exact: true }).fill('The daemon reports the created record');
  await page.getByRole('button', { name: 'More options' }).click();
  await page.getByLabel('Workflow', { exact: true }).fill('coding-task');
  await page.getByRole('button', { name: 'Create item' }).click();
  // UI-10: the new Board row repeats "Item created.", so wait on the status line itself.
  const createdStatus = page.getByTestId('created-status');
  await createdStatus.waitFor();
  assert.equal(await createdStatus.innerText(), 'Item created.');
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
  const since = events[0].seq;
  const firstEvents = await get('/v1/events?since=' + since + '&limit=1');
  assert.equal(firstEvents.events.length, 1);
  assert.equal(firstEvents.events[0].seq, events[1].seq);
  assert(firstEvents.next_after);
  const nextEvents = await get('/v1/events?since=' + since + '&limit=1&after=' + encodeURIComponent(firstEvents.next_after));
  assert.equal(nextEvents.events.length, 1);
  assert.equal(nextEvents.events[0].seq, events[2].seq);
  console.log('Chrome followed real Board and event cursors, and event pages preserved the since filter.');
  assert.deepEqual(violations, []);
  phase = 'pairing and revocation';
  await checkPairing(browser, origin, daemon, binary, demo);
  phase = 'daemon port';
  await page.context().addCookies([{
    name: 'hboard_ui', value: secret, url: origin, httpOnly: true, sameSite: 'Strict',
  }]);
  await checkDaemonPort(page, join(demo, 'home/.hboard/daemon.yaml'));
  console.log(`Chrome ${browser.version()}: real sign-in, inbox, approve, reject, release, reopen, withdraw, file and polling passed.`);
} catch (error) {
  console.error("Real UI check failed during " + phase + ".");
  throw error;
} finally {
  await browser.close();
}

async function checkDaemonPort(page: Page, yamlPath: string) {
  const before = await readFile(yamlPath, 'utf8');
  const header = () => page.getByTestId('page-title').evaluate(el => el.getBoundingClientRect().top);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(new URL('/app/settings/network?project=default', origin).href);
  await page.getByTestId('daemon-running').waitFor();
  await page.getByTestId('daemon-saved').waitFor();
  const top = await header();
  await page.getByTestId('port-input').fill('80');
  assert.equal(await page.getByTestId('port-save').isDisabled(), true);
  await page.getByTestId('port-invalid').waitFor();
  const occupied = Bun.spawn(['python3', '-c', [
    'import socket',
    's = socket.socket()',
    's.bind(("127.0.0.1", 0))',
    's.listen(1)',
    'print(s.getsockname()[1], flush=True)',
    'import time',
    'time.sleep(120)',
  ].join('\n')], { stdout: 'pipe', stderr: 'pipe' });
  const occupiedPort = Number(new TextDecoder().decode((await occupied.stdout.getReader().read()).value).trim());
  try {
    await page.getByTestId('port-input').fill(String(occupiedPort));
    await page.getByTestId('port-save').click();
    await page.getByTestId('port-error').waitFor();
    assert.match(await page.getByTestId('port-error').innerText(), /already in use/);
    assert.equal(await readFile(yamlPath, 'utf8'), before);
  } finally {
    occupied.kill();
  }
  const open = Bun.listen({ hostname: '127.0.0.1', port: 0, socket: { data() {}, open() {} } });
  const port = open.port;
  open.stop(true);
  await page.getByTestId('port-input').fill(String(port));
  await page.getByTestId('port-save').click();
  await page.getByText('Saved. Restart hboard to use port ' + port + '.').waitFor();
  assert.match(await page.getByTestId('port-restart').innerText(), /hboard restart/);
  assert.match(await page.getByTestId('port-url').innerText(), new RegExp(':' + port));
  assert.match(await readFile(yamlPath, 'utf8'), new RegExp('127\\.0\\.0\\.1:' + port));
  assert.equal(await header(), top);
  console.log(JSON.stringify({ realDaemonPort: port }));
}
