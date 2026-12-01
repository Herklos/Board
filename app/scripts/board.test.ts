import { expect, test } from 'bun:test';
import { presentBoard, presentRecord } from '../ui/board';
import type { BoardRecord } from '../ui/api';

const fixture = (id: string, status: string, updated_at = '2026-12-01T08:18:00Z'): BoardRecord => ({
  id, status, updated_at, project: 'default', kind: 'task', fields_json: '{"title":"Fixture"}', links_json: '{}',
  workflow: null, run_id: null, frozen_digest: null, hold_json: null, team: null, version: 1, created_at: updated_at,
});

test('Board groups known statuses in lifecycle order and ranks latest rows first', () => {
  const groups = presentBoard([
    fixture('other', 'custom'), fixture('old', 'open', '2026-12-01T07:18:00Z'),
    fixture('finished', 'done'), fixture('new', 'open'), fixture('working', 'in_progress'),
  ]);
  expect(groups.map(group => group.status)).toEqual(['open', 'in_progress', 'done', 'custom']);
  expect(groups[0].rows.map(row => row.id)).toEqual(['new', 'old']);
  expect(groups.map(group => group.offset)).toEqual([0, 2, 3, 4]);
});

test('invalid legacy record sections render empty', () => {
  const record = presentRecord({
    ...fixture('r0', 'open'), fields_json: 'no', links_json: '[]', hold_json: 'false',
  }, []);
  expect(record.fields).toEqual([]);
  expect(record.links).toEqual([]);
  expect(record.held).toBe(false);
  expect(record.title).toBe('r0');
});
