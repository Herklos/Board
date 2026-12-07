import { expect, test } from 'bun:test';
import { presentAgents, presentLoop, quietLine } from '../ui/agents';

test('runner presentation only trusts explicit mode and recognized state', () => {
  const { roles } = presentAgents({ ok: true, data: { roles: [
    { name: 'manual', runner: { mode: 'attach', state: 'active' } },
    { name: `'; echo unwanted\n`, runner: { mode: 'driven', adapter_instance: 't3',
      state: 'stopped', limits: { daily_starts: 3, cooldown_seconds: '2', consecutive_failures: -1 } } },
    { live_session_count: 7 },
    { runner: { mode: 'driven', state: 'idle' } },
  ] } });
  expect(roles.map(role => [role.driveMode, role.runnerState, role.runnerCaps, role.startCommand])).toEqual([
    ['Attach', 'unknown', '', ''],
    ['Adapter-driven · t3', 'stopped', '3 starts/day', 'hboard runner run'],
    ['Unknown', 'unknown', '', ''],
    ['Adapter-driven · unknown instance', 'unknown', '', 'hboard runner run'],
  ]);
});
import { mockDaemon } from './mock-daemon';

test('OpenCode status is advisory, adapter-specific, and expires with the poll', () => {
  const runner = { mode: 'driven', adapter: 'opencode', state: 'active', server_state: 'idle', version: '1.19.6' };
  const { roles } = presentAgents({ ok: true, data: { roles: [
    { runner },
    { runner: { ...runner, state: 'stopped' } },
    { runner: { ...runner, server_state: '<script>', version: '1.19.6\n' } },
    { runner: { ...runner, adapter: 'fake' } },
  ] } });
  expect(roles.map(role => role.acpStatus)).toEqual(['', '', '', '']);
  expect(roles.map(role => role.openCodeStatus)).toEqual([
    'OpenCode · Server: idle · Version: 1.19.6',
    'OpenCode · Server: inconnu · Version: inconnu',
    'OpenCode · Server: inconnu · Version: inconnu',
    '',
  ]);
});

test('ACP status shows only the protocol version', () => {
  const runner = { mode: 'driven', adapter: 'acp', state: 'active', version: '1.0.0' };
  const { roles } = presentAgents({ ok: true, data: { roles: [
    { runner },
    { runner: { ...runner, state: 'stopped' } },
    { runner: { ...runner, version: '1' } },
  ] } });
  expect(roles.map(role => role.acpStatus)).toEqual([
    'ACP · Version: 1.0.0',
    'ACP · Version: inconnu',
    'ACP · Version: inconnu',
  ]);
  expect(roles.every(role => role.openCodeStatus === '')).toBe(true);
});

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


test('loop projection names all known stops and preserves a future reason as text', () => {
  for (const [reason, plain] of Object.entries({
    queue_empty: 'queue empty', task_limit: 'task limit reached', no_progress: 'no progress',
    idle_expired: 'idle wait expired', daemon_down_never_recorded: 'daemon unavailable',
    '<img onerror="canary">': '<img onerror="canary">',
  })) {
    expect(presentLoop({ state: 'stopped', reason })).toMatchObject({
      loopState: 'Stopped: ' + plain, stuck: reason === 'no_progress',
    });
  }
  expect(presentLoop({ state: 'waiting', idle_used_secs: 95, tasks: 2, continues: 3 })).toEqual({
    loopState: 'Waiting for work (1 min 35 sec so far)',
    loopCounters: '2 submitted, 3 rounds without progress', stuck: false, tasks: '2',
  });
  for (const value of [undefined, [], false, { state: 3, tasks: -1, continues: '3' }]) {
    expect(presentLoop(value)).toEqual({
      loopState: 'Loop state unavailable', loopCounters: '0 submitted, 0 rounds without progress', stuck: false, tasks: '0',
    });
  }
});

