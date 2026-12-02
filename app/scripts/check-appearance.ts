import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

await withWorld('solo-day', async world => {
  const dir = join(import.meta.dir, '../.work/z2-appearance');
  const profile = join(world.folder, 'chrome-profile');
  await mkdir(join(profile, 'Default'), { recursive: true });
  await mkdir(dir, { recursive: true });
  await writeFile(join(profile, 'Default/Preferences'), JSON.stringify({
    webkit: { webprefs: { default_font_size: 32, default_fixed_font_size: 26 } },
  }));
  const browser = await chromium.launchPersistentContext(profile, {
    executablePath: process.env.CHROME, headless: true, viewport: { width: 360, height: 800 }, hasTouch: true,
  });
  try {
    const page = browser.pages()[0];
    const font = await page.evaluate(() => getComputedStyle(document.documentElement).fontSize);
    assert.equal(font, '32px', 'Chrome did not use the 32px browser font preference');
    await pairForTest(page, world.pairLink('Appearance fixture'));
    const { approvals, holds } = await world.owner('/v1/needs-you');
    const scopes = [
      ['inbox', '/app/'],
      ['approval', '/app/needs/' + encodeURIComponent('approval:' + approvals[0].id)],
      ['hold', '/app/needs/' + encodeURIComponent('hold:' + holds[0].target)],
    ] as const;
    for (const [scheme, motion] of [['light', 'no-preference'], ['dark', 'reduce']] as const) {
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: motion });
      for (const [screen, path] of scopes) {
        await page.goto(world.url + path);
        await page.getByTestId(screen === 'inbox' ? 'inbox-list' : 'inbox-detail').waitFor();
        const sample = await page.evaluate(() => ({
          dark: matchMedia('(prefers-color-scheme: dark)').matches,
          reduced: matchMedia('(prefers-reduced-motion: reduce)').matches,
          viewport: innerWidth, scrollWidth: document.documentElement.scrollWidth,
          pageFont: getComputedStyle(document.documentElement).fontSize,
          headingFont: getComputedStyle(document.querySelector('[data-testid="page-title"]')!).fontSize,
          background: getComputedStyle(document.querySelector('main')!).backgroundColor,
          activeAnimations: document.getAnimations().length,
        }));
        await page.screenshot({ path: join(dir, `${screen}-${scheme}.png`) });
        console.log(JSON.stringify({ screen, scheme, motion, browserFont: font, ...sample }));
      }
    }
  } finally {
    await browser.close();
  }
});
