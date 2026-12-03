import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';
import { questionPlan, withWorld, type WorldName } from './world';

// Usage: bun scripts/check-questions.ts [solo-day|overnight|crowded|hostile|multilingual|degraded]
const name = (process.argv[2] ?? 'solo-day') as WorldName;
const plan = questionPlan[name];
assert(plan, 'Choose a world with passed questions: ' + Object.keys(questionPlan).join(', '));
const [passedCount] = plan;
const answerPath = '/v1/owner/questions/answer';

await withWorld(name, async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const phone = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const page = await phone.newPage();
    await pairForTest(page, world.pairLink('Questions fixture'));
    const sends: unknown[] = [];
    page.on('request', request => {
      if (request.method() === 'POST' && new URL(request.url()).pathname === answerPath) {
        sends.push(request.postDataJSON());
      }
    });
    const listed = async () => (await world.owner('/v1/owner/questions')).questions as
      { id: string; question: string; record_id: string }[];
    const questions = await listed();
    assert.equal(questions.length, passedCount, 'The fixture passed-question count');

    await page.goto(world.url + '/app/');
    const list = page.getByTestId('questions-list');
    await list.waitFor({ timeout: 7500 });
    const cards = list.locator('[data-testid^="question-"]');
    assert.equal(await cards.count(), passedCount);
    assert.equal(await list.locator('img').count(), 0, 'Question text must render as text, not markup');
    await list.getByText(questions[0].question.slice(0, 10), { exact: false }).first().waitFor();
    const filter = page.getByTestId('filter-all');
    assert.ok(await list.evaluate((section, button) =>
      Boolean(section.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING),
      await filter.elementHandle()), 'Questions must precede the filters');
    assert.equal(await page.getByText('Nothing needs you right now.', { exact: true }).count(), 0);
    console.log(JSON.stringify({ world: name, scenario: 'listed', questions: passedCount }));

    const field = list.getByLabel('Answer', { exact: true });
    const send = list.getByRole('button', { name: 'Send answer', exact: true });
    await cards.nth(0).getByRole('button', { name: 'Answer', exact: true }).click();
    await field.waitFor();
    await list.getByText('Answers can be up to 8 KiB (8192 bytes).', { exact: true }).waitFor();
    await field.press('Escape');
    await field.waitFor({ state: 'detached' });
    assert.equal(sends.length, 0);

    await cards.nth(0).getByRole('button', { name: 'Answer', exact: true }).click();
    await field.fill('   ');
    await send.click();
    await list.getByText('Write an answer before sending.', { exact: true }).waitFor();
    assert.equal(sends.length, 0);
    console.log(JSON.stringify({ world: name, scenario: 'blank answer', sent: 0 }));

    await field.fill('a'.repeat(8193));
    await send.click();
    await page.getByText('This answer is over 8 KiB. Shorten it and send again.', { exact: true }).waitFor();
    assert.equal(sends.length, 0);
    console.log(JSON.stringify({ world: name, scenario: 'oversize answer', bytes: 8193, sent: 0 }));

    await field.fill('src/lib.rs');
    const reply = page.waitForResponse(response => response.request().method() === 'POST' &&
      new URL(response.url()).pathname === answerPath, { timeout: 7500 });
    await send.click();
    assert.equal((await reply).status(), 200);
    await page.getByText('Answer sent. The agent can read it now.', { exact: true }).waitFor();
    await page.waitForFunction(count => document.querySelectorAll('[data-testid^="question-"]').length === count, passedCount - 1);
    assert.deepEqual(sends[0], { question_id: questions[0].id, answer: 'src/lib.rs' });
    const read = await world.agent('read_item', { record_id: questions[0].record_id });
    const answered = (read.questions as { id: string; state: string; answer: string }[]).find(row => row.id === questions[0].id);
    assert.equal(answered?.state, 'answered');
    assert.equal(answered?.answer, 'src/lib.rs', 'The asking agent must read the answer back');
    console.log(JSON.stringify({ world: name, scenario: 'answer and read_item', status: 200, readBack: true }));

    if (passedCount > 1) {
      // Commit the competing answer after the browser submits but before its request reaches the daemon.
      // This keeps background refreshes from closing the form before the click.
      await page.route('**/v1/owner/questions/answer**', async route => {
        await world.owner(answerPath, { question_id: questions[1].id, answer: 'answered elsewhere' });
        await route.continue();
      }, { times: 1 });
      await cards.nth(0).getByRole('button', { name: 'Answer', exact: true }).click();
      await field.fill('typed in the browser');
      await send.click();
      await page.getByText('This question was already answered. The stored answer is shown below and the list is reloaded.', { exact: true }).waitFor();
      await page.getByText('answered elsewhere', { exact: true }).waitFor();
      await page.waitForFunction(count => document.querySelectorAll('[data-testid^="question-"]').length === count,
        passedCount - 2, { timeout: 7500 });
      console.log(JSON.stringify({ world: name, scenario: 'answered elsewhere', shownStored: true, listedAfter: passedCount - 2 }));
    }
    assert.deepEqual((await listed()).map(question => question.id), questions.slice(2).map(question => question.id),
      'Only the answered questions leave the inbox');
  } finally {
    await browser.close();
  }
});
