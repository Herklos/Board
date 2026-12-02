import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

// U-009 bisect: separates growth of the live DOM from growth of the CDP node
// counter (detached nodes retained by JS), per phase: idle polls, item
// changes, filter re-renders, and an open detail view.
await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Retention bisect'));
    await page.getByTestId('inbox-list').waitFor();
    const cdp = await context.newCDPSession(page);
    const sample = async (label: string) => {
      await cdp.send('HeapProfiler.collectGarbage');
      const heap = (await cdp.send('Runtime.getHeapUsage')).usedSize;
      const counters = await cdp.send('Memory.getDOMCounters');
      const live = await page.evaluate(() => document.getElementsByTagName('*').length);
      const out = { label, heap, cdpNodes: counters.nodes, liveNodes: live,
        listeners: await page.evaluate(() => (window as unknown as { __z9?: unknown }).__z9 === undefined ? -1 : -1) };
      console.log(JSON.stringify({ label, heap, cdpNodes: counters.nodes, liveNodes: live }));
      return out;
    };

    const idleStart = await sample('idle-start');
    await Bun.sleep(60_000);
    const idleEnd = await sample('idle-end');

    const changeStart = await sample('change-start');
    for (let i = 0; i < 10; i++) {
      const { record_id } = (await world.owner('/v1/records', {
        title: 'Retention probe ' + i, criterion: 'Measure growth', workflow: 'world-review',
      })).result;
      const { step_id } = await world.agent('claim_next', { record_id });
      const { approval_id } = await world.agent('request_approval', { step_id, summary: 'Retention probe ' + i });
      await page.getByTestId('inbox-approval:' + approval_id).waitFor({ timeout: 9000 });
      await world.owner('/v1/approvals/' + encodeURIComponent(approval_id) + '/decide',
        { decision: 'approve', summary_hash: (await world.owner('/v1/needs-you')).approvals.find((row: { id: string }) => row.id === approval_id)?.summary_hash ?? '' });
    }
    const changeEnd = await sample('change-end');

    const filterStart = await sample('filter-start');
    for (const testId of ['filter-approvals', 'filter-holds', 'filter-all', 'filter-approvals', 'filter-all']) {
      await page.getByTestId(testId).click();
      await Bun.sleep(700);
    }
    const filterEnd = await sample('filter-end');

    const { approvals } = await world.owner('/v1/needs-you');
    await page.getByTestId('inbox-approval:' + approvals[0].id).click();
    await page.getByTestId('inbox-detail').waitFor();
    const detailStart = await sample('detail-start');
    for (let i = 0; i < 10; i++) {
      const { record_id } = (await world.owner('/v1/records', {
        title: 'Detail probe ' + i, criterion: 'Measure detail growth', workflow: 'world-review',
      })).result;
      const { step_id } = await world.agent('claim_next', { record_id });
      const { approval_id } = await world.agent('request_approval', { step_id, summary: 'Detail probe ' + i });
      await page.getByTestId('inbox-approval:' + approval_id).waitFor({ timeout: 9000 });
      await world.owner('/v1/approvals/' + encodeURIComponent(approval_id) + '/decide',
        { decision: 'approve', summary_hash: (await world.owner('/v1/needs-you')).approvals.find((row: { id: string }) => row.id === approval_id)?.summary_hash ?? '' });
    }
    const detailEnd = await sample('detail-end');

    const pct = (end: number, start: number) => Math.round((end / start - 1) * 100);
    console.log(JSON.stringify({ kind: 'delta',
      idleMinutes: { cdpNodes: pct(idleEnd.cdpNodes, idleStart.cdpNodes), liveNodes: pct(idleEnd.liveNodes, idleStart.liveNodes), heap: pct(idleEnd.heap, idleStart.heap) },
      tenChanges: { cdpNodes: pct(changeEnd.cdpNodes, changeStart.cdpNodes), liveNodes: pct(changeEnd.liveNodes, changeStart.liveNodes), heap: pct(changeEnd.heap, changeStart.heap) },
      fiveFilterToggles: { cdpNodes: pct(filterEnd.cdpNodes, filterStart.cdpNodes), liveNodes: pct(filterEnd.liveNodes, filterStart.liveNodes), heap: pct(filterEnd.heap, filterStart.heap) },
      detailPlusTenChanges: { cdpNodes: pct(detailEnd.cdpNodes, detailStart.cdpNodes), liveNodes: pct(detailEnd.liveNodes, detailStart.liveNodes), heap: pct(detailEnd.heap, detailStart.heap) } }));
  } finally {
    await browser.close();
  }
});
