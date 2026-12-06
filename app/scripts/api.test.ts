import { expect, test } from 'bun:test';
import { createApi } from '../ui/api';
import { sanitizeText, parseObject } from '../ui/text';
import { relativeAge } from '../ui/time';

test('removes concealment controls and retains accents, CJK and emoji sequences', () => {
  expect(sanitizeText('a\u202E\u2066\u2069\u200B café 字 👩‍💻')).toBe('a café 字 👩‍💻');
  expect(parseObject('{broken')).toEqual({});
  expect(parseObject('[]')).toEqual({});
  expect(relativeAge('2026-12-01T08:18:00Z', () => Date.parse('2026-12-01T08:30:00Z'))).toBe('12 min ago');
});

const endpoints = [
  ['/v1/status', 'GET', (api: Api) => api.status()],
  ['/login', 'POST', (api: Api) => api.login('fake-only')],
  ['/logout', 'POST', (api: Api) => api.logout()],
  ['/v1/needs-you?project=demo', 'GET', (api: Api) => api.needsYou('demo')],
  ['/v1/board?project=demo', 'GET', (api: Api) => api.board('demo')],
  ['/v1/records/r%2F12?project=demo', 'GET', (api: Api) => api.record('demo', 'r/12')],
  ['/v1/events?project=demo&since=42', 'GET', (api: Api) => api.events('demo', 42)],
  ['/v1/approvals/a12/decide?project=demo', 'POST', (api: Api) => api.decide('demo', 'a12', 'approve', 'digest')],
  ['/v1/holds/default%23r12/release?project=demo', 'POST', (api: Api) => api.release('demo', 'default#r12')],
  ['/v1/holds/team%3Acore/reopen?project=demo', 'POST', (api: Api) => api.reopen('demo', 'team:core', 'fixture')],
  ['/v1/holds/default%23r12/withdraw?project=demo', 'POST', (api: Api) => api.withdraw('demo', 'default#r12', 'fixture')],
  ['/v1/records?project=demo', 'POST', (api: Api) => api.createRecord('demo', { title: 'T', criterion: 'C' }, 'key')],
  ['/v1/owner/devices', 'GET', (api: Api) => api.devices()],
  ['/v1/owner/devices/d12/revoke', 'POST', (api: Api) => api.revoke('d12')],
  ['/v1/owner/pair-codes', 'POST', (api: Api) => api.pairCode()],
] as const;
type Api = ReturnType<typeof createApi>;

for (const [path, method, call] of endpoints) {
  test(method + ' ' + path + ' handles success, errors and invalid responses once', async () => {
    const replies = [
      { reply: () => Response.json({ ok: true }), expected: { ok: true, data: { ok: true } } },
      { reply: () => Response.json({ error: { code: 'summary_changed', rule: 'Rule', next: 'Next' } }, { status: 409 }), expected: { ok: false, error: { status: 409, code: 'summary_changed', rule: 'Rule', next: 'Next' } } },
      { reply: () => new Response('<html>'), expected: { ok: false, error: { status: 200, code: 'invalid_response' } } },
      { reply: () => new Response('{"ok"'), expected: { ok: false, error: { status: 200, code: 'invalid_response' } } },
      { reply: () => { throw new Error('timed out'); }, expected: { ok: false, error: { status: 0, code: 'connection_failed' } } },
    ];
    for (const { reply, expected } of replies) {
      let count = 0;
      const api = createApi(async (url, init) => {
        count++;
        expect(url).toBe(path);
        expect(init.method ?? 'GET').toBe(method);
        expect(init.credentials).toBe('same-origin');
        expect(init.exactTimeout).toBe(8000);
        return reply();
      });
      expect(await call(api)).toMatchObject(expected);
      expect(count).toBe(1);
    }
  });
}

test('the event poll backs off to 60 seconds and resets on success', async () => {
  const { startPolling, finishPoll, pollHealth } = await import('../ui/polling');
  const noJitter = () => 0;
  let state = startPolling(0);
  state = finishPoll(state, 0, 42, noJitter);
  expect(state).toMatchObject({ cursor: 42, nextPoll: 3000, delay: 3000, revision: 1 });
  expect(pollHealth(state, 14999)).toEqual({ live: true, stale: false });
  expect(pollHealth(state, 15000)).toEqual({ live: false, stale: false });
  expect(pollHealth(state, 30000)).toEqual({ live: false, stale: true });
  for (const delay of [6000, 12000, 24000, 48000, 60000]) {
    const at = state.nextPoll;
    state = finishPoll(state, at, null, noJitter);
    expect(state.nextPoll).toBe(at + delay);
  }
  state = finishPoll(state, state.nextPoll, 42, noJitter);
  expect(state.revision).toBe(1);
  expect(state.delay).toBe(3000);
});

