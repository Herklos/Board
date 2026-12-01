const fixtureSecret = 'fake-ui-secret';

const errorStatus: Record<string, number> = {
  no_ui_cookie: 401, wrong_credential: 401, bad_secret: 401,
  pair_required: 403, source_not_allowed: 403, device_expired: 403, foreign_origin: 403,
  bad_limit: 400, bad_cursor: 400, bad_fields: 400, bad_decision: 400, no_approval: 404, not_found: 404,
  summary_changed: 409, already_decided: 409, engine_error: 409,
  rate_limited: 429, server_error: 500,
};

const epoch = '2026-12-01T08:18:00Z';
const titles = ['Publish the release notes', 'Check the timeout fallback', 'Approve the test plan', 'Confirm the deployment window'];
const records = ['open', 'in_progress', 'done', 'fixture_unknown'].map((status, index) => ({
  id: 'r' + index, project: 'default', kind: 'task', status, version: 1,
  fields_json: JSON.stringify({ title: titles[index] }), links_json: '{}', hold_json: null,
  team: 'core', workflow: 'coding-task', run_id: null, frozen_digest: null, created_at: epoch, updated_at: epoch,
}));

const steps = records.map((record, index) => ({
  id: 's' + index, run_id: 'run' + index, record_id: record.id, flow_index: 1,
  name: 'Human approval', role: 'gate', team: 'core', state: 'awaiting_approval',
  attempt: 1, max_attempts: 1, lease_owner: null, lease_expires_at: null,
  last_activity_at: epoch, next_run_at: null, commit_sha: null, payload_json: '{}',
}));
const recordContext = records.map(({ id, kind, status, workflow }, index) => ({
  id, kind, status, workflow, title: titles[index],
}));
const stepContext = steps.map(({ id, name, role, flow_index, state }) => ({ id, name, role, flow_index, state }));

const approvals = titles.map((title, index) => ({
  id: 'a' + index, step_id: steps[index].id, summary: title + '\nReview the criteria before deciding.',
  summary_hash: 'fixture-hash-' + index, state: 'pending', decided_by: null, decided_at: null, note: null,
  ...(index !== 3 && { record: recordContext[index], step: stepContext[index] }),
  ...(index !== 3 && { created_at: epoch }),
}));

const events = [41, 42].map(seq => ({
  seq, at: epoch, project: 'default', record_id: 'r0', step_id: 's0',
  session_id: null, kind: 'fixture', idempotency_key: null, result_json: null,
}));

