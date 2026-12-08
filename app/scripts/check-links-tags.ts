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

  const server = await chromium.launchServer({ executablePath: process.env.CHROME, headless: true });
  try {
    const browser = await chromium.connect(server.wsEndpoint());
    const context = await browser.newContext();
    await context.addCookies([{ name: 'hboard_ui', url: world.url,
      value: (await Bun.file(join(world.folder, 'home/.hboard/ui-secret')).text()).trim() }]);
    const page = await context.newPage();
    page.setDefaultTimeout(12000);
    const boardCalls: string[] = [];
    page.on('request', request => {
      const url = new URL(request.url());
      if (url.pathname === '/v1/board') boardCalls.push(url.search);
    });
    const openBoard = async (width: number, query = '') => {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${world.url}/app/board?project=default${query}`);
      await page.getByTestId('tag-filter').waitFor();
    };
    await openBoard(390);
    await page.screenshot({ path: join(shots, 'board-390.png'), fullPage: true });
    const card = page.getByTestId(`board-record-${blockedId}`);
    await card.getByText('alpha', { exact: true }).waitFor();
    await card.getByText(/Blocked by 1/).waitFor();
    const tagged = page.getByTestId(`board-record-${openId}`);
    await tagged.getByText('+1', { exact: true }).waitFor();
    const before = await card.boundingBox();
    await page.reload();
    await page.getByTestId(`board-record-${blockedId}`).waitFor();
    const after = await page.getByTestId(`board-record-${blockedId}`).boundingBox();
    assert(before && after && before.height === after.height, 'card height changed after load');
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

    await page.goto(`${world.url}/app/new?project=default`);
    await page.getByTestId('tag-draft').fill('Bad Tag!');
    await page.getByTestId('add-tag').click();
    await page.getByRole('textbox', { name: 'Title', exact: true }).fill('Bad tags');
    await page.getByRole('textbox', { name: 'Criterion', exact: true }).fill('Rejected tag');
    await page.getByRole('button', { name: 'Create item' }).click();
    await page.getByText(/not valid/i).waitFor();
    await page.goto(`${world.url}/app/new?project=default`);
    const many = Array.from({ length: 11 }, (_, index) => `New ${index}`).join('\n');
    await page.getByRole('textbox', { name: 'Title', exact: true }).fill('Too many links');
    await page.getByRole('textbox', { name: 'Criterion', exact: true }).fill('Over the cap');
    await page.getByTestId('depends-new').fill(many);
    await page.getByRole('button', { name: 'Create item' }).click();
    await page.getByRole('status').filter({ hasText: /10 new records/i }).waitFor();

    await page.route('**/v1/owner/devices?view=links**', route => route.fulfill({ status: 403, contentType: 'application/json', body: '{"ok":false}' }));
    await page.goto(`${world.url}/app/new?project=default`);
    await page.getByRole('textbox', { name: 'Title', exact: true }).waitFor();
    assert.equal(await page.getByTestId('tag-editor').count(), 0);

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
