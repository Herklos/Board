import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium, type BrowserContext, type Page } from '../.exact/node_modules/playwright-core/index.mjs';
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

const timingKeys = ['lease_build_minutes', 'lease_review_minutes', 'inactivity_minutes',
  'max_leased_per_harness', 'approval_reminder_hours', 'device_idle_days'];

// The Timing page against the real daemon: its values, a save read back from GET /v1/settings, a refusal
// the daemon words only by code, a replay, and a reset to the file value (WO-28).
async function checkTimingAgainstDaemon(world: Awaited<Parameters<Parameters<typeof withWorld>[1]>[0]>, context: BrowserContext, page: Page, settings: any) {
  await page.setViewportSize({ width: 1280, height: 900 });
  assert.deepEqual(Object.keys(settings.timing).sort(), [...timingKeys].sort(), 'The daemon sends the six timing keys');
  await page.goto(world.url + '/app/settings/timing?project=default');
  const build = page.getByTestId('timing-input-lease_build_minutes');
  await build.waitFor();
  for (const key of timingKeys) {
    const entry = settings.timing[key];
    assert.equal(await page.getByTestId('timing-input-' + key).inputValue(), String(entry.value), key);
    assert.equal(await page.getByTestId('timing-source-' + key).innerText(),
      { app: 'Set in app', file: 'File', default: 'Default' }[entry.source as string], key + ' source');
    assert.equal(entry.restart_required, entry.value !== entry.running_value);
  }
  const before = settings.timing.lease_build_minutes;
  const save = page.getByTestId('timing-save');
  const sent: { key?: string; body: unknown }[] = [];
  await page.route(/\/v1\/settings$/, route => {
    const request = route.request();
    if (request.method() === 'PATCH') sent.push({ key: request.headers()['idempotency-key'], body: request.postDataJSON() });
    return route.continue();
  });
  const wanted = before.value + 5;
  await build.fill(String(wanted));
  assert.equal(sent.length, 0, 'Typing must not save');
  await save.click();
  await page.getByText('Saved. The change applies after the daemon restarts.').waitFor();
  await page.waitForFunction(() => document.activeElement?.id === 'timing-status');
  assert.equal(await page.getByTestId('timing-status').getAttribute('aria-live'), 'polite');
  assert.deepEqual(sent.map(item => item.body), [{ lease_build_minutes: wanted }]);
  assert(sent[0].key && sent[0].key.length <= 128);
  const after = (await world.owner('/v1/settings')).timing.lease_build_minutes;
  assert.deepEqual([after.value, after.source, after.restart_required, after.running_value],
    [wanted, 'app', true, before.running_value], 'The saved value reads back from the daemon');
  await page.getByTestId('timing-restart-lease_build_minutes')
    .getByText('Restart required. Running with ' + before.running_value + ' minutes.').waitFor();
  assert.equal(await page.getByTestId('timing-source-lease_build_minutes').innerText(), 'Set in app');
  // A reload shows the same thing: the daemon, not the page, holds it.
  await page.reload();
  await build.waitFor();
  assert.equal(await build.inputValue(), String(wanted));
  // The daemon refuses a value the page would not send. The page words the refusal from its code.
  await page.unroute(/\/v1\/settings$/);
  await page.route(/\/v1\/settings$/, route => route.request().method() === 'PATCH'
    ? route.continue({ postData: JSON.stringify({ lease_build_minutes: 99999 }) }) : route.continue());
  await build.fill(String(wanted + 1));
  await save.click();
  await page.getByText('Build lease is outside its allowed range.').waitFor();
  await page.getByText('Use a whole number from 1 to 10,080.').waitFor();
  assert.equal((await world.owner('/v1/settings')).timing.lease_build_minutes.value, wanted, 'A refused save changes nothing');
  await page.unroute(/\/v1\/settings$/);
  // The same label with the same body is a replay; with another body it is a conflict.
  const patch = (key: string, data: object) => context.request.patch(world.url + '/v1/settings', {
    headers: { 'Idempotency-Key': key, Origin: world.url }, data,
  });
  assert.equal((await patch('replay-1', { inactivity_minutes: 41 })).status(), 200);
  assert.equal((await patch('replay-1', { inactivity_minutes: 41 })).status(), 200);
  const conflict = await patch('replay-1', { inactivity_minutes: 42 });
  assert.equal(conflict.status(), 409);
  assert.equal((await conflict.json()).error.code, 'idempotency_conflict');
  assert.equal((await world.owner('/v1/settings')).timing.inactivity_minutes.value, 41);
  // Reset to file values sends null for each key set in the app and the daemon falls back to its baseline.
  await page.goto(world.url + '/app/settings/timing?project=default');
  await page.getByTestId('timing-source-inactivity_minutes').getByText('Set in app').waitFor();
  const resetBody = page.waitForRequest(request => request.method() === 'PATCH');
  await page.getByTestId('timing-reset').click();
  assert.deepEqual((await resetBody).postDataJSON(), { lease_build_minutes: null, inactivity_minutes: null });
  await page.getByText('Reset to the file values. The change applies after the daemon restarts.').waitFor();
  const reset = (await world.owner('/v1/settings')).timing;
  for (const key of ['lease_build_minutes', 'inactivity_minutes']) {
    assert.notEqual(reset[key].source, 'app', key + ' reset');
    assert.equal(reset[key].restart_required, false, key + ' matches what is running again');
  }
  assert.equal(reset.lease_build_minutes.value, before.value);
  await page.getByTestId('timing-reset').waitFor();
  assert.equal(await page.getByTestId('timing-reset').isDisabled(), true);
  // A person who has already moved focus keeps it. The status is still announced.
  let releasePatch = () => {};
  await page.route(/\/v1\/settings$/, async route => {
    if (route.request().method() === 'PATCH') await new Promise<void>(resolve => { releasePatch = resolve; });
    return route.continue();
  });
  await page.getByTestId('timing-input-lease_build_minutes').fill(String(before.value + 1));
  const pendingSave = page.getByTestId('timing-save').click();
  await page.waitForRequest(request => request.method() === 'PATCH');
  const elsewhere = page.getByRole('link', { name: 'About', exact: true });
  await elsewhere.focus();
  releasePatch();
  await pendingSave;
  await page.getByText('Saved. The change applies after the daemon restarts.').waitFor();
  assert.equal(await elsewhere.evaluate(el => el === document.activeElement), true, 'Saving must not take focus from another control');
  assert.equal(await page.getByTestId('timing-status').getAttribute('aria-live'), 'polite');
  await page.unroute(/\/v1\/settings$/);
  console.log(JSON.stringify({ world: name, timing: { saved: wanted, refused: true, replay: true, reset: true, focusKept: true } }));
}

