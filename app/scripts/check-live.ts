import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

const duration = Number(process.argv[2] ?? 1200);
assert(Number.isInteger(duration) && duration > 0 && duration <= 1200);
await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  const dir = join(import.meta.dir, '../.work/z5');
  await mkdir(dir, { recursive: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Live updates fixture'));
    const comparison = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const plainInbox = await comparison.newPage();
    await pairForTest(plainInbox, world.pairLink('Inbox-only fixture'));
    await plainInbox.getByTestId('inbox-list').waitFor();
    const hidden = await context.newPage();
    let hiddenPolls = 0;
    hidden.on('request', request => {
      if (new URL(request.url()).pathname === '/v1/events') hiddenPolls++;
    });
    await hidden.goto(world.url + '/app/');
    await hidden.getByTestId('inbox-list').waitFor();
    await page.bringToFront();
    const hiddenStart = hiddenPolls;
    const visibilityAtStart = await hidden.evaluate(() => document.visibilityState);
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
    const seenSeq = new Set<number>();
    let repeatedSeq = 0;
    let invalidSeq = 0;
    let resumeWithoutReplay = true;
    const batches: Promise<void>[] = [];
    let lastCursor: number | undefined;
    page.on('response', response => {
      const url = new URL(response.url());
      if (url.pathname !== '/v1/events' || !response.ok()) return;
      batches.push((async () => {
        const since = Number(url.searchParams.get('since'));
        const data = await response.json();
        if (lastCursor !== undefined && since < lastCursor) resumeWithoutReplay = false;
        lastCursor = Math.max(lastCursor ?? 0, since);
        for (const event of data.events ?? []) {
          if (seenSeq.has(event.seq)) repeatedSeq++;
          if (event.seq <= since) invalidSeq++;
          seenSeq.add(event.seq);
        }
      })().catch(() => undefined));
    });
    await page.evaluate(() => scrollTo(0, 480));
    const startingScroll = await page.evaluate(() => scrollY);
    const callsPlain: number[] = [];
    plainInbox.on('request', request => {
      if (new URL(request.url()).pathname.startsWith('/v1/')) callsPlain.push(Date.now());
    });
    const detailCdp = await context.newCDPSession(page);
    const listCdp = await comparison.newCDPSession(plainInbox);
    const sample = async (label: string) => {
      const measure = async (scope: 'detail' | 'inbox', cdp: typeof detailCdp, at: number[]) => {
        await cdp.send('HeapProfiler.collectGarbage');
        const heap = (await cdp.send('Runtime.getHeapUsage')).usedSize;
        const nodes = (await cdp.send('Memory.getDOMCounters')).nodes;
        const rpm = at.filter(time => time >= Date.now() - 60_000).length;
        const result = { kind: 'sample', label, scope, heap, nodes, requestsInLastMinute: rpm };
        console.log(JSON.stringify(result));
        return result;
      };
      return { detail: await measure('detail', detailCdp, requests.map(r => r.at)),
        inbox: await measure('inbox', listCdp, callsPlain) };
    };
    const before = await sample('start');
    const delays: number[] = [];
    console.log(JSON.stringify({ kind: 'viewport', startingScroll, visibilityAtStart }));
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
      const latencyMs = Date.now() - started;
      if (observed) delays.push(latencyMs);
      const out = { kind: 'tick', tick, observed, latencyMs, draftIntact: noteValue === draft,
        focused, stable, priorScroll, scroll, recentEvents: requests.filter(r => r.path === '/v1/events').slice(-2).map(r => r.cursor) };
      console.log(JSON.stringify(out));
      if (!focused || noteValue !== draft || !observed) await page.screenshot({ path: join(dir, 'failure.png') });
      if (tick % 30 === 0) await sample('tick-' + tick);
      await Bun.sleep(Math.max(100, 5000 - (Date.now() - started)));
    }
    const after = await sample('end');
    const hiddenAtEnd = await hidden.evaluate(() => document.visibilityState);
    const hiddenBeforeShow = hiddenPolls - hiddenStart;
    await hidden.bringToFront();
    const caughtUp = previous ? await hidden.getByTestId('inbox-approval:' + previous).waitFor({ timeout: 12_000 })
      .then(() => true, () => false) : false;
    await Promise.all(batches);
    const { events: server } = await world.owner('/v1/events?since=0');
    const min = Math.min(...seenSeq);
    const max = Math.max(...seenSeq);
    const gaps = server.filter((event: { seq: number }) => event.seq >= min && event.seq <= max && !seenSeq.has(event.seq)).length;
    const growth = (scope: 'detail' | 'inbox', metric: 'heap' | 'nodes') =>
      Math.round((after[scope][metric] / before[scope][metric] - 1) * 100);
    const sorted = delays.toSorted((a, b) => a - b);
    console.log(JSON.stringify({ kind: 'delta', seconds: Math.round((Date.now() - start) / 1000), ticks: tick,
      detailHeapPercent: growth('detail', 'heap'), detailNodesPercent: growth('detail', 'nodes'),
      inboxHeapPercent: growth('inbox', 'heap'), inboxNodesPercent: growth('inbox', 'nodes'),
      delays: { min: sorted[0], median: sorted[Math.floor(sorted.length / 2)], max: sorted.at(-1), over5Seconds: sorted.filter(n => n > 5000).length },
      visibilityAtStart, hiddenAtEnd, hiddenBeforeShow, caughtUp,
      cursor: { repeatedSeq, invalidSeq, gaps, nondecreasing: resumeWithoutReplay, observedEvents: seenSeq.size }, errors }));
  } finally {
    await browser.close();
  }
});
