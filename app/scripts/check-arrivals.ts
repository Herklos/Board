import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

// U7-1: 40 live arrivals and the request rate of the two inbox reads.
const arrivals = 40;
await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Arrival fixture'));
    const calls: { at: number; path: string }[] = [];
    page.on('request', request => {
      const url = new URL(request.url());
      if (url.pathname === '/v1/events' || url.pathname === '/v1/needs-you') {
        calls.push({ at: Date.now(), path: url.pathname });
      }
    });
    await page.goto(world.url + '/app/', { timeout: 30_000 });
    const list = page.getByTestId('inbox-list');
    await list.waitFor();
    const quietFrom = Date.now();
    await Bun.sleep(45_000);
    const quietTo = Date.now();
    const delays: number[] = [];
    const burstFrom = Date.now();
    for (let i = 0; i < arrivals; i++) {
      const { record_id } = (await world.owner('/v1/records', {
        title: 'Arrival probe ' + i, criterion: 'Measure the poll', workflow: 'world-review',
      })).result;
      const { step_id } = await world.agent('claim_next', { record_id });
      const { approval_id } = await world.agent('request_approval', { step_id, summary: 'Arrival probe ' + i });
      const started = Date.now();
      const seen = await list.getByTestId('inbox-approval:' + approval_id).waitFor({ timeout: 12_000 })
        .then(() => true, () => false);
      const latencyMs = Date.now() - started;
      if (seen) delays.push(latencyMs);
      console.log(JSON.stringify({ kind: 'arrival', i, seen, latencyMs }));
    }
    const burstTo = Date.now();
    const rate = (from: number, to: number, path: string) => {
      const count = calls.filter(call => call.path === path && call.at >= from && call.at < to).length;
      return Math.round(count * 60_000 / (to - from));
    };
    const eventTimes = calls.filter(call => call.path === '/v1/events' && call.at >= quietFrom && call.at < quietTo)
      .map(call => call.at);
    const gaps = eventTimes.slice(1).map((at, index) => at - eventTimes[index]);
    const sorted = delays.toSorted((a, b) => a - b);
    console.log(JSON.stringify({
      kind: 'summary',
      arrivals: delays.length,
      missed: arrivals - delays.length,
      delays: sorted.length ? {
        min: sorted[0],
        median: sorted[Math.floor(sorted.length / 2)],
        max: sorted.at(-1),
        over5Seconds: sorted.filter(n => n > 5_000).length,
      } : null,
      quietRpm: { events: rate(quietFrom, quietTo, '/v1/events'), needsYou: rate(quietFrom, quietTo, '/v1/needs-you') },
      burstRpm: { events: rate(burstFrom, burstTo, '/v1/events'), needsYou: rate(burstFrom, burstTo, '/v1/needs-you') },
      quietEventGapMs: gaps.length ? { min: Math.min(...gaps), max: Math.max(...gaps) } : null,
    }));
    assert.equal(delays.length, arrivals, 'An arrival never appeared');
  } finally {
    await browser.close();
  }
});