async function checkSettingsHeader(page: Page, origin: string) {
  const tabs = ['Account', 'Devices', 'Projects', 'Network', 'Timing', 'About'];
  const readsSettings = new Set(['Projects', 'Network', 'Timing', 'About']);
  const nav = page.getByRole('navigation', { name: 'Settings', exact: true });
  const subtitle = page.getByTestId('settings-subtitle');
  const skeleton = page.getByTestId('settings-loading');
  const endpoint = '**/v1/settings';
  const shots = '/tmp/l12-settings';
  await mkdir(shots, { recursive: true });
  async function measure(tab: string) {
    await page.evaluate(() => document.fonts.ready.then(() => undefined));
    assert.equal(await nav.getByRole('link', { name: tab, exact: true }).getAttribute('aria-current'), 'page');
    assert.equal(await subtitle.count(), 1);
    assert((await subtitle.innerText()).trim().length > 0, tab + ' has an empty subtitle');
    const box = await subtitle.boundingBox();
    assert(box && Math.round(box.height) === 22, tab + ' subtitle is not 22px');
    return nav.evaluate(element => {
      const subtitle = element.previousElementSibling;
      if (subtitle?.getAttribute('data-testid') !== 'settings-subtitle' ||
          subtitle.previousElementSibling?.getAttribute('data-testid') !== 'page-title') {
        throw new Error('Expected the Settings title, subtitle and navigation in sequence');
      }
      return element.getBoundingClientRect().top;
    });
  }
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 900 });
    const positions = [];
    for (const tab of tabs) {
      const { promise, resolve } = Promise.withResolvers<void>();
      await page.route(endpoint, async route => {
        await promise;
        if (name === 'degraded') await route.fallback();
        else await route.continue();
      });
      try {
        const href = origin + '/app/settings/' + tab.toLowerCase() + '?project=default';
        if (readsSettings.has(tab)) {
          await Promise.all([
            page.waitForRequest(endpoint, { timeout: 7500 }),
            page.goto(href),
          ]);
          await skeleton.waitFor();
          const loading = await measure(tab);
          assert.equal(await skeleton.evaluate(element => element.getBoundingClientRect().height), 112);
          if (tab === 'Projects') await page.screenshot({ path: join(shots, `projects-loading-${width}.png`) });
          resolve();
          await skeleton.waitFor({ state: 'hidden' });
          const loaded = await measure(tab);
          if (tab === 'Projects') await page.screenshot({ path: join(shots, `projects-loaded-${width}.png`) });
          positions.push({ tab, loading, loaded });
        } else {
          const requested = page.waitForRequest(endpoint, { timeout: 1500 }).then(() => true, () => false);
          await page.goto(href);
          await page.getByRole('heading', { name: tab, exact: true }).waitFor();
          assert.equal(await skeleton.count(), 0, tab + ' showed the Settings skeleton');
          if (tab === 'Account') await page.getByTestId('sign-out').waitFor();
          if (tab === 'Devices') {
            const shown = await page.locator('[data-testid=settings-subtitle]').evaluate(subtitle => {
              const content = subtitle.parentElement?.lastElementChild;
              return content ? getComputedStyle(content).display : '';
            });
            assert.equal(shown, 'flex', 'Devices content is hidden while Settings loads');
          }
          const loading = await measure(tab);
          if (tab === 'Account') await page.screenshot({ path: join(shots, `account-loading-${width}.png`) });
          assert.equal(await requested, false, tab + ' requested Settings before showing its own content');
          resolve();
          const loaded = await measure(tab);
          if (tab === 'Account') await page.screenshot({ path: join(shots, `account-loaded-${width}.png`) });
          positions.push({ tab, loading, loaded });
        }
      } finally {
        resolve();
        await page.unroute(endpoint);
      }
    }
    const expected = positions[0].loaded;
    for (const { tab, loading, loaded } of positions) {
      assert.equal(loading, expected, tab + ' pending Settings navigation at ' + width);
      assert.equal(loaded, expected, tab + ' loaded Settings navigation at ' + width);
    }
    console.log(JSON.stringify({ width, settingsNav: positions }));
  }
}

