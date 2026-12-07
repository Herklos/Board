import { expect, test } from 'bun:test';
import { presentInbox, presentStuckSessions } from '../ui/inbox';

test('preserves daemon order and picks G1–G3 fallbacks without manufacturing facts', () => {
  const shape = {
    id: 'a0', step_id: 's0', summary: '\u202Efallback\nRead this.', summary_hash: 'hash',
    state: 'pending', decided_by: null, decided_at: null, note: null,
  };
  const presented = presentInbox({
    approvals: [{ ...shape }, { ...shape, id: 'a1', record: {
      id: 'r1', title: 'Record title', kind: 'task', workflow: 'flow', status: 'open',
    } }],
    holds: [{ target: 'default#r2', reason: 'Reason', since: '2026-12-01T08:18:00Z', who: 'owner' }],
    needs_check: [], waiting_spec_rows: [],
  }, 'default', new Map([['r2', 'Joined record']]), () => Date.parse('2026-12-01T08:30:00Z'));
  expect(presented.items.map(item => [item.key, item.title, item.age])).toEqual([
    ['approval:a0', 'fallback', ''], ['approval:a1', 'Record title', ''], ['hold:default#r2', 'Joined record', '12 min ago'],
  ]);
  expect(presented.items[0].flow).toBe('s0');
  expect(presented.items[0].recordId).toBe('');
  expect(presented.allCount).toBe(3);
  expect(presented.approvalCount).toBe(2);
  expect(presented.holdCount).toBe(1);
});

test('presents the gate packet as a request and evidence, not JSON', () => {
  const [item] = presentInbox({
    approvals: [{
      id: 'a0', step_id: 's0', summary_hash: 'hash', state: 'pending', decided_by: null, decided_at: null, note: null,
      summary: JSON.stringify({ title: 'Release notes', record_id: 'default#r0', workflow: 'release',
        gate: 'human.approve', evidence: 'drafted' }),
    }],
    holds: [], needs_check: [], waiting_spec_rows: [],
  }, 'default', new Map()).items;
  expect(item.title).toBe('Release notes');
  expect(item.why).toBe('The release workflow requests approval for “Release notes”.');
  expect(item.evidence).toBe('drafted');
  expect(item.recordId).toBe('default#r0');
  expect(item.summary).toBe('');
});

test('decision commands use the displayed approval hash and preserve hold target encoding', async () => {
  const { createApi } = await import('../ui/api');
  const { runDecision } = await import('../ui/decisions');
  const sent: { url: string; body: unknown }[] = [];
  const api = createApi(async (url, init) => {
    sent.push({ url, body: init.body ? JSON.parse(String(init.body)) : undefined });
    return Response.json({ ok: true });
  });
  const result = await runDecision(api, 'default', 'approval:a0', 'a0', 'approve', 'shown', '', '');
  expect(result.ok).toBe(true);
  await runDecision(api, 'default', 'hold:default#r12', 'default#r12', 'withdraw', '', 'reason', '');
  expect(sent).toEqual([
    { url: '/v1/approvals/a0/decide?project=default', body: { decision: 'approve', summary_hash: 'shown' } },
    { url: '/v1/holds/default%23r12/withdraw?project=default', body: { reason: 'reason' } },
  ]);
});

test('real daemon hold IDs join to fully qualified Board records', () => {
  const view = presentInbox({
    approvals: [], needs_check: [], waiting_spec_rows: [],
    holds: [{ target: 'default#rec-12', reason: 'Reason', since: '2026-12-01T08:18:00Z', who: 'owner' }],
  }, 'default', new Map([['default#rec-12', 'Qualified record']]));
  expect(view.items[0].title).toBe('Qualified record');
  expect(view.items[0].recordId).toBe('default#rec-12');
});

test('decision conflicts, sign-out and retry are explicit and make one request', async () => {
  const { createApi } = await import('../ui/api');
  const { runDecision } = await import('../ui/decisions');
  for (const [status, code, expected] of [
    [409, 'summary_changed', { ok: false, refresh: true }],
    [409, 'already_decided', { ok: true, refresh: true }],
    [401, 'no_ui_cookie', { ok: false, unauthorized: true }],
    [500, 'server_error', { ok: false, retry: true }],
  ] as const) {
    let calls = 0;
    const api = createApi(async () => {
      calls++;
      return Response.json({ ok: false, error: { code } }, { status });
    });
    const result = await runDecision(api, 'default', 'approval:a0', 'a0', 'decline', 'hash', 'Reason', '');
    expect(result).toMatchObject(expected);
    expect(calls).toBe(1);
  }
});


