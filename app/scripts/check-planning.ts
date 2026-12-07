import assert from 'node:assert/strict';
import { join } from 'node:path';
import { mkdir } from 'node:fs/promises';
import { Database } from 'bun:sqlite';
import { chromium, type Page } from '../.exact/node_modules/playwright-core/index.mjs';
import type { Approval } from '../ui/api';
import { documentTemplates } from '../ui/product';
import { pairForTest } from './native-pair';
import { withWorld } from './world';

async function fits(page: Page) {
  for (const width of [160, 320, 768, 1280]) {
    await page.setViewportSize({ width, height: 900 });
    await page.waitForFunction(wide => {
      const nav = document.querySelector('[role="navigation"]');
      return nav && Boolean(document.querySelector('[data-testid="mobile-tabs"]')) === !wide;
    }, width >= 1024);
    const measured = await page.evaluate(() => document.documentElement.scrollWidth);
    assert(measured <= width + 1, new URL(page.url()).pathname + ' scrolls to ' + measured + ' at ' + width);
  }
}

async function capture(page: Page, name: string) {
  const dir = process.env.UI_PLANNING_OUTPUT;
  if (!dir) return;
  await mkdir(dir, { recursive: true });
  for (const [width, height] of [[390, 844], [1280, 900]]) {
    await page.setViewportSize({ width, height });
    await page.evaluate(async () => {
      await document.fonts.ready;
      window.scrollTo(0, 0);
    });
    await page.screenshot({ path: join(dir, `${name}-${width}x${height}.png`), animations: 'disabled' });
  }
}

async function submit(page: Page, endpoint: RegExp) {
  const response = page.waitForResponse(item =>
    endpoint.test(new URL(item.url()).pathname) && item.request().method() === 'POST');
  await page.getByRole('button', { name: 'File proposal' }).click();
  const reply = await response;
  const payload = await reply.json();
  assert(reply.ok() && payload.ok, JSON.stringify(payload));
  await page.getByText('Proposal filed for review.', { exact: true }).waitFor();
  return String(payload.result.record_id);
}

if (process.argv[2] === 'org-sharing') {
  await withWorld('org-sharing', async world => {
    const { id, approval } = await world.proposeSharedPersona();
    const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
    try {
      const page = await browser.newPage();
      page.setDefaultTimeout(7500);
      await pairForTest(page, world.pairLink('Shared persona fixture'));
      const impact = page.getByTestId('inheritance-impact');
      const document = world.url + '/app/product/document/' + encodeURIComponent(id) + '?project=org';
      await page.goto(world.url + '/app/needs/' + encodeURIComponent('approval:' + approval.id) + '?project=org');
      await impact.getByText('Inherited by web (persona)', { exact: true }).waitFor();
      await impact.getByText(/Tasks already claimed keep/).waitFor();
      await fits(page);
      await page.goto(document);
      await impact.getByText(/Approving changes/).waitFor();
      await fits(page);
      await world.owner('/v1/approvals/' + encodeURIComponent(approval.id) + '/decide?project=org',
        { decision: 'approve', summary_hash: approval.summary_hash });
      await page.goto(document);
      await impact.getByText('Inherited by web (persona)', { exact: true }).waitFor();
      assert.equal(await impact.getByText(/Approving changes/).count(), 0);
      await fits(page);
      console.log('Shared persona impact verified before and after approval at four widths');
    } finally {
      await browser.close();
    }
  });
  process.exit(0);
}

