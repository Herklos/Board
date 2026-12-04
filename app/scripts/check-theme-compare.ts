import assert from 'node:assert/strict';
import type { Browser } from '../.exact/node_modules/playwright-core';

// A design document with `proposed.fields.tokens` (WO-27) is previewed beside the approved tokens.
export async function checkThemeCompare(browser: Browser, origin: string | URL) {
  for (const world of ['solo-day', 'hostile'] as const) {
    const context = await browser.newContext({
      extraHTTPHeaders: { 'X-HBoard-Fixture-World': world }, reducedMotion: 'reduce',
    });
    try {
      await context.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
      for (const width of [160, 320, 390, 768, 1280]) {
        const page = await context.newPage();
        const requests: string[] = [];
        const violations: string[] = [];
        page.on('pageerror', error => violations.push(error.message));
        await page.setViewportSize({ width, height: 900 });
        await page.goto(new URL('/app/product/theme/design-fixture?project=default', origin).href);
        const compare = page.getByTestId('theme-compare');
        await compare.waitFor();
        const approved = page.getByTestId('theme-preview');
        const proposed = page.getByTestId('theme-preview-proposed');
        await approved.waitFor();
        await proposed.waitFor();
        const light = (target: typeof approved) => target.evaluate(el => getComputedStyle(el).backgroundColor);
        assert.equal(await light(approved), 'rgb(255, 255, 255)');
        assert.equal(await light(proposed), world === 'hostile' ? 'rgb(254, 220, 186)' : 'rgb(245, 246, 244)');
        const summary = page.getByTestId('theme-changes');
        const text = await summary.innerText();
        if (world === 'solo-day') {
          assert.equal((await page.getByTestId('theme-changes-summary').innerText()).trim(), '4 tokens differ.');
          for (const line of ['color.dark.accent: #93c5fd → #5eead4', 'color.light.accent: #1d4ed8 → #0b6b63',
            'color.light.background: #ffffff → #f5f6f4', 'type.scale.body: 16 → 18']) assert(text.includes(line), line);
        } else {
          assert(text.includes('<img onerror="canary">') || text.includes('javascript:canary'));
          assert.equal(await summary.locator('script, img').count(), 0);
          assert.equal(await page.locator('img[onerror]').count(), 0);
        }
        // Side by side when there is room, stacked when there is not, never wider than the page.
        const a = await approved.boundingBox();
        const b = await proposed.boundingBox();
        assert(a && b);
        if (width >= 768) assert(Math.abs(a.y - b.y) < 4 && a.x < b.x, 'previews should sit side by side at ' + width);
        if (width <= 390) assert(b.y > a.y + a.height - 1 && Math.abs(a.x - b.x) < 4, 'previews should stack at ' + width);
        for (const box of [a, b]) assert(box.x >= 0 && box.x + box.width <= width + 1, 'preview overflows at ' + width);
        // Dark applies to both previews, and the switch sends nothing.
        page.on('request', request => requests.push(request.url()));
        await page.getByRole('button', { name: 'Dark', exact: true }).click();
        assert.equal(await light(approved), 'rgb(17, 17, 17)');
        assert.equal(await light(proposed), 'rgb(17, 17, 17)');
        await page.getByRole('button', { name: 'Light', exact: true }).click();
        assert.deepEqual(requests, [], 'Previews and mode switches must not send requests');
        // The proposal styles its own box only.
        assert.equal(await page.getByTestId('root').evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(245, 246, 244)');
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), 'overflow at ' + width);
        assert.deepEqual(violations, []);
        await page.close();
      }
      const page = await context.newPage();
      // No proposal: exactly the approved preview.
      await page.goto(new URL('/app/product/theme/design-plain?project=default', origin).href);
      await page.getByTestId('theme-preview').waitFor();
      for (const id of ['theme-compare', 'theme-preview-proposed', 'theme-changes']) {
        assert.equal(await page.getByTestId(id).count(), 0, id + ' should not render without a proposal');
      }
      await page.getByText('Approved preview', { exact: true }).waitFor();
      // Tokens the preview refuses are still listed in text, with a reason where the preview would be.
      await page.goto(new URL('/app/product/theme/design-bad?project=default', origin).href);
      await page.getByText(/no complete light and dark colour sets/).waitFor();
      await page.getByTestId('theme-preview').waitFor();
      assert.equal(await page.getByTestId('theme-preview-proposed').count(), 0);
      assert((await page.getByTestId('theme-changes').innerText()).includes('color.light.background: #ffffff → red'));
      await page.close();
    } finally {
      await context.close();
    }
  }
  console.log('Theme comparison passed at 160, 320, 390, 768 and 1280px (side by side, stacked, hostile, absent).');
}
