import { loopWorld, questionPlan, type WorldName } from './world';

const fixtureSecret = 'fake-ui-secret';

const errorStatus: Record<string, number> = {
  no_ui_cookie: 401, wrong_credential: 401, bad_secret: 401,
  pair_required: 403, source_not_allowed: 403, device_expired: 403, foreign_origin: 403,
  bad_limit: 400, bad_cursor: 400, bad_fields: 400, bad_decision: 400, no_approval: 404, not_found: 404,
  summary_changed: 409, already_decided: 409, engine_error: 409,
  no_question: 404, wrong_state: 409, too_large: 413, bad_answer: 400,
  rate_limited: 429, server_error: 500,
};

// The WO-28 settings refusals send a code and the setting's name and no sentence (docs/SETTINGS_UI_CONTRACT.md).
const settingStatus: Record<string, number> = {
  bad_idempotency_key: 400, invalid_settings_object: 400, invalid_json: 400,
  setting_not_editable: 422, setting_range: 422, setting_type: 422, idempotency_conflict: 409,
};
const timingKeys = [
  ['lease_build_minutes', 'minutes', 10_080, 120], ['lease_review_minutes', 'minutes', 10_080, 30],
  ['inactivity_minutes', 'minutes', 10_080, 40], ['max_leased_per_harness', 'leases', 100, 2],
  ['approval_reminder_hours', 'hours', 8_760, 24], ['device_idle_days', 'days', 365, 90],
] as const;
// What daemon.yaml says. The first is set, so it shows `file`; the rest are defaults.
const timingFile: Record<string, number> = { lease_review_minutes: 20, inactivity_minutes: 30 };
const timingWorlds = new Map<string, { overrides: Map<string, number>; seen: Map<string, string>; saves: number }>();
// A check names its own state with X-HBoard-Fixture-Id so runs do not share saved timing.
function timingState(id: string) {
  let state = timingWorlds.get(id);
  if (!state) {
    // Review lease was saved earlier as 30 and the daemon has not restarted since: it still runs 20.
    state = { overrides: new Map([['lease_review_minutes', 30]]), seen: new Map(), saves: 0 };
    timingWorlds.set(id, state);
  }
  return state;
}
export const mockTimingSaves = (id = 'shared') => timingState(id).saves;

