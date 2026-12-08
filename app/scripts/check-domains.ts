import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { withWorld } from './world';

const hostile = '<img src="/domain-canary" onerror="alert(1)">' + 'Unbroken'.repeat(35);
const names = ['code', 'product'];
const catalogKeys = {
  open: 'items_open', approvals: 'waiting_approvals', sessions: 'sessions_live',
  total: 'items_total', papercuts: 'papercuts_open',
};
const query = (domain: string) => new URLSearchParams({ project: 'default', domain });
await withWorld('empty', async world => {
  console.log({ daemonPid: world.daemonPid, httpPort: new URL(world.url).port });
  const file = (domain: string, title: string, kind = 'task') => world.owner('/v1/records', {
    kind, title, criterion: 'Fixture evidence',
    workflow: kind === 'task' ? (domain === 'product' ? 'world-gate' : 'world-review') : 'roadmap-change',
    domains: [domain],
  });
  const hostileTask = hostile.slice(0, 115);
  const { result: { record_id } } = await file('code', hostileTask);
  const call = await world.joinRole('builder', 'implementation', 'default', 'domains-fixture', { domain: 'code' });
  assert((await call('claim_next', { record_id })).step_id);
  await file('code', 'Code checkpoint', 'milestone');
  const { result: product } = await file('product', 'Product fixture');
  const productCall = await world.joinRole('builder', 'implementation', 'default', 'domains-product-fixture', { domain: 'product' });
  const { step_id } = await productCall('claim_next', { record_id: product.record_id });
  assert(step_id);
  const commit = Bun.spawnSync(['git', 'rev-parse', 'HEAD'], { cwd: join(world.folder, 'default') });
  assert.equal(commit.exitCode, 0);
  await productCall('submit', { step_id, commit: commit.stdout.toString().trim(), evidence: 'Fixture evidence' });
  for (const kind of ['decision', 'goal', 'memory']) {
    await world.owner('/v1/documents', {
      kind, body: 'Fixture body', fields: { title: `Product ${kind}` }, domains: ['product'],
    });
  }
  const { result: memory } = await world.owner('/v1/documents', {
    kind: 'memory', body: 'Approved fixture body', fields: { title: 'Approved note' }, domains: ['product'],
  });
  const review = await world.joinRole('critic', 'design', 'default', 'domains-memory-fixture', { domain: 'product' });
  const memoryClaim = await review('claim_next', { record_id: memory.record_id });
  assert(memoryClaim.step_id);
  await review('verify', { step_id: memoryClaim.step_id, decision: 'accept', note: 'Fixture review' });
  const { approvals } = await world.owner(`/v1/needs-you?${query('product')}`);
  const gate = approvals.find((approval: { record?: { id: string } }) => approval.record?.id === memory.record_id);
  assert(gate);
  await world.owner(`/v1/approvals/${encodeURIComponent(gate.id)}/decide`, {
    decision: 'approve', summary_hash: gate.summary_hash,
  });
  const { domains } = await world.owner('/v1/domains?project=default');
  assert.deepEqual(domains.map((row: { name: string }) => row.name), names);
  assert(domains.every((row: { items_open: number }) => row.items_open > 0));
  assert.equal(domains[0].sessions_live, 1);
  assert(domains[1].waiting_approvals > 0);
  const server = await chromium.launchServer({ executablePath: process.env.CHROME, headless: true });
  const methods = new Set<string>();
  const reads = new Set<string>();
    const inboxRequests: string[] = [];
  try {
    console.log({ chromePid: server.process().pid, controlPort: new URL(server.wsEndpoint()).port });
    const browser = await chromium.connect(server.wsEndpoint());
    const context = await browser.newContext();
    await context.addCookies([{ name: 'hboard_ui', url: world.url,
      value: (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim() }]);
    const page = await context.newPage();
    page.setDefaultTimeout(7500);
    let dialogs = 0, canaryRequests = 0;
    page.on('dialog', async dialog => { dialogs++; await dialog.dismiss(); });
    page.on('request', request => {
      const url = new URL(request.url());
      if (url.origin !== world.url) return;
      methods.add(request.method());
      if (url.pathname.startsWith('/v1/')) reads.add(url.pathname + url.search);
      if (url.pathname === '/v1/needs-you') inboxRequests.push(url.search);
      if (url.pathname === '/domain-canary') canaryRequests++;
    });
    const open = (path = '') => page.goto(`${world.url}/app/domains${path}?project=default`);
    const noOverflow = async () => {
      const size = await page.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
      assert(size[0] <= size[1], `${page.url()}: page width ${size[0]} > ${size[1]}`);
    };
    const count = async (key: string, value: number) => {
      const metric = page.getByTestId(`domain-count-${key}`);
      await metric.waitFor();
      assert.equal(await metric.textContent(), String(value), key);
    };
    for (const width of [320, 768, 1280]) {
      await page.setViewportSize({ width, height: 900 });
      await open();
      await page.getByRole('heading', { name: 'Domains', exact: true }).waitFor();
      assert.equal(await page.getByTestId(/^domain-card-/).count(), 2);
      await noOverflow();
      for (const domain of domains) {
        await open();
        const card = page.getByRole('link', { name: domain.title, exact: true });
        await card.waitFor();
        assert.equal(await card.evaluate(node => (node as HTMLElement).tabIndex), 0);
        assert.match((await card.getAttribute('href')) ?? '', new RegExp(`/domains/${domain.name}\\?project=default$`));
        await card.focus();
        await page.keyboard.press('Enter');
        await page.waitForURL(`**/domains/${domain.name}?project=default`);
        await page.getByRole('heading', { name: domain.title, exact: true }).waitFor();
        for (const [key, field] of Object.entries(catalogKeys)) await count(key, domain[field]);
        if (domain.name === 'product') await page.getByText('Product fixture', { exact: true }).waitFor();
        const api = await world.owner(`/v1/domains/usage?${query(domain.name)}`);
        const cli = JSON.parse(world.command(['usage', '--domain', domain.name, '--project', 'default', '--url', world.url]));
        assert.deepEqual(cli, api);
        const totals = { calls: 0, tokens: 0, runs: 0 };
        for (const day of Object.values(api.days) as { runs: number; roles: Record<string, {
          calls: number; tokens_input: number; tokens_output: number;
        }> }[]) {
          totals.runs += day.runs;
          for (const role of Object.values(day.roles)) {
            totals.calls += role.calls;
            totals.tokens += role.tokens_input + role.tokens_output;
          }
        }
        assert(totals.runs > 0);
        if (domain.name === 'code') assert(totals.calls > 0);
        for (const [key, value] of Object.entries(totals)) await count(key, value);
        await noOverflow();
        for (const [section, text] of [
          ['Tasks', domain.name === 'code' ? hostileTask : 'Product fixture'],
          ['Roadmap', domain.name === 'code' ? 'Code checkpoint' : 'No roadmap items in this domain yet.'],
          ['Decisions', domain.name === 'code' ? 'No decisions for this domain yet.' : 'Product decision'],
          ['Goals', domain.name === 'code' ? 'No goals for this domain yet.' : 'Product goal'],
          ['Memory', domain.name === 'code' ? 'No memory notes for this domain yet.' : 'Approved note'],
          ['Config', 'Configuration'],
        ]) {
          const nav = page.getByRole('navigation', { name: 'Domain sections' });
          const link = nav.getByRole('link', { name: section, exact: true });
          await link.focus();
          await page.keyboard.press('Enter');
          await page.waitForURL(`**/domains/${domain.name}/${section.toLowerCase()}?project=default`);
          await page.getByText(text, { exact: true }).waitFor();
          assert.equal(await link.getAttribute('aria-current'), 'page');
          if (section === 'Tasks') {
            assert.equal(await page.getByText(domain.name === 'code' ? 'Product fixture' : hostileTask, { exact: true }).count(), 0);
            await page.reload();
            await page.getByText(text, { exact: true }).waitFor();
          }
          if (section === 'Memory') assert.equal(await page.getByText('Product memory', { exact: true }).count(), 0);
          await noOverflow();
        }
      }
      console.log({ width, domains: names, comparison: 'catalog UI/API and usage UI/API/CLI' });
    }
    await open('/unknown/tasks');
    await page.getByText('This domain could not be found.').waitFor();
    const boardFailure = '**/v1/board?project=default&domain=code';
    await page.route(boardFailure, route => route.fulfill({ status: 503, json: { ok: false } }));
    await open('/code/tasks');
    await page.getByText('Some domain data is unavailable.').waitFor();
    await page.unroute(boardFailure);
    await page.getByRole('button', { name: 'Retry', exact: true }).click();
    await page.getByText(hostileTask, { exact: true }).waitFor();

    await file('code', 'Code phase', 'phase');
    await file('code', 'Code epic', 'epic');
    const filter = page.getByRole('combobox', { name: 'Domain', exact: true });
    const filteredPath = (screen: string, domain: string) =>
      `/app/${screen}?project=default${domain ? `&domain=${domain}` : ''}`;
    const visit = async (screen: string, domain: string) => {
      await page.goto(world.url + filteredPath(screen, domain));
      await filter.locator('option[value="code"]').waitFor({ state: 'attached' });
      assert.equal(await filter.inputValue(), domain);
    };
    for (const width of [320, 768, 1280]) {
      await page.setViewportSize({ width, height: 900 });
      await visit('board', '');
      const layout = await page.getByTestId('domain-filter').evaluate(select => {
        const project = document.querySelector('[data-testid="project"]')!;
        const nav = document.querySelector('[role="navigation"][aria-label="Main"]')!;
        const content = document.querySelector('#page-content')!;
        const bounds = (element: Element) => {
          const { x, y, width, height } = element.getBoundingClientRect();
          return { x, y, width, height };
        };
        return {
          count: document.querySelectorAll('[data-testid="domain-filter"]').length,
          label: select.previousElementSibling?.textContent,
          inContent: content.contains(select),
          belowProject: project.parentElement?.nextElementSibling === select.parentElement,
          project: bounds(project),
          domain: bounds(select),
          nav: bounds(nav),
        };
      });
      assert.equal(layout.count, 1);
      assert.equal(layout.label, 'Domain');
      assert.equal(layout.inContent, width < 1024);
      assert.equal(layout.belowProject, width >= 1024);
      if (width >= 1024) assert.equal(layout.project.x, layout.domain.x);
      console.log({ width, layout });
      for (const domain of ['', ...names]) {
        const params = new URLSearchParams({ project: 'default', ...(domain && { domain }) });
        const [board, roadmap, inbox] = await Promise.all(['board', 'roadmap', 'needs-you'].map(
          endpoint => world.owner(`/v1/${endpoint}?${params}`),
        ));
        await visit('board', domain);
        const groups = page.getByTestId('board-groups');
        await groups.waitFor();
        const labels = await groups.getByRole('heading', { level: 2 }).evaluateAll(
          nodes => nodes.map(node => Number(node.getAttribute('aria-label')?.split(' ').at(-1))),
        );
        assert.equal(labels.reduce((sum, value) => sum + value, 0), board.records.length);
        assert.deepEqual(new Set(await groups.getByTestId(/^board-record-/).evaluateAll(
          nodes => nodes.map(node => node.getAttribute('data-testid')?.slice('board-record-'.length)),
        )), new Set(board.records.map((record: { id: string }) => record.id)));
        await noOverflow();

        await page.getByRole('link', { name: 'Roadmap', exact: true }).click();
        await page.waitForURL(world.url + filteredPath('roadmap', domain));
        await page.getByRole('heading', { name: 'Milestones', exact: true }).waitFor();
        const phases = [...roadmap.now, ...roadmap.next, ...roadmap.later];
        if (phases.length) await page.getByRole('heading', { level: 3 }).first().waitFor();
        assert.equal(await page.getByRole('heading', { level: 3 }).count(), phases.length);
        if (!phases.length) await page.getByText('No phases or epics yet.').waitFor();
        for (const phase of phases) {
          for (const epic of phase.epics) {
            const link = page.locator(`a[href^="/app/board/${encodeURIComponent(epic.id)}?"]`);
            await link.waitFor();
            const counts = (await link.locator('..').textContent()) ?? '';
            assert(counts.includes(`${epic.progress.done}/${epic.progress.total} tasks complete`), counts);
          }
        }
        assert.equal(await filter.inputValue(), domain);
        await noOverflow();

        const total = ['approvals', 'holds', 'questions', 'stuck_sessions']
          .reduce((sum, key) => sum + (inbox[key]?.length ?? 0), 0);
        await page.getByRole('navigation').getByRole('link', { name: /^Needs you(?: \d+)?$/ }).click();
        await page.waitForURL(world.url + filteredPath('', domain));
        for (const [label, expected] of [['All', total], ['Approvals', inbox.approvals.length], ['Holds', inbox.holds.length]]) {
          await page.getByRole('button', { name: `${label} ${expected}`, exact: true }).waitFor();
        }
        const requestStart = inboxRequests.length;
        await page.reload();
        await filter.locator('option[value="code"]').waitFor({ state: 'attached' });
        await page.getByRole('button', { name: `All ${total}`, exact: true }).waitFor();
        assert.equal(await filter.inputValue(), domain);
        const reloaded = inboxRequests.slice(requestStart);
        assert(reloaded.length > 0);
        assert(reloaded.every(search => (new URLSearchParams(search).get('domain') ?? '') === domain));
        await noOverflow();
      }
      console.log({ width, comparison: 'Board, Roadmap and Needs you UI/API, including omitted domain and empty results' });
    }

    await visit('board', '');
    assert.equal(await filter.locator('option[value="code"]').textContent(), hostile);
    await page.getByTestId('project').focus();
    for (let tab = 0; tab < 12 && !(await filter.evaluate(node => document.activeElement === node)); tab++) {
      await page.keyboard.press('Tab');
    }
    assert(await filter.evaluate(node => document.activeElement === node), 'Domain picker is not reachable by Tab');
    await page.keyboard.press('p');
    await page.waitForURL(world.url + filteredPath('board', 'product'));
    await filter.selectOption('');
    await page.waitForURL(world.url + filteredPath('board', ''));
    await visit('roadmap', 'code');
    await page.getByRole('link', { name: 'Releases', exact: true }).click();
    await page.waitForURL(world.url + filteredPath('releases', ''));
    assert.equal(await filter.count(), 0);

    const catalog = '**/v1/domains?project=default';
    const unavailable = (route: { fulfill: (options: { status: number; json: object }) => Promise<void> }) =>
      route.fulfill({ status: 503, json: { ok: false } });
    for (const [screen, endpoint, recovered] of [
      ['board', 'board', hostileTask],
      ['roadmap', 'roadmap', 'Code phase'],
      ['', 'needs-you', 'All 0'],
    ]) {
      await page.goto(world.url + filteredPath(screen, 'unknown'));
      await page.getByText('Unknown domain.', { exact: false }).waitFor();
      assert.equal(await filter.inputValue(), 'unknown');
      await filter.selectOption('');
      await page.waitForURL(world.url + filteredPath(screen, ''));

      const filtered = (url: URL) => url.pathname === `/v1/${endpoint}` && url.searchParams.get('domain') === 'code';
      await page.route(filtered, unavailable);
      await page.route(catalog, unavailable);
      await page.goto(world.url + filteredPath(screen, 'code'));
      await page.getByText('Could not load domains.').waitFor();
      assert.equal(await filter.inputValue(), 'code');
      const retry = page.getByRole('button', { name: 'Retry', exact: true });
      await retry.waitFor();
      await page.unroute(filtered);
      await page.unroute(catalog);
      await page.getByRole('button', { name: 'Retry domains', exact: true }).click();
      await retry.click();
      await page.getByText(recovered, { exact: true }).waitFor();
    }

    assert.equal(dialogs, 0);
    assert.equal(canaryRequests, 0);
    assert.equal(await page.locator('img[src="/domain-canary"]').count(), 0);
    assert.deepEqual([...methods], ['GET']);
    for (const domain of names) {
      assert(reads.has(`/v1/board?project=default&limit=200&domain=${domain}`));
    }
    for (const domain of names) {
      for (const path of ['board', 'roadmap', 'releases', 'domains/usage', 'needs-you']) {
        assert(reads.has(`/v1/${path}?${query(domain)}`), `Missing filtered GET: ${path}, ${domain}`);
      }
      for (const kind of ['decision', 'goal', 'memory']) {
        assert(reads.has(`/v1/documents?${query(domain)}&kind=${kind}`), `Missing filtered GET: ${kind}, ${domain}`);
      }
    }
  } finally {
    console.log({ browserMethods: [...methods], browserReads: [...reads].sort() });
    await server.close();
    assert.throws(() => process.kill(server.process().pid!, 0), { code: 'ESRCH' });
  }
}, false, {
  async configure(folder) {
    await Bun.write(join(folder, 'default/.hboard/domains.yaml'), JSON.stringify({
      default_domain: 'code',
      domains: {
        code: { title: hostile, summary: hostile, ready: hostile, done: hostile, icon: 'code' },
        product: { title: 'Product area', summary: 'Product fixture domain', icon: 'layers' },
      },
    }));
  },
});
