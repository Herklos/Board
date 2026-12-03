import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { presentLoop } from '../ui/agents';
import { pairForTest } from './native-pair';
import { withWorld, worlds, type WorldName } from './world';

const name = (process.argv[2] || 'solo-day') as WorldName;
assert(Object.hasOwn(worlds, name), 'Select a real fixture world');

await withWorld(name, async world => {
  let sharedId = '';
  if (name === 'many-projects') {
    const { token } = JSON.parse(world.command([
      'enroll', 'builder', '--machine', 'shared-fixture', '--project', 'org', '--project', 'web', '--json',
    ]));
    for (const project of ['org', 'web']) {
      const response = await fetch(world.url + '/v1/call/join', {
        method: 'POST',
        headers: { Authorization: 'Bearer ' + token, 'X-HBoard-Project': project,
          'Content-Type': 'application/json', Origin: world.url, 'Idempotency-Key': 'shared-agent-' + project },
        body: JSON.stringify({ harness: 'ui-org-fixture', model: 'gpt-test', role: 'builder', team: 'implementation' }),
      });
      assert.equal(response.status, 200, project + ' join');
      assert((await response.json()).result?.session_id, project + ' session');
    }
    const { identities } = await world.owner('/v1/agents/all');
    const shared = identities.find(identity => identity.projects.some(row => row.project === 'org') &&
      identity.projects.some(row => row.project === 'web'));
    assert(shared, 'Identity did not span projects');
    assert.equal(shared.total_live_sessions, 2);
    sharedId = shared.id;
  }
  const directory = await world.owner('/v1/agents?project=default');
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Agents fixture'));
    const secret = (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim();
    // The bearer probe enrolls an identity. Read the page first so an empty world stays empty.

    if (name === 'degraded') {
      assert.equal((await context.request.get(world.url + '/v1/agents?project=default')).status(), 200);
      console.log(JSON.stringify({ world: name, agents: directory.roles.length, unfaulted: 200 }));
      await page.route(/\/v1\/agents\/all$/, route => route.fulfill({
        status: 404, contentType: 'application/json',
        body: JSON.stringify({ ok: false, error: { code: 'not_found', rule: '', next: '' } }),
      }));
      await page.setViewportSize({ width: 160, height: 400 });
      await page.goto(world.url + '/app/agents?project=default');
      await page.getByText('This daemon shows agents for the selected project only.', { exact: true }).waitFor({ timeout: 7500 });
      const scroll = await page.evaluate(() => document.documentElement.scrollWidth);
      assert(scroll <= 161, 'degraded agents scrolled');
    } else {
      await page.setViewportSize({ width: 160, height: 400 });
      await page.goto(world.url + '/app/agents?project=default');
      await page.getByRole('heading', { name: 'Roles', exact: true }).waitFor({ timeout: 7500 });
      if (directory.roles.length === 0) await page.getByText('No roles are configured for this project.').waitFor();
      else await page.getByText(directory.roles[0].name, { exact: true }).first().waitFor();
      if (directory.identities.length === 0) {
        await page.getByText('No identities are enrolled for this project.').waitFor();
      } else {
        await page.getByText(directory.identities[0].id, { exact: false }).first().waitFor();
        const session = directory.identities.flatMap((identity: { projects: { sessions: { health: string; loop: unknown }[] }[] }) =>
          identity.projects.flatMap(project => project.sessions))[0];
        if (session) {
          assert(session.loop, 'The daemon omitted session loop state');
          await page.getByText(session.health === 'active' ? 'Active' : session.health, { exact: false }).first().waitFor();
          await page.getByTestId('session-loop').filter({ hasText: presentLoop(session.loop).loopState }).first().waitFor();
          await page.getByText(presentLoop(session.loop).loopCounters, { exact: true }).first().waitFor();
        }
      }
      await page.getByText(/A session is quiet after/).waitFor();
      const measured = await page.evaluate(() => ({
        scroll: document.documentElement.scrollWidth,
        buttons: [...document.querySelectorAll('button')].map(button => button.textContent?.trim()).filter(Boolean),
        html: document.body.innerHTML,
      }));
      assert(measured.scroll <= 161, name + ' agents scrolled to ' + measured.scroll);
      assert.equal(measured.buttons.length, 0, 'Agents exposed a button: ' + measured.buttons.join(', '));
      assert(!measured.html.includes(secret), 'The UI secret was rendered');
      if (name === 'hostile') {
        assert((await page.getByText('canary text', { exact: false }).count()) > 0, 'Hostile text was not rendered');
        assert.equal(await page.locator('img[onerror]').count(), 0, 'Hostile markup became an element');
        const canary = await page.evaluate(() => (window as { canary?: unknown }).canary);
        assert.equal(canary, undefined);
      }
    }
    if (name === 'many-projects') {
      await page.goto(world.url + '/app/agents?project=org');
      await page.getByText(sharedId, { exact: true }).first().waitFor();
      await page.getByText('web builder', { exact: true }).waitFor();
      const roster = page.getByTestId('agents-body');
      await roster.getByText('Live sessions 2', { exact: true }).waitFor();
      for (const width of [160, 320, 768, 1280]) {
        await page.setViewportSize({ width, height: 900 });
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1));
      }
    }
    const inbox = await world.owner('/v1/needs-you');
    await page.goto(world.url + '/app/');
    await page.getByTestId('inbox-list').waitFor();
    assert.equal(await page.getByTestId('stuck-sessions').count(), inbox.stuck_sessions?.length ? 1 : 0);
    const probe = world.command(['token', 'create', '--role', 'builder', '--machine', 'agents-probe', '--project', 'default']);
    const token = probe.split('\n').find(line => line.startsWith('token: '))?.slice('token: '.length).trim() ?? '';
    assert(token.startsWith('hb-'), 'The probe did not return a role token');
    for (const path of ['/v1/settings', '/v1/about', '/v1/agents?project=default', '/v1/needs-you', '/v1/agents/all']) {
      const response = await context.request.get(world.url + path, { headers: { Authorization: 'Bearer ' + token } });
      assert.equal(response.status(), 403, path);
      const body = await response.text();
      assert(body.includes('wrong_credential'), path);
      assert(!body.includes(token), path);
    }
    assert(!(await page.content()).includes(token), 'The role token was rendered');
    console.log(JSON.stringify({
      world: name, roles: directory.roles.length, identities: directory.identities.length,
      quiet: directory.quiet_after_secs,
    }));
  } finally {
    await browser.close();
  }
});