export async function mockDaemon(request: Request): Promise<Response> {
  const url = new URL(request.url);
  const { pathname } = url;
  const method = request.method;
  const fakeSession = request.headers.get('Cookie')?.split('; ').includes('hboard_ui=fake-session');
  const error = (code: string) => Response.json({
    ok: false,
    error: { code, rule: 'The fixture rejected the request.', next: 'Check the fixture inputs.' },
  }, { status: errorStatus[code], headers: code === 'rate_limited' ? { 'Retry-After': '12' } : undefined });
  const forced = request.headers.get('X-HBoard-Fixture');
  if (forced === 'slow') await Bun.sleep(200);
  if (forced === 'non-json') return new Response('fixture text');
  if (forced === 'truncated') return new Response('{"ok"');
  if (forced && Object.hasOwn(errorStatus, forced)) return error(forced);

  if (method === 'GET' && pathname === '/v1/status') {
    return fakeSession
      ? Response.json({ ok: true, projects: [{ name: 'default' }, { name: 'secondary' }] })
      : error('no_ui_cookie');
  }
  if (method === 'POST' && pathname === '/login') {
    const type = request.headers.get('Content-Type');
    const secret = type?.startsWith('application/json')
      ? (await request.json()).secret
      : new URLSearchParams(await request.text()).get('secret');
    if (secret === fixtureSecret) {
      return Response.json({ ok: true }, { headers: {
        'Set-Cookie': 'hboard_ui=fake-session; HttpOnly; SameSite=Strict; Path=/',
      } });
    }
    const forcedLogin = typeof secret === 'string' ? secret.replace(/^fake-/, '') : '';
    return error(Object.hasOwn(errorStatus, forcedLogin) ? forcedLogin : 'bad_secret');
  }
  if (method === 'POST' && pathname === '/logout') {
    return Response.json({ ok: true }, { headers: {
      'Set-Cookie': 'hboard_ui=; Max-Age=0; HttpOnly; SameSite=Strict; Path=/',
    } });
  }
  if (pathname.startsWith('/v1/') && !fakeSession) return error('no_ui_cookie');
  if (method === 'GET' && pathname === '/v1/needs-you') {
    return Response.json({
      approvals, needs_check: [], waiting_spec_rows: [],
      holds: [{ target: 'default#r1', reason: 'Verifier evidence pending', who: 'owner', since: epoch, record: recordContext[1] }],
    });
  }
  const since = Number(url.searchParams.get('since') ?? 0);
  const limit = url.searchParams.get('limit');
  const after = url.searchParams.get('after');
  const project = url.searchParams.get('project') ?? 'default';

  function page<T>(key: string, rows: T[], cursor: (row: T) => string) {
    if (limit === null && after === null) return Response.json({ [key]: rows });
    const count = limit === null ? rows.length : Number(limit);
    if (limit !== null && (!Number.isSafeInteger(count) || count < 1)) return error('bad_limit');
    const start = after === null ? 0 : rows.findIndex(row => cursor(row) === after) + 1;
    if (after !== null && start === 0) return error('bad_cursor');
    const batch = rows.slice(start, start + count);
    return Response.json({ [key]: batch, next_after: start + batch.length < rows.length ? cursor(batch.at(-1)!) : null });
  }

  if (method === 'GET' && pathname === '/v1/board') {
    return page('records', records, row => 'board-' + project + '-' + row.id);
  }
  if (method === 'GET' && pathname.startsWith('/v1/records/')) {
    const id = decodeURIComponent(pathname.slice('/v1/records/'.length));
    const record = records.find(row => row.id === id);
    return record ? Response.json({ record, verdicts: [], steps: steps.filter(step => step.record_id === id) }) : error('not_found');
  }
  if (method === 'GET' && pathname === '/v1/events') {
    return page('events', events.filter(row => row.seq > since), row => 'events-' + row.seq);
  }
  if (method === 'POST' && /^\/v1\/approvals\/[^/]+\/decide$/.test(pathname)) {
    const body = await request.json();
    if (!['approve', 'decline'].includes(body.decision)) return error('bad_decision');
    const approval = approvals.find(row => row.id === pathname.split('/')[3]);
    if (!approval) return error('no_approval');
    if (approval.summary_hash !== body.summary_hash) return error('summary_changed');
    return Response.json({ ok: true, approval_id: approval.id, state: body.decision === 'approve' ? 'approved' : 'declined' });
  }
  if (method === 'POST' && /^\/v1\/holds\/[^/]+\/(release|reopen|withdraw)$/.test(pathname)) {
    const [, , , target, action] = pathname.split('/');
    return Response.json({ ok: true, target: decodeURIComponent(target), action, result: {} });
  }
  if (method === 'POST' && pathname === '/v1/records') {
    const fields = await request.json();
    if (!fields.title?.trim() || !fields.criterion?.trim()) return error('bad_fields');
    return Response.json({ ok: true, result: { id: 'r4' } });
  }
  if (method === 'GET' && pathname === '/v1/owner/devices') {
    return Response.json({ ok: true, result: [{ id: 'd1', label: 'Fixture device', created: epoch, last_seen: null, revoked: null }] });
  }
  if (method === 'POST' && /\/v1\/owner\/devices\/[^/]+\/revoke$/.test(pathname)) {
    return Response.json({ ok: true });
  }
  if (method === 'POST' && pathname === '/v1/owner/pair-codes') {
    return Response.json({ code: 'fake-pair-code', url: '/pair?code=fake-pair-code' });
  }
  return error('not_found');
}

if (import.meta.main) {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: mockDaemon });
  console.log(server.url.href);
}