await withWorld('empty', async world => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  page.setDefaultTimeout(7500);
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  const trace: string[] = [];
  page.on('response', reply => {
    const path = new URL(reply.url()).pathname;
    if (path.startsWith('/v1/')) trace.push(path + ' ' + reply.status());
  });
  page.on('console', message => { if (message.type() === 'error') trace.push(message.text()); });
  try {
    await pairForTest(page, world.pairLink('Planning fixture'));
    const nav = page.getByRole('navigation');
    const title = page.getByTestId('page-title');
    async function open(path: string) {
      await page.goto(world.url + '/app/' + path + '?project=default');
    }
    const navLink = (name: string) => nav.getByRole('link', { name, exact: true });
    // Product documents are reached from the Product domain.
    const openProduct = async () => {
      await navLink('Domains').click();
      await page.getByTestId('domain-card-product').click();
      await page.getByTestId('domain-documents').click();
    };
    // Roadmap and Releases are tabs of the Project page now, not sidebar items.
    const projectTab = {
      click: async (tab: string) => {
        await page.getByRole('navigation', { name: 'Main', exact: true }).getByRole('link', { name: 'Board', exact: true }).click();
        await page.getByRole('navigation', { name: 'Project', exact: true }).getByRole('link', { name: tab, exact: true }).click();
      },
    };
    const approvalFor = async (id: string) => {
      const { approvals } = await world.owner('/v1/needs-you?project=default') as { approvals: Approval[] };
      const approval = approvals.find(item => item.record?.id === id);
      assert(approval, 'Real owner gate missing for ' + id);
      return approval;
    };
    const approve = async (id: string) => {
      const approval = await approvalFor(id);
      await world.owner('/v1/approvals/' + encodeURIComponent(approval.id) + '/decide?project=default',
        { decision: 'approve', summary_hash: approval.summary_hash });
    };
    const critic = await world.joinRole('critic', 'design');
    const challenger = await world.joinRole('challenger', 'planning');
    type Reviewer = typeof critic;
    const review = async (actor: Reviewer, id: string) => {
      const result = await actor('claim_next', { record_id: id });
      assert(result?.step_id, 'Review claim missing for ' + id + ' ' + JSON.stringify(result));
      await actor('verify', { step_id: result.step_id, decision: 'accept', note: 'Checked in the UI fixture.' });
    };

    await projectTab.click('Roadmap');
    await page.getByText('No phases or epics yet.').waitFor();
    await fits(page);
    await projectTab.click('Releases');
    await page.getByText('No releases yet.').waitFor();
    await openProduct();
    await page.getByText('No product documents yet.').waitFor();

    const longName = 'Plan' + 'LongName'.repeat(12);
    const phase = await world.owner('/v1/records?project=default', {
      kind: 'phase', workflow: 'roadmap-change', title: longName, criterion: 'Complete the work',
    });
    const milestone = await world.owner('/v1/records?project=default', {
      kind: 'milestone', workflow: 'roadmap-change', title: 'Review checkpoint', criterion: '2026-12-10',
    });

    await projectTab.click('Releases');
    await page.getByRole('link', { name: 'Propose a release' }).click();
    await page.getByLabel('Version').fill('2.4.0');
    await page.getByLabel('Target date (YYYY-MM-DD)').fill('2026-12-19');
    await page.getByLabel('Workflow').fill('release-run');
    await page.getByRole('button', { name: 'Planning fields and links' }).click();
    await page.getByLabel('Fields (JSON)').fill(JSON.stringify({ notes_ref: 'notes-draft', checklist: [{ done: true }, { done: false }] }));
    await page.getByLabel('Links (JSON)').fill(JSON.stringify([{ type: 'depends_on', target: milestone.result.record_id }]));
    const releaseId = await submit(page, /^\/v1\/records$/);

    await world.owner('/v1/records?project=default', {
      kind: 'epic', workflow: 'roadmap-change', title: 'Ship the planning views', criterion: 'Verify linked work',
      links: [
        { type: 'part_of', target: phase.result.record_id },
        { type: 'targets', target: releaseId },
        { type: 'depends_on', target: milestone.result.record_id },
      ],
    });
    await projectTab.click('Releases');
    const releaseLink = page.getByRole('link', { name: /2\.4\.0/ });
    await releaseLink.waitFor();
    await capture(page, 'releases');
    await releaseLink.click();
    await page.getByText('Checklist 1/2 complete').waitFor();
    await page.getByText('notes-draft', { exact: true }).waitFor();
    await page.getByRole('link', { name: 'Ship the planning views', exact: true }).waitFor();
    await page.getByRole('link', { name: 'Review checkpoint', exact: true }).waitFor();
    await fits(page);
    await capture(page, 'release');

    await projectTab.click('Roadmap');
    await page.getByRole('heading', { name: longName, exact: true }).waitFor();
    await page.getByLabel('Filter by release').selectOption(releaseId);
    await page.getByText('0/0 tasks complete', { exact: true }).waitFor();
    await page.getByText('Blocked by', { exact: true }).waitFor();
    await fits(page);
    await capture(page, 'roadmap');
    await page.getByRole('link', { name: 'Propose an item' }).click();
    await page.getByLabel('Planning item type').selectOption('milestone');
    await page.getByLabel('Owner note').fill('Browser checkpoint');
    await page.getByLabel('Date or condition').fill('2026-12-14');
    const checkpoint = await submit(page, /^\/v1\/records$/);
    await page.getByRole('link', { name: 'Open Needs you' }).click();
    await page.getByTestId('inbox-list').waitFor();
    await review(challenger, checkpoint);
    const approval = await approvalFor(checkpoint);
    const approvalLink = page.getByTestId('inbox-approval:' + approval.id);
    await approvalLink.click({ timeout: 15000 });
    await page.getByText('Agent notes', { exact: true }).waitFor();
    // A new item diffs against empty content: every line is added, none removed (WO-27 pm_diff).
    const newDiff = page.getByTestId('pm-diff');
    await newDiff.waitFor();
    const newMarks = await newDiff.getByTestId('pm-diff-line').evaluateAll(rows => rows.map(row => row.firstElementChild?.textContent));
    assert(newMarks.length > 0 && newMarks.every(mark => mark === '+'), 'A new item should only add lines: ' + newMarks);
    await newDiff.getByText(/Browser checkpoint/).first().waitFor();
    await fits(page);
    await capture(page, 'planning-approval');
    await approve(checkpoint);
    await open('roadmap/change/' + encodeURIComponent(checkpoint));
    const pmFields = page.getByLabel('Fields (JSON)');
    await pmFields.waitFor();
    const previous = JSON.parse(await pmFields.inputValue());
    assert.equal(previous.owner_note, 'Browser checkpoint');
    await pmFields.fill(JSON.stringify({ ...previous, owner_note: 'Revised browser checkpoint' }));
    assert.equal(await submit(page, /\/proposals$/), checkpoint);
    // The change against the approved revision shows only the changed line, removed then added.
    await review(challenger, checkpoint);
    const changed = await approvalFor(checkpoint);
    assert.match(changed.pm_diff ?? '', /^- .*owner_note.*Browser checkpoint/m);
    await page.goto(world.url + '/app/needs/' + encodeURIComponent('approval:' + changed.id) + '?project=default');
    const changeDiff = page.getByTestId('pm-diff');
    await changeDiff.waitFor();
    const changeLines = await changeDiff.getByTestId('pm-diff-line').allInnerTexts();
    assert(changeLines.some(line => line.startsWith('-') && line.includes('Browser checkpoint')), changeLines.join(' | '));
    assert(changeLines.some(line => line.startsWith('+') && line.includes('Revised browser checkpoint')), changeLines.join(' | '));
    await fits(page);
    await approve(checkpoint);

    // A release proposal with a changed date: the owner's draft is approved, then a later edit moves the date.
    const initial = await world.owner('/v1/records?project=default', {
      kind: 'release', workflow: 'release-initial', title: '1.0.0', criterion: '2026-12-20',
    });
    const initialId = String(initial.result.record_id);
    // A release belongs to the implementation team, unlike roadmap items.
    const releaseChallenger = await world.joinRole('challenger', 'implementation', 'default', 'world-challenger-release');
    await review(releaseChallenger, initialId);
    await approve(initialId);
    await open('roadmap/change/' + encodeURIComponent(initialId));
    const releaseFields = page.getByLabel('Fields (JSON)');
    await releaseFields.waitFor();
    const releaseBefore = JSON.parse(await releaseFields.inputValue());
    assert.equal(releaseBefore.target_date, '2026-12-20');
    await releaseFields.fill(JSON.stringify({ ...releaseBefore, target_date: '2026-12-27' }));
    assert.equal(await submit(page, /\/proposals$/), initialId);
    await review(releaseChallenger, initialId);
    const moved = await approvalFor(initialId);
    await page.goto(world.url + '/app/needs/' + encodeURIComponent('approval:' + moved.id) + '?project=default');
    const dateDiff = page.getByTestId('pm-diff');
    await dateDiff.waitFor();
    const dateLines = await dateDiff.getByTestId('pm-diff-line').allInnerTexts();
    assert(dateLines.some(line => line.startsWith('-') && line.includes('2026-12-20')), dateLines.join(' | '));
    assert(dateLines.some(line => line.startsWith('+') && line.includes('2026-12-27')), dateLines.join(' | '));
    assert.equal((await dateDiff.getByTestId('pm-diff-summary').innerText()).trim(), '1 line removed, 1 line added.', dateLines.join(' | '));
    await fits(page);
    await approve(initialId);

    await openProduct();
    await page.getByRole('link', { name: 'Propose a document' }).click();
    await page.getByLabel('Document type').selectOption('design');
    await page.getByLabel('Document text').fill('Initial design.');
    const fields = { ...documentTemplates.design, title: 'Theme' + 'LongName'.repeat(32) };
    const documentFields = page.getByLabel('Fields (JSON)');
    await documentFields.fill('[]');
    await page.getByRole('button', { name: 'File proposal' }).click();
    await page.getByText('Fields must be a JSON object.', { exact: true }).waitFor();
    await documentFields.fill(JSON.stringify(fields));
    const designId = await submit(page, /^\/v1\/documents$/);
    await page.getByRole('link', { name: 'Open document' }).click();
    await page.getByText(/^pending$/i).waitFor();
    await page.getByRole('link', { name: 'Theme preview' }).click();
    await page.getByText('No approved theme tokens to preview.').waitFor();

    await review(critic, designId);
    await approve(designId);
    await openProduct();
    const designLink = page.getByRole('link', { name: /ThemeLongName/ });
    await designLink.waitFor();
    await capture(page, 'product');
    await designLink.click();
    await page.getByText('Initial design.', { exact: true }).waitFor();
    await fits(page);
    await capture(page, 'document');
    await page.getByRole('link', { name: 'Propose changes' }).click();
    assert.equal(await page.getByLabel('Document text').inputValue(), 'Initial design.');
    await page.getByLabel('Document text').fill('Approved revision two.');
    const revisionFields = JSON.parse(await documentFields.inputValue());
    revisionFields.tokens.color.light.background = '#e5e7eb';
    await documentFields.fill(JSON.stringify(revisionFields));
    assert.equal(await submit(page, /^\/v1\/documents$/), designId);
    await page.getByRole('link', { name: 'Open document' }).click();
    await page.getByText(/^pending$/i).waitFor();
    await page.getByText('Initial design.', { exact: true }).waitFor();
    await page.getByRole('link', { name: 'Theme preview' }).click();
    const preview = page.getByTestId('theme-preview');
    await preview.waitFor();
    assert.equal(await preview.evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(255, 255, 255)');
    await page.getByRole('link', { name: 'Back to design document' }).click();
    await page.getByText('Initial design.', { exact: true }).waitFor();
    await review(critic, designId);
    // With the gate open the pending edit comes back as `proposed` (WO-27) and is previewed beside the approved tokens.
    await page.getByRole('link', { name: 'Theme preview' }).click();
    const proposedPreview = page.getByTestId('theme-preview-proposed');
    await proposedPreview.waitFor();
    assert.equal(await preview.evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(255, 255, 255)');
    assert.equal(await proposedPreview.evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(229, 231, 235)');
    assert.equal((await page.getByTestId('theme-changes-summary').innerText()).trim(), '1 token differs.');
    await page.getByText('color.light.background: #ffffff → #e5e7eb', { exact: true }).waitFor();
    await fits(page);
    await page.getByRole('link', { name: 'Back to design document' }).click();
    await page.getByText('Initial design.', { exact: true }).waitFor();
    await approve(designId);
    await page.getByText('Approved revision two.', { exact: true }).waitFor({ timeout: 15000 });
    await page.getByText(/\+Approved revision two\./).waitFor();

    const previewRequests: string[] = [];
    await page.getByRole('link', { name: 'Theme preview' }).click();
    await preview.waitFor();
    assert.equal(await preview.evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(229, 231, 235)');
    await capture(page, 'theme');
    const recordRequest = (request: { url: () => string }) => previewRequests.push(request.url());
    page.on('request', recordRequest);
    await page.getByRole('button', { name: 'Dark', exact: true }).click();
    assert.equal(await preview.evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(17, 17, 17)');
    await page.getByRole('button', { name: 'Light', exact: true }).click();
    assert.equal(await preview.evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(229, 231, 235)');
    await fits(page);
    page.off('request', recordRequest);
    assert.deepEqual(previewRequests, [], 'Theme mode switches must not send requests');

    // Simulate an external content digest in this temporary database only.
    const approved = await world.owner('/v1/documents/' + encodeURIComponent(designId) + '?project=default');
    const db = new Database(join(world.folder, 'default', 'board.db'));
    try {
      const update = db.run(
        `INSERT INTO content_revisions (doc_id, revision_id, digest, revision_json)
         SELECT doc_id, revision_id, ?, revision_json
         FROM approved_revisions WHERE doc_id = ? AND revision_id = ?
         ON CONFLICT(doc_id, revision_id) DO UPDATE SET digest = excluded.digest`,
        ['fixture-external-digest', designId, approved.revision_id],
      );
      assert.equal(update.changes, 1);
    } finally {
      db.close();
    }
    await page.getByRole('link', { name: 'Back to design document' }).click();
    await page.getByText(/^drifted$/i).waitFor();
    await fits(page);

    await open('releases/missing');
    await page.getByText('This release could not be found.').waitFor();
    await fits(page);
    await open('product/document/missing');
    await page.getByText('This document could not be found.').waitFor();
    await fits(page);
    await page.route('**/v1/roadmap?*', route => route.fulfill({ status: 503, json: { ok: false } }));
    await projectTab.click('Roadmap');
    await page.getByText('Could not load this page.').waitFor();
    await fits(page);
    await page.unroute('**/v1/roadmap?*');
    await page.getByRole('button', { name: 'Retry', exact: true }).click();
    assert.equal(await title.innerText(), 'Roadmap');
    await page.getByRole('heading', { name: longName, exact: true }).waitFor();
    assert.deepEqual(errors, [], 'Uncaught browser errors');
    console.log('Planning, Releases, Product and Theme browser flows passed against a temporary daemon.');
  } catch (error) {
    console.error(new URL(page.url()).pathname, await page.locator('main').innerText({ timeout: 1000 }).catch(() => ''), errors, trace.slice(-30));
    throw error;
  } finally {
    await browser.close();
  }
});
