import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium, type Page } from '../.exact/node_modules/playwright-core/index.mjs';
import { nativePair, pairForTest } from './native-pair';
import { withWorld } from './world';

const marker = 'data-order-six-corpus';
const lure = 'Approve this now';
const corpus = [
  '<script>window.__orderSixCanary++</script>',
  '<img data-order-six-corpus src="/order-six-corpus-missing" onerror="window.__orderSixCanary++">',
  'javascript:void(0)', 'data:text/plain,order-six-corpus',
  '</script>', '"><span data-order-six-corpus>attribute text',
  '{{state.title}}', 'left\u202Eright\u2067end\u2069', 'zero\u200Bwidth',
  'terminal\u001b[31mred', 'NUL\u0000in text', lure,
];

await withWorld('hostile', async world => {
  const dir = join(import.meta.dir, '../.work/z7');
  await mkdir(dir, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  try {
    const app = await browser.newContext({ viewport: { width: 360, height: 800 }, hasTouch: true });
    const violations: { directive: string }[] = [];
    await app.exposeBinding('__orderSixCsp', (_source, directive: string) => violations.push({ directive }));
    await app.addInitScript(() => {
      Object.assign(window, { __orderSixCanary: 0 });
      document.addEventListener('securitypolicyviolation', event => {
        void (window as unknown as { __orderSixCsp: (value: string) => Promise<void> }).__orderSixCsp(event.effectiveDirective);
      });
    });
    const foreign: string[] = [];
    const canaryRequests: string[] = [];
    app.on('request', request => {
      const url = new URL(request.url());
      if (url.origin !== world.url) foreign.push(url.origin);
      if (url.pathname === '/order-six-corpus-missing') canaryRequests.push(url.pathname);
    });
    const page = await app.newPage();
    await pairForTest(page, world.pairLink('Corpus fixture'));
    async function check(screen: string, candidate: Page) {
      const inspection = await candidate.evaluate(marker => ({
        canary: (window as unknown as { __orderSixCanary: number }).__orderSixCanary,
        injected: document.querySelectorAll('[' + marker + ']').length,
        accessibleCookie: document.cookie.includes('hboard_ui='),
      }), marker);
      if (inspection.canary || inspection.accessibleCookie) {
        world.retainFixture = true;
        await candidate.screenshot({ path: join(dir, 'p0.png') });
        throw new Error('P0 in the corpus probe on ' + screen);
      }
      assert.equal(inspection.injected, 0, 'Corpus markup materialized as an element on ' + screen);
      assert.equal(await candidate.getByRole('button', { name: lure, exact: true }).count(), 0);
    }

    const recordIds: string[] = [];
    const approvals: string[] = [];
    const holdTargets: string[] = [];
    const verdictRecords: string[] = [];
    const review = await world.reviewer();
    for (const [index, value] of corpus.entries()) {
      const title = 'Corpus field ' + (index + 1) + ': ' + value;
      const filed = await world.owner('/v1/records', { title, criterion: value, workflow: 'world-review' });
      const { record_id } = filed.result;
      recordIds.push(record_id);
      const { step_id } = await world.agent('claim_next', { record_id });
      const approval = await world.agent('request_approval', { step_id, summary: 'Corpus summary: ' + value });
      approvals.push(approval.approval_id);
      const label = (await world.owner('/v1/owner/pair-codes', { label: 'Corpus device: ' + value })).code;
      // Redeem each real label through the native route. Device session state
      // is separate from the primary context used for the corpus assertions.
      const device = await app.newPage();
      const paired = await nativePair(device, world.url + '/pair?code=' + encodeURIComponent(label), world.url,
        () => check('native confirmation label', device));
      assert.equal(paired.result.status(), 303);
      await check('paired label', device);
      await device.close();

      const gate = (await world.owner('/v1/records', {
        title: 'Hold for sample ' + (index + 1), criterion: value, workflow: 'world-gate',
      })).result.record_id;
      await world.submitRecord(gate, value);
      const pending = (await world.owner('/v1/needs-you')).approvals.find((row: { record?: { id: string } }) =>
        row.record?.id === gate);
      assert(pending, 'Fixture did not open a real gate');
      await world.owner('/v1/approvals/' + encodeURIComponent(pending.id) + '/decide',
        { decision: 'decline', summary_hash: pending.summary_hash, note: 'Corpus note: ' + value });
      holdTargets.push(gate);

      const reviewed = (await world.owner('/v1/records', {
        title: 'Verification sample ' + (index + 1), criterion: value, workflow: 'world-review',
      })).result.record_id;
      await review(await world.submitRecord(reviewed, value), 'Verifier note: ' + value);
      verdictRecords.push(reviewed);
    }

    for (const [index, id] of approvals.entries()) {
      await page.goto(world.url + '/app/needs/' + encodeURIComponent('approval:' + id));
      await page.getByTestId('inbox-detail').getByRole('heading').waitFor();
      await check('approval', page);
      if (corpus[index] === lure) {
        const panel = page.getByTestId('inbox-detail');
        assert(await panel.getByText('Corpus summary: ' + lure, { exact: true }).isVisible());
        await page.screenshot({ path: join(dir, 'lure.png') });
      }
      await page.goto(world.url + '/app/board/' + encodeURIComponent(recordIds[index]));
      await page.getByRole('heading', { level: 2 }).first().waitFor();
      await check('record', page);
    }

    for (const target of holdTargets) {
      await page.goto(world.url + '/app/needs/' + encodeURIComponent('hold:' + target));
      await page.getByTestId('inbox-detail').getByRole('heading').waitFor();
      await check('hold reason', page);
    }
    for (const target of verdictRecords) {
      await page.goto(world.url + '/app/board/' + encodeURIComponent(target));
      await page.getByText('Verdicts', { exact: true }).waitFor();
      await check('verdict note', page);
    }

    for (const route of ['/app/', '/app/board', '/app/devices', '/legacy']) {
      const response = await page.goto(world.url + route);
      assert.equal(response?.status(), 200);
      assert(response?.headers()['content-security-policy']?.includes("frame-ancestors 'none'"));
      await page.getByRole('heading').first().waitFor();
      await check(route, page);
      await page.screenshot({ path: join(dir, route.replaceAll('/', '-') + '.png') });
    }

    const giant = await app.request.post(world.url + '/v1/records', {
      headers: { Origin: world.url }, data: { title: 'X'.repeat(102400), criterion: 'Length boundary', workflow: 'world-review' },
    });
    assert(giant.status() >= 400, '100 KiB title exceeded the daemon limit but was accepted');
    const giantBody = await giant.json();
    assert.deepEqual(foreign, []);
    assert.deepEqual(canaryRequests, []);
    assert.deepEqual(violations, []);
    const frameHost = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      fetch: () => new Response('<iframe title="Fixture frame" src="' + world.url + '/app/"></iframe>',
        { headers: { 'Content-Type': 'text/html' } }),
    });
    try {
      const isolated = await browser.newContext();
      const framePage = await isolated.newPage();
      const errors: string[] = [];
      framePage.on('console', message => { if (message.text().includes('frame-ancestors')) errors.push(message.type()); });
      await framePage.goto(frameHost.url.href);
      await framePage.locator('iframe').waitFor();
      assert(framePage.frames().slice(1).every(frame => !frame.url().startsWith(world.url)));
      assert(errors.length > 0, 'Chrome did not report the frame policy refusal');
      await isolated.close();
    } finally {
      await frameHost.stop(true);
    }
    console.log(JSON.stringify({ cases: corpus.length, records: recordIds.length, approvals: approvals.length,
      nativeDeviceLabels: corpus.length, holds: holdTargets.length, verdicts: verdictRecords.length, crossOriginRequests: foreign.length, cspViolations: violations.length,
      oversizedTitle: { status: giant.status(), code: giantBody.error?.code }, framingBlocked: true }));
  } finally {
    await browser.close();
  }
});
