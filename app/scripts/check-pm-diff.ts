import assert from 'node:assert/strict';
import type { Browser } from '../.exact/node_modules/playwright-core';
import { hostileDiffLines, planningDiffLines } from './mock-daemon';

// Planning gates (WO-27) carry `pm_diff`. The mock sends it on approval a2 in every world but degraded.
export async function checkPmDiff(browser: Browser, origin: string | URL) {
  for (const world of ['solo-day', 'hostile', 'degraded'] as const) {
    const context = await browser.newContext({
      extraHTTPHeaders: { 'X-HBoard-Fixture-World': world }, reducedMotion: 'reduce',
    });
    try {
      await context.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
      for (const width of [160, 320, 390, 768, 1280]) {
        const page = await context.newPage();
        const requests: string[] = [];
        page.on('request', request => requests.push(request.method() + ' ' + new URL(request.url()).pathname));
        await page.setViewportSize({ width, height: 900 });
        await page.goto(new URL('/app/needs/approval%3Aa2?project=default', origin).href);
        await page.getByRole('heading', { name: /Approve the test plan|Approval 3|^3 /, level: 2 }).first().waitFor();
        const diff = page.getByTestId('pm-diff');
        if (world === 'degraded') {
          assert.equal(await diff.count(), 0, 'A gate without pm_diff must render as before');
          await page.getByRole('button', { name: 'Approve', exact: true }).waitFor();
        } else {
          await diff.waitFor();
          const lines = diff.getByTestId('pm-diff-line');
          const expected = world === 'hostile' ? hostileDiffLines : planningDiffLines;
          assert.equal(await lines.count(), expected.length);
          // Added and removed lines differ by their text marker, not only by colour.
          const marks = await lines.evaluateAll(rows => rows.map(row => row.firstElementChild?.textContent ?? ''));
          assert.deepEqual(marks, expected.map(line => line.startsWith('- ') ? '-' : line.startsWith('+ ') ? '+' : ''));
          const summary = (await diff.getByTestId('pm-diff-summary').innerText()).trim();
          if (world === 'solo-day') assert.equal(summary, '2 lines removed, 3 lines added.');
          assert.match(await diff.innerText(), /plain text/);
          const text = await diff.innerText();
          if (world === 'hostile') {
            // Hostile text is shown, never executed, and wraps inside its own box.
            assert(text.includes('<script>canary diff</script>') && text.includes('<img onerror="canary">'));
            assert(!text.includes('‮'));
            assert.equal(await diff.locator('script, img').count(), 0);
          }
          const box = await diff.getByTestId('pm-diff-lines').boundingBox();
          assert(box && box.x >= 0 && box.x + box.width <= width + 1, 'The diff box overflows at ' + width);
          const inner = await diff.getByTestId('pm-diff-lines').evaluate(el => el.scrollWidth <= el.clientWidth + 1);
          assert(inner, 'A diff line scrolls inside its box at ' + width + 'px');
          const approve = await page.getByRole('button', { name: 'Approve', exact: true }).boundingBox();
          assert(approve && box.y < approve.y, 'The diff must sit above the decision buttons');
          // The two kinds of line also differ by fill; the marker is the part that carries the meaning.
          const fills = await lines.evaluateAll(rows => rows.map(row => getComputedStyle(row).backgroundColor));
          const removedFill = fills[expected.findIndex(line => line.startsWith('- '))];
          const addedFill = fills[expected.findIndex(line => line.startsWith('+ '))];
          assert.notEqual(removedFill, addedFill);
          // Reading the diff makes no write and no extra read of its own.
          assert.deepEqual(requests.filter(item => !item.startsWith('GET ') && !item.includes('/events')), []);
        }
        // An approval with no diff keeps today's view.
        await page.goto(new URL('/app/needs/approval%3Aa0?project=default', origin).href);
        await page.getByRole('button', { name: 'Approve', exact: true }).waitFor();
        assert.equal(await page.getByTestId('pm-diff').count(), 0);
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1),
          world + ' approval overflows at ' + width);
        await page.close();
      }
    } finally {
      await context.close();
    }
  }
  console.log('Planning diff passed at 160, 320, 390, 768 and 1280px (plain, hostile, absent).');
}
