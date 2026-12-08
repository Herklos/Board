import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium, type Page } from '../.exact/node_modules/playwright-core/index.mjs';
import { sampleContrast } from './pixel-contrast';
import { loopWorld } from './world';
import { pairForTest } from './native-pair';
import { withWorld, worlds, type WorldName } from './world';

const widths = [
  [160, 400, true], [180, 400, true], [320, 740, true], [360, 800, true], [390, 844, true],
  [740, 320, true], [800, 360, true], [844, 390, true], [768, 1024, true], [1280, 900, false],
] as const;
const work = process.env.UI_LAYOUT_OUTPUT || join(import.meta.dir, '../.work/z2');
const name = process.argv[2] as WorldName;
const widthFilter = Number(process.argv[3] || 0);
const screenFilter = process.argv[4]?.startsWith('--') ? '' : process.argv[4] || '';
const remainingOnly = process.argv.includes('--remaining');
const pixels = process.argv.includes('--pixels');
const mockLoop = process.argv.includes('--mock-loop');
const assertWidth = process.argv.includes('--assert-width');
const widthViolations: string[] = [];

async function checkDecisionButtonFill(page: Page, screen: 'approval' | 'hold') {
  const expected = screen === 'approval'
    ? [['Approve', '11,107,99,255'], ['Reject', '255,255,255,255']]
    : [['Withdraw item', '255,255,255,255']];
  for (const [name, rgba] of expected) {
    const button = page.getByRole('button', { name, exact: true });
    await button.evaluate(el => el.scrollIntoView({ block: 'center' }));
    const image = await button.screenshot({ scale: 'css', timeout: 5000 });
    const pixel = await page.evaluate(async data => {
      const bytes = Uint8Array.from(atob(data), char => char.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const context = canvas.getContext('2d')!;
      context.drawImage(bitmap, 0, 0);
      return context.getImageData(12, 6, 1, 1).data.join(',');
    }, image.toString('base64'));
    assert.equal(pixel, rgba, `${name} rendered background pixel`);
  }
}
assert(Object.hasOwn(worlds, name), 'Select a real fixture world');

async function pixelAt(page: Page, target: ReturnType<Page['locator']>, x: number, y: number) {
  const image = await target.screenshot({ scale: 'css', timeout: 5000 });
  return page.evaluate(async ({ data, x, y }) => {
    const bytes = Uint8Array.from(atob(data), char => char.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext('2d')!;
    context.drawImage(bitmap, 0, 0);
    return context.getImageData(x, y, 1, 1).data.join(',');
  }, { data: image.toString('base64'), x, y });
}

// UI-16: the planning diff. Added and removed lines differ by marker text and by fill, and fit the viewport.
async function checkPlanningDiffLayout(page: Page, width: number) {
  const diff = page.getByTestId('pm-diff');
  const lines = diff.getByTestId('pm-diff-line');
  const marks = await lines.evaluateAll(rows => rows.map(row => row.firstElementChild?.textContent ?? ''));
  assert(marks.length > 0 && marks.every(mark => mark === '+' || mark === '-'), 'diff markers at ' + width + ': ' + marks);
  const box = await diff.getByTestId('pm-diff-lines').boundingBox();
  assert(box && box.x >= 0 && box.x + box.width <= width + 1, 'The planning diff overflows at ' + width);
  assert(await diff.getByTestId('pm-diff-lines').evaluate(el => el.scrollWidth <= el.clientWidth + 1), 'A diff line scrolls at ' + width);
  // Measure both before any element screenshot scrolls the page.
  const decision = await page.getByRole('button', { name: 'Approve', exact: true }).boundingBox();
  assert(decision && box.y < decision.y, 'The diff must sit above the decision buttons at ' + width);
  const added = lines.filter({ hasText: /^\+/ }).first();
  await added.evaluate(el => el.scrollIntoView({ block: 'center' }));
  const rowBox = await added.boundingBox();
  assert.equal(await pixelAt(page, added, 4, Math.floor((rowBox?.height ?? 8) / 2)), '227,241,239,255', 'added line fill');
  assert.equal(await page.getByTestId('pm-diff').getByText(/plain text/).count(), 1);
}

// UI-16: Timing. Controls are 44 px or more, nothing clips, and the enabled Save button paints the accent.
async function checkTimingLayout(page: Page, width: number, world: string) {
  const body = page.getByTestId('timing-body');
  const small = await body.locator('input, button').evaluateAll(els => els.filter(el => el.getBoundingClientRect().height < 44)
    .map(el => el.getAttribute('aria-label') || el.textContent));
  assert.deepEqual(small, [], 'Timing controls under 44px at ' + width);
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), 'Timing scrolls at ' + width);
  assert.equal(await body.locator('input').count(), 6, world + ' timing inputs');
  const build = page.getByTestId('timing-input-lease_build_minutes');
  const value = Number(await build.inputValue());
  await build.fill(String(value + 1));
  const save = page.getByRole('button', { name: 'Save changes', exact: true });
  await save.evaluate(el => el.scrollIntoView({ block: 'center' }));
  assert.equal(await pixelAt(page, save, 12, 6), '11,107,99,255', 'Save changes rendered pixel');
  assert.equal(await pixelAt(page, page.getByRole('button', { name: 'Reset to file values', exact: true }), 12, 6), '255,255,255,255');
  await build.fill(String(value));
}