const epoch = '2026-12-01T08:18:00Z';
const titles = ['Publish the release notes', 'Check the timeout fallback', 'Approve the test plan', 'Confirm the deployment window'];
const records = ['open', 'in_progress', 'done', 'fixture_unknown'].map((status, index) => ({
  id: 'r' + index, project: 'default', kind: 'task', status, version: 1,
  fields_json: JSON.stringify({ title: titles[index], ...(index === 0 && { criterion: 'Fixture release criterion.', body: 'Fixture release spec.' }) }), links_json: '{}', hold_json: null,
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

const questionText = [
  'Which file should change?', '<script>canary question</script>', 'Is the Idempotency key reused?',
  'Should the migration run before the rollout? 日本語の質問', 'javascript:canary',
];
const answered = new Map<string, string>();
export const answerLimitBytes = 8192;
function passedQuestions(world: WorldName) {
  const count = questionPlan[world]?.[0] ?? 0;
  return Array.from({ length: count }, (_, index) => ({
    id: 'q-' + index, kind: 'question', project: 'default', record_id: recordContext[index % 4].id,
    step_id: steps[index % 4].id, state: 'passed', question: questionText[index % questionText.length],
    asked_by_session: 'sess-' + (index % 3), created_at: new Date(Date.parse(epoch) + index * 60_000).toISOString(),
    step: stepContext[index % 4], record: recordContext[index % 4],
  })).filter(question => !answered.has(question.id));
}

// What `pm_diff` looks like: changed lines only, each `- ` or `+ `, one optional truncation note.
export const planningDiffLines = [
  '- body: Offline pairing', '+ body: Offline pairing (moved to the release after next)',
  '+ body: Two-machine field test', '- target_date: "2026-12-19"', '+ target_date: "2026-12-26"',
];
export const hostileDiffLines = [
  '- body: <script>canary diff</script>', '+ body: <img onerror="canary"> ' + 'W'.repeat(400),
  '- links: ' + '[{"type":"depends_on","target":"x"}]'.repeat(12), '+ links: {{state.title}} javascript:canary',
  '+ body: left\u202Eright \u05E9\u05DC\u05D5\u05DD \u0645\u0631\u062D\u0628\u0627 \u200Bzero\u200Bwidth',
  '[truncated: diff is 99999 bytes, limit 65536]',
];
const planningDiff = (hostile: boolean) => (hostile ? hostileDiffLines : planningDiffLines).join('\n');

// A design document with approved tokens. `design-fixture` has an unapproved edit, as the daemon sends
// it while one is pending (WO-27 `proposed`); `design-plain` has none and must render as before.
const approvedTokens = {
  color: {
    light: { background: '#ffffff', surface: '#f4f4f5', text: '#111111', accent: '#1d4ed8', danger: '#b91c1c' },
    dark: { background: '#111111', surface: '#1c1c1f', text: '#f5f5f5', accent: '#93c5fd', danger: '#fca5a5' },
  },
  type: { scale: { body: 16, title: 24 } }, space: { md: 12 }, radius: { sm: 8 },
};
export const proposedTokens = {
  color: {
    light: { ...approvedTokens.color.light, background: '#f5f6f4', accent: '#0b6b63' },
    dark: { ...approvedTokens.color.dark, accent: '#5eead4' },
  },
  type: { scale: { body: 18, title: 24 } }, space: { md: 12 }, radius: { sm: 8 },
};
const hostileTokens = {
  color: {
    light: { ...approvedTokens.color.light, background: '#fedcba', 'url(javascript:canary)': 'red; display:none' },
    dark: { ...approvedTokens.color.dark, '<img onerror="canary">': '#123456' },
  },
  type: { family: '<script>canary</script>', scale: { body: 99999, title: -5 } }, space: { md: 'wide' },
  ['x'.repeat(300)]: { value: 'y'.repeat(500) }, injected: 'left\u202Eright javascript:canary',
};
// `design-bad` proposes colours the preview refuses (not six-digit hex): the text summary still lists them.
const badTokens = { ...approvedTokens, color: { light: { background: 'red', text: 'url(x)', surface: '#fff', accent: '#0b6b63' }, dark: approvedTokens.color.dark } };
function designDocument(id: string, hostile: boolean) {
  const tokens = id === 'design-bad' ? badTokens : hostile ? hostileTokens : proposedTokens;
  const proposed = id === 'design-plain' ? undefined
    : { body: 'Proposed body.', fields: { title: hostile ? '<b>Proposed canary</b>' : 'Proposed theme', tokens }, revision_id: null };
  return {
    id, kind: 'design', status: proposed ? 'pending' : 'approved', body: 'Approved body.', revision_id: 'rev-1',
    digest: 'sha256:abc', fields: { title: 'Fixture theme', tokens: approvedTokens }, ...(proposed && { proposed }),
  };
}

const events = [41, 42].map(seq => ({
  seq, at: epoch, project: 'default', record_id: 'r0', step_id: 's0',
  session_id: null, kind: 'fixture', idempotency_key: null, result_json: null,
}));

// The `timing` object of GET /v1/settings. `running_value` is the value the daemon started with.
function timingView(hostile: boolean, state: ReturnType<typeof timingState>) {
  const view: Record<string, unknown> = {};
  for (const [name, unit, max, fallback] of timingKeys) {
    const baseline = timingFile[name] ?? fallback;
    const saved = state.overrides.get(name);
    const value = saved ?? baseline;
    view[name] = {
      value, source: saved !== undefined ? 'app' : name in timingFile ? 'file' : 'default', editable: true,
      min: 1, max, unit, running_value: baseline, restart_required: value !== baseline,
    };
  }
  if (hostile) {
    // Keys and sources the contract does not list are shown read only, as text.
    view['<img onerror="canary">' + 'K'.repeat(200)] = {
      value: 7, source: '<script>canary source</script>', editable: true, min: 1, max: 9, unit: 'javascript:canary',
      running_value: 7, restart_required: false,
    };
    view.listen_port = { value: 9, source: 'file', editable: false, min: 1, max: 65_535, unit: 'ports', running_value: 9, restart_required: false };
  }
  return view;
}

export async function mockDaemon(request: Request, world: WorldName = 'solo-day'): Promise<Response> {
  const url = new URL(request.url);
  const { pathname } = url;
  const method = request.method;
  const fakeSession = request.headers.get('Cookie')?.split('; ').includes('hboard_ui=fake-session');
  const error = (code: string) => Response.json({
    ok: false,
    error: { code, rule: 'The fixture rejected the request.', next: 'Check the fixture inputs.' },
  }, { status: errorStatus[code], headers: code === 'rate_limited' ? { 'Retry-After': '12' } : undefined });
  const fixtureWorld = request.headers.get('X-HBoard-Fixture-World');
  const shared = world === 'many-projects' || fixtureWorld === 'many-projects' || fixtureWorld === 'hostile';
  const consumer = fixtureWorld === 'hostile' ? '<img onerror="canary">' + 'A'.repeat(250) : 'web';
  const kinds = fixtureWorld === 'hostile' ? ['<script>canary kind</script>' + 'B'.repeat(250)] : ['persona'];
  const inheritedBy = [{ project: consumer, kinds }];
  const hosted = shared ? ['default', 'secondary', 'org', consumer, 'scratch'] : ['default', 'secondary'];
  const forced = request.headers.get('X-HBoard-Fixture');
  const stateId = request.headers.get('X-HBoard-Fixture-Id') ?? 'shared';
  if (forced === 'slow') await Bun.sleep(200);
  if (forced === 'non-json') return new Response('fixture text');
  if (forced === 'truncated') return new Response('{"ok"');
  if (forced && Object.hasOwn(errorStatus, forced)) return error(forced);

  if (method === 'GET' && pathname === '/v1/status') {
    return fakeSession
      ? Response.json({ ok: true, projects: hosted.map(name => ({ name })) })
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
  const bearer = request.headers.get('Authorization')?.startsWith('Bearer ') === true;
  const ownerInfo = pathname === '/v1/settings' || pathname === '/v1/about' || pathname === '/v1/agents' || pathname === '/v1/agents/all' || pathname === '/v1/needs-you' || pathname === '/v1/needs-you/all';
  if (ownerInfo && bearer && !fakeSession) {
    return Response.json({
      ok: false,
      error: { code: 'wrong_credential', rule: 'The fixture rejected the request.', next: 'Use the owner session.' },
    }, { status: 403 });
  }
  if (pathname.startsWith('/v1/') && !fakeSession) return error('no_ui_cookie');
  const loop = loopWorld(world);
  if (method === 'GET' && pathname === '/v1/needs-you/all') {
    if (world !== 'many-projects' && fixtureWorld !== 'many-projects') return error('not_found');
    const slots = ['default', 'secondary', 'org'].map((project, index) => ({
      project, approvals: [{ ...approvals[index], project }], holds: [], needs_check: [],
      waiting_spec_rows: [], drift: [], questions: [], stuck_sessions: [],
    }));
    return Response.json({ projects: [...slots, { project: 'scratch', error: 'store_error' }],
      totals: { approvals: 3, holds: 0, needs_check: 0, waiting_spec_rows: 0, drift: 0, questions: 0, stuck_sessions: 0 } });
  }
  if (method === 'GET' && pathname === '/v1/needs-you') {
    return Response.json({
      approvals: approvals.map((item, index) => shared && index === 0 ? { ...item, inherited_by: inheritedBy }
        : world === 'solo-day' ? { ...item, summary: item.summary + '\nTest evidence: fixture verification passed (exit code 0)' } : item)
        // Planning gates carry the proposal diff (WO-27). a2 shows one in every world but degraded, where the
        // daemon could not read the staged proposal and so sends no field; a1 has an empty diff in hostile.
        .map((item, index) => world === 'degraded' || fixtureWorld === 'degraded' || forced === 'no-pm-diff' ? item
          : index === 2 ? { ...item, pm_diff: planningDiff(fixtureWorld === 'hostile') }
          : index === 1 && fixtureWorld === 'hostile' ? { ...item, pm_diff: '' } : item),
      needs_check: [], waiting_spec_rows: [],
      holds: [{ target: 'default#r1', reason: 'Verifier evidence pending', who: 'owner', since: epoch, record: recordContext[1] }],
      // The fixture 'no-questions' omits the key, as a daemon before N3 does.
      ...(forced !== 'no-questions' && { questions: passedQuestions(world) }), ...loop.inbox,
    });
  }
  if (method === 'GET' && pathname === '/v1/owner/questions') {
    return Response.json({ ok: true, questions: passedQuestions(world) });
  }
  if (method === 'POST' && pathname === '/v1/owner/questions/answer') {
    const body = await request.json().catch(() => null);
    const id = typeof body?.question_id === 'string' ? body.question_id : '';
    const known = Array.from({ length: questionPlan[world]?.[0] ?? 0 }, (_, index) => 'q-' + index);
    if (!known.includes(id)) return error('no_question');
    // A second answer returns the first stored answer, as the daemon does.
    if (answered.has(id)) {
      return Response.json({ ok: true, question_id: id, state: 'answered', answer: answered.get(id), answered_by: 'person' });
    }
    const answer = typeof body?.answer === 'string' ? body.answer : '';
    if (answer.trim() === '') return error('bad_answer');
    if (new TextEncoder().encode(answer).length > answerLimitBytes) return error('too_large');
    answered.set(id, answer.replace(/[\u0000-\u001f]/g, '').trim());
    return Response.json({ ok: true, question_id: id, state: 'answered', answer: answered.get(id), answered_by: 'person' });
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
  if (method === 'GET' && (pathname === '/v1/documents/design-fixture' || pathname === '/v1/documents/design-plain' || pathname === '/v1/documents/design-bad')) {
    return Response.json(designDocument(pathname.split('/').at(-1)!, fixtureWorld === 'hostile'));
  }
  if (method === 'GET' && pathname === '/v1/documents/persona-fixture' && shared) {
    return Response.json({ id: 'persona-fixture', kind: 'persona', status: 'pending', fields: { name: 'Ada' }, body: 'Release reviewer.' });
  }
  if (method === 'GET' && pathname === '/v1/documents/persona-fixture/revisions' && shared) {
    return Response.json({ revisions: [] });
  }
  if (method === 'GET' && pathname.startsWith('/v1/records/')) {
    const id = decodeURIComponent(pathname.slice('/v1/records/'.length));
    if (shared && id === 'persona-fixture') return Response.json({ inherited_by: inheritedBy });
    const record = records.find(row => row.id === id);
    const approval = approvals.find(row => row.record?.id === id);
    const verdicts = world === 'solo-day' && approval ? [{
      id: `verdict-${id}`, step_id: approval.step_id, record_id: id,
      decision: 'accept', reason_code: '', failing_clause: null,
      note: 'Checked the fixture submission.', commit_sha: null, digest: null,
      verifier_session: 'fixture-reviewer', created_at: epoch,
    }] : [];
    return record ? Response.json({ record, verdicts, steps: steps.filter(step => step.record_id === id) }) : error('not_found');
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
    return Response.json({ ok: true, result: { record_id: 'r4', workflow: 'coding-task', run_id: 'run4', step_id: 's4' } });
  }
  if (method === 'GET' && pathname === '/v1/settings') {
    return Response.json({
      editable: false, listen: '127.0.0.1:9', public_url: null, listen_all_interfaces: false,
      data_dir: '/tmp/hboard-fixture', daemon_config: '/tmp/hboard-fixture/daemon.yaml',
      projects: [
        { name: 'default', engine_adapter: 'sqlite', content_adapters: ['sqlite'], config_dir: null, db_path: null },
        { name: 'secondary', engine_adapter: 'sqlite', content_adapters: ['sqlite'], config_dir: '/tmp/hboard-fixture/secondary', db_path: '/tmp/hboard-fixture/secondary/board.db' },
      ],
      ...(shared && {
        roles_library: { path: null, roles: ['builder', 'reviewer'] },
        projects: hosted.map(name => ({
          name, engine_adapter: 'sqlite', content_adapters: ['sqlite'],
          ...(name === 'org' && { inherited_by: inheritedBy }),
          ...(name === consumer && { inherits: [{ from: 'org', kinds }] }),
        })),
      }),
      versions: { binary_version: '0.1.0', commit: 'fixture', schema_version: 9 },
      ...(forced !== 'no-timing' && { timing: timingView(fixtureWorld === 'hostile', timingState(stateId)) }),
      ...((world === 'degraded' || fixtureWorld === 'degraded') && forced !== 'no-timing' && {
        timing_error: 'settings.db could not be read; showing daemon.yaml timing values',
      }),
    });
  }
  if (method === 'PATCH' && pathname === '/v1/settings') {
    const refuse = (code: string, key: string | null = null) =>
      Response.json({ ok: false, error: { code, key } }, { status: settingStatus[code] });
    const label = request.headers.get('Idempotency-Key')?.trim() ?? '';
    if (!label || label.length > 128) return refuse('bad_idempotency_key');
    const body = await request.json().catch(() => null);
    if (body === null || typeof body !== 'object' || Array.isArray(body) || Object.keys(body).length === 0) {
      return refuse('invalid_settings_object');
    }
    const state = timingState(stateId);
    const fingerprint = JSON.stringify(body);
    for (const [name, value] of Object.entries(body as Record<string, unknown>)) {
      const key = timingKeys.find(([known]) => known === name);
      if (!key) return refuse('setting_not_editable', name);
      if (value === null) continue;
      if (typeof value !== 'number' || !Number.isInteger(value)) return refuse('setting_type', name);
      if (value < 1 || value > key[2]) return refuse('setting_range', name);
    }
    const earlier = state.seen.get(label);
    if (earlier !== undefined) return earlier === fingerprint ? Response.json({ ok: true }) : refuse('idempotency_conflict');
    state.seen.set(label, fingerprint);
    state.saves++;
    for (const [name, value] of Object.entries(body as Record<string, number | null>)) {
      if (value === null) state.overrides.delete(name);
      else state.overrides.set(name, value);
    }
    return Response.json({ ok: true });
  }
  if (method === 'GET' && pathname === '/v1/about') {
    return Response.json({
      versions: { binary_version: '0.1.0', commit: 'fixture', schema_version: 9 },
      started_at: 1780000000, app_source: 'dist',
    });
  }
  if (method === 'GET' && pathname === '/v1/agents/all' && fixtureWorld === 'degraded') return error('not_found');
  if (method === 'GET' && (pathname === '/v1/agents' || pathname === '/v1/agents/all')) {
    const hostile = '<script>canary text</script>';
    const long = 'A'.repeat(400);
    const sessionCount = loop.sessions.length - (world === 'solo-day' ? 1 : 0);
    return Response.json({
      project, quiet_after_secs: 1200,
      roles: [
        { name: 'builder', title: 'builder', description: 'Implements approved work.', tools: ['read', 'write', 'shell'], reads: ['task'], writes: ['task'], independent_of: null, teams: ['implementation'], live_session_count: 1, health: { missing_description: false, no_live_session: false } },
        { name: 'planner', title: hostile, description: long, tools: [hostile], reads: ['spec_row'], writes: [], independent_of: null, teams: ['product'], live_session_count: 0, health: { missing_description: false, no_live_session: true } },
      ],
      identities: [
        {
          id: 'builder-fixture',
          uptime: world === 'empty' ? { current_since: null, up_secs_24h: 0, up_secs_7d: 0, up_secs_30d: 0, intervals: [] } : {
            current_since: new Date(Date.now() - 5 * 3_600_000).toISOString(), up_secs_24h: 18_000 + 3_600, up_secs_7d: 90_000, up_secs_30d: 400_000,
            intervals: [
              { from: new Date(Date.now() - 9 * 86_400_000).toISOString(), to: new Date(Date.now() - 9 * 86_400_000 + 4 * 3_600_000).toISOString() },
              { from: new Date(Date.now() - 2 * 86_400_000).toISOString(), to: new Date(Date.now() - 2 * 86_400_000 + 3_600_000).toISOString() },
              { from: new Date(Date.now() - 5 * 3_600_000).toISOString(), to: null },
            ],
          },
          usage: { calls_24h: 1234, calls_7d: 5678, submits_7d: 9, by_tool: { list_items: 300, claim_next: 40, submit: 9, '<script>canary text</script>': 3 } },
          ...(world === 'empty' ? {} : { tokens: { input: 1_200_000, output: 34_000 } }),
          live_session_count: sessionCount - (world === 'empty' ? 0 : 1), total_live_sessions: sessionCount,
          machines: [
            { name: 'fixture', created_at: epoch, last_seen_at: epoch, revoked_at: null, os: 'Linux 6.8', arch: 'x86_64', harness_version: '2.1.0' },
            { name: 'old-laptop', created_at: '1780000000', last_seen_at: null, revoked_at: epoch },
          ],
          projects: [
            { project, role: loop.role, unknown_role: false, sessions: world === 'empty' ? [] : [
              ...(world === 'solo-day' ? [] : [loop.sessions[2]]),
              { loop: loop.sessions[0]?.loop, id: 'session-active', harness: 'ui-fixture', model: 'claude-sonnet', model_family: 'anthropic', machine: 'fixture', started_at: epoch, last_seen_at: epoch, health: 'active', calls: 1200, tokens: { input: 1_000_000, output: 30_000 }, os: 'Linux 6.8', arch: 'x86_64', harness_version: '2.1.0' },
              { loop: loop.sessions[1]?.loop, id: 'session-quiet', harness: hostile, model: long, model_family: 'fixture', machine: 'fixture', started_at: 'not-a-time', last_seen_at: 1780000000, health: 'quiet' },
            ] },
            { project: shared ? consumer : 'secondary', role: 'planner', unknown_role: false, sessions: world === 'empty' ? [] : [
              { loop: loop.sessions[3]?.loop, id: 'loop-3', harness: 'ui-fixture', model: 'gpt-test', model_family: 'openai', machine: 'fixture', started_at: epoch, last_seen_at: epoch, health: 'at_risk' },
            ] },
          ],
        },
      ],
    });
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
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: request => mockDaemon(request) });
  console.log(server.url.href);
}
