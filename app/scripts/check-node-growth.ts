import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

// U-009 screen bisect. Live DOM versus the CDP node counter, with a GC
// before every sample: inbox idle, inbox edits, inbox plus detail, board.
const cycles = Number(process.argv[2] ?? 8);
await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Node growth'));
    await page.goto(world.url + '/app/');
    await page.getByTestId('inbox-list').waitFor();
    const cdp = await context.newCDPSession(page);
    const sample = async (label: string) => {
      await cdp.send('HeapProfiler.collectGarbage');
      const heap = (await cdp.send('Runtime.getHeapUsage')).usedSize;
      const counters = await cdp.send('Memory.getDOMCounters');
      const liveNodes = await page.evaluate(() => document.getElementsByTagName('*').length);
      console.log(JSON.stringify({ label, heap, cdpNodes: counters.nodes, liveNodes }));
      return { heap, cdpNodes: counters.nodes, liveNodes };
    };
    const addAndDecide = async (title: string) => {
      const { record_id } = (await world.owner('/v1/records', {
        title, criterion: 'Measure growth', workflow: 'world-review',
      })).result;
      const { step_id } = await world.agent('claim_next', { record_id });
      const { approval_id } = await world.agent('request_approval', { step_id, summary: title });
      await page.getByTestId('inbox-approval:' + approval_id).waitFor({ timeout: 12_000 });
      const row = (await world.owner('/v1/needs-you')).approvals.find((item: { id: string }) => item.id === approval_id);
      await world.owner('/v1/approvals/' + encodeURIComponent(approval_id) + '/decide',
        { decision: 'approve', summary_hash: row.summary_hash });
      await page.getByTestId('inbox-approval:' + approval_id).waitFor({ state: 'detached', timeout: 12_000 });
    };

    const idleStart = await sample('inbox-idle-start');
    await Bun.sleep(30_000);
    const idleEnd = await sample('inbox-idle-end');

    const listStart = await sample('inbox-edits-start');
    for (let i = 0; i < cycles; i++) {
      await addAndDecide('Inbox probe ' + i);
      await sample('inbox-edit-' + i);
    }
    const listEnd = await sample('inbox-edits-end');

    const { approvals } = await world.owner('/v1/needs-you');
    await page.getByTestId('inbox-approval:' + approvals[0].id).click();
    await page.getByTestId('inbox-detail').waitFor();
    const detailStart = await sample('detail-edits-start');
    for (let i = 0; i < cycles; i++) await addAndDecide('Detail probe ' + i);
    const detailEnd = await sample('detail-edits-end');

    await page.goto(world.url + '/app/board');
    await page.getByTestId('board-groups').waitFor();
    const boardIdleStart = await sample('board-idle-start');
    await Bun.sleep(20_000);
    const boardIdleEnd = await sample('board-idle-end');

    const delta = (end: { cdpNodes: number; liveNodes: number; heap: number }, start: typeof end) => ({
      cdpNodes: end.cdpNodes - start.cdpNodes,
      liveNodes: end.liveNodes - start.liveNodes,
      heap: end.heap - start.heap,
    });
    console.log(JSON.stringify({
      kind: 'delta', cycles,
      inboxIdle: delta(idleEnd, idleStart),
      inboxEdits: delta(listEnd, listStart),
      detailEdits: delta(detailEnd, detailStart),
      boardIdle: delta(boardIdleEnd, boardIdleStart),
    }));
  } finally {
    await browser.close();
  }
});
