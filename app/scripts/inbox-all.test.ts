import { expect, test } from 'bun:test';
import { presentInboxAll } from '../ui/inbox';

test('aggregate inbox keeps project scope, daemon counts and partial errors', () => {
  const project = 'work & 東京';
  const result = presentInboxAll({
    projects: [
      { project, approvals: [{ id: 'a1', project }, { id: 'wrong', project: 'scratch' }], stuck_sessions: null },
      { project: 'scratch', error: 'store_error' },
      { project: 'docs', needs_check: [{ id: 'step1', record_id: 'task1' }] },
    ],
    totals: { approvals: 2, needs_check: 1 },
  });
  expect(result.totalCount).toBe(3);
  expect(result.groups[0].projectQuery).toBe('?project=work%20%26%20%E6%9D%B1%E4%BA%AC');
  expect(result.groups[0].counts).toContain('Approvals 1');
  expect(result.groups[0].counts).toContain('Stuck sessions unavailable');
  expect(result.groups[0].rows.map(row => row.target)).toEqual(['approval:a1']);
  expect(result.groups[1].error).toBe('store_error');
  expect(result.groups[1].rows).toEqual([]);
  expect(result.groups[2].rows.map(row => row.target)).toEqual(['task1']);
  expect(result.groups[2].counts).toContain('Needs check 1');
});
