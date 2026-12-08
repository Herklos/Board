import { asObject, type JsonObject } from './text';

export interface ApiError {
  status: number;
  code: string;
  rule: string;
  next: string;
  retryAfter?: number;
  // Names the setting a refusal is about (settings contract).
  key?: string;
}

export type ApiResult<T> = { ok: true; data: T } | { ok: false; error: ApiError };
export interface Project { name: string }
export interface Status {
  ok: boolean;
  projects: Project[];
}
export interface RecordContext {
  id: string;
  kind: string;
  status: string;
  title?: string;
  workflow?: string;
}
export interface StepContext { id: string; name: string; role: string; flow_index: number; state: string }
export interface Approval {
  inherited_by?: unknown;
  id: string;
  step_id: string;
  summary: string;
  summary_hash: string;
  state: string;
  decided_by: string | null;
  decided_at: string | null;
  note: string | null;
  record?: RecordContext;
  step?: StepContext;
  created_at?: string;
  // Planning gates only (WO-27): the proposal against the approved revision, as plain text.
  pm_diff?: string;
}
export interface Hold {
  target: string;
  reason: string;
  who: string;
  since: string;
  record?: RecordContext;
}
export interface Step extends StepContext {
  run_id: string;
  record_id: string;
  team: string | null;
  attempt: number;
  max_attempts: number;
  lease_owner: string | null;
  lease_expires_at: string | null;
  last_activity_at: string | null;
  next_run_at: string | null;
  commit_sha: string | null;
  payload_json: string;
}
export interface BoardRecord {
  id: string;
  project: string;
  kind: string;
  status: string;
  fields_json: string;
  links_json: string;
  team: string | null;
  workflow: string | null;
  run_id: string | null;
  frozen_digest: string | null;
  hold_json: string | null;
  version: number;
  created_at: string;
  updated_at: string;
}
export interface Verdict {
  id: string;
  step_id: string;
  record_id: string;
  decision: string;
  reason_code: string;
  failing_clause: string | null;
  note: string | null;
  commit_sha: string | null;
  digest: string | null;
  verifier_session: string;
  created_at: string;
}
export interface BoardEvent {
  seq: number;
  at: string;
  project: string;
  record_id: string | null;
  step_id: string | null;
  session_id: string | null;
  kind: string;
  idempotency_key: string | null;
  result_json: string;
}
export interface Inbox {
  // Absent on older daemons, [] when nothing is stuck, null when the daemon
  // could not read them (DN-104). Rows are validated in presentStuckSessions.
  stuck_sessions?: unknown[] | null;
  approvals: Approval[];
  holds: Hold[];
  needs_check: Step[];
  waiting_spec_rows: BoardRecord[];
  // Passed questions only (N3). Absent on daemons before N3, [] when none.
  questions?: unknown[] | null;
}
export interface RecordInput {
  title: string;
  criterion: string;
  kind?: string;
  workflow?: string;
  cited?: string;
  source?: string;
  fields?: JsonObject;
  links?: unknown[];
  domains?: string[];
}
export interface Device {
  id: string;
  label: string;
  created: string;
  last_seen: string | null;
  revoked: string | null;
}

export const requiresSignIn = (error: ApiError) =>
  error.status === 401 || error.code === 'device_expired';

export interface PairCode {
  code: string;
  url?: string;
  expires_at?: string;
}

type Options = RequestInit & { exactTimeout: number };
type Transport = (path: string, options: Options) => Promise<Response>;

const timeout = 8_000;
const text = (value: unknown) => typeof value === 'string' ? value : '';
const failure = (status: number, code: string, rule = '', next = '') =>
  ({ ok: false, error: { status, code, rule, next } }) as const;
const scoped = (path: string, project: string, extra?: Record<string, string>) =>
  path + '?' + new URLSearchParams({ project, ...extra }).toString();

interface Pagination {
  limit: number;
  after?: string;
}

