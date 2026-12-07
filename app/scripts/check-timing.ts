import assert from 'node:assert/strict';
import type { Browser, Page } from '../.exact/node_modules/playwright-core';

const keys = ['lease_build_minutes', 'lease_review_minutes', 'inactivity_minutes',
  'max_leased_per_harness', 'approval_reminder_hours', 'device_idle_days'];

async function pixel(page: Page, name: string) {
  const image = await page.getByRole('button', { name, exact: true }).screenshot({ scale: 'css', timeout: 5000 });
  return page.evaluate(async data => {
    const bytes = Uint8Array.from(atob(data), char => char.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext('2d')!;
    context.drawImage(bitmap, 0, 0);
    return context.getImageData(12, 6, 1, 1).data.join(',');
  }, image.toString('base64'));
}

// The same screen at the five widths the app is held to: no horizontal scroll, no clipped text,
// controls 44 px or more.
export async function timingFits(page: Page, width: number) {
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), 'Timing scrolls at ' + width);
  const clipped = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>('[data-testid^="timing-"] *')]
    .filter(el => el.children.length === 0 && el.innerText?.trim() && /hidden|clip/.test(getComputedStyle(el).overflowX) &&
      el.scrollWidth > el.clientWidth + 2).map(el => el.innerText.slice(0, 40)));
  assert.deepEqual(clipped, [], 'Clipped timing text at ' + width);
  const small = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>('[data-testid="timing-body"] input, [data-testid="timing-body"] button')]
    .filter(el => el.getBoundingClientRect().height < 44).map(el => el.getAttribute('aria-label') || el.innerText));
  assert.deepEqual(small, [], 'Timing controls under 44px at ' + width);
}

