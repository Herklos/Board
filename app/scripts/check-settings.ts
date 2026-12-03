import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium, type Page } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld, worlds, type WorldName } from './world';

const name = (process.argv[2] || 'solo-day') as WorldName;
assert(Object.hasOwn(worlds, name), 'Select a real fixture world');
const widths = [160, 320, 768, 1280] as const;

function fits(page: Page, width: number) {
  return page.evaluate(limit => ({
    scroll: document.documentElement.scrollWidth,
    clipped: [...document.querySelectorAll<HTMLElement>('p,span,h1,h2,h3,a,button')].filter(el => {
      const style = getComputedStyle(el);
      return el.innerText.trim() && el.children.length === 0 &&
        (style.overflowX === 'hidden' || style.overflowX === 'clip') && el.scrollWidth > el.clientWidth + 2;
    }).map(el => el.innerText.slice(0, 40)),
  }), width).then(measured => {
    assert(measured.scroll <= width + 1, name + ' settings scrolled to ' + measured.scroll + ' at ' + width);
    assert.equal(measured.clipped.length, 0, 'Clipped settings text: ' + measured.clipped.join(' | '));
  });
}

await withWorld(name, async world => {
  const settings = await world.owner('/v1/settings');
  const about = await world.owner('/v1/about');
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    await pairForTest(page, world.pairLink('Settings fixture'));
    const secret = (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim();

    if (name === 'degraded') {
      assert.equal((await context.request.get(world.url + '/v1/settings')).status(), 200);
      assert.equal((await context.request.get(world.url + '/v1/about')).status(), 200);
      assert.equal((await context.request.get(world.url + '/v1/agents?project=default')).status(), 200);
      console.log(JSON.stringify({ world: name, unfaulted: 200 }));
      await page.route(/\/v1\/(settings|about|agents)(\?|$)/, route => route.fulfill({
        status: 404, contentType: 'application/json',
        body: JSON.stringify({ ok: false, error: { code: 'not_found', rule: '', next: '' } }),
      }));
    }

    await page.setViewportSize({ width: 160, height: 400 });
    await page.goto(world.url + '/app/devices?project=default');
    await page.getByRole('heading', { name: 'Devices', exact: true }).waitFor({ timeout: 7500 });
    assert.equal(new URL(page.url()).pathname, '/app/settings/devices');
    assert.equal(new URL(page.url()).searchParams.get('project'), 'default');
    await page.getByText('Settings fixture').waitFor();
    await fits(page, 160);

    if (name !== 'degraded') {
      // Revoking the signed-in device ends the session. Pair a second device and revoke that one.
      const other = await browser.newContext({ viewport: { width: 390, height: 844 } });
      const otherPage = await other.newPage();
      await pairForTest(otherPage, world.pairLink('Other device'));
      await other.close();
      await page.goto(world.url + '/app/settings/devices?project=default');
      const otherDevice = page.getByText('Other device', { exact: true });
      await otherDevice.waitFor();
      const card = otherDevice.locator('xpath=ancestor::div[.//button][1]');
      await card.getByRole('button', { name: 'Revoke', exact: true }).click();
      await card.getByRole('button', { name: 'Confirm revoke' }).click();
      await card.getByText('Revoked', { exact: true }).waitFor();
      await page.getByRole('button', { name: 'Pair another device' }).click();
      const link = page.locator('#pairing-link');
      await link.waitFor();
      assert(!(page.url().includes('code=')));
      await page.getByRole('button', { name: 'Cancel', exact: true }).click();
      assert.equal(await page.locator('#pairing-link').count(), 0);
    }

    const sections = [
      ['/app/settings/account', 'Account', 'This browser is signed in'],
      ['/app/settings/projects', 'Projects', settings.projects[0].name],
      ['/app/settings/network', 'Network', settings.listen],
      ['/app/settings/timing', 'Timing', 'Not available from this daemon.'],
      ['/app/settings/about', 'About', about.versions.commit],
    ] as const;
    for (const width of widths) {
      await page.setViewportSize({ width, height: width === 160 ? 400 : 900 });
      for (const [path, heading, text] of sections) {
        if (name === 'degraded' && (path.endsWith('/projects') || path.endsWith('/network') || path.endsWith('/about'))) {
          await page.goto(world.url + path);
          await page.getByText('This information is unavailable.', { exact: true }).waitFor({ timeout: 7500 });
        } else {
          await page.goto(world.url + path + '?project=default');
          await page.getByRole('heading', { name: heading, exact: true }).waitFor({ timeout: 7500 });
          await page.getByText(text, { exact: false }).locator('visible=true').first().waitFor();
        }
        if (name === 'many-projects' && path.endsWith('/projects')) {
          await page.getByTestId('roles-library').getByText(/builder/).waitFor();
          await page.getByText('Inherits from', { exact: true }).waitFor();
          await page.getByText('Inherited by', { exact: true }).waitFor();
          assert.equal(await page.getByRole('link', { name: 'org', exact: true }).getAttribute('href'),
            '/app/settings/projects?project=org');
        }
        await fits(page, width);
      }
      await page.goto(world.url + '/app/board?project=default');
      const button = page.getByTestId('new-item');
      await button.waitFor();
      const box = await button.boundingBox();
      assert(box && box.height >= 44 && box.y >= 0 && box.y < (width === 160 ? 400 : 900),
        'New item is not visible at ' + width);
      await fits(page, width);
    }

    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(world.url + '/app/board');
    await page.getByRole('link', { name: 'Settings', exact: true }).click();
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await page.waitForURL(url => url.pathname === '/app/signin', { timeout: 7500 });

    const guest = await browser.newContext({ viewport: { width: 390, height: 844 } });
    const signedOut = await guest.newPage();
    await signedOut.goto(world.url + '/app/devices?project=default');
    await signedOut.waitForURL(url => url.pathname === '/app/signin', { timeout: 7500 });
    await signedOut.getByLabel('UI secret').fill(secret);
    await signedOut.getByRole('button', { name: 'Sign in', exact: true }).click();
    await signedOut.waitForURL(url => url.pathname === '/app/settings/devices', { timeout: 7500 });
    assert.equal(new URL(signedOut.url()).searchParams.get('project'), 'default');
    await signedOut.getByRole('heading', { name: 'Devices', exact: true }).waitFor();
    const dom = await signedOut.content();
    assert(!dom.includes(secret), 'The UI secret was rendered');
    await guest.close();
    console.log(JSON.stringify({ world: name, settings: true, redirect: true, signOut: true, commit: about.versions.commit }));
  } finally {
    await browser.close();
  }
});