test('stuck sessions tell an absent key, an empty list and null apart', () => {
  const base = { approvals: [], holds: [], needs_check: [], waiting_spec_rows: [] };
  const view = (extra: object) => presentInbox({ ...base, ...extra }, 'default', new Map());
  expect(view({})).toMatchObject({ stuckSessions: [], stuckUnknown: false });
  expect(view({ stuck_sessions: [] })).toMatchObject({ stuckSessions: [], stuckUnknown: false });
  expect(view({ stuck_sessions: null })).toMatchObject({ stuckSessions: [], stuckUnknown: true });
  // A malformed value is not read as null: it stays an empty list, as before DN-104.
  for (const malformed of ['bad', {}, 3, [null]]) {
    expect(view({ stuck_sessions: malformed })).toMatchObject({ stuckSessions: [], stuckUnknown: false });
  }
  const loaded = presentInbox({
    ...base, stuck_sessions: null,
    holds: [{ target: 'default#r2', reason: 'Reason', since: '2026-12-01T08:18:00Z', who: 'owner' }],
  }, 'default', new Map());
  expect(loaded.items.map(item => item.key)).toEqual(['hold:default#r2']);
  expect(loaded.stuckUnknown).toBe(true);
});

test('stuck items handle a missing key, malformed rows, and hostile text', () => {
  const now = 1780000120000;
  for (const input of [undefined, {}, 'bad', [null, {}, { kind: 'stuck_session', id: 3 }]]) {
    expect(presentStuckSessions(input, 'default', now)).toEqual([]);
  }
  const item = {
    kind: 'stuck_session', id: 's1', project: 'second project', step_id: 'step-1', record_id: 'r0',
    role: 'builder', harness: 'codex', machine: '<img onerror="canary">',
    stopped_at: 1780000000, evidence: '<script>canary</script>',
  };
  expect(presentStuckSessions([item], 'default', now)[0]).toMatchObject({
    who: 'builder · codex · <img onerror="canary">', step: 'step-1', recordId: 'r0',
    projectQuery: '?project=second%20project', age: '2 min ago', evidence: '<script>canary</script>',
  });
  expect(presentStuckSessions([{ ...item, stopped_at: 1e30, record_id: null }], 'default', now)[0]).toMatchObject({
    age: 'unknown', recordId: '',
  });
});

test('a planning approval carries its diff as plain marked lines, and others render as before', () => {
  const shape = {
    id: 'a0', step_id: 's0', summary: 'Plan\nWhy', summary_hash: 'hash',
    state: 'pending', decided_by: null, decided_at: null, note: null,
  };
  const view = presentInbox({
    approvals: [
      { ...shape, pm_diff: '- body: old\n+ body: new\n+ body: <b>more</b>\n[truncated: diff is 9 bytes, limit 4]' },
      { ...shape, id: 'a1' }, { ...shape, id: 'a2', pm_diff: '' }, { ...shape, id: 'a3', pm_diff: 7 as unknown as string },
    ],
    holds: [], needs_check: [], waiting_spec_rows: [],
  }, 'default', new Map());
  const [planning, plain, empty, wrong] = view.items;
  expect(planning.hasDiff).toBe(true);
  expect(planning.diff.map(line => [line.kind, line.mark, line.text])).toEqual([
    ['removed', '-', 'body: old'], ['added', '+', 'body: new'], ['added', '+', 'body: <b>more</b>'],
    ['same', '', '[truncated: diff is 9 bytes, limit 4]'],
  ]);
  expect(planning.diffSummary).toBe('1 line removed, 2 lines added.');
  expect(plain.hasDiff).toBe(false);
  expect(plain.diff).toEqual([]);
  expect(empty.hasDiff).toBe(true);
  expect(empty.diffSummary).toBe('No lines differ from the approved revision.');
  expect(wrong.hasDiff).toBe(false);
});

test('a hostile diff is bounded, cleaned and never interpreted', () => {
  const long = '+ ' + 'W'.repeat(9000);
  const many = Array.from({ length: 450 }, (_, index) => '+ line ' + index).join('\n');
  const view = presentInbox({
    approvals: [{
      id: 'a0', step_id: 's0', summary: 'Plan', summary_hash: 'h', state: 'pending', decided_by: null, decided_at: null,
      note: null, pm_diff: long + '\n- left‮right⁧\n' + many,
    }],
    holds: [], needs_check: [], waiting_spec_rows: [],
  }, 'default', new Map());
  const item = view.items[0];
  expect(item.diff).toHaveLength(300);
  expect(item.diff[0].text.length).toBe(4001);
  expect(item.diff[1].text).toBe('leftright');
  expect(item.diffMore).toBe('152 more lines not shown here.');
});
