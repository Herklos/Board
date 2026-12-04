import { expect, test } from 'bun:test';
import { presentTheme, tokenChanges } from '../ui/product';

const approved = {
  color: {
    light: { background: '#ffffff', surface: '#f4f4f5', text: '#111111', accent: '#1d4ed8' },
    dark: { background: '#111111', surface: '#1c1c1f', text: '#f5f5f5', accent: '#93c5fd' },
  },
  type: { scale: { body: 16, title: 24 } }, space: { md: 12 },
};
const document = (extra: object = {}) => ({
  ok: true as const, data: {
    id: 'default#d1', kind: 'design', status: 'pending', revision_id: 'rev-1', body: 'Approved.',
    fields: { title: 'Theme', tokens: approved }, ...extra,
  },
});

test('a design document without a proposal previews as before and has no comparison', () => {
  const view = presentTheme(document());
  expect(view.modes.map(mode => mode.id)).toEqual(['light', 'dark']);
  expect(view.proposed).toEqual([]);
  expect(view.changes).toEqual([]);
  expect(view.changesSummary).toBe('');
});

test('a proposal is previewed beside the approved tokens with a text summary of what differs', () => {
  const proposed = {
    ...approved,
    color: { ...approved.color, light: { ...approved.color.light, accent: '#0b6b63' } },
    type: { scale: { body: 18, title: 24 } },
  };
  const view = presentTheme(document({ proposed: { body: 'New.', fields: { tokens: proposed }, revision_id: null } }));
  expect(view.proposed).toHaveLength(1);
  expect(view.proposed[0].bodySize).toBe(18);
  expect(view.proposed[0].modes.map(mode => mode.accent)).toEqual(['#0b6b63', '#93c5fd']);
  expect(view.modes[0].accent).toBe('#1d4ed8');
  expect(view.changesSummary).toBe('2 tokens differ.');
  expect(view.changes.map(change => change.text)).toEqual([
    'color.light.accent: #1d4ed8 → #0b6b63', 'type.scale.body: 16 → 18',
  ]);
});

test('a proposal without tokens, or on another kind, is not compared', () => {
  expect(presentTheme(document({ proposed: { body: 'Only text.', fields: { title: 'x' }, revision_id: null } })).proposed).toEqual([]);
  expect(presentTheme(document({ kind: 'vision', proposed: { fields: { tokens: approved } } })).proposed).toEqual([]);
  expect(presentTheme(document({ proposed: { fields: { tokens: [] } } })).proposed).toEqual([]);
});

test('hostile proposed tokens never reach a style and are bounded in the summary', () => {
  const hostile = {
    color: { light: { ...approved.color.light, background: 'url(javascript:canary)' }, dark: approved.color.dark },
    type: { family: '<script>canary</script>', scale: { body: 99999, title: -5 } },
    ['k'.repeat(400)]: 'v‮end'.repeat(100),
    ...Object.fromEntries(Array.from({ length: 60 }, (_, index) => ['extra' + index, index])),
  };
  const view = presentTheme(document({ proposed: { fields: { tokens: hostile } } }));
  const [set] = view.proposed;
  expect(set.modes).toEqual([]);
  expect(set.family).toBe('system-ui');
  expect(set.bodySize).toBe(24);
  expect(set.titleSize).toBe(16);
  expect(view.changes).toHaveLength(40);
  expect(view.changesMore).toMatch(/more not shown/);
  expect(view.changes.every(change => [...change.text].length < 400 && !change.text.includes('‮'))).toBe(true);
});

test('token changes name added and removed tokens', () => {
  const result = tokenChanges({ a: { b: 1 }, gone: 'x' }, { a: { b: 1 }, fresh: [1, 2] });
  expect(result.lines.map(line => line.text)).toEqual(['fresh: added, [1,2]', 'gone: removed (was x)']);
  expect(tokenChanges({ a: 1 }, { a: 1 }).summary).toBe('The proposed tokens match the approved tokens.');
});