const pageQuery = (page?: Pagination) => page
  ? { limit: String(page.limit), ...(page.after && { after: page.after }) }
  : {};

export async function collectPages<T>(
  read: (page: Pagination) => Promise<ApiResult<{ rows: T[]; next_after?: string | null }>>,
  maxRows = Infinity,
): Promise<ApiResult<{ rows: T[]; hasMore: boolean }>> {
  const rows: T[] = [];
  const seen = new Set<string>();
  let after: string | undefined;
  do {
    const reply = await read({ limit: Math.min(200, maxRows - rows.length), after });
    if (!reply.ok) return reply;
    for (const row of reply.data.rows) rows.push(row);
    after = reply.data.next_after ?? undefined;
    if (after) {
      if (seen.has(after)) return failure(200, 'invalid_response');
      seen.add(after);
    }
  } while (after && rows.length < maxRows);
  return { ok: true, data: { rows, hasMore: Boolean(after) } };
}

function retryAfter(response: Response): number | undefined {
  const value = response.headers.get('Retry-After');
  if (!value) return;
  const seconds = /^\d+$/.test(value) ? Number(value) : Math.ceil((Date.parse(value) - Date.now()) / 1000);
  return Number.isFinite(seconds) ? Math.max(0, seconds) : undefined;
}

