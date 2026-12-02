import { expect, test } from 'bun:test';
import { presentAgents, quietLine } from '../ui/agents';
import { mockDaemon } from './mock-daemon';

const now = Date.parse('2026-12-01T08:30:00Z');

test('agents projection keeps roles, sessions, and several project rows', () => {
  const view = presentAgents({
    ok: true,
    data: {
      project: 'default', quiet_after_secs: 1200,
      roles: [{
        name: 'reviewer', title: 'reviewer', description: 'Checks the work.',
        tools: ['read'], reads: ['task'], writes: [], independent_of: 'builder',
        live_session_count: 0, health: { missing_description: false, no_live_session: true },
      }],
      identities: [{
        id: 'reviewer-desk', live_session_count: 1,
        machines: [{ name: 'desk', created_at: '1780000000', last_seen_at: null, revoked_at: '2026-12-01T08:00:00Z' }],
        projects: [
          { project: 'default', role: 'reviewer', unknown_role: false, sessions: [] },
          { project: 'secondary', role: 'reviewer', unknown_role: true, sessions: [{
            id: 's1', harness: 'codex', model: 'gpt', model_family: 'openai', machine: 'desk',
            started_at: '2026-12-01T08:00:00Z', last_seen_at: '2026-12-01T08:20:00Z', health: 'at_risk',
          }] },
        ],
      }],
    },
  }, now);
  expect(view.quietLine).toBe('A session is quiet after 20 min without a call.');
  expect(view.roles[0]?.flags.map(flag => flag.text)).toEqual(['No live session']);
  expect(view.roles[0]?.independentOf).toBe('builder');
  expect(view.identities[0]?.machines[0]?.revoked).toBe(true);
  expect(view.identities[0]?.machines[0]?.lastSeen).toBe('unknown');
  expect(view.identities[0]?.projects).toHaveLength(2);
  expect(view.identities[0]?.projects[1]?.sessions[0]?.healthKey).toBe('at_risk');
});

test('empty and malformed agent payloads stay empty instead of throwing', () => {
  const empty = presentAgents({ ok: true, data: { roles: [], identities: [] } }, now);
  expect(empty.roles).toEqual([]);
  expect(empty.identities).toEqual([]);
  expect(empty.quietLine).toContain('unknown');
  const broken = presentAgents({ ok: true, data: { roles: [null, { health: null }], identities: [{ projects: [null] }] } }, now);
  expect(broken.roles[1]?.flags).toEqual([]);
  expect(broken.identities[0]?.projects[0]?.role).toBe('unknown');
  expect(presentAgents({ ok: false, error: { status: 404, code: 'not_found', rule: '', next: '' } }).unavailable).toBe(true);
  expect(presentAgents({ ok: false, error: { status: 401, code: 'no_ui_cookie', rule: '', next: '' } }).unauthorized).toBe(true);
  expect(presentAgents({ ok: false, error: { status: 500, code: 'server_error', rule: 'Down', next: '' } }).ok).toBe(false);
});

test('hostile agent strings stay text and quiet health is named', () => {
  const hostile = '<script>canary text</script>' + 'א'.repeat(20);
  const view = presentAgents({
    ok: true,
    data: {
      quiet_after_secs: '1200',
      roles: [{ name: hostile, title: hostile, description: hostile, tools: [hostile], health: { missing_description: true, no_live_session: false } }],
      identities: [{ id: hostile, machines: [{ name: hostile, last_seen_at: 'not-a-time' }], projects: [{ sessions: [{ health: 'quiet', model: hostile, started_at: '1780000000' }] }] }],
    },
  }, now);
  expect(view.roles[0]?.title).toBe(hostile);
  expect(view.roles[0]?.title.includes('<script>')).toBe(true);
  expect(view.roles[0]?.flags[0]?.text).toBe('Missing description');
  expect(view.identities[0]?.projects[0]?.sessions[0]?.health).toBe('Quiet');
  expect(view.identities[0]?.projects[0]?.sessions[0]?.started).not.toBe('unknown');
  expect(quietLine(-1)).toContain('unknown');
});

test('a role bearer is refused the owner info routes', async () => {
  const token = 'hb-builder-fixture-secret';
  for (const path of ['/v1/settings', '/v1/about', '/v1/agents?project=default']) {
    const response = await mockDaemon(new Request('http://fixture' + path, {
      headers: { Authorization: 'Bearer ' + token },
    }));
    expect(response.status).toBe(403);
    const body = await response.text();
    expect(body).toContain('wrong_credential');
    expect(body.includes(token)).toBe(false);
  }
});