test('loop worlds preserve the old inbox shape and exercise all states in busy worlds', async () => {
  for (const world of ['solo-day', 'overnight', 'crowded', 'empty', 'degraded', 'hostile', 'multilingual', 'many-projects', 'unreadable'] as const) {
    const read = async (path: string) => (await mockDaemon(new Request('http://fixture' + path, {
      headers: { Cookie: 'hboard_ui=fake-session' },
    }), world)).json();
    const inbox = await read('/v1/needs-you');
    const directory = await read('/v1/agents');
    const sessions = directory.identities[0].projects.flatMap((project: { sessions: unknown[] }) => project.sessions);
    expect(sessions.every((session: { loop?: unknown }) => session.loop)).toBe(true);
    if (world === 'solo-day') expect(inbox).not.toHaveProperty('stuck_sessions');
    if (world === 'empty' || world === 'degraded') expect(inbox.stuck_sessions).toEqual([]);
    if (world === 'unreadable') {
      expect(inbox).toHaveProperty('stuck_sessions', null);
      expect(Object.keys(inbox).at(-1)).toBe('stuck_sessions');
      expect(inbox.approvals.length + inbox.holds.length).toBeGreaterThan(0);
    } else {
      expect(inbox.stuck_sessions).not.toBeNull();
    }
    if (world === 'overnight' || world === 'crowded') {
      expect(sessions.map((session: { loop: unknown }) => presentLoop(session.loop).loopState)).toEqual(
        expect.arrayContaining(['Working', 'Waiting for work (1 min 35 sec so far)', 'Stopped: queue empty', 'Stopped: no progress']),
      );
      expect(inbox.stuck_sessions).toHaveLength(1);
    }
  }
});

test('telemetry from the daemon is projected, and absence stays absent', () => {
  const day = 86_400_000;
  const stamp = (ms: number) => new Date(now - ms).toISOString();
  const view = presentAgents({ ok: true, data: { roles: [], identities: [
    { id: 'a', machines: [{ name: 'desk', os: 'Linux 6.8', arch: 'x86_64', harness_version: '2.1.0', last_seen_at: null, revoked_at: null }],
      projects: [{ project: 'p', role: 'r', sessions: [{ id: 's', calls: 1234, tokens: { input: 1200, output: 5 }, os: 'Linux', started_at: stamp(3600_000), last_seen_at: stamp(0), health: 'active' }] }],
      uptime: { current_since: stamp(3600_000), up_secs_24h: 7200, up_secs_7d: 3600, up_secs_30d: 0,
        intervals: [{ from: stamp(40 * day), to: stamp(29 * day) }, { from: stamp(day), to: stamp(day - 3600_000) }, { from: stamp(3600_000), to: null }] },
      usage: { calls_24h: 12, calls_7d: 1500, submits_7d: 3, by_tool: { submit: 3, list_items: 30, bogus: -1 } },
      tokens: { input: 1_000_000 } },
    { id: 'b', machines: [], projects: [] },
  ] } }, now);
  const [a, b] = view.identities;
  expect(a.machines[0].details).toBe('Linux 6.8 · x86_64 · v2.1.0');
  expect(a.projects[0].sessions[0]).toMatchObject({ calls: '1,234', tokens: 'in 1,200 · out 5', hostDetails: 'Linux' });
  expect(a.up24).toBe('2 h · 8%');
  expect(a.up30).toBe('0 min · 0%');
  expect(a.tools.map(tool => tool.name)).toEqual(['list_items', 'submit']);
  expect(a.tools[0].grow).toBe(100);
  expect(a.calls7).toBe('1,500');
  expect(a.tokensIn).toBe('1,000,000');
  expect(a.tokensOut).toBe('');
  expect(a.strip.every(part => part.grow >= 1)).toBe(true);
  expect(a.strip.some(part => part.up) && a.strip.some(part => !part.up)).toBe(true);
  expect(a.strip.at(-1)).toMatchObject({ up: true });
  // The 40-day-old interval is clipped to the last 30 days, so the strip starts inside it.
  expect(a.strip[0]).toMatchObject({ up: true });
  expect(b.uptimeKnown).toBe(false);
  expect(b.usageKnown).toBe(false);
  expect(b.tokensKnown).toBe(false);
  expect(b.strip).toHaveLength(1);
});
