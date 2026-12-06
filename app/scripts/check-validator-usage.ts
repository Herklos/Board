import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { withWorld } from './world';

const keys = ['verdicts', 'accepted_then_owner_rejected', 'reversals'];
const endpoint = '/v1/domains/validator-metrics?project=default&domain=';
const fixtureDomain = 'product';
await withWorld('solo-day', async world => {
  console.log({ daemonPid: world.daemonPid, httpPort: new URL(world.url).port });
  const git = Bun.spawnSync(['git', 'rev-parse', 'HEAD'], { cwd: join(world.folder, 'default') });
  assert.equal(git.exitCode, 0);
  const commit = git.stdout.toString().trim();
  for (const domain of ['code', fixtureDomain]) {
    const builder = await world.joinRole('builder', 'implementation', 'default', `usage-builder-${domain}`,
      { domain, model: 'claude-sonnet' });
    const reviewer = await world.joinRole('reviewer', 'implementation', 'default', `usage-reviewer-${domain}`, { domain });
    const { result: { record_id } } = await world.owner('/v1/records', {
      title: 'Usage fixture', criterion: 'Fixture evidence', workflow: 'world-verified-gate', domains: [domain],
    });
    for (const decision of domain === fixtureDomain ? ['reject', 'accept'] : ['accept']) {
      const work = await builder('claim_next', { record_id });
      await builder('submit', { step_id: work.step_id, commit, evidence: 'Fixture evidence' });
      const check = await reviewer('claim_next', { record_id });
      await reviewer('verify', { step_id: check.step_id, decision, failing_clause: 'Fixture evidence' });
    }
    const { approvals } = await world.owner('/v1/needs-you');
    const gate = approvals.find((row: { record?: { id: string } }) => row.record?.id === record_id);
    assert(gate);
    await world.owner(`/v1/approvals/${encodeURIComponent(gate.id)}/decide`, {
      decision: 'decline', summary_hash: gate.summary_hash, note: 'Fixture decline',
    });
  }

  const server = await chromium.launchServer({ executablePath: process.env.CHROME, headless: true });
  try {
    console.log({ chromePid: server.process().pid, controlPort: new URL(server.wsEndpoint()).port });
    const browser = await chromium.connect(server.wsEndpoint());
    const context = await browser.newContext();
    await context.addCookies([{ name: 'hboard_ui', url: world.url,
      value: (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim() }]);
    const page = await context.newPage();
    page.setDefaultTimeout(7500);
    const methods = new Set<string>();
    page.on('request', request => {
      if (request.url().startsWith(world.url + '/')) methods.add(request.method());
    });
    const open = (domain: string) => page.goto(`${world.url}/app/domains/${encodeURIComponent(domain)}/usage?project=default`);
    const compare = async (counts: Record<string, number>) => {
      for (const key of keys) {
        const metric = page.getByTestId(`validator-${key}`);
        await metric.waitFor();
        assert.equal(await metric.textContent(), String(counts[key]), key);
      }
    };
    try {
      await page.goto(`${world.url}/app/domains/code?project=default`);
      await page.getByRole('link', { name: 'Usage', exact: true }).click();
      await page.getByTestId('validator-verdicts').waitFor();
      for (const label of ['Verdicts', 'Accepted then owner rejected', 'D9 reversals']) {
        await page.getByText(label, { exact: true }).waitFor();
      }
      for (const help of ['Only recorded verify decisions', 'The decline date is used', 'UTC rejection date']) {
        await page.getByText(help, { exact: false }).waitFor();
      }
      for (const domain of ['code', fixtureDomain]) {
        const api = await world.owner(endpoint + domain);
        const cli = JSON.parse(world.command(['validator-metrics', '--domain', domain, '--project', 'default', '--url', world.url]));
        assert.deepEqual(cli, api);
        assert(api.totals.counts.verdicts > 0);
        if (domain === fixtureDomain) {
          assert.equal(api.totals.counts.reversals, 1);
          assert.equal(api.totals.counts.accepted_then_owner_rejected, 1);
        }
        await open(domain);
        await compare(api.totals.counts);
        const today = api.days.at(-1);
        const link = page.getByRole('link', { name: today.date, exact: true });
        await link.focus();
        await page.keyboard.press('Enter');
        await page.waitForURL(`**&period=${today.date}`);
        await compare(today.metrics.counts);
        await page.reload();
        await compare(today.metrics.counts);
        const empty = api.days[0];
        await page.getByRole('link', { name: empty.date, exact: true }).click();
        await page.getByText('No verification verdicts were recorded for this period.').waitFor();
        await compare(empty.metrics.counts);
        console.log({ domain, totals: Object.fromEntries(keys.map(key => [key, api.totals.counts[key]])) });
      }
      const domainNav = page.getByRole('navigation', { name: 'Domains', exact: true });
      await domainNav.getByRole('link', { name: 'code', exact: true }).focus();
      await page.keyboard.press('Enter');
      await page.waitForURL(/\/domains\/code\/usage\?.*&period=\d{4}-\d{2}-\d{2}$/);
      const hostile = '<img src=x onerror="window.usageCanary=1">\n' + 'x'.repeat(180);
      await page.route(/\/v1\/domains\?/, route => route.fulfill({ json: { domains: [{ name: hostile }] } }));
      await open('code');
      const domains = page.getByRole('navigation', { name: 'Domains', exact: true });
      await domains.getByRole('link').waitFor();
      assert.equal(await domains.getByRole('link').textContent(), hostile);
      assert.equal(await domains.locator('img').count(), 0);
      const href = await domains.getByRole('link').getAttribute('href');
      assert(href);
      assert.equal(decodeURIComponent(new URL(href, world.url).pathname.split('/').at(-2)!), hostile);
      await open('absent');
      await page.getByText('This domain could not be found.').waitFor();
      await page.route(/\/v1\/domains\/validator-metrics\?/, route => route.fulfill({ status: 503 }));
      await open('code');
      await page.getByText('Validator metrics are unavailable.', { exact: false }).waitFor();
    } finally {
      console.log({ observedHttpMethods: [...methods].sort() });
      assert.deepEqual([...methods], ['GET']);
    }
  } finally {
    await server.close();
  }
}, false, { configure: async folder => {
  const path = join(folder, 'default/.hboard/domains.yaml');
  const { domains: { code } } = Bun.YAML.parse(await Bun.file(path).text()) as { domains: { code: object } };
  await Bun.write(path, JSON.stringify({ default_domain: 'code', domains: { code, [fixtureDomain]: code } }));
} });