export async function checkTiming(browser: Browser, origin: string | URL) {
  const login = async (headers: Record<string, string>) => {
    const context = await browser.newContext({ extraHTTPHeaders: headers, reducedMotion: 'reduce' });
    await context.request.post(new URL('/login', origin).href, { data: { secret: 'fake-ui-secret' } });
    return context;
  };
  const url = new URL('/app/settings/timing?project=default', origin).href;
  const source = (page: Page, key: string) => page.getByTestId('timing-source-' + key).innerText();

  // The page itself, at every width: values, sources, restart note, no autosave.
  for (const width of [160, 320, 390, 768, 1280]) {
    const context = await login({ 'X-HBoard-Fixture-Id': 'layout-' + width });
    const page = await context.newPage();
    const writes: string[] = [];
    page.on('request', request => { if (request.method() !== 'GET') writes.push(request.method() + ' ' + request.url()); });
    await page.setViewportSize({ width, height: 900 });
    await page.goto(url);
    await page.getByTestId('timing-input-lease_build_minutes').waitFor();
    for (const key of keys) assert.equal(await page.getByTestId('timing-input-' + key).count(), 1, key);
    assert.deepEqual(await Promise.all(keys.map(key => page.getByTestId('timing-input-' + key).inputValue())),
      ['120', '30', '30', '2', '24', '90']);
    assert.deepEqual(await Promise.all(keys.map(key => source(page, key))),
      ['Default', 'Set in app', 'File', 'Default', 'Default', 'Default']);
    await page.getByTestId('timing-restart-lease_review_minutes').getByText('Restart required. Running with 20 minutes.').waitFor();
    await page.getByTestId('timing-restart').getByText('1 saved change applies after the daemon restarts.').waitFor();
    await page.getByText('minutes', { exact: true }).first().waitFor();
    // Each input is labelled with its name and unit.
    await page.getByLabel('Build lease (minutes)', { exact: true }).waitFor();
    assert.equal(await page.getByTestId('timing-save').isDisabled(), true);
    assert.equal(await page.getByTestId('timing-reset').isDisabled(), false);
    await timingFits(page, width);
    // Typing is not saving.
    await page.getByTestId('timing-input-lease_build_minutes').fill('45');
    await page.waitForTimeout(400);
    assert.deepEqual(writes, [], 'Timing must not save while typing');
    assert.equal(await page.getByTestId('timing-save').isDisabled(), false);
    // The enabled Save button paints the accent colour; Reset to file values is a white outline button.
    assert.equal(await pixel(page, 'Save changes'), '11,107,99,255', 'Save changes rendered pixel');
    assert.equal(await pixel(page, 'Reset to file values'), '255,255,255,255', 'Reset rendered pixel');
    await timingFits(page, width);
    await context.close();
  }

  // Editing, validating, saving, replaying and resetting, against the stateful mock.
  {
    const context = await login({ 'X-HBoard-Fixture-Id': 'flow' });
    const page = await context.newPage();
    await page.setViewportSize({ width: 1280, height: 900 });
    const patches: { key: string | undefined; body: unknown }[] = [];
    let failNext: 'abort' | 'range' | 'conflict' | 'server' | undefined;
    await page.route(/\/v1\/settings$/, async route => {
      const request = route.request();
      if (request.method() !== 'PATCH') return route.continue();
      patches.push({ key: request.headers()['idempotency-key'], body: request.postDataJSON() });
      const mode = failNext;
      failNext = undefined;
      if (mode === 'abort') return route.abort('failed');
      if (mode === 'range') return route.fulfill({ status: 422, json: { ok: false, error: { code: 'setting_range', key: 'lease_build_minutes' } } });
      if (mode === 'conflict') return route.fulfill({ status: 409, json: { ok: false, error: { code: 'idempotency_conflict', key: null } } });
      if (mode === 'server') return route.fulfill({ status: 500, json: { ok: false, error: { code: 'store_error', rule: 'The settings database is busy.', next: 'Try again in a moment.' } } });
      return route.continue();
    });
    await page.goto(url);
    const build = page.getByTestId('timing-input-lease_build_minutes');
    const save = page.getByTestId('timing-save');
    await build.waitFor();
    // Client validation: refused before any request, and Save stays off.
    for (const bad of ['0', '10081', '1.5', 'soon', '']) {
      await build.fill(bad);
      await page.getByTestId('timing-invalid-lease_build_minutes').getByText('Enter a whole number from 1 to 10080.').waitFor();
      assert.equal(await save.isDisabled(), true, 'Save must be off for ' + JSON.stringify(bad));
    }
    assert.deepEqual(patches, []);
    // A refusal from the daemon is shown in words, the typed value stays, and nothing else changes.
    await build.fill('45');
    failNext = 'range';
    await save.click();
    const status = page.getByTestId('timing-status');
    await status.getByText('Build lease is outside its allowed range.').waitFor();
    await page.getByText('Use a whole number from 1 to 10,080.').waitFor();
    assert.equal(await build.inputValue(), '45');
    // A lost connection, then the same body again: the same label, so the daemon replays instead of repeating.
    failNext = 'abort';
    await save.click();
    await page.getByText(/Could not reach HBoard|could not be saved/).first().waitFor();
    await save.click();
    await page.getByText('Saved. The change applies after the daemon restarts.').waitFor();
    assert.equal(patches.length, 3);
    assert.deepEqual(patches.map(item => item.body), [{ lease_build_minutes: 45 }, { lease_build_minutes: 45 }, { lease_build_minutes: 45 }]);
    assert.equal(patches[1].key, patches[2].key, 'A retry of the same body must reuse its Idempotency-Key');
    assert(patches.every(item => item.key && item.key.length >= 1 && item.key.length <= 128));
    assert.equal(await page.getByTestId('timing-status').evaluate(el => el === document.activeElement), true, 'Status takes focus');
    // The saved value is read back from the daemon: source, restart note, and the recent list.
    await page.getByTestId('timing-restart-lease_build_minutes').getByText('Restart required. Running with 120 minutes.').waitFor();
    assert.equal(await source(page, 'lease_build_minutes'), 'Set in app');
    assert.equal(await build.inputValue(), '45');
    await page.getByTestId('timing-restart').getByText('2 saved changes apply after the daemon restarts.').waitFor();
    await page.getByTestId('timing-recent').getByText('Build lease 120 → 45 minutes', { exact: true }).waitFor();
    assert.equal(await save.isDisabled(), true, 'Nothing left to save');
    // Saving the old value again must not replay the first save: a new body gets a new label.
    // Each save is followed by a reload of /v1/settings; wait for it so the next edit starts from settled data.
    const settle = async () => {
      const reloaded = page.waitForResponse(r => r.url().includes('/v1/settings') && r.request().method() === 'GET');
      await save.click();
      await reloaded;
    };
    await build.fill('50');
    await settle();
    await page.getByTestId('timing-recent').getByText('Build lease 45 → 50 minutes', { exact: true }).waitFor();
    // The recent list is written when the save returns; the field follows once /v1/settings has been read again.
    await page.waitForFunction(() => (document.querySelector('[data-testid="timing-input-lease_build_minutes"]') as HTMLInputElement | null)?.value === '50');
    assert.equal(await build.inputValue(), '50');
    await build.fill('45');
    await settle();
    await page.waitForFunction(() => document.querySelector('[data-testid="timing-recent"]')?.textContent?.includes('Build lease 50 → 45 minutes'));
    // Five requests, three saves: the failed attempts reused their label, each later save took a new one.
    assert.equal(patches.length, 5);
    assert.equal(new Set(patches.map(item => item.key)).size, 3, 'Each distinct save needs its own label');
    assert.notEqual(patches[4].key, patches[2].key, 'Saving 45 again after 50 must not replay the first save');
    // A label already used for other values is refused by the daemon; the page says so.
    await build.fill('60');
    failNext = 'conflict';
    await save.click();
    await page.getByText('This save was already used for different values.').waitFor();
    failNext = 'server';
    await save.click();
    await page.getByText('The settings database is busy.').waitFor();
    await page.getByText('Try again in a moment.').waitFor();
    // Reset to file values sends null for every key set in the app, and only those.
    await build.fill('120');
    await page.getByTestId('timing-reset').click();
    await page.getByText('Reset to the file values. The change applies after the daemon restarts.').waitFor();
    assert.deepEqual(patches.at(-1)?.body, { lease_build_minutes: null, lease_review_minutes: null });
    await page.waitForFunction(() => document.querySelector('[data-testid="timing-source-lease_review_minutes"]')?.textContent === 'File');
    assert.equal(await page.getByText('File', { exact: true }).and(page.getByTestId('timing-source-lease_review_minutes')).getAttribute('title'),
      'Configured in the daemon configuration file');
    await page.getByText('File: configured in the daemon configuration file.', { exact: true }).waitFor();
    assert.deepEqual(await Promise.all(keys.map(key => page.getByTestId('timing-input-' + key).inputValue())),
      ['120', '20', '30', '2', '24', '90']);
    assert.equal(await page.getByTestId('timing-restart').count(), 0, 'No restart note when running matches saved');
    assert.equal(await page.getByTestId('timing-reset').isDisabled(), true, 'Nothing is set in the app any more');
    await timingFits(page, 1280);
    await context.close();
  }

  // Hostile keys, sources and units: read only text, never markup.
  for (const width of [160, 320, 768, 1280]) {
    const context = await login({ 'X-HBoard-Fixture-World': 'hostile', 'X-HBoard-Fixture-Id': 'hostile-' + width });
    const page = await context.newPage();
    await page.setViewportSize({ width, height: 900 });
    await page.goto(url);
    await page.getByTestId('timing-input-lease_build_minutes').waitFor();
    const body = page.getByTestId('timing-body');
    await body.getByText('<script>canary source</script>', { exact: true }).waitFor();
    await body.getByText('listen_port', { exact: true }).waitFor();
    assert.equal(await page.getByTestId('timing-input-listen_port').count(), 0, 'A key the contract does not list must not be editable');
    assert.equal(await body.locator('input').count(), 6);
    assert.equal(await body.locator('script, img').count(), 0);
    assert.equal(await page.locator('img[onerror]').count(), 0);
    await timingFits(page, width);
    await context.close();
  }

  // An older daemon that sends no timing, and one that could not read its settings database.
  {
    const context = await login({ 'X-HBoard-Fixture': 'no-timing' });
    const page = await context.newPage();
    await page.goto(url);
    await page.getByTestId('timing-unavailable').getByText('Not available from this daemon.').waitFor();
    assert.equal(await page.getByTestId('timing-save').count(), 0);
    await context.close();
  }
  for (const width of [160, 1280]) {
    const context = await login({ 'X-HBoard-Fixture-World': 'degraded', 'X-HBoard-Fixture-Id': 'degraded-' + width });
    const page = await context.newPage();
    await page.setViewportSize({ width, height: 900 });
    await page.goto(url);
    await page.getByTestId('timing-error').getByText('The saved timing changes could not be read.').waitFor();
    await page.getByTestId('timing-error').getByText('settings.db could not be read; showing daemon.yaml timing values').waitFor();
    await timingFits(page, width);
    await context.close();
  }
  // Keyboard: the inputs are reached in order, then Reset and Save.
  {
    const context = await login({ 'X-HBoard-Fixture-Id': 'keys' });
    const page = await context.newPage();
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(url);
    await page.getByTestId('timing-input-lease_build_minutes').waitFor();
    await page.getByTestId('timing-input-lease_build_minutes').focus();
    const order: string[] = [];
    for (let index = 0; index < 5; index++) {
      await page.keyboard.press('Tab');
      order.push(await page.evaluate(() => document.activeElement?.getAttribute('aria-label') || document.activeElement?.textContent?.trim() || ''));
    }
    assert.deepEqual(order, ['Review lease (minutes)', 'Inactivity (minutes)', 'Leases per harness (leases)',
      'Approval reminder (hours)', 'Idle device (days)']);
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement?.textContent?.trim()), 'Reset to file values');
    assert(await page.evaluate(() => document.activeElement?.matches(':focus-visible')));
    await context.close();
  }
  console.log('Timing page passed at 160, 320, 390, 768 and 1280px (values, sources, validation, save, replay, reset, hostile, degraded, keyboard).');
}
