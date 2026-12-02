import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { withWorld } from './world';

const duration = Number(process.argv[2] ?? 1200);
assert(Number.isInteger(duration) && duration > 0 && duration <= 1200);
await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  const dir = join(import.meta.dir, '../.work/z5');
  await mkdir(dir, { recursive: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const url = new URL(world.pairLink('Live updates fixture'));
    const paired = await context.request.post(world.url + '/pair', {
      form: { code: url.searchParams.get('code')! }, headers: { Origin: world.url }, maxRedirects: 0,
    });
    assert.equal(paired.status(), 303);
    const page = await context.newPage();
    const requests: { at: number; path: string; cursor: string | null }[] = [];
    page.on('request', request => {
      const url = new URL(request.url());
      if (url.pathname.startsWith('/v1/')) requests.push({ at: Date.now(), path: url.pathname, cursor: url.searchParams.get('since') });
    });
    const errors: string[] = [];
    page.on('pageerror', error => errors.push(error.name));
    const { approvals } = await world.owner('/v1/needs-you');
    await page.goto(world.url + '/app/needs/' + encodeURIComponent('approval:' + approvals[0].id));
    const detail = page.getByTestId('inbox-detail');
    await detail.getByRole('button', { name: 'Reject', exact: true }).click();
    const note = detail.getByRole('textbox');
    const draft = 'Partly typed review draft 👩🏽‍💻';
    await note.fill(draft);
    await note.focus();
    await note.evaluate(el => el.id = 'z5-focused-note');
    const list = page.getByTestId('inbox-list');
    const cdp = await context.newCDPSession(page);
    const sample = async (label: string) => {
      const heap = (await cdp.send('Runtime.getHeapUsage')).usedSize;
      const nodes = (await cdp.send('Memory.getDOMCounters')).nodes;
      const rpm = requests.filter(r => r.at >= Date.now() - 60_000).length;
      console.log(JSON.stringify({ kind: 'sample', label, heap, nodes, requestsInLastMinute: rpm }));
      return { heap, nodes, rpm };
    };
    const before = await sample('start');
    const start = Date.now();
    let previous: string | undefined;
    let tick = 0;
    while (Date.now() - start < duration * 1000) {
      const priorOrder = await list.getByRole('link').evaluateAll(nodes => nodes.map(n => n.getAttribute('data-testid')));
      const priorScroll = await page.evaluate(() => scrollY);
      if (previous) {
        const item = (await world.owner('/v1/needs-you')).approvals.find((row: { id: string }) => row.id === previous);
        if (item) await world.owner('/v1/approvals/' + encodeURIComponent(item.id) + '/decide',
          { decision: 'approve', summary_hash: item.summary_hash });
      }
      const title = 'Live world tick ' + ++tick;
      const { record_id } = (await world.owner('/v1/records', {
        title, criterion: 'Review the next update', workflow: 'world-review',
      })).result;
      const { step_id } = await world.agent('claim_next', { record_id });
      const { approval_id } = await world.agent('request_approval', { step_id, summary: 'Live browser update' });
      previous = approval_id;
      const started = Date.now();
      const observed = await list.getByTestId('inbox-approval:' + approval_id).waitFor({ timeout: 8500 }).then(() => true, () => false);
      const noteValue = await note.inputValue({ timeout: 3000 }).catch(() => undefined);
      const focused = await page.evaluate(() => document.activeElement?.id === 'z5-focused-note');
      const currentOrder = await list.getByRole('link').evaluateAll(nodes => nodes.map(n => n.getAttribute('data-testid')));
      const oldSet = new Set(priorOrder);
      const newSet = new Set(currentOrder);
      const stable = JSON.stringify(priorOrder.filter(key => newSet.has(key))) ===
        JSON.stringify(currentOrder.filter(key => oldSet.has(key)));
      const scroll = await page.evaluate(() => scrollY);
      const out = { kind: 'tick', tick, observed, latencyMs: Date.now() - started, draftIntact: noteValue === draft,
        focused, stable, priorScroll, scroll, recentEvents: requests.filter(r => r.path === '/v1/events').slice(-2).map(r => r.cursor) };
      console.log(JSON.stringify(out));
      if (!focused || noteValue !== draft || !observed) await page.screenshot({ path: join(dir, 'failure.png') });
      await Bun.sleep(Math.max(100, 5000 - (Date.now() - started)));
    }
    const after = await sample('end');
    console.log(JSON.stringify({ kind: 'delta', seconds: Math.round((Date.now() - start) / 1000), ticks: tick,
      heapPercent: Math.round((after.heap / before.heap - 1) * 100), nodesPercent: Math.round((after.nodes / before.nodes - 1) * 100), errors }));
  } finally {
    await browser.close();
  }
});
