import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { nextTemplateKey } from '../ui/templates';
import { withWorld } from './world';

const shots = join(import.meta.dir, '../.work/l9b-shots');
await mkdir(shots, { recursive: true });

const catalogue = ['code', 'product', 'growth', 'ops', 'security'].map(id => ({
  id,
  title: id[0].toUpperCase() + id.slice(1),
  summary: `${id} template summary`,
  icon: 'code',
  activated: id === 'product',
  roles: id === 'security'
    ? [{ id: 'reviewer', description: 'Reviews the change.', recommended: true, installed: true }]
    : [
      { id: 'builder', description: 'Builds the change.', recommended: true, installed: false },
      { id: 'reviewer', description: 'Reviews the change.', recommended: true, installed: false },
      { id: 'scribe', description: 'Writes the note.', recommended: false, installed: false },
    ],
  parameters: [{ name: 'check', description: 'Command that must pass.', required: true, suggested: 'cargo test' }],
  workflows: id === 'security'
    ? [{ id: 'audit', playable_with: ['reviewer'] }]
    : [
      { id: 'coding-task', playable_with: ['builder', 'reviewer'] },
      { id: 'note', playable_with: ['scribe'] },
    ],
}));

function plan(body: { roles?: string | string[] }) {
  const roles = body.roles;
  const names = roles === 'all' ? ['builder', 'reviewer', 'scribe'] : roles === 'none' || roles == null ? [] : roles;
  const missingReviewer = !names.includes('reviewer');
  return {
    ok: true,
    plan: {
      writes: [{ path: '.hboard/domains.yaml', action: 'create', reason: 'create' }, { path: '.hboard/roles.yaml', action: 'merge', reason: 'merge' }],
      roles_added: names,
      roles_kept: [],
      workflows_playable: names.includes('scribe') || names.length === 0 ? [] : ['note'],
      workflows_not_playable: missingReviewer ? [{ id: 'coding-task', missing: ['reviewer'] }] : [],
      conflicts: [{ kind: 'role', name: 'builder', path: '.hboard/roles.yaml' }],
      default_domain_becomes: null,
    },
  };
}

let mode: 'ok' | 'forbidden' | 'in-use' | 'conflict' | 'role' | 'offline' = 'ok';
const seenKeys: string[] = [];
const previews: { roles?: string | string[] }[] = [];
const hits: string[] = [];
let lastStatus = 0;

function installRoutes(page: { route: (pattern: string, handler: (route: { request: () => { method: () => string; url: () => string; postDataJSON: () => { roles?: string | string[] }; headers: () => Record<string, string> }; fulfill: (init: object) => Promise<void>; abort: (errorCode?: string) => Promise<void> }) => Promise<void>) => Promise<void> }) {
  return page.route('**/v1/domain-templates**', async route => {
    const request = route.request();
    const url = new URL(request.url());
    if (request.method() === 'GET') {
      await route.fulfill({ json: { templates: catalogue } });
      return;
    }
    hits.push(request.method() + ' ' + url.pathname);
    const key = request.headers()['idempotency-key'] ?? '';
    if (key) seenKeys.push(key);
    if (url.pathname.endsWith('/preview')) {
      const body = request.postDataJSON();
      previews.push(body);
      await route.fulfill({ json: plan(body) });
      return;
    }
    if (url.pathname.endsWith('/activate')) {
      lastStatus = mode === 'forbidden' ? 403 : 200;
      if (mode === 'forbidden') {
        await route.fulfill({ status: 403, json: { ok: false, error: { code: 'local_owner_required' } } });
        return;
      }
      if (mode === 'conflict') {
        await route.fulfill({ status: 409, json: { ok: false, error: { code: 'idempotency_conflict' } } });
        return;
      }
      if (mode === 'role') {
        await route.fulfill({ status: 422, json: { ok: false, error: { code: 'unknown_role' } } });
        return;
      }
      if (mode === 'offline') {
        await route.abort('failed');
        return;
      }
      await route.fulfill({ json: {
        ok: true, restart_required: true, restart_command: 'hboard restart',
        result: { ...plan(request.postDataJSON()).plan, written: ['.hboard/domains.yaml'] },
      } });
      return;
    }
    if (mode === 'in-use') {
      await route.fulfill({ status: 409, json: { ok: false, error: { code: 'domain_in_use', open_records: ['rec-open-1'], count: 2 } } });
      return;
    }
    await route.fulfill({ json: {
      ok: true, restart_required: true, removed: ['.hboard/domains.yaml'],
      kept: [{ path: '.hboard/roles.yaml', reason: 'unused, left on disk' }],
    } });
  });
}