async function inspectLayout(page: Page) {
  return page.evaluate(() => {
    const visible = (el: Element) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden';
    };
    const label = (el: HTMLElement) => el.getAttribute('aria-label') || el.getAttribute('title') ||
      [...(el as HTMLInputElement).labels ?? []].map(v => v.innerText).join(' ') || el.innerText.trim();
    const controls = [...document.querySelectorAll<HTMLElement>('a[href],button,input:not([type=hidden]),select,textarea,[role=button]')].filter(visible);
    const sizes = controls.map(el => {
      const { width, height, left, right, top, bottom } = el.getBoundingClientRect();
      return { label: label(el), role: el.tagName, width: Math.round(width), height: Math.round(height),
        clipped: right > innerWidth + 1 || left < -1, viewport: top < innerHeight && bottom > 0 };
    });
    const clippedText = [...document.querySelectorAll<HTMLElement>('p,span,h1,h2,h3,label,[role=heading]')]
      .filter(el => visible(el) && el.children.length === 0 && el.innerText.trim() &&
        (el.scrollWidth > el.clientWidth + 2 || el.scrollHeight > el.clientHeight + 2) &&
        /hidden|clip/.test(getComputedStyle(el).overflow)).map(el => el.innerText.slice(0, 80)).slice(0, 15);
    const luminance = (rgb: number[]) => rgb.slice(0, 3).map(v => {
      const n = v / 255;
      return n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4;
    }).reduce((sum, n, i) => sum + n * [0.2126, 0.7152, 0.0722][i], 0);
    const color = (css: string) => (css.match(/[\d.]+/g) || []).map(Number);
    const insufficientContrast = [];
    for (const el of [...document.querySelectorAll<HTMLElement>('body *')].filter(visible)) {
      if (![...el.childNodes].some(n => n.nodeType === Node.TEXT_NODE && n.textContent?.trim())) continue;
      const style = getComputedStyle(el);
      const ink = color(style.color);
      let surface = [255, 255, 255];
      for (let ancestor: HTMLElement | null = el; ancestor; ancestor = ancestor.parentElement) {
        const bg = color(getComputedStyle(ancestor).backgroundColor);
        if (bg.length === 3 || bg[3] === 1) { surface = bg; break; }
        if (bg[3] > 0) break;
      }
      if (ink.length !== 3 || el.matches(':disabled')) continue;
      const pair = [luminance(ink), luminance(surface)].sort((a, b) => b - a);
      const ratio = (pair[0] + 0.05) / (pair[1] + 0.05);
      const fontSize = parseFloat(style.fontSize);
      const target = fontSize >= 24 || (fontSize >= 18.67 && Number(style.fontWeight) >= 700) ? 3 : 4.5;
      if (ratio < target && insufficientContrast.length < 15) {
        insufficientContrast.push({ text: el.innerText.slice(0, 60), ratio: Math.round(ratio * 100) / 100, target });
      }
    }
    return { viewport: innerWidth, scrollWidth: document.documentElement.scrollWidth,
      main: document.querySelectorAll('main,[role=main]').length, nav: document.querySelectorAll('nav,[role=navigation]').length,
      sizes, clippedText, insufficientContrast };
  });
}

