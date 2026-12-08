import { expect, test } from 'bun:test';
import { presentSettings } from '../ui/settings';
import { formatUptime, parseInstant, shownTime } from '../ui/time';

const now = Date.parse('2026-12-01T08:30:00Z');
const failure = (status: number, code = 'request_failed') =>
  ({ ok: false as const, error: { status, code, rule: 'Rule', next: 'Next' } });

test('settings keeps reachable facts and drops null paths', () => {
  const view = presentSettings({
    ok: true,
    data: {
      listen: '127.0.0.1:7878', public_url: null, listen_all_interfaces: false,
      projects: [{ name: 'default', engine_adapter: 'sqlite', content_adapters: ['sqlite'], config_dir: null, db_path: null }],
      versions: { binary_version: '0.1.0', commit: 'b1dbf5e', schema_version: 9 },
    },
  }, {
    ok: true,
    data: { versions: {}, started_at: 1780000000, app_source: 'placeholder' },
  }, now);
  expect(view.ok).toBe(true);
  expect(view.reachable).toBe(false);
  expect(view.phoneOrigin).toBe('127.0.0.1:7878');
  expect(view.projects[0]?.paths).toEqual([]);
  expect(view.schema).toBe('9');
  expect(view.appSource).toBe('placeholder');
  expect(view.uptime).not.toBe('unknown');
  expect(view.savedListen).toBe('127.0.0.1:7878');
  expect(view.savedPort).toBe('7878');
});

test('settings shows a public origin and only real paths', () => {
  const view = presentSettings({
    ok: true,
    data: {
      listen: '0.0.0.0:7878', public_url: 'https://board.example', listen_all_interfaces: true,
      projects: [{ name: '<b>alpha</b>', engine_adapter: 'sqlite', content_adapters: ['sqlite', 'git'], config_dir: '/data/alpha', db_path: '/data/alpha/board.db' }],
      versions: { binary_version: '0.1.0', commit: 'fixture', schema_version: 9 },
    },
  }, failure(500), now);
  expect(view.reachable).toBe(true);
  expect(view.publicUrl).toBe('https://board.example');
  expect(view.phoneOrigin).toBe('https://board.example');
  expect(view.projects[0]).toMatchObject({ name: '<b>alpha</b>', content: 'sqlite, git' });
  expect(view.projects[0]?.paths.map(path => path.kind)).toEqual(['config', 'db']);
  expect(view.appSource).toBe('unknown');
  expect(view.uptime).toBe('unknown');
});

test('settings reports unavailable, unauthorized, and missing fields without throwing', () => {
  expect(presentSettings(failure(404), failure(404)).unavailable).toBe(true);
  expect(presentSettings(failure(401, 'no_ui_cookie'), failure(401)).unauthorized).toBe(true);
  const broken = presentSettings({ ok: true, data: { projects: [null, 'nope', {}], versions: {} } }, { ok: true, data: {} }, now);
  expect(broken.ok).toBe(true);
  expect(broken.listen).toBe('unknown');
  expect(broken.projects).toHaveLength(3);
  expect(broken.schema).toBe('unknown');
});

test('timestamps accept RFC 3339, epoch seconds, and epoch strings', () => {
  expect(parseInstant('2026-12-01T08:18:00Z')).toBe(Date.parse('2026-12-01T08:18:00Z'));
  expect(parseInstant(1780000000)).toBe(1780000000 * 1000);
  expect(parseInstant('1780000000')).toBe(1780000000 * 1000);
  expect(parseInstant('not-a-time')).toBeNull();
  expect(parseInstant(null)).toBeNull();
  expect(shownTime('not-a-time', now)).toBe('unknown');
  expect(shownTime(1780000000, now)).not.toBe('unknown');
  expect(formatUptime('nope', now)).toBe('unknown');
  expect(formatUptime(now / 1000, now)).toBe('Just started');
});