function assertKeyReuse() {
  const first = nextTemplateKey({ fingerprint: '', key: '' }, 'same', false);
  const retry = nextTemplateKey(first, 'same', true);
  assert.equal(retry.key, first.key);
  const again = nextTemplateKey(first, 'same', false);
  assert.notEqual(again.key, first.key);
  const changed = nextTemplateKey(first, 'other', true);
  assert.notEqual(changed.key, first.key);
}

await withWorld('domain-templates', async world => {
  console.log({ daemonPid: world.daemonPid, httpPort: new URL(world.url).port });
  assertKeyReuse();
  const server = await chromium.launchServer({ executablePath: process.env.CHROME, headless: true });
  try {
    console.log({ chromePid: server.process().pid, controlPort: new URL(server.wsEndpoint()).port });
    const browser = await chromium.connect(server.wsEndpoint());
    const context = await browser.newContext();
    await context.addCookies([{ name: 'hboard_ui', url: world.url,
      value: (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim() }]);
    const page = await context.newPage();
    page.setDefaultTimeout(10000);
    let dialogs = 0;
    page.on('dialog', async dialog => { dialogs++; await dialog.dismiss(); });
    const shot = async (name: string) => {
      const file = join(shots, name + '.png');
      await page.screenshot({ path: file, fullPage: true });
      console.log({ shot: file });
    };
    const noOverflow = async () => {
      const size = await page.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
      assert(size[0] <= size[1] + 1, `page width ${size[0]} > ${size[1]}`);
    };
    const open = async () => {
      await page.goto(`${world.url}/app/domains?project=default`);
      await page.getByRole('heading', { name: 'Domain templates', exact: true }).waitFor();
    };
    const checked = async (role: string) => page.getByTestId(`template-role-code-${role}`).getAttribute('aria-checked');

    for (const [width, height] of [[390, 844], [1280, 900]] as const) {
      await page.setViewportSize({ width, height });
      let release: (() => void) | undefined;
      const gate = new Promise<void>(resolve => { release = resolve; });
      await page.route('**/v1/domain-templates?project=default', async route => {
        await gate;
        await route.fulfill({ json: { templates: catalogue } });
      });
      const going = page.goto(`${world.url}/app/domains?project=default`);
      await page.getByRole('heading', { name: 'Domain templates', exact: true }).waitFor();
      const before = await page.getByRole('heading', { name: 'Domain templates', exact: true }).boundingBox();
      release?.();
      await going;
      await page.getByTestId('template-card-code').waitFor();
      const after = await page.getByRole('heading', { name: 'Domain templates', exact: true }).boundingBox();
      assert(before && after && before.y === after.y, `catalogue heading moved from ${before?.y} to ${after?.y}`);
      await page.unroute('**/v1/domain-templates?project=default');
      await page.unroute('**/v1/domain-templates**');
      await installRoutes(page);
      await page.reload();
      await page.getByTestId('template-card-code').waitFor();
      assert.equal(await page.getByTestId(/^template-card-/).count(), 5);
      assert.match(await page.getByTestId('template-card-code').innerText(), /3 roles/);
      assert.match(await page.getByTestId('template-card-code').innerText(), /2 workflows/);
      const security = await page.getByTestId('template-card-security').innerText();
      assert.match(security, /1 role\b/);
      assert.match(security, /1 workflow\b/);
      assert.doesNotMatch(security, /1 roles|1 workflows/);
      await page.getByTestId('template-open-security').press('Enter');
      await page.getByTestId('template-panel-security').getByText('Already installed', { exact: true }).waitFor();
      assert.equal(await page.getByTestId('template-panel-security').getByText('Activated', { exact: true }).count(), 0);
      await page.getByTestId('template-panel-security').getByRole('button', { name: 'Cancel', exact: true }).press('Enter');
      await noOverflow();
      await shot(`catalogue-${width}`);

      const activate = page.getByTestId('template-open-code');
      await activate.focus();
      await page.keyboard.press('Enter');
      await page.getByTestId('template-panel-code').waitFor();
      const expectRecommended = async () => {
        assert.equal(await checked('builder'), 'true');
        assert.equal(await checked('reviewer'), 'true');
        assert.equal(await checked('scribe'), 'false');
      };
      await expectRecommended();
      await page.evaluate(() => document.querySelector('[data-testid="template-role-code-builder"]')?.setAttribute('aria-checked', 'false'));
      await assert.rejects(expectRecommended);
      await page.evaluate(() => document.querySelector('[data-testid="template-role-code-builder"]')?.setAttribute('aria-checked', 'true'));
      await shot(`panel-${width}`);
      await page.getByTestId('template-role-code-reviewer').focus();
      await page.keyboard.press('Enter');
      await page.getByText('reviewer needed so builder can work independently').waitFor();
      await page.getByText('In conflict: builder (.hboard/roles.yaml)').waitFor();
      await shot(`preview-${width}`);
      const live = page.getByTestId('template-preview-code');
      const expectUnplayable = (text: string) => {
        assert.match(text, /reviewer needed so builder can work independently/);
      };
      expectUnplayable(await live.textContent() ?? '');
      assert.throws(() => expectUnplayable('preview cleared'));

      await page.getByTestId('template-none-code').press('Enter');
      assert.equal(await checked('builder'), 'false');
      assert.equal(await checked('reviewer'), 'false');
      assert.equal(await checked('scribe'), 'false');
      await page.getByTestId('template-all-code').press('Enter');
      assert.equal(await checked('scribe'), 'true');
      await page.getByTestId('template-none-code').focus();
      await page.keyboard.press('Enter');
      const field = page.getByTestId('template-param-check');
      await field.focus();
      await page.keyboard.press('Meta+A');
      await page.keyboard.press('Backspace');
      const commit = page.getByTestId('template-activate-code');
      assert.equal(await commit.isEnabled(), false);
      await field.focus();
      await page.keyboard.insertText('cargo test');
      await page.getByText('In conflict: builder (.hboard/roles.yaml)').waitFor();
      assert.equal(await commit.isEnabled(), true);
      await commit.press('Enter');
      await page.getByTestId('template-activated').getByText('Activated. Restart hboard to use it.').waitFor();
      await page.getByText('hboard restart', { exact: true }).waitFor();
      assert.equal(await page.getByRole('button', { name: /restart/i }).count(), 0);
      await shot(`success-${width}`);
      await noOverflow();

      mode = 'forbidden';
      await open();
      await page.getByTestId('template-open-growth').focus();
      await page.keyboard.press('Enter');
      await page.getByText('In conflict: builder (.hboard/roles.yaml)').waitFor();
      const refused = page.getByTestId('template-activate-growth');
      await refused.focus();
      await page.keyboard.press('Enter');
      await page.getByText('Do this from the machine that runs hboard.').waitFor();
      await page.getByText('hboard domain add growth').waitFor();
      await shot(`refusal-${width}`);
      mode = 'ok';
      await noOverflow();
    }

    await page.setViewportSize({ width: 1280, height: 900 });
    mode = 'in-use';
    await open();
    await page.getByTestId('template-remove-product').focus();
    await page.keyboard.press('Enter');
    await page.getByText('Files that only this domain uses are deleted.').waitFor();
    await page.getByTestId('template-confirm-remove-product').press('Enter');
    await page.getByTestId('template-record-rec-open-1').waitFor();
    assert.match(await page.getByTestId('template-record-rec-open-1').getAttribute('href') ?? '', /\/board\/rec-open-1\?project=default$/);
    await page.getByText('1 more open records are not listed.').waitFor();
    mode = 'ok';
    await page.route('**/v1/status', async route => {
      const response = await route.fetch();
      const body = await response.json();
      if (Array.isArray(body.projects) && !body.projects.some((item: { name?: string }) => item.name === 'beta')) {
        body.projects.push({ name: 'beta' });
      }
      await route.fulfill({ json: body });
    });
    await page.route('**/v1/domains?*', async route => {
      const url = new URL(route.request().url());
      if (url.searchParams.get('project') === 'beta') {
        await route.fulfill({ json: { domains: [] } });
        return;
      }
      await route.fallback();
    });
    await page.reload();
    await page.getByTestId('project').locator('option[value="beta"]').waitFor({ state: 'attached' });
    await page.getByTestId('template-open-code').press('Enter');
    await page.getByText('In conflict: builder (.hboard/roles.yaml)').waitFor();
    assert.equal(await page.getByTestId('template-activate-code').isEnabled(), true);
    await page.getByTestId('template-activate-code').press('Enter');
    await page.getByTestId('template-activated').waitFor();
    await page.getByTestId('project').selectOption('beta');
    await page.waitForURL('**project=beta**');
    await page.waitForFunction(() => document.querySelector('[data-testid="project"]').value === 'beta');
    await page.waitForFunction(() => document.querySelectorAll('[data-testid="template-activated"]').length === 0);
    await page.getByTestId('template-card-code').waitFor();
    assert.equal(await page.getByTestId('template-preview-code').count(), 0);
    await page.getByTestId('template-open-code').press('Enter');
    assert.equal(await page.getByTestId('template-activate-code').isEnabled(), false);
    await page.getByText('In conflict: builder (.hboard/roles.yaml)').waitFor();
    assert.equal(await page.getByTestId('template-activate-code').isEnabled(), true);
    await page.getByTestId('project').selectOption('default');
    await page.waitForFunction(() => document.querySelector('[data-testid="project"]').value === 'default');
    await page.getByTestId('template-card-ops').waitFor();
    await page.waitForTimeout(400);
    mode = 'conflict';
    await page.getByTestId('template-open-ops').press('Enter');
    await page.getByTestId('template-panel-ops').waitFor();
    await page.getByText('In conflict: builder (.hboard/roles.yaml)').waitFor();
    await page.getByTestId('template-activate-ops').press('Enter');
    await page.getByText('This action was already sent with a different request. Start it again.').waitFor();
    mode = 'role';
    await page.getByTestId('template-activate-ops').press('Enter');
    await page.getByText('One of the selected agents is not in this template.').waitFor();
    mode = 'offline';
    const keysBefore = seenKeys.length;
    await page.getByTestId('template-activate-ops').press('Enter');
    await page.getByText('Could not reach HBoard. Check the connection and try again.').waitFor();
    mode = 'ok';
    await page.getByTestId('template-activate-ops').press('Enter');
    await page.getByTestId('template-activated').waitFor();
    const retried = seenKeys.slice(keysBefore);
    assert.equal(retried.length, 2);
    assert.equal(retried[0], retried[1]);
    assert.equal(dialogs, 0);
    assert(seenKeys.length > 0 && seenKeys.every(key => key.length > 0 && key.length <= 128));

    await page.unroute('**/v1/domain-templates**');
    let offer: 'none' | 'one' = 'none';
    let liveCards = true;
    await page.route('**/v1/domains?*', async route => {
      const url = new URL(route.request().url());
      if (url.searchParams.get('project') !== 'default' || url.pathname !== '/v1/domains') {
        await route.fallback();
        return;
      }
      const domains = liveCards ? [{
        name: 'live', title: 'Live domain', summary: 'Still on the board', icon: 'code',
        ready: 'Ready', done: 'Done', items_open: 1, items_total: 2, waiting_approvals: 0,
        sessions_live: 0, papercuts_open: 0, skills: {}, workflows: [], mcp: [], credentials: [],
        grants: { tools: [], reads: [], writes: [] },
      }] : [];
      await route.fulfill({ json: { domains } });
    });
    await page.route('**/v1/domain-templates**', async route => {
      const request = route.request();
      const url = new URL(request.url());
      if (request.method() === 'GET') {
        const rows = catalogue.map(item => ({ ...item, activated: offer === 'one' && item.id === 'product' }));
        await route.fulfill({ json: { templates: rows } });
        return;
      }
      if (url.pathname.endsWith('/preview')) {
        await route.fulfill({ json: { ok: true, plan: {
          writes: [], roles_added: [], roles_kept: ['builder', 'reviewer'], workflows_playable: [],
          workflows_not_playable: [
            { id: 'coding-task', missing: [], reason: 'independence_same_family' },
            { id: 'spec-change', missing: [], reason: 'independence_unassigned' },
            { id: 'note', missing: [] },
          ],
          conflicts: [], default_domain_becomes: null,
        } } });
        return;
      }
      await route.fallback();
    });
    await page.reload();
    await page.getByTestId('template-offer').waitFor();
    await page.getByText('Live domain', { exact: true }).waitFor();
    assert.match(await page.getByTestId('template-offer').innerText(), /Activate a domain template/);
    await page.getByTestId('template-open-code').press('Enter');
    await page.getByText('coding-task: reviewer is in the same model family as the builder').waitFor();
    await page.getByText('spec-change: a model family is not assigned, so independence cannot be checked').waitFor();
    const previewText = await page.getByTestId('template-preview-code').innerText();
    assert.doesNotMatch(previewText, /note is not playable/);
    assert.doesNotMatch(previewText, /selected agents/);
    offer = 'one';
    liveCards = false;
    await page.reload();
    await page.getByTestId('template-card-product').waitFor();
    await page.getByText('No domains are available in this project.').waitFor();
    assert.equal(await page.getByTestId('template-offer').count(), 0);
    await page.unroute('**/v1/domain-templates**');
    await page.unroute('**/v1/domains?*');
    const listed = await world.owner('/v1/domain-templates?project=default');
    assert.equal(listed.templates.length, 5);
    const preview = await fetch(new URL('/v1/domain-templates/growth/preview?project=default', world.url), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Cookie: 'hboard_ui=' + (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim(), Origin: world.url },
      body: JSON.stringify({ roles: 'all', params: {} }),
    });
    assert.equal(preview.status, 200);
    const previewBody = await preview.json();
    assert.equal(previewBody.ok, true);
    const secret = (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim();
    const activate = await fetch(new URL('/v1/domain-templates/growth/activate?project=default', world.url), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Cookie: 'hboard_ui=' + secret, Origin: world.url, 'Idempotency-Key': 'l9b-growth-activate' },
      body: JSON.stringify({ roles: 'all', params: {} }),
    });
    const activateBody = await activate.json();
    assert.equal(activate.status, 200, JSON.stringify(activateBody));
    assert.equal(activateBody.restart_required, true);
    assert.equal(activateBody.restart_command, 'hboard restart');
    const replay = await fetch(new URL('/v1/domain-templates/growth/activate?project=default', world.url), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Cookie: 'hboard_ui=' + secret, Origin: world.url, 'Idempotency-Key': 'l9b-growth-activate' },
      body: JSON.stringify({ roles: 'all', params: {} }),
    });
    assert.equal(replay.status, 200);
    await world.owner('/v1/records', { kind: 'idea', title: 'Growth still open', criterion: 'Leave this record open', workflow: 'roadmap-change', domains: ['growth'] });
    const blocked = await fetch(new URL('/v1/domain-templates/growth/deactivate?project=default', world.url), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Cookie: 'hboard_ui=' + secret, Origin: world.url, 'Idempotency-Key': 'l9b-growth-remove' },
      body: '{}',
    });
    const blockedBody = await blocked.json();
    assert.equal(blocked.status, 409, JSON.stringify(blockedBody));
    assert.equal(blockedBody.error.code, 'domain_in_use');
    assert(Array.isArray(blockedBody.error.open_records) && blockedBody.error.open_records.length > 0);
    const token = world.command(['token', 'create', '--role', 'builder', '--machine', 'l9b-remote', '--project', 'default']);
    const roleToken = token.split('\n').map(line => line.startsWith('token: ') ? line.slice(7).trim() : '').find(Boolean) ?? '';
    assert(roleToken);
    const foreign = await fetch(new URL('/v1/domain-templates/ops/activate?project=default', world.url), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + roleToken, Origin: world.url, 'Idempotency-Key': 'l9b-role-token' },
      body: JSON.stringify({ roles: 'none', params: {} }),
    });
    const foreignBody = await foreign.json();
    assert.equal(foreign.status, 403, JSON.stringify(foreignBody));
    assert.equal(foreignBody.error.code, 'wrong_credential');
    const ops = await fetch(new URL('/v1/domain-templates/ops/activate?project=default', world.url), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Cookie: 'hboard_ui=' + secret, Origin: world.url, 'Idempotency-Key': 'l9b-ops-activate' },
      body: JSON.stringify({ roles: 'all', params: {} }),
    });
    assert.equal(ops.status, 200, await ops.clone().text());
    const removed = await fetch(new URL('/v1/domain-templates/ops/deactivate?project=default', world.url), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Cookie: 'hboard_ui=' + secret, Origin: world.url, 'Idempotency-Key': 'l9b-ops-remove' },
      body: '{}',
    });
    const removedBody = await removed.json();
    assert.equal(removed.status, 200, JSON.stringify(removedBody));
    assert.equal(removedBody.restart_required, true);
    assert.equal(removedBody.restart_command, undefined);
    assert(Array.isArray(removedBody.kept));
    console.log({ realDaemon: 'catalogue, preview, activate, domain_in_use, 403, deactivate' });
  } finally {
    await server.close();
  }
});