export function createApi(transport: Transport) {
  async function send<T>(path: string, init: RequestInit = {}): Promise<ApiResult<T>> {
    let response: Response;
    try {
      response = await transport(path, { ...init, credentials: 'same-origin', cache: 'no-store', exactTimeout: timeout });
    } catch {
      return failure(0, 'connection_failed');
    }

    let payload: JsonObject;
    try {
      const parsed = response.status === 204 ? {} : await response.json();
      if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
        return failure(response.status, 'invalid_response');
      }
      payload = asObject(parsed);
    } catch {
      return failure(response.status, 'invalid_response');
    }
    if (response.ok && payload.ok !== false) return { ok: true, data: payload as T };

    const problem = asObject(payload.error);
    return {
      ok: false,
      error: {
        status: response.status,
        code: text(problem.code) || 'request_failed',
        rule: text(problem.rule),
        next: text(problem.next),
        retryAfter: retryAfter(response),
        ...(typeof problem.key === 'string' && { key: problem.key }),
      },
    };
  }

  function post<T>(path: string, body?: object, headers?: Record<string, string>) {
    return send<T>(path, {
      method: 'POST',
      ...(body && { body: JSON.stringify(body), headers: { 'Content-Type': 'application/json', ...headers } }),
    });
  }

  const hold = (project: string, target: string, action: string, body?: object) =>
    post<JsonObject>(scoped('/v1/holds/' + encodeURIComponent(target) + '/' + action, project), body);

  return {
    status: () => send<Status>('/v1/status'),
    login: (secret: string) => post<{ ok: boolean }>('/login', { secret }),
    logout: () => post<{ ok: boolean }>('/logout'),
    domainCatalog: (project: string) =>
      send<{ domains: { name: string; title: string }[] }>(scoped('/v1/domains', project)),
    needsYou: (project: string, domain = '') =>
      send<Inbox>(scoped('/v1/needs-you', project, domain ? { domain } : undefined)),
    needsYouAll: () => send<{ projects?: unknown; totals?: unknown }>('/v1/needs-you/all'),
    board: (project: string, page?: Pagination, domain = '', tag = '') =>
      send<{ records: BoardRecord[]; next_after?: string | null }>(
        scoped('/v1/board', project, { ...pageQuery(page), ...(domain && { domain }), ...(tag && { tag }) })),
    tags: (project: string, domain = '') =>
      send<{ tags: { name: string; count: number }[] }>(
        scoped('/v1/tags', project, domain ? { domain } : undefined)),
    patchLinksTags: (project: string, id: string, body: JsonObject, key: string) =>
      send<JsonObject>(scoped('/v1/records/' + encodeURIComponent(id) + '/links-tags', project), {
        method: 'PATCH', body: JSON.stringify(body),
        headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key },
      }),
    record: (project: string, id: string) =>
      send<{ record: BoardRecord; inherited_by?: unknown; verdicts: Verdict[]; steps?: Step[]; questions?: unknown[] }>(scoped('/v1/records/' + encodeURIComponent(id), project)),
    events: (project: string, since: number, page?: Pagination) =>
      send<{ events: BoardEvent[]; next_after?: string | null }>(scoped('/v1/events', project, { since: String(since), ...pageQuery(page) })),
    decide: (project: string, id: string, decision: 'approve' | 'decline', summaryHash: string, note?: string) =>
      post<JsonObject>(scoped('/v1/approvals/' + encodeURIComponent(id) + '/decide', project),
        { decision, summary_hash: summaryHash, ...(note !== undefined && { note }) }),
    answerQuestion: (project: string, questionId: string, answer: string) =>
      post<JsonObject>(scoped('/v1/owner/questions/answer', project), { question_id: questionId, answer }),
    release: (project: string, target: string) => hold(project, target, 'release'),
    reopen: (project: string, target: string, reason: string) => hold(project, target, 'reopen', { reason }),
    withdraw: (project: string, target: string, reason: string) => hold(project, target, 'withdraw', { reason }),
    createRecord: (project: string, input: RecordInput, key: string) =>
      post<JsonObject>(scoped('/v1/records', project), input, { 'Idempotency-Key': key }),
    roadmap: (project: string, domain = '', tag = '') =>
      send<JsonObject>(scoped('/v1/roadmap', project, { ...(domain && { domain }), ...(tag && { tag }) })),
    releases: (project: string, domain = '') =>
      send<JsonObject>(scoped('/v1/releases', project, domain ? { domain } : undefined)),
    releasePage: (project: string, id: string) =>
      send<JsonObject>(scoped('/v1/releases/' + encodeURIComponent(id), project)),
    documents: (project: string) => send<JsonObject>(scoped('/v1/documents', project)),
    document: (project: string, id: string) =>
      send<JsonObject>(scoped('/v1/documents/' + encodeURIComponent(id), project)),
    revisions: (project: string, id: string) =>
      send<JsonObject>(scoped('/v1/documents/' + encodeURIComponent(id) + '/revisions', project)),
    proposePm: (project: string, id: string, input: JsonObject, key: string) =>
      post<JsonObject>(scoped(id ? '/v1/records/' + encodeURIComponent(id) + '/proposals' : '/v1/records', project),
        input, { 'Idempotency-Key': key }),
    proposeDocument: (project: string, input: JsonObject, key: string) =>
      post<JsonObject>(scoped('/v1/documents', project), input, { 'Idempotency-Key': key }),
    devices: () => send<{ result: Device[] }>('/v1/owner/devices'),
    revoke: (id: string) => post<JsonObject>('/v1/owner/devices/' + encodeURIComponent(id) + '/revoke'),
    pairCode: () => post<PairCode>('/v1/owner/pair-codes'),
    settings: () => send<JsonObject>('/v1/settings'),
    saveSettings: (changes: Record<string, number | null>, key: string) =>
      send<JsonObject>('/v1/settings', {
        method: 'PATCH', body: JSON.stringify(changes),
        headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key },
      }),
    saveRole: (project: string, name: string, changes: Record<string, string | null>, key: string) =>
      send<JsonObject>(scoped('/v1/roles/' + encodeURIComponent(name), project), {
        method: 'PATCH', body: JSON.stringify(changes),
        headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key },
      }),
    about: () => send<JsonObject>('/v1/about'),
    allAgents: () => send<JsonObject>('/v1/agents/all'),
    agents: (project: string) => send<JsonObject>(project ? scoped('/v1/agents', project) : '/v1/agents'),
  };
}