await withWorld(name, async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  const dir = join(work, name);
  await mkdir(dir, { recursive: true });
  const board = await world.owner('/v1/board');
  const inbox = await world.owner('/v1/needs-you');
  const questions = (await world.owner('/v1/owner/questions')).questions as unknown[];
  const screens = [
    { name: 'sign-in', path: '/app/signin' },
    { name: 'pair', path: '', ready: 'Pair this device' },
    { name: 'inbox', path: '/app/' },
    { name: 'questions', path: questions.length > 0 ? '/app/' : undefined },
    { name: 'approval', path: inbox.approvals[0] && '/app/needs/' + encodeURIComponent('approval:' + inbox.approvals[0].id) },
    { name: 'hold', path: inbox.holds[0] && '/app/needs/' + encodeURIComponent('hold:' + inbox.holds[0].target) },
    { name: 'board', path: '/app/board' },
    { name: 'roadmap', path: '/app/roadmap' },
    { name: 'releases', path: '/app/releases' },
    { name: 'release-missing', path: '/app/releases/fixture-missing' },
    { name: 'product', path: '/app/product' },
    { name: 'document-missing', path: '/app/product/document/fixture-missing' },
    { name: 'theme-missing', path: '/app/product/theme/fixture-missing' },
    { name: 'record', path: board.records[0] && '/app/board/' + encodeURIComponent(board.records[0].id) },
    { name: 'new', path: '/app/new' },
    { name: 'devices', path: '/app/settings/devices' },
    { name: 'domains', path: '/app/domains' },
    { name: 'domain-overview', path: '/app/domains/security' },
    { name: 'domain-config', path: '/app/domains/ops/config' },
    { name: 'agents', path: '/app/agents' },
    { name: 'settings-account', path: '/app/settings/account' },
    { name: 'settings-projects', path: '/app/settings/projects' },
    { name: 'settings-network', path: '/app/settings/network' },
    { name: 'settings-timing', path: '/app/settings/timing' },
    { name: 'settings-about', path: '/app/settings/about' },
  ];
  if (name === 'many-projects') {
    screens.push({ name: 'inbox-all', path: '/app/?project=default&inbox=all' });
  }
  if (mockLoop && loopWorld(name).inbox.stuck_sessions?.length) {
    screens.push({ name: 'stuck', path: '/app/needs/stuck%3A0' });
  }
  if (screenFilter.startsWith('planning-')) {
    const { approval } = await world.proposePlanningChange();
    screens.push({ name: 'planning-approval', path: '/app/needs/' + encodeURIComponent('approval:' + approval.id) });
  }
  if (name === 'many-projects' && screenFilter.startsWith('shared-')) {
    const { id, approval } = await world.proposeSharedPersona();
    screens.push(
      { name: 'shared-document', path: '/app/product/document/' + encodeURIComponent(id) + '?project=org' },
      { name: 'shared-approval', path: '/app/needs/' + encodeURIComponent('approval:' + approval.id) + '?project=org' },
    );
  }
  try {
    const signedIn = await browser.newContext();
    await pairForTest(await signedIn.newPage(), world.pairLink('Layout test'));
    const state = await signedIn.storageState();
    await signedIn.close();
    for (const [width, height, touch] of widths) {
      if (widthFilter && width !== widthFilter) continue;
      if (remainingOnly && name === 'overnight' && ![768, 844, 1280].includes(width)) continue;
      const context = await browser.newContext({ viewport: { width, height }, hasTouch: touch, storageState: state });
      const guest = await browser.newContext({ viewport: { width, height }, hasTouch: touch });
      for (const screen of screens) {
        if (screenFilter && screen.name !== screenFilter) continue;
        if (remainingOnly && name === 'overnight' && width === 844 && screen.name !== 'devices') continue;
        if (pixels && !['inbox', 'approval', 'hold'].includes(screen.name)) continue;
        if (screen.path === undefined) {
          console.log(JSON.stringify({ world: name, width, height, screen: screen.name, notRun: 'fixture has no matching row' }));
          continue;
        }
        const unsigned = screen.name === 'pair' || screen.name === 'sign-in';
        const page = await (unsigned ? guest : context).newPage();
        if (mockLoop && (screen.name === 'inbox' || screen.name === 'stuck')) {
          await page.route(/\/v1\/needs-you(\?|$)/, route => route.fulfill({ json: { ...inbox, ...loopWorld(name).inbox } }));
        }
        const errors: string[] = [];
        const network: string[] = [];
        page.on('pageerror', error => errors.push(error.name));
        page.on('response', response => {
          const url = new URL(response.url());
          if (url.pathname !== '/pair') network.push(`${response.status()} ${url.pathname}`);
        });
        try {
          const href = screen.name === 'pair' ? world.pairLink('Layout preview') : new URL(screen.path, world.url).href;
          await page.goto(href, { timeout: 5000 });
          if (screen.name === 'pair') await page.getByRole('heading', { name: 'Pair this device' }).waitFor({ timeout: 5000 });
          else await page.getByTestId('page-title').waitFor({ timeout: 5000 });
          if (screen.name === 'stuck') await page.getByRole('link', { name: 'Open in Agents' }).waitFor({ timeout: 5000 });
          if (screen.name.startsWith('shared-')) await page.getByTestId('inheritance-impact').waitFor({ timeout: 5000 });
          if (screen.name === 'planning-approval') await page.getByTestId('pm-diff').waitFor({ timeout: 5000 });
          if (screen.name === 'settings-timing') await page.getByTestId('timing-input-lease_build_minutes').waitFor({ timeout: 5000 });
          if (name === 'many-projects' && screen.name === 'settings-projects') {
            await page.getByTestId('roles-library').waitFor({ timeout: 5000 });
          }
          if (screen.name === 'inbox') await page.getByTestId('inbox-list').waitFor({ timeout: 5000 });
          if (screen.name === 'inbox-all') {
            await page.getByTestId('inbox-all').waitFor({ timeout: 5000 });
            await page.getByTestId('inbox-all-totals').waitFor({ timeout: 5000 });
          }
          if (screen.name === 'questions') {
            await page.locator('[data-testid^="inbox-question:"]').first().click({ timeout: 5000 });
            await page.getByTestId('questions-list').waitFor({ timeout: 5000 });
          }
          if (screen.name === 'inbox' && mockLoop && loopWorld(name).inbox.stuck_sessions?.length) {
            await page.getByTestId('stuck-sessions').waitFor({ timeout: 5000 });
          }
          if (screen.name === 'inbox') {
            const nav = page.getByRole('navigation').filter({ has: page.getByRole('link', { name: /Needs you/ }) });
            assert.equal(await nav.locator('[aria-current="page"]').count(), 1, 'UI-20 current navigation');
            if (width < 1024) {
              const tabs = page.getByTestId('mobile-tabs').locator('a,button');
              assert.equal(await tabs.count(), 5, 'UI-20 mobile navigation count');
              assert.deepEqual(await tabs.evaluateAll(items => items.map(item =>
                item instanceof HTMLAnchorElement ? new URL(item.href).pathname : item.tagName,
              )), ['/app/', '/app/board', '/app/agents', '/app/domains', 'BUTTON']);
              for (const tab of await tabs.all()) {
                assert((await tab.boundingBox())!.height >= 44, 'UI-20 mobile navigation target');
              }
            } else {
              assert.deepEqual(await nav.locator(':scope > a').evaluateAll(anchors =>
                anchors.map(anchor => new URL((anchor as HTMLAnchorElement).href).pathname)),
              ['/app/', '/app/board']);
              const domains = nav.getByTestId('nav-domains');
              assert.deepEqual(await domains.locator('..').getByRole('link').evaluateAll(anchors =>
                anchors.map(anchor => new URL((anchor as HTMLAnchorElement).href).pathname)),
              ['/app/agents', '/app/domains', '/app/settings/account']);
              assert.equal(await domains.locator('..').evaluate(group => getComputedStyle(group).marginTop === '0px'), false);
            }
            const filters = page.getByTestId('inbox-list').locator('button[data-testid^="filter-"]');
            assert.equal(await filters.count(), 5, 'UI-20 inbox filters');
            assert.equal(await filters.locator('xpath=self::*[@aria-pressed]').count(), 5, 'UI-20 pressed filter semantics');
            const unknown = mockLoop && loopWorld(name).inbox.stuck_sessions === null;
            const notice = page.getByTestId('stuck-sessions-unknown');
            if (unknown) {
              await notice.waitFor({ timeout: 5000 });
              assert.equal(await notice.getAttribute('role'), 'status');
              assert.equal(await page.getByText('Nothing needs you right now.', { exact: true }).count(), 0,
                'The empty-inbox text showed for an unknown stuck list');
            } else {
              assert.equal(await notice.count(), 0, 'A readable stuck list showed the unknown notice');
            }
          }
          if (screen.name === 'agents') await page.getByRole('heading', { name: 'Roles', exact: true }).waitFor();
          await page.evaluate(() => document.fonts.ready.then(() => undefined));
          const screenshot = join(dir, `${screen.name}-${width}x${height}.png`);
          await page.screenshot({ path: screenshot, timeout: 5000 });
          if (screen.name === 'approval' || screen.name === 'hold') {
            await checkDecisionButtonFill(page, screen.name);
          }
          const measured = await inspectLayout(page);
          if (assertWidth) {
            assert.deepEqual(measured.clippedText, [], 'UI-21 no clipped text');
            assert.deepEqual(measured.insufficientContrast, [], 'UI-21 readable text contrast');
            if (!unsigned) {
              const primaryNav = page.getByRole('navigation').filter({ has: page.getByRole('link', { name: /Needs you/ }) });
              assert.equal(await primaryNav.locator('[aria-current="page"]').count(), 1, 'UI-21 one current primary destination');
              for (const target of await primaryNav.locator('a,button').all()) {
                assert((await target.boundingBox())!.height >= 44, 'UI-21 primary navigation target height');
              }
            }
          }
          if (screen.name === 'planning-approval') await checkPlanningDiffLayout(page, width);
          if (screen.name === 'settings-timing') await checkTimingLayout(page, width, name);
          if (screen.name === 'board') {
            const filters = page.getByLabel('Status', { exact: true }).getByRole('button');
            assert((await filters.count()) > 1, 'UI-21 Board has status filter pills');
            assert.equal(await filters.locator('xpath=self::*[@aria-pressed="true"]').count(), 1, 'UI-21 Board has one active status');
            for (const filter of await filters.all()) {
              assert((await filter.boundingBox())!.height >= 44, 'UI-21 Board status pill target');
              assert.match((await filter.getAttribute('aria-pressed')) ?? '', /^(true|false)$/, 'UI-21 Board status pill state');
            }
          }
          const pixelContrast = pixels ? await sampleContrast(page, screenshot.replace('.png', '-pixels')) : undefined;
          if (screen.name === 'inbox-all') {
            assert(measured.scrollWidth <= measured.viewport + 1,
              `inbox-all overflows at ${width}px (${measured.scrollWidth} > ${measured.viewport})`);
            assert.equal(measured.clippedText.length, 0,
              `inbox-all clipped text at ${width}px: ${measured.clippedText.join(' | ')}`);
          }
          if (assertWidth && measured.scrollWidth > measured.viewport + 1) {
            widthViolations.push(`${screen.name} at ${width}px needs ${measured.scrollWidth}px`);
          }
          const tab = [];
          for (let i = 0; i < Math.min(7, measured.sizes.length); i++) {
            await page.keyboard.press('Tab');
            tab.push(await page.evaluate(() => {
              const el = document.activeElement as HTMLElement | null;
              if (!el) return null;
              const css = getComputedStyle(el);
              return { element: el.tagName, label: el.getAttribute('aria-label') || el.innerText.slice(0, 60),
                focusVisible: el.matches(':focus-visible'), outline: css.outlineStyle, shadow: css.boxShadow !== 'none' };
            }));
          }
          console.log(JSON.stringify({ world: name, screen: screen.name, width, height, touch, screenshot, ...measured,
            small: touch ? measured.sizes.filter(size => size.width < 44 || size.height < 44) : [],
            tab, errors, network, pixelContrast }));
        } catch (error) {
          if (assertWidth || screen.name === 'approval' || screen.name === 'hold') {
            widthViolations.push(screen.name + ' failed at ' + width + 'px: ' + String(error));
          }
          console.log(JSON.stringify({ world: name, width, height, screen: screen.name,
            notRun: error instanceof Error ? error.name : 'browser error', errors, network }));
        } finally {
          await page.close();
        }
      }
      await guest.close();
      await context.close();
    }
  } finally {
    await browser.close();
  }
});

assert.deepEqual(widthViolations, [], 'The page must fit its viewport');
