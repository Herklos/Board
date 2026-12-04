import { expect, test } from 'bun:test';
import { createApi } from '../ui/api';
import { presentSettings } from '../ui/settings';
import { presentTiming, timingRefusal } from '../ui/timing';

const entry = (value: number, extra: object = {}) => ({
  value, source: 'default', editable: true, min: 1, max: 10_080, unit: 'minutes', running_value: value,
  restart_required: false, ...extra,
});
const failure = (status: number) => ({ ok: false as const, error: { status, code: 'x', rule: '', next: '' } });

test('timing rows keep the contract order and show source, range and restart state', () => {
  const rows = presentTiming({
    device_idle_days: entry(90, { unit: 'days', max: 365 }),
    lease_build_minutes: entry(120),
    lease_review_minutes: entry(30, { source: 'app', running_value: 20, restart_required: true }),
    inactivity_minutes: entry(30, { source: 'file' }),
  });
  expect(rows.map(row => row.key)).toEqual(['lease_build_minutes', 'lease_review_minutes', 'inactivity_minutes', 'device_idle_days']);
  expect(rows[1]).toMatchObject({
    label: 'Review lease', sourceLabel: 'Set in app', running: 20, restartRequired: true, editable: true,
    min: 1, max: 10_080, original: '30', draft: '30', changed: false, invalid: '',
  });
  expect(rows.map(row => row.sourceLabel)).toEqual(['Default', 'Set in app', 'File', 'Default']);
  expect(rows[3].max).toBe(365);
});

test('only the six listed keys are editable, and anything else is read only text', () => {
  const rows = presentTiming({
    lease_build_minutes: entry(120, { editable: false }),
    listen_port: entry(7878, { editable: true, unit: 'ports', max: 65_535 }),
    '<img onerror="x">‮': entry(7, { source: '<script>x</script>', unit: 'javascript:x' }),
    broken: { value: 'soon' },
    nested: entry(1.5),
  });
  expect(rows.map(row => [row.key, row.editable])).toEqual([
    ['lease_build_minutes', false], ['<img onerror="x">', false], ['listen_port', false],
  ]);
  expect(rows[1].sourceLabel).toBe('<script>x</script>');
  expect(rows[1].note).toBe('Read only.');
  expect(presentTiming(null)).toEqual([]);
  expect(presentTiming([1, 2])).toEqual([]);
});

test('settings carries timing, its error text, and whether the daemon sends it at all', () => {
  const ok = (data: object) => ({ ok: true as const, data });
  const view = presentSettings(ok({ listen: 'x', timing: { lease_build_minutes: entry(120) },
    timing_error: 'settings.db could not be read; showing daemon.yaml timing values' }), failure(404));
  expect(view.timingKnown).toBe(true);
  expect(view.timing).toHaveLength(1);
  expect(view.timingError).toMatch(/settings\.db could not be read/);
  const old = presentSettings(ok({ listen: 'x' }), failure(404));
  expect(old.timingKnown).toBe(false);
  expect(old.timing).toEqual([]);
  expect(presentSettings(failure(404), failure(404)).timingKnown).toBe(false);
});

test('a save is a PATCH with an Idempotency-Key and a null resets a key', async () => {
  const sent: { url: string; method?: string; headers: Record<string, string>; body: unknown }[] = [];
  const api = createApi(async (url, init) => {
    sent.push({ url, method: init.method, headers: init.headers as Record<string, string>, body: JSON.parse(String(init.body)) });
    return Response.json({ ok: false, error: { code: 'setting_range', key: 'lease_build_minutes' } }, { status: 422 });
  });
  const reply = await api.saveSettings({ lease_build_minutes: 0, lease_review_minutes: null }, 'key-1');
  expect(sent).toEqual([{
    url: '/v1/settings', method: 'PATCH',
    headers: { 'Content-Type': 'application/json', 'Idempotency-Key': 'key-1' },
    body: { lease_build_minutes: 0, lease_review_minutes: null },
  }]);
  expect(reply.ok).toBe(false);
  if (!reply.ok) {
    expect(reply.error).toMatchObject({ status: 422, code: 'setting_range', key: 'lease_build_minutes' });
    expect(timingRefusal(reply.error)).toEqual({
      rule: 'Build lease is outside its allowed range.', next: 'Use a whole number from 1 to 10,080.',
    });
  }
});

test('every refusal in the contract has words, and an unknown one falls back to what the daemon said', () => {
  for (const code of ['setting_range', 'setting_type', 'setting_not_editable', 'invalid_settings_object', 'bad_idempotency_key', 'idempotency_conflict']) {
    const copy = timingRefusal({ status: 422, code, rule: '', next: '', key: 'device_idle_days' });
    expect(copy.rule.length).toBeGreaterThan(10);
    expect(copy.next.length).toBeGreaterThan(10);
  }
  expect(timingRefusal({ status: 422, code: 'setting_range', rule: '', next: '', key: 'device_idle_days' }).next)
    .toBe('Use a whole number from 1 to 365.');
  expect(timingRefusal({ status: 422, code: 'setting_type', rule: '', next: '', key: '<b>x</b>‮' }).rule)
    .toBe('<b>x</b> needs a whole number.');
  expect(timingRefusal({ status: 500, code: 'store_error', rule: 'Daemon rule.', next: 'Daemon next.' }))
    .toEqual({ rule: 'Daemon rule.', next: 'Daemon next.' });
  expect(timingRefusal({ status: 500, code: 'store_error', rule: '', next: '' }).rule).toBe('The timing settings could not be saved.');
});
