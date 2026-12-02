import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

const worlds = ['crowded', 'overnight'] as const;
for (const name of worlds) {
  await withWorld(name, async world => {
    const dir = join(import.meta.dir, '../.work/z9');
    await mkdir(dir, { recursive: true });
    const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
    try {
      const context = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
      const setup = await context.newPage();
      await pairForTest(setup, world.pairLink('Speed fixture'));
      await setup.close();
      await context.addInitScript(() => {
        const captured: { paints: PerformanceEntry[]; tasks: PerformanceEntry[] } = { paints: [], tasks: [] };
        Object.assign(window, { __z9: captured });
        for (const [type, sink] of [['paint', captured.paints], ['longtask', captured.tasks]] as const) {
          new PerformanceObserver(entries => sink.push(...entries.getEntries())).observe({ type, buffered: true });
        }
        document.addEventListener('click', () => {
          if (performance.getEntriesByName('z9-tap').length === 0) performance.mark('z9-tap');
          const record = new MutationObserver(() => {
            if (document.querySelector('[data-testid="inbox-detail"] [role=heading]')) {
              performance.mark('z9-feedback');
              record.disconnect();
            }
          });
          record.observe(document.body, { childList: true, subtree: true });
        }, { capture: true });
      });
      const page = await context.newPage();
      const cdp = await context.newCDPSession(page);
      await cdp.send('Emulation.setCPUThrottlingRate', { rate: 4 });
      await cdp.send('Network.enable');
      await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });
      await cdp.send('Network.emulateNetworkConditions', {
        offline: false, latency: 150, downloadThroughput: 200_000, uploadThroughput: 93_750, connectionType: 'cellular3g',
      });
      await page.goto(world.url + '/app/', { timeout: 30_000 });
      const first = page.getByTestId('inbox-list').getByRole('link').first();
      await first.waitFor({ timeout: 25_000 });
      const usable = await page.evaluate(() => performance.now());
      const paint = await page.evaluate(() => performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? null);
      const reads = await page.evaluate(() => performance.getEntriesByType('resource')
        .filter(entry => entry.name.includes('/v1/status') || entry.name.includes('/v1/needs-you'))
        .map(entry => ({ path: new URL(entry.name).pathname, start: Math.round(entry.startTime), end: Math.round(entry.responseEnd) })));
      await first.tap();
      await page.getByTestId('inbox-detail').getByRole('heading').waitFor({ timeout: 25_000 });
      const timings = await page.evaluate(() => {
        type Captured = { __z9: { tasks: PerformanceEntry[] } };
        const { tasks } = (window as unknown as Captured).__z9;
        const tap = performance.getEntriesByName('z9-tap')[0]?.startTime;
        const feedback = performance.getEntriesByName('z9-feedback')[0]?.startTime;
        return { tapToFeedbackMs: tap !== undefined && feedback !== undefined ? feedback - tap : null,
          longestTaskAtTapMs: Math.max(0, ...tasks.filter(task => tap !== undefined && task.startTime + task.duration >= tap).map(task => task.duration)),
          longestTaskMs: Math.max(0, ...tasks.map(task => task.duration)) };
      });
      await page.getByRole('link', { name: 'Back to Needs you', exact: true }).click();
      await first.waitFor({ timeout: 25_000 });
      const frames = await page.evaluate(() => new Promise<number[]>(resolve => {
        const times: number[] = [];
        const start = performance.now();
        function frame(now: number) {
          if (times.length) {
            scrollTo(0, (now - start) * 2);
          }
          times.push(now);
          if (now - start < 1000) requestAnimationFrame(frame);
          else resolve(times.slice(1).map((time, index) => time - times[index]));
        }
        requestAnimationFrame(frame);
      }));
      assert(frames.length > 0);
      await page.screenshot({ path: join(dir, name + '.png') });
      console.log(JSON.stringify({ world: name, firstContentMs: paint, usableMs: usable, reads, ...timings,
        scrollFrames: frames.length, longestFrameMs: Math.max(...frames), cpuSlowdown: 4,
        network: { latencyMs: 150, downBytesPerSecond: 200000, upBytesPerSecond: 93750 } }));
    } finally {
      await browser.close();
    }
  });
}
