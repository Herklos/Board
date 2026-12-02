import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

// Z5 hidden-tab check. Headless Chrome keeps background tabs "visible", so the
// lifecycle state is forced through CDP to observe the visibility-gated polls.
await withWorld('overnight', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Hidden tab fixture'));
    await page.getByTestId('inbox-list').waitFor();
    let polls = 0;
    page.on('request', request => {
      if (new URL(request.url()).pathname === '/v1/events') polls++;
    });
    const cdp = await context.newCDPSession(page);
    const visiblePolls = polls;
    await Bun.sleep(12_000);
    const visibleWindow = polls - visiblePolls;
    const stateBefore = await page.evaluate(() => document.visibilityState);

    await cdp.send('Page.setWebLifecycleState', { state: 'frozen' });
    const stateHidden = await page.evaluate(() => document.visibilityState);
    const hiddenStart = polls;
    await Bun.sleep(30_000);
    const hiddenWindow = polls - hiddenStart;

    await cdp.send('Page.setWebLifecycleState', { state: 'active' });
    const stateActive = await page.evaluate(() => document.visibilityState);
    const { record_id } = (await world.owner('/v1/records', {
      title: 'Hidden tab catch-up', criterion: 'Arrives while hidden', workflow: 'world-review',
    })).result;
    const { step_id } = await world.agent('claim_next', { record_id });
    const { approval_id } = await world.agent('request_approval', { step_id, summary: 'Catch-up probe' });
    const caughtUp = await page.getByTestId('inbox-approval:' + approval_id).waitFor({ timeout: 15_000 })
      .then(() => true, () => false);
    await Bun.sleep(12_000);
    const activeWindow = polls - hiddenStart - hiddenWindow;
    console.log(JSON.stringify({ stateBefore, stateHidden, stateActive,
      visiblePollsIn12s: visibleWindow, hiddenPollsIn30s: hiddenWindow, activePollsAfterResume: activeWindow,
      caughtUpWhileResuming: caughtUp }));
    if (stateHidden === 'hidden') {
      assert.equal(hiddenWindow, 0, 'A hidden tab must not poll /v1/events');
      assert(caughtUp, 'The inbox must catch up when the tab is active again');
      assert(activeWindow > 0, 'Polling must resume when the tab is active again');
    } else {
      console.log('NOT VERIFIED: headless Chrome keeps visibilityState "visible" even in the frozen lifecycle state; the visibility gate could not be exercised here.');
    }
  } finally {
    await browser.close();
  }
});
