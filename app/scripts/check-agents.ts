import { checkCredentials } from './credential-scan';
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
    const cookies = await context.cookies(world.url);
    const sessionSecrets = cookies.filter(cookie => cookie.name === 'hboard_ui').map(cookie => cookie.value);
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
        await page.getByTestId('agent-card-i0').waitFor();
        if (session) {
          assert(session.loop, 'The daemon omitted session loop state');
          // The list shows one card per agent. Sessions, loop state and counters live on its own page.
          await page.getByTestId('agent-card-i0').getByRole('link').first().click();
          await page.getByTestId('agent-detail').waitFor({ timeout: 7500 });
          assert.match(new URL(page.url()).pathname, /^\/app\/agents\/[^/]+$/);
          await page.getByText(session.health === 'active' ? 'Active' : session.health, { exact: false }).first().waitFor();
          await page.getByTestId('session-loop').filter({ hasText: presentLoop(session.loop).loopState }).first().waitFor();
          await page.getByText(presentLoop(session.loop).loopCounters, { exact: true }).first().waitFor();
          // Telemetry from the daemon: uptime windows and strip, usage, tokens, host details.
          await page.getByTestId('agent-uptime').getByText('Last 7 days', { exact: true }).waitFor();
          await page.getByTestId('uptime-strip').waitFor();
          await page.getByTestId('agent-usage').getByText('Calls, 7 days', { exact: true }).waitFor();
          const scroll = await page.evaluate(() => document.documentElement.scrollWidth);
          assert(scroll <= 161, 'agent page scrolled to ' + scroll);
          await page.goto(world.url + '/app/agents?project=default');
          await page.getByRole('heading', { name: 'Roles', exact: true }).waitFor({ timeout: 7500 });
          if (name === 'solo-day') {
            // Role text is editable: the title and description are display text and apply at once.
            const role = directory.roles[0]?.name;
            assert(role, 'The daemon sent no role');
            await page.goto(world.url + '/app/agents/role/' + encodeURIComponent(role) + '?project=default');
            await page.getByTestId('role-editor').waitFor({ timeout: 7500 });
            assert.equal(await page.getByTestId('role-save').isDisabled(), true, 'Nothing to save yet');
            const roleScroll = await page.evaluate(() => document.documentElement.scrollWidth);
            assert(roleScroll <= 161, 'role page scrolled to ' + roleScroll);
            await page.getByTestId('role-title').fill('Edited ' + role);
            await page.getByTestId('role-description').fill('Edited by the UI check.');
            await page.getByTestId('role-save').click();
            await page.getByTestId('role-status').getByText('Saved.', { exact: true }).waitFor({ timeout: 7500 });
            await page.getByTestId('role-title-source').getByText('Set in app', { exact: true }).waitFor({ timeout: 7500 });
            const edited = await world.owner('/v1/roles/' + encodeURIComponent(role) + '?project=default');
            assert.equal(edited.title, 'Edited ' + role);
            assert.equal(edited.description, 'Edited by the UI check.');
            assert.deepEqual(edited.editable_fields, ['title', 'description']);
            await page.getByTestId('role-title').fill(' ');
            await page.getByText('Enter a title.', { exact: true }).waitFor();
            assert.equal(await page.getByTestId('role-save').isDisabled(), true, 'A blank title must not be saved');
            await page.getByTestId('role-title-reset').click();
            await page.getByTestId('role-title-source').getByText('Config', { exact: true }).waitFor({ timeout: 7500 });
            await page.getByTestId('role-description-reset').click();
            await page.getByTestId('role-description-source').getByText('Config', { exact: true }).waitFor({ timeout: 7500 });
            const restored = await world.owner('/v1/roles/' + encodeURIComponent(role) + '?project=default');
            assert.equal(restored.title, directory.roles[0].title);
            await page.goto(world.url + '/app/agents?project=default');
            await page.getByRole('heading', { name: 'Roles', exact: true }).waitFor({ timeout: 7500 });
          }
        }
      }
      await page.getByText(/A session is quiet after/).waitFor();
      const measured = await page.evaluate(() => ({
        scroll: document.documentElement.scrollWidth,
        buttons: [...document.querySelectorAll('[data-testid="agents-body"] button')].map(button => button.textContent?.trim()).filter(Boolean),
        html: document.body.innerHTML,
      }));
      assert(measured.scroll <= 161, name + ' agents scrolled to ' + measured.scroll);
      assert.equal(measured.buttons.length, 0, 'Agents exposed a button: ' + measured.buttons.join(', '));
      checkCredentials(measured.html, [secret, ...sessionSecrets]);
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
    const agentsHtml = await page.content();
    const inbox = await world.owner('/v1/needs-you');
    await page.goto(world.url + '/app/');
    await page.getByTestId('inbox-list').waitFor();
    assert.equal(await page.getByTestId('stuck-sessions').count(), inbox.stuck_sessions?.length ? 1 : 0);
    const notice = page.getByTestId('stuck-sessions-unknown');
    const emptyText = page.getByText('Nothing needs you right now.', { exact: true });
    // The real daemon sends null only under the stuck_sessions_read failpoint, which this build lacks.
    assert(Array.isArray(inbox.stuck_sessions), 'The real daemon did not send a stuck list');
    assert.equal(await notice.count(), 0, 'A readable stuck list showed the unknown notice');
    if (name === 'unreadable') {
      // No approvals or holds: [] shows the empty text, null must not.
      assert.equal(inbox.approvals.length + inbox.holds.length, 0);
      assert.deepEqual(inbox.stuck_sessions, []);
      await emptyText.waitFor();
      let served: unknown[] | null | undefined = null;
      let reads = 0;
      // The rest of the body is the real daemon's answer read above.
      await page.route(/\/v1\/needs-you(\?|$)/, route => {
        reads++;
        const { stuck_sessions: _, ...rest } = inbox;
        return route.fulfill({ json: served === undefined ? rest : { ...rest, stuck_sessions: served } });
      });
      await page.reload();
      await notice.waitFor();
      assert.equal(await notice.getAttribute('role'), 'status');
      assert.equal((await notice.innerText()).trim(), 'Could not load stuck sessions.');
      assert.equal(await emptyText.count(), 0, 'The empty-inbox text showed for an unknown stuck list');
      assert.equal(await page.getByTestId('stuck-sessions').count(), 0);
      for (const width of [160, 320, 768, 1280]) {
        await page.setViewportSize({ width, height: 900 });
        assert(await notice.isVisible(), 'The unknown notice is hidden at ' + width + 'px');
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), 'Notice scrolled at ' + width);
      }
      // Retry reuses the inbox refresh. The daemon's next answer is [], so the notice goes and the empty text returns.
      served = [];
      const before = reads;
      await page.getByTestId('stuck-sessions-retry').click();
      await emptyText.waitFor();
      assert.equal(await notice.count(), 0);
      assert(reads > before, 'Retry did not read Needs you again');
      // An absent key keeps the old behaviour: no notice, empty text shown.
      served = undefined;
      await page.reload();
      await emptyText.waitFor();
      assert.equal(await notice.count(), 0);
      await page.unroute(/\/v1\/needs-you(\?|$)/);
      console.log(JSON.stringify({ world: name, stuckUnknown: 'null shown, [] and absent hidden', retryReads: reads - before }));
    }
    const probe = world.command(['token', 'create', '--role', 'builder', '--machine', 'agents-probe', '--project', 'default']);
    const token = probe.split('\n').find(line => line.startsWith('token: '))?.slice('token: '.length).trim() ?? '';
    assert(token.startsWith('hb-'), 'The probe did not return a role token');
    for (const path of ['/v1/settings', '/v1/about', '/v1/agents?project=default', '/v1/needs-you', '/v1/agents/all']) {
      const response = await context.request.get(world.url + path, { headers: { Authorization: 'Bearer ' + token } });
      assert.equal(response.status(), 403, path);
      const body = await response.text();
      assert(body.includes('wrong_credential'), path);
      checkCredentials(body, [token, secret, ...sessionSecrets]);
    }
    checkCredentials(agentsHtml, [token, secret, ...sessionSecrets]);
    checkCredentials(await page.content(), [token, secret, ...sessionSecrets]);
    const approval = inbox.approvals?.[0];
    if (approval) {
      await page.goto(world.url + '/app/needs/' + encodeURIComponent('approval:' + approval.id));
      await page.getByText('Summary fingerprint ' + approval.summary_hash.slice(0, 12), { exact: true }).waitFor();
      checkCredentials(await page.content(), [token, secret, ...sessionSecrets]);
      await page.evaluate(planted => {
        const canary = document.createElement('span');
        canary.id = 'credential-canary';
        canary.textContent = planted;
        document.body.append(canary);
      }, token);
      const planted = await page.content();
      assert.throws(() => checkCredentials(planted, []), /DOM contains an agent token/);
      await page.locator('#credential-canary').evaluate(element => element.remove());
      checkCredentials(await page.content(), [token, secret, ...sessionSecrets]);
      console.log('Real approval fingerprint ' + approval.summary_hash.slice(0, 12) + ' passed; planted role token rejected.');
    }
    console.log(JSON.stringify({
      world: name, roles: directory.roles.length, identities: directory.identities.length,
      quiet: directory.quiet_after_secs,
    }));
  } finally {
    await browser.close();
  }
});
