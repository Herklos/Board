import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

if (Bun.spawnSync(['sqlite3', '-version']).exitCode !== 0) {
  console.log('NOT RUN: sqlite3 is unavailable');
  process.exit(0);
}

await withWorld('overnight', async world => {
  await world.stop();
  const result = Bun.spawnSync(['sqlite3', join(world.folder, 'default/board.db'), `
    UPDATE approvals
    SET created_at = strftime('%Y-%m-%dT%H:%M:%SZ', created_at, '-90000 seconds')
    WHERE id IN (SELECT id FROM approvals WHERE state = 'pending' ORDER BY id DESC LIMIT 5);
    SELECT changes();
  `], { stdout: 'pipe', stderr: 'pipe' });
  assert.equal(result.exitCode, 0, 'Fixture approval aging failed');
  assert.equal(result.stdout.toString().trim(), '5');
  await world.start();
  const { approvals } = await world.owner('/v1/needs-you');
  const aged = new Set(approvals.filter((item: { created_at: string }) =>
    Date.now() - Date.parse(item.created_at) > 24 * 3600 * 1000).map((item: { id: string }) => item.id));
  assert.equal(aged.size, 5);
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  const dir = join(import.meta.dir, '../.work/z1-aged');
  await mkdir(dir, { recursive: true });
  try {
    const phone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const page = await phone.newPage();
    await pairForTest(page, world.pairLink('Reminder fixture'));
    const list = page.getByTestId('inbox-list');
    await list.getByTestId('inbox-approval:' + approvals[0].id).waitFor();
    const keys = await list.locator('[data-testid^="inbox-approval:"]').evaluateAll(elements => elements.map(el => {
      const r = el.getBoundingClientRect();
      return { id: el.getAttribute('data-testid')?.slice('inbox-approval:'.length), text: (el as HTMLElement).innerText,
        width: r.width, height: r.height, withinHorizontalViewport: r.left >= 0 && r.right <= innerWidth };
    }));
    assert.equal(keys.length, 25);
    console.log(JSON.stringify({ scenario: 'five aged approvals', aged: aged.size,
      ranks: keys.flatMap((row, i) => aged.has(row.id) ? [i + 1] : []),
      wording: keys.filter(row => aged.has(row.id)).map(row => row.text.split('\n')[1]),
      shortSideAtLeast44: keys.every(row => Math.min(row.width, row.height) >= 44),
      withinHorizontalViewport: keys.every(row => row.withinHorizontalViewport) }));
    await page.screenshot({ path: join(dir, 'inbox-360.png') });
    await list.getByTestId('inbox-approval:' + [...aged][0]).tap();
    const detail = page.getByTestId('inbox-detail');
    await detail.getByRole('button', { name: 'Reject', exact: true }).tap();
    await detail.getByRole('textbox').focus();
    const edit = { approveWhileTyping: await detail.getByRole('button', { name: 'Approve', exact: true }).isVisible(),
      rejectWhileTyping: await detail.getByRole('button', { name: 'Reject', exact: true }).isVisible(),
      confirmationWhileTyping: await detail.getByRole('button', { name: 'Send rejection', exact: true }).isVisible() };
    await page.screenshot({ path: join(dir, 'note-editor-360.png') });
    console.log(JSON.stringify({ scenario: 'note editor', ...edit }));
  } finally {
    await browser.close();
  }
});
