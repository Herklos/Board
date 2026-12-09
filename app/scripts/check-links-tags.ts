import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { withWorld } from './world';

const shots = join(import.meta.dir, '../.work/l11');
await mkdir(shots, { recursive: true });

await withWorld('links-tags', async world => {
  const file = (body: Record<string, unknown>) => world.owner('/v1/records?project=default', body);
  const openTask = await file({
    title: 'Open dependency', criterion: 'Still open', workflow: 'coding-task', domains: ['code'],
    fields: { tags: ['alpha', 'beta', 'gamma', 'delta'] },
  });
  const openId = openTask.result.record_id as string;
  const settled = await file({
    title: 'Settled note', criterion: 'Settled note', workflow: 'coding-task',
    domains: ['product'], fields: { tags: ['alpha'] },
  });
  const settledId = settled.result.record_id as string;
  const blocked = await file({
    title: 'Blocked task', criterion: 'Waits on the open task', workflow: 'coding-task', domains: ['code'],
    fields: { tags: ['alpha'] },
    links: [{ type: 'depends_on', target: openId }, { type: 'related_to', target: settledId }],
  });
  const blockedId = blocked.result.record_id as string;
  await file({
    title: 'Incoming block', criterion: 'Points at the open task', workflow: 'coding-task', domains: ['code'],
    links: [{ type: 'depends_on', target: openId }],
  });
  const absent = JSON.stringify([{ type: 'depends_on', target: 'default#absent' }]).replaceAll("'", "''");
  const stored = spawnSync('sqlite3', [
    join(world.folder, 'default/board.db'),
    `UPDATE records SET links_json = '${absent}' WHERE id = '${settledId}'`,
  ]);
  assert.equal(stored.status, 0, stored.stderr.toString());

  assert(process.env.HBOARD_BIN, 'HBOARD_BIN must point at the real daemon binary');
  const issued = world.command(['token', 'create', '--role', 'builder', '--machine', 'links-role', '--project', 'default']);
  const token = (issued.match(/"token"\s*:\s*"([^"]+)"/) ?? issued.match(/\b(hb\S+)/))?.[1];
  assert(token, 'role token was not issued: ' + issued);
  const denied = await fetch(`${world.url}/v1/owner/devices?view=links&project=default`, {
    headers: { Authorization: `Bearer ${token}` },
  });
  assert.equal(denied.ok, false, 'a role token must not count as the owner');

  const server = await chromium.launchServer({ executablePath: process.env.CHROME, headless: true });
  try {
    const browser = await chromium.connect(server.wsEndpoint());
    const context = await browser.newContext();
    await context.addCookies([{ name: 'hboard_ui', url: world.url,
      value: (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim() }]);
    const page = await context.newPage();
    page.setDefaultTimeout(12000);
    const boardCalls: string[] = [];
    const patches: string[] = [];
    page.on('request', request => {
      const url = new URL(request.url());
      if (url.pathname === '/v1/board') boardCalls.push(url.search);
      if (request.method() === 'PATCH' && url.pathname.includes('/links-tags')) patches.push(request.postData() ?? '');
    });
    const openBoard = async (width: number, query = '') => {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${world.url}/app/board?project=default${query}`);
      await page.getByTestId('tag-filter').waitFor();
    };
    let releaseBoard = () => {};
    const boardGate = new Promise<void>(resolve => { releaseBoard = resolve; });
    let heldBoard = false;
    await page.route('**/v1/board?*', async route => {
      if (!heldBoard) {
        heldBoard = true;
        await boardGate;
      }
      await route.continue();
    });
    await page.setViewportSize({ width: 390, height: 900 });
    await page.goto(`${world.url}/app/board?project=default`);
    await page.getByTestId('link-tags-meta').waitFor();
    const loadingHeight = (await page.getByTestId('link-tags-meta').boundingBox())?.height;
    releaseBoard();
    await page.getByTestId(`board-record-${blockedId}`).waitFor();
    const loadedHeight = (await page.getByTestId(`board-record-${blockedId}`).getByTestId('link-tags-meta').boundingBox())?.height;
    assert.equal(loadedHeight, loadingHeight, 'card meta height changed from loading to loaded');
    await openBoard(390);
    await page.screenshot({ path: join(shots, 'board-390.png'), fullPage: true });
    const card = page.getByTestId(`board-record-${blockedId}`);
    await card.getByText('alpha', { exact: true }).waitFor();
    await card.getByText(/Blocked by 1/).waitFor();
    const tagged = page.getByTestId(`board-record-${openId}`);
    await tagged.getByText('+1', { exact: true }).waitFor();
    await page.goto(`${world.url}/app/roadmap?project=default`);
    await page.getByTestId('tag-filter').selectOption('alpha');
    await page.waitForURL(/tag=alpha/);
    await page.goto(`${world.url}/app/board/${encodeURIComponent(blockedId)}?project=default`);
    await page.getByText('Depends on').waitFor();
    await page.getByText('Open dependency').waitFor();
    await page.goto(`${world.url}/app/board/${encodeURIComponent(settledId)}?project=default`);
    await page.getByText('Not found: default#absent').waitFor();

    await openBoard(1280);
    await page.screenshot({ path: join(shots, 'board-1280.png'), fullPage: true });
    boardCalls.length = 0;
    await page.getByTestId('tag-filter').selectOption('alpha');
    await page.waitForURL(/tag=alpha/);
    assert(page.url().includes('domain=') === false || page.url().includes('tag=alpha'));
    await page.getByTestId(`board-record-${blockedId}`).waitFor();
    assert(boardCalls.some(search => search.includes('tag=alpha') && !search.includes('after=')));
    await page.goto(`${world.url}/app/board?project=default&domain=code&tag=alpha`);
    await page.waitForURL(/domain=code/);
    await page.waitForURL(/tag=alpha/);
    await page.getByTestId(`board-record-${blockedId}`).waitFor();
    await page.getByTestId('tag-filter').selectOption('');
    assert(page.url().includes('domain=code'));
    assert(!page.url().includes('tag='));

    await page.goto(`${world.url}/app/new?project=default`);
    await page.getByTestId('tag-editor').waitFor();
    assert.equal(await page.getByTestId('tag-draft').isDisabled(), false);
    await page.getByTestId('depends-new').fill('Created dependency');
    await page.getByRole('textbox', { name: 'Title', exact: true }).fill('Parent with dependency');
    await page.getByRole('textbox', { name: 'Criterion', exact: true }).fill('Parent is filed');
    await page.getByRole('button', { name: 'Create item' }).click();
    await page.getByTestId('created-status').waitFor();
    await page.getByText('Created dependency').waitFor();

    await page.goto(`${world.url}/app/board/${encodeURIComponent(openId)}?project=default`);
    await page.getByTestId('dependency-target').fill(blockedId);
    await page.getByTestId('add-dependency').click();
    await page.getByTestId('links-status').waitFor();
    assert.match(await page.getByTestId('links-status').innerText(), /cycle|closes/i);
    assert(patches.some(body => {
      const parsed = JSON.parse(body) as { tags?: unknown; links?: { type?: string; target?: string; new?: { title?: string; kind?: string; criterion?: string } }[] };
      return !('tags' in parsed) && Array.isArray(parsed.links) && parsed.links.every(link => {
        const keys = Object.keys(link).sort();
        const contractKeys = keys.join(',') === 'target,type'
          || (keys.join(',') === 'new,type' && link.new && Object.keys(link.new).sort().join(',') === 'criterion,kind,title');
        return contractKeys;
      });
    }), patches.join('\n'));
    await page.getByTestId('dependency-target').fill(settledId);
    await page.getByTestId('add-dependency').click();
    await page.getByTestId('links-status').waitFor();
    assert.doesNotMatch(await page.getByTestId('links-status').innerText(), /idempotency|already belongs/i);

    await page.goto(`${world.url}/app/new?project=default`);
    await page.getByTestId('tag-draft').fill('Bad Tag!');
    await page.getByTestId('add-tag').click();
    await page.getByText('That tag is not a valid label.').waitFor();
    assert.equal(await page.getByText('bad tag!', { exact: true }).count(), 0);
    await page.goto(`${world.url}/app/new?project=default`);
    const many = Array.from({ length: 11 }, (_, index) => `New ${index}`).join('\n');
    await page.getByRole('textbox', { name: 'Title', exact: true }).fill('Too many links');
    await page.getByRole('textbox', { name: 'Criterion', exact: true }).fill('Over the cap');
    await page.getByTestId('depends-new').fill(many);
    await page.getByRole('button', { name: 'Create item' }).click();
    await page.getByText('This item has more than 10 new records or 30 links.').waitFor();

    await page.route('**/v1/owner/devices?view=links**', route => route.fulfill({ status: 403, contentType: 'application/json', body: '{"ok":false}' }));
    await page.goto(`${world.url}/app/new?project=default`);
    await page.getByRole('textbox', { name: 'Title', exact: true }).waitFor();
    assert.equal(await page.getByTestId('tag-editor').count(), 0);
    await page.unroute('**/v1/owner/devices?view=links**');
    await page.route('**/v1/owner/devices?view=links**', route => route.abort());
    await page.goto(`${world.url}/app/new?project=default`);
    await page.getByRole('textbox', { name: 'Title', exact: true }).waitFor();
    assert.equal(await page.getByTestId('tag-editor').count(), 0, 'a failed owner check must hide the tag field');

    await page.setViewportSize({ width: 390, height: 900 });
    await page.keyboard.press('Tab');
    const focused = await page.evaluate(() => {
      const node = document.activeElement as HTMLElement | null;
      if (!node) return '';
      return getComputedStyle(node).outlineStyle;
    });
    assert.notEqual(focused, 'none');
    const contract = await Bun.file(join(import.meta.dir, '../ui/app.contract')).text();
    assert(contract.includes('if owner'));
    assert.equal(settledId.length > 0, true);
  } finally {
    await server.close();
  }
});
