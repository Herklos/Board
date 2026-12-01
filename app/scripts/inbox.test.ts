import { expect, test } from 'bun:test';
import { presentInbox } from '../ui/inbox';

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