function yamlScalar(value: string) {
  if (value === '' || /[:#\n{}[\],&*!|>'"%@`]|^\s|\s$/.test(value) || value !== value.trim()) return JSON.stringify(value);
  return value;
}

function blockYaml(value: unknown, indent = 0): string {
  const pad = '  '.repeat(indent);
  if (Array.isArray(value)) {
    if (value.length === 0) return '[]\n';
    return value.map(item => {
      const rendered = blockYaml(item, indent + 1);
      if (item !== null && typeof item === 'object') return `${pad}-\n${rendered}`;
      return `${pad}- ${rendered.trim()}\n`;
    }).join('');
  }
  if (value !== null && typeof value === 'object') {
    return Object.entries(value).map(([key, item]) => {
      if (item !== null && typeof item === 'object') return `${pad}${key}:\n${blockYaml(item, indent + 1)}`;
      const scalar = item === null ? 'null' : typeof item === 'string' ? yamlScalar(item) : String(item);
      return `${pad}${key}: ${scalar}\n`;
    }).join('');
  }
  return `${value === null ? 'null' : typeof value === 'string' ? yamlScalar(value) : String(value)}\n`;
}

async function freePort() {
  const server = Bun.listen({ hostname: '127.0.0.1', port: 0, socket: { data() {}, open() {} } });
  const port = server.port;
  server.stop(true);
  return port;
}

// Bun.listen can set SO_REUSEADDR, so the daemon's probe would still bind. Hold the port
// with a socket that does not share it.
function holdPort() {
  const proc = Bun.spawn(['python3', '-c', [
    'import socket',
    's = socket.socket()',
    's.bind(("127.0.0.1", 0))',
    's.listen(1)',
    'print(s.getsockname()[1], flush=True)',
    'import time',
    'time.sleep(120)',
  ].join('\n')], { stdout: 'pipe', stderr: 'pipe' });
  const reader = proc.stdout.getReader();
  const ready = reader.read().then(({ value }) => Number(new TextDecoder().decode(value).trim()));
  return { port: ready, stop: () => { proc.kill(); } };
}

async function checkDaemonPort(world: { url: string; folder: string }, browser: Awaited<ReturnType<typeof chromium.launch>>, paired: Page, secret: string) {
  const yamlPath = join(world.folder, 'home/.hboard/daemon.yaml');
  const beforeFile = await readFile(yamlPath, 'utf8');
  await paired.setViewportSize({ width: 1280, height: 900 });
  await paired.goto(world.url + '/app/settings/network?project=default');
  await paired.getByTestId('daemon-address').waitFor();
  await paired.getByTestId('daemon-running').waitFor();
  await paired.getByTestId('daemon-saved').waitFor();
  const header = () => paired.getByTestId('page-title').evaluate(el => el.getBoundingClientRect().top);
  const loadedHeader = await header();
  await paired.getByTestId('port-input').fill('80');
  assert.equal(await paired.getByTestId('port-save').isDisabled(), true);
  await paired.getByTestId('port-invalid').waitFor();
  const occupied = holdPort();
  const occupiedPort = await occupied.port;
  const ownerContext = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const owner = await ownerContext.newPage();
  try {
    // POST /login mints a device cookie. The address endpoint accepts only the file secret.
    await ownerContext.addCookies([{
      name: 'hboard_ui', value: secret, url: world.url, httpOnly: true, sameSite: 'Strict',
    }]);
    if (name === 'solo-day') {
      const shots = '/tmp/l7b-port';
      await mkdir(shots, { recursive: true });
      const settings = await (await ownerContext.request.get(world.url + '/v1/settings')).json();
      settings.daemon_address.listen = settings.listen;
      settings.daemon_address.url = 'http://' + settings.listen;
      await owner.route('**/v1/settings', route => route.request().method() === 'GET'
        ? route.fulfill({ json: settings })
        : route.continue());
      await owner.goto(world.url + '/app/settings/network?project=default');
      await owner.getByTestId('daemon-running').waitFor();
      assert.equal(await owner.getByTestId('daemon-address-diff').count(), 0);
      await owner.screenshot({ path: join(shots, 'normal-1280.png') });
      await owner.setViewportSize({ width: 390, height: 844 });
      await owner.screenshot({ path: join(shots, 'normal-390.png') });
      await owner.unroute('**/v1/settings');
      await owner.setViewportSize({ width: 1280, height: 900 });
    }
    await owner.goto(world.url + '/app/settings/network?project=default');
    await owner.getByTestId('daemon-saved').waitFor();
    const ownerHeader = await owner.getByTestId('page-title').evaluate(el => el.getBoundingClientRect().top);
    if (name === 'solo-day') {
      await owner.screenshot({ path: '/tmp/l7b-port/different-1280.png' });
      await owner.setViewportSize({ width: 390, height: 844 });
      await owner.screenshot({ path: '/tmp/l7b-port/different-390.png' });
      await owner.setViewportSize({ width: 1280, height: 900 });
      await owner.getByTestId('port-input').fill('80');
      await owner.screenshot({ path: '/tmp/l7b-port/error-1280.png' });
      await owner.setViewportSize({ width: 390, height: 844 });
      await owner.screenshot({ path: '/tmp/l7b-port/error-390.png' });
      await owner.setViewportSize({ width: 1280, height: 900 });
    }
    const wanted = await freePort();
    await owner.getByTestId('port-input').fill(String(occupiedPort));
    await owner.getByTestId('port-save').click();
    await owner.getByTestId('port-error').waitFor();
    assert.match(await owner.getByTestId('port-error').innerText(), /already in use/);
    assert.equal(await readFile(yamlPath, 'utf8'), beforeFile, 'port_in_use changed the daemon file');
    // The fixture writes daemon.yaml as one JSON line. The address editor rewrites a listen
    // line and refuses a file it cannot put back unchanged. Block YAML is the file shape it edits.
    await writeFile(yamlPath, blockYaml(JSON.parse(beforeFile)));
    await owner.getByTestId('port-input').fill(String(wanted));
    await owner.getByTestId('port-save').click();
    await owner.getByText('Saved. Restart hboard to use port ' + wanted + '.').waitFor();
    assert.equal(await owner.getByTestId('port-status').getAttribute('aria-live'), 'polite');
    assert.match(await owner.getByTestId('port-restart').innerText(), /hboard restart/);
    assert.match(await owner.getByTestId('port-url').innerText(), new RegExp('http://127\\.0\\.0\\.1:' + wanted));
    await owner.getByTestId('port-restart-note').waitFor();
    assert.match(await readFile(yamlPath, 'utf8'), new RegExp('127\\.0\\.0\\.1:' + wanted));
    assert.equal(await owner.getByTestId('page-title').evaluate(el => el.getBoundingClientRect().top), ownerHeader);
    assert.equal(await header(), loadedHeader);
    if (name === 'solo-day') {
      await owner.screenshot({ path: '/tmp/l7b-port/success-1280.png' });
      await owner.setViewportSize({ width: 390, height: 844 });
      await owner.screenshot({ path: '/tmp/l7b-port/success-390.png' });
    }
  } finally {
    occupied.stop();
    await ownerContext.close();
  }
  const fresh = await freePort();
  await paired.goto(world.url + '/app/settings/network?project=default');
  await paired.getByTestId('port-input').fill(String(fresh));
  await paired.getByTestId('port-save').click();
  await paired.getByTestId('port-local-only').waitFor();
  assert.equal(await paired.getByTestId('port-input').count(), 0);
  assert.equal(await header(), loadedHeader);
  console.log(JSON.stringify({ world: name, port: { card: true, invalid: true, occupied: occupiedPort, saved: true, forbidden: true, header: loadedHeader } }));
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

    await checkSettingsHeader(page, world.url);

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

    if (name !== 'degraded') await checkTimingAgainstDaemon(world, context, page, settings);
    if (name !== 'degraded') await checkDaemonPort(world, browser, page, secret);

    const sections = [
      ['/app/settings/account', 'Account', 'This browser is signed in'],
      ['/app/settings/projects', 'Projects', settings.projects[0].name],
      ['/app/settings/network', 'Network', settings.listen],
      ['/app/settings/timing', 'Timing', name === 'degraded' ? 'This information is unavailable.' : 'Build lease'],
      ['/app/settings/about', 'About', about.versions.commit],
    ] as const;
    for (const width of widths) {
      await page.setViewportSize({ width, height: width === 160 ? 400 : 900 });
      for (const [path, heading, text] of sections) {
        if (name === 'degraded' && (path.endsWith('/projects') || path.endsWith('/network') || path.endsWith('/about') || path.endsWith('/timing'))) {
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
    await page.getByTestId('settings-this-device').getByTestId('sign-out').click();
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
