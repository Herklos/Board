import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';
import { traceBrowser } from './trace-browser';

await withWorld('solo-day', async world => {
  const home = join(world.folder, 'home');
  const secret = (await Bun.file(join(home, '.hboard/ui-secret')).text()).trim();
  const token = /^token: (.+)$/m.exec(world.command([
    'token', 'create', '--role', 'builder', '--machine', 'loop-check', '--project', 'default',
  ]))?.[1];
  assert(token, 'Fixture token creation failed');
  let sequence = 0;
  async function call(name: string, args: object) {
    const response = await fetch(world.url + '/v1/call/' + name, {
      method: 'POST',
      headers: {
        Authorization: 'Bearer ' + token, 'X-HBoard-Project': 'default',
        'Content-Type': 'application/json', 'Idempotency-Key': 'loop-real-' + ++sequence,
      },
      body: JSON.stringify(args),
      signal: AbortSignal.timeout(8000),
    });
    const body = await response.json();
    assert(response.ok && body.ok, name + ' failed: ' + (body.error?.code ?? response.status));
    return body.result;
  }
  assert.deepEqual((await world.owner('/v1/needs-you')).stuck_sessions, []);
  const title = 'Real loop check task';
  const { result: { record_id } } = await world.owner('/v1/records', {
    title, criterion: 'Exercise the stop hook', workflow: 'world-review',
  });
  const { session_id } = await call('join', {
    harness: 'claude-code', model: 'claude-sonnet-4', team: 'implementation', role: 'builder',
  });
  const { step_id } = await call('claim_next', { session_id, record_id });
  assert(step_id, 'Fixture claim returned no lease');
  let continues = 0;
  for (; continues < 6; continues++) {
    const hook = Bun.spawnSync({
      cmd: ['sh', '-ec', [
        'mkdir -p "$HOME/.hboard/run/by-ppid"',
        'printf "%s\\n" "$1" > "$HOME/.hboard/run/by-ppid/$$"',
        '"$2" hook stop --harness claude-code',
        'rm "$HOME/.hboard/run/by-ppid/$$"',
      ].join('\n'), 'sh', session_id, world.binary],
      env: { ...process.env, HOME: home, HBOARD_TOKEN: token, HBOARD_URL: world.url, HBOARD_PROJECT: 'default' },
      stdin: new TextEncoder().encode('{"stop_hook_active":true}'), stdout: 'pipe', stderr: 'pipe',
    });
    assert.equal(hook.exitCode, 0, 'Stop hook failed');
    const decision = JSON.parse(hook.stdout.toString());
    if (decision.decision !== 'block') break;
  }
  assert(continues > 0 && continues < 6, 'The stop hook did not reach its no-progress limit');
  const inbox = await world.owner('/v1/needs-you');
  assert.equal(inbox.stuck_sessions.length, 1);
  assert.equal(Object.keys(inbox).at(-1), 'stuck_sessions');
  const [item] = inbox.stuck_sessions;
  assert.equal(item.kind, 'stuck_session');
  assert.equal(item.id, session_id);
  assert.equal(item.session_id, session_id);
  assert.equal(item.step_id, step_id);
  assert.equal(item.record_id, record_id);
  assert.equal(item.project, 'default');
  assert.equal(item.reason, 'no_progress');
  assert.equal(item.continues, 3);
  const directory = await world.owner('/v1/agents');
  const identity = directory.identities.find((entry: { id: string }) => entry.id === item.identity);
  const session = identity?.projects.find((project: { project: string }) => project.project === 'default')
    ?.sessions.find((entry: { machine: string }) => entry.machine === 'loop-check');
  assert.deepEqual(session?.loop, {
    state: 'stopped', reason: 'no_progress', tasks: 0, continues: item.continues, idle_used_secs: 0,
  });
  for (const path of ['/v1/agents', '/v1/needs-you']) {
    const response = await fetch(world.url + path);
    assert.equal(response.status, 401);
    assert.equal((await response.json()).error.code, 'no_ui_cookie');
  }
  assert(!JSON.stringify(inbox).includes(token) && !JSON.stringify(inbox).includes(secret));
  console.log(JSON.stringify({ realStuckSession: item }));
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const page = await browser.newPage({ reducedMotion: 'reduce' });
    await traceBrowser(browser, [page], world.url);
    await pairForTest(page, world.pairLink('Real loop check'));
    for (const width of [160, 320, 768, 1280]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(world.url + '/app/agents');
      await page.getByTestId('agent-grid').getByText('Stuck', { exact: true }).first().waitFor();
      await page.goto(world.url + '/app/agents/' + encodeURIComponent(item.identity));
      await page.getByText('Stopped: no progress', { exact: true }).waitFor();
      await page.getByText('0 submitted, ' + item.continues + ' rounds without progress', { exact: true }).waitFor();
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
      await page.goto(world.url + '/app/');
      await page.getByTestId('stuck-sessions').getByTestId('inbox-stuck:0').click();
      const section = page.getByTestId('inbox-detail');
      await section.getByText(item.evidence, { exact: true }).waitFor();
      await section.getByText('Step ' + step_id, { exact: true }).waitFor();
      const record = section.getByRole('link', { name: 'Record ' + record_id, exact: true });
      await record.focus();
      assert(await record.evaluate(node => node === document.activeElement));
      assert.equal(await section.getByRole('button').count(), 0);
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
      const html = await page.content();
      assert(!html.includes(token) && !html.includes(secret));
      await record.press('Enter');
      await page.getByRole('heading', { name: title, exact: true }).waitFor({ timeout: 8000 });
      console.log(JSON.stringify({ width, agents: 'stopped/no_progress', inbox: 1, recordLink: 'opened' }));
    }
  } finally {
    await browser.close();
  }
});
