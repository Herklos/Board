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
    assert.equal(dialogs, 0);
    assert.equal(canaryRequests, 0);
    assert.equal(await page.locator('img[src="/domain-canary"]').count(), 0);
    assert.deepEqual([...methods], ['GET']);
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
