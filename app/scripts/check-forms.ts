import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

await withWorld('solo-day', async world => {
  const dir = join(import.meta.dir, '../.work/z8');
  await mkdir(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const phone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const page = await phone.newPage();
    await pairForTest(page, world.pairLink('Form fixture'));
    const title = page.getByLabel('Title', { exact: true });
    const criterion = page.getByLabel('Criterion', { exact: true });
    const submit = page.getByRole('button', { name: 'Create item', exact: true });
    const pathname = '/v1/records';
    const sends: string[] = [];
    page.on('request', request => {
      if (request.method() === 'POST' && new URL(request.url()).pathname === pathname) {
        sends.push(request.headers()['idempotency-key'] ?? '');
      }
    });
    const open = async () => {
      await page.goto(world.url + '/app/new');
      await submit.waitFor({ timeout: 7500 });
      await page.getByRole('button', { name: 'More options' }).click();
      await page.getByLabel('Workflow', { exact: true }).fill('world-review');
    };
    const count = async () => ((await world.owner('/v1/board')).records as unknown[]).length;
    const run = async (label: string, titleValue: string, criterionValue: string) => {
      await open();
      await title.fill(titleValue);
      await criterion.fill(criterionValue);
      const event = page.waitForResponse(response => response.request().method() === 'POST' &&
        new URL(response.url()).pathname === pathname, { timeout: 7500 });
      await submit.click();
      const response = await event;
      const body = await response.json().catch(() => ({}));
      console.log(JSON.stringify({ scenario: label, status: response.status(), code: body.error?.code,
        titleChars: [...titleValue].length, criterionBytes: Buffer.byteLength(criterionValue) }));
      return { status: response.status(), body, key: sends.at(-1)! };
    };

    await open();
    await submit.click();
    await page.getByText('Enter a title and criterion.', { exact: true }).waitFor();
    await title.fill('   ');
    await criterion.fill(' \t  ');
    await submit.click();
    await page.getByText('Enter a title and criterion.', { exact: true }).waitFor();
    assert.equal(sends.length, 0);
    console.log(JSON.stringify({ scenario: 'empty and whitespace', submissions: 0 }));

    for (const length of [199, 200, 201]) {
      const result = await run('title threshold', 'É'.repeat(length), 'A valid criterion');
      assert.equal(result.status, length <= 200 ? 200 : 409);
    }
    for (const bytes of [8191, 8192, 8193]) {
      const result = await run('criterion threshold', 'Boundary ' + bytes, 'a'.repeat(bytes));
      assert.equal(result.status, bytes <= 8192 ? 200 : 409);
    }
    const huge = await run('large paste', 'Large paste', 'a'.repeat(102400));
    assert.equal(huge.status, 409);

    await open();
    await title.fill('Offline draft 👩🏽‍💻');
    await criterion.fill('Checks preserve Unicode 日本語 and the draft');
    const records = (await world.owner('/v1/board')).records;
    await page.getByLabel('Cited items', { exact: true }).fill(records.slice(0, 2).map((row: { id: string }) => row.id).join(', '));
    await criterion.focus();
    await page.setViewportSize({ width: 360, height: 440 });
    await submit.scrollIntoViewIfNeeded();
    assert(await submit.isVisible());
    await page.screenshot({ path: join(dir, '440px-visible-area.png') });
    const before = await count();
    await phone.setOffline(true);
    await submit.click();
    await page.getByText('Could not create this item.', { exact: true }).waitFor();
    assert.equal(await title.inputValue(), 'Offline draft 👩🏽‍💻');
    assert.equal(await count(), before);
    await phone.setOffline(false);
    const success = page.waitForResponse(response => response.request().method() === 'POST' && new URL(response.url()).pathname === pathname);
    await submit.evaluate((button: HTMLButtonElement) => { button.click(); button.click(); });
    const created = await success;
    assert.equal(created.status(), 200);
    const { result } = await created.json();
    // The highlighted Board row can repeat this text, so read the status element itself.
    const createdStatus = page.getByTestId('created-status');
    await createdStatus.waitFor();
    assert.equal(await createdStatus.innerText(), 'Item created.');
    assert.equal(await count(), before + 1);
    const currentRecord = (await world.owner('/v1/records/' + encodeURIComponent(result.record_id))).record;
    const cited = JSON.parse(currentRecord.fields_json ?? '{}').cited ?? [];
    assert(records.slice(0, 2).every((row: { id: string }) => cited.includes(row.id)),
      'The cited field must store the comma-separated record ids');
    const priorKey = sends.at(-1)!;
    assert(priorKey.length > 0);
    await page.reload();
    const replay = await phone.request.post(world.url + pathname, {
      headers: { Origin: world.url, 'Idempotency-Key': priorKey },
      data: { title: 'Offline draft 👩🏽‍💻', criterion: 'Checks preserve Unicode 日本語 and the draft' },
    });
    assert.equal(replay.status(), 200);
    assert.equal((await replay.json()).result.record_id, result.record_id);
    assert.equal(await count(), before + 1);
    console.log(JSON.stringify({ scenario: 'offline, double submit, cited items and idempotency after reload',
      created: 1, cited: 2, shortViewportReachable: true }));

    const bad = await phone.request.post(world.url + pathname, { headers: { Origin: world.url }, data: { title: '', criterion: '' } });
    assert.equal(bad.status(), 400);
    assert.equal((await bad.json()).error.code, 'bad_fields');
    console.log(JSON.stringify({ scenario: 'daemon bad_fields', status: bad.status(), code: 'bad_fields' }));
  } finally {
    await browser.close();
  }
});