test('foreground poll jitter stays inside 300 ms', async () => {
  const { finishPoll, foregroundDelay, pollInterval, pollJitterMs, startPolling } = await import('../ui/polling');
  for (const unit of [0, 0.5, 0.999, 1]) {
    expect(foregroundDelay(() => unit) - pollInterval).toBeLessThanOrEqual(pollJitterMs);
    expect(foregroundDelay(() => unit)).toBeGreaterThanOrEqual(pollInterval);
    const state = finishPoll(startPolling(0), 0, 7, () => unit);
    expect(state.nextPoll - pollInterval).toBeLessThanOrEqual(pollJitterMs);
    expect(state.delay).toBe(pollInterval);
  }
});

test('the first status and needs-you reads reuse the entry-script promises', async () => {
  const { takeWarm, warmTransport } = await import('../ui/warm');
  const status = Promise.resolve(new Response('status'));
  const inbox = Promise.resolve(new Response('inbox'));
  (globalThis as { __hboardWarm?: unknown }).__hboardWarm = { project: 'default', status, inbox };
  const warm = takeWarm();
  expect((globalThis as { __hboardWarm?: unknown }).__hboardWarm).toBeUndefined();
  const transport = warmTransport(warm, async () => new Response('network'));
  expect(await (await transport('/v1/status', {})).text()).toBe('status');
  expect(await (await transport('/v1/status', {})).text()).toBe('network');
  expect(await (await transport('/v1/needs-you?project=default&domain=code', {})).text()).toBe('network');
  expect(await (await transport('/v1/needs-you?project=default', {})).text()).toBe('inbox');
  expect(await (await transport('/v1/needs-you?project=default', {})).text()).toBe('network');
  expect(await (await transport('/v1/needs-you?project=other', {})).text()).toBe('network');
});

test('the mock covers each daemon route and documented error class', async () => {
  const { mockDaemon } = await import('./mock-daemon');
  const cookie = 'hboard_ui=fake-session';
  const adapter = (scenario?: string) => createApi(async (path, init) => {
    const headers = new Headers(init.headers);
    headers.set('Cookie', cookie);
    if (scenario) headers.set('X-HBoard-Fixture', scenario);
    return mockDaemon(new Request(new URL(path, 'http://127.0.0.1'), { ...init, headers }));
  });
  const api = adapter();
  const successes = await Promise.all([
    api.status(), api.login('fake-ui-secret'), api.logout(), api.needsYou('default'),
    api.board('default'), api.record('default', 'r1'), api.events('default', 0),
    api.decide('default', 'a0', 'approve', 'fixture-hash-0'),
    api.release('default', 'default#r1'), api.reopen('default', 'team:core', 'fixture'),
    api.withdraw('default', 'default#r1', 'fixture'),
    api.createRecord('default', { title: 'T', criterion: 'C' }, 'key'),
    api.devices(), api.revoke('d1'), api.pairCode(),
  ]);
  expect(successes.every(reply => reply.ok)).toBe(true);
  for (const [status, code] of [
    [401, 'no_ui_cookie'], [401, 'wrong_credential'], [401, 'bad_secret'],
    [403, 'source_not_allowed'], [403, 'pair_required'], [403, 'foreign_origin'],
    [404, 'no_approval'], [404, 'not_found'], [400, 'bad_fields'], [400, 'bad_decision'],
    [409, 'summary_changed'], [409, 'already_decided'], [409, 'engine_error'],
    [429, 'rate_limited'], [500, 'server_error'],
  ] as const) {
    expect(await adapter(code).status()).toMatchObject({ ok: false, error: {
      status, code, ...(status === 429 && { retryAfter: 12 }),
    } });
  }
});

test('New item sends only documented fields and the current form key', async () => {
  const api = createApi(async (path, init) => {
    expect(path).toBe('/v1/records?project=default');
    expect(new Headers(init.headers).get('Idempotency-Key')).toBe('form-key');
    expect(JSON.parse(String(init.body))).toEqual({ title: 'Title', criterion: 'Criterion', cited: 'r1,r2' });
    return Response.json({ ok: true });
  });
  expect((await api.createRecord('default', { title: 'Title', criterion: 'Criterion', cited: 'r1,r2' }, 'form-key')).ok).toBe(true);
});
