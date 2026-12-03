import { expect, test } from 'bun:test';
import { presentAgents } from '../ui/agents';
import { inheritedBy, inheritanceRows } from '../ui/inheritance';
import { presentSettings } from '../ui/settings';
import { mockDaemon } from './mock-daemon';

const ok = (data: unknown) => ({ ok: true as const, data });

test('optional inheritance and library fields ignore malformed data', () => {
  expect(inheritanceRows(undefined)).toEqual([]);
  expect(inheritedBy([null, { project: 'web', kinds: false }, { project: 42, kinds: ['persona'] }])).toBe('');
  expect(inheritanceRows([{ from: 'org & web', kinds: ['persona', null] }], 'from')).toEqual([
    { key: '0', project: 'org & web', query: '?project=org%20%26%20web', kinds: 'persona' },
  ]);
  expect(presentSettings(ok({ roles_library: { path: {}, roles: [false, 'critic'] } }), ok({})).rolesLibrary).toBe('critic');
});

test('project filter retains all memberships and the daemon-wide total', () => {
  const local = ok({ roles: [{ name: 'builder' }], quiet_after_secs: 1200 });
  const result = presentAgents(local, 0, ok({ identities: [
    { id: 'shared', total_live_sessions: 2, projects: [{ project: 'org' }, { project: 'web' }] },
    { id: 'malformed', total_live_sessions: 'invalid', projects: null },
  ] }), 'org');
  expect(result.roles[0].name).toBe('builder');
  expect(result.identities.map(row => [row.id, row.liveSessions, row.projects.length])).toEqual([['shared', '2', 2]]);
});

test('mock contract covers sharing, hostile text, legacy absence and roster 404', async () => {
  const get = (path: string, world?: string) => mockDaemon(new Request('http://localhost' + path, {
    headers: { Cookie: 'hboard_ui=fake-session', ...(world && { 'X-HBoard-Fixture-World': world }) },
  }));
  expect((await (await get('/v1/settings')).json()).roles_library).toBeUndefined();
  const settings = await (await get('/v1/settings', 'many-projects')).json();
  expect(settings.projects.find(row => row.name === 'web').inherits).toEqual([{ from: 'org', kinds: ['persona'] }]);
  const hostile = await (await get('/v1/needs-you', 'hostile')).json();
  expect(hostile.approvals[0].inherited_by[0].project).toContain('<img');
  expect((await get('/v1/agents/all', 'degraded')).status).toBe(404);
});
