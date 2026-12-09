import type { Answer, Sources } from './app.contract.d.ts';
import { presentAgents, roleRefusal } from './agents';
import { presentDomains } from './domains';
import { loadTemplates, nextTemplateKey, runTemplate, type TemplateKey, type TemplateResult } from './templates';
import { validatorUsage } from './validator-usage';
import { collectPages, createApi, requiresSignIn, type ApiError, type ApiResult, type BoardEvent, type BoardRecord } from './api';
import { presentBoard, presentRecord } from './board';
import { presentPairing } from './devices';
import { runDecision } from './decisions';
import { documentTemplates, presentDocument, presentDocuments, presentTheme } from './product';
import { presentPmDraft, presentReleasePage, presentReleases, presentRoadmap } from './roadmap';
import { addressRefusal } from './address';
import { presentSettings } from './settings';
import { timingRefusal } from './timing';
import { asObject, parseObject, sanitizeText, type JsonObject } from './text';
import { presentInboxAll, presentInbox, recordTitle } from './inbox';
import { runAnswer } from './questions';
import { finishPoll, startPolling, type PollState } from './polling';
import { relativeAge } from './time';
import { ownerErrorCopy, signInMessage, strings } from './strings';
import { takeWarm, warmTransport } from './warm';

export const grants = 'net.fetch self';

export function tagFieldOffered(owner: boolean) {
  return owner;
}

const api = createApi(warmTransport(takeWarm(), (path, options) => fetch(path, options)));

const errorCopy = (error: ApiError) => ownerErrorCopy(error) ?? { rule: error.rule, next: error.next };
const errorMessage = (error: ApiError) => {
  const { rule, next } = errorCopy(error);
  return [rule, next].filter(Boolean).join(' ');
};
const polls = new Map<string, PollState>();
let saving = { fingerprint: '', label: '' };
let addressSaving = { fingerprint: '', label: '' };
let templateKey: TemplateKey = { fingerprint: '', key: '' };
let aggregateUnavailable = false;
const emptyInbox = {
  aggregate: false, fallback: false, groups: [], totalsText: '', totalCount: 0, loadedAt: 0,
  ok: true, unauthorized: false, rule: '', next: '', items: [], waiting: [], stuckSessions: [], stuckUnknown: false,
  questions: [], allCount: 0, approvalCount: 0, holdCount: 0,
};

const tagPattern = /^[a-z0-9\-_/:]+$/u;

function recordTags(record: BoardRecord) {
  const value = parseObject(record.fields_json).tags;
  return Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];
}

function cardMeta(record?: BoardRecord) {
  const tags = record ? recordTags(record) : [];
  const blockedBy = Array.isArray(record && (record as BoardRecord & { blocked_by?: unknown }).blocked_by)
    ? ((record as BoardRecord & { blocked_by?: unknown }).blocked_by as unknown[]).filter((item): item is string => typeof item === 'string')
    : [];
  const related = Number((record && (record as BoardRecord & { related_count?: unknown }).related_count) ?? 0);
  const blocks = Number((record && (record as BoardRecord & { blocks_count?: unknown }).blocks_count) ?? 0);
  const linked = (Number.isFinite(related) ? related : 0) + (Number.isFinite(blocks) ? blocks : 0);
  return {
    tags: tags.slice(0, 3),
    tagsMore: tags.length > 3 ? `+${tags.length - 3}` : '',
    blocked: blockedBy.length === 0 ? '' : `Blocked by ${blockedBy.length}. ${strings.linksBlockedWhy}`,
    related: linked === 0 ? '' : `${linked} linked`,
  };
}

function decorateGroups<T extends { id: string }>(groups: { status: string; label: string; offset: number; rows: T[] }[], records: BoardRecord[]) {
  const byId = new Map(records.map(record => [record.id, record]));
  return groups.map(group => ({
    ...group,
    rows: group.rows.map(row => ({ ...row, ...cardMeta(byId.get(row.id)) })),
  }));
}

const linkLabels: Record<string, string> = {
  depends_on: strings.linksDependsOn, blocks: strings.linksBlocks, related_to: strings.linksRelatedTo,
  part_of: strings.linksPartOf, targets: strings.linksTargets, ships_in: strings.linksShipsIn,
  informs: strings.linksInforms,
};

function presentLinks(record: BoardRecord) {
  const links = Array.isArray((record as BoardRecord & { links?: unknown }).links)
    ? (record as BoardRecord & { links?: unknown[] }).links ?? []
    : [];
  const groups = new Map<string, { type: string; label: string; rows: { id: string; title: string; status: string; missing: boolean; target: string }[] }>();
  links.forEach((item, index) => {
    const link = asObject(item);
    const type = typeof link.type === 'string' ? link.type : 'related_to';
    const target = typeof link.target === 'string' ? link.target : '';
    const title = typeof link.title === 'string' ? link.title : '';
    const status = typeof link.status === 'string' ? link.status : '';
    const missing = title === '' && status === '';
    const group = groups.get(type) ?? { type, label: linkLabels[type] ?? type, rows: [] };
    group.rows.push({
      id: `${type}-${index}`,
      title: missing ? `${strings.linksNotFound}: ${target}` : title,
      status: missing ? '' : status,
      missing,
      target,
    });
    groups.set(type, group);
  });
  return [...groups.values()];
}

function linkFailure(error: ApiError, links: { title?: string }[]) {
  if (error.code === 'invalid_tag') {
    const label = error.key || 'that tag';
    return { rule: `The tag “${label}” is not valid.`, next: 'Use 1 to 32 characters from a-z, 0-9, hyphen, underscore, slash, and colon.' };
  }
  if (error.code === 'too_large') {
    return { rule: 'This item has more than 10 new records or 30 links.', next: 'Remove some links and save again.' };
  }
  if (error.code === 'dependency_cycle') {
    const who = error.key;
    return {
      rule: who ? `“${who}” closes a dependency cycle.` : 'These dependencies form a cycle.',
      next: 'Remove the depends-on link that closes the cycle.',
    };
  }
  if (error.code === 'duplicate_link') return { rule: 'That link is already on this record.', next: 'Keep a single link to that record.' };
  if (error.code === 'link_self') return { rule: 'A record cannot link to itself.', next: 'Choose a different record.' };
  if (error.code === 'tags_owner_only') return { rule: 'Only the owner can change tags.', next: 'Sign in as the owner to edit tags.' };
  const index = /links\[(\d+)\]/u.exec(error.rule);
  if (index) {
    const title = links[Number(index[1])]?.title || `link ${index[1]}`;
    return { rule: `The link for “${title}” is not valid.`, next: error.next || 'Correct that link and save again.' };
  }
  return errorCopy(error);
}

async function ownerJson(path: string, init: RequestInit = {}): Promise<ApiResult<JsonObject>> {
  let response: Response;
  try {
    response = await fetch(path, { credentials: 'same-origin', cache: 'no-store', ...init });
  } catch {
    return { ok: false, error: { status: 0, code: 'connection_failed', rule: '', next: '' } };
  }
  let payload: unknown;
  try {
    payload = response.status === 204 ? {} : await response.json();
  } catch {
    return { ok: false, error: { status: response.status, code: 'invalid_response', rule: '', next: '' } };
  }
  const body = asObject(payload);
  if (response.ok && body.ok !== false) return { ok: true, data: body };
  const problem = asObject(body.error);
  const text = (value: unknown) => typeof value === 'string' ? value : '';
  return {
    ok: false,
    error: {
      status: response.status,
      code: text(problem.code) || 'request_failed',
      rule: text(problem.rule),
      next: text(problem.next),
      ...(typeof problem.key === 'string' && { key: problem.key }),
    },
  };
}

function filteredQuery(project: string, domain: string, tag: string, page?: { limit: number; after?: string }) {
  const params = new URLSearchParams({ project });
  if (page) {
    params.set('limit', String(page.limit));
    if (page.after) params.set('after', page.after);
  }
  if (domain) params.set('domain', domain);
  if (tag) params.set('tag', tag);
  return params.toString();
}

async function tagOptions(project: string, domain: string) {
  if (!project) return [];
  const reply = await ownerJson('/v1/tags?' + filteredQuery(project, domain, ''));
  if (!reply.ok || !Array.isArray(reply.data.tags)) return [];
  return reply.data.tags.map(tag => {
    const row = asObject(tag);
    return { name: String(row.name), label: `${row.name} (${row.count})` };
  });
}

async function readBoard(project: string, limit = Infinity, domain = '', tag = '') {
  return collectPages<BoardRecord>(async page => {
    const reply = await ownerJson('/v1/board?' + filteredQuery(project, domain, tag, page));
    return reply.ok
      ? {
        ok: true,
        data: {
          rows: (Array.isArray(reply.data.records) ? reply.data.records : []) as BoardRecord[],
          next_after: typeof reply.data.next_after === 'string' ? reply.data.next_after : null,
        },
      }
      : reply;
  }, limit);
}

function proposalResult(reply: Awaited<ReturnType<typeof api.proposeDocument>>) {
  return reply.ok
    ? { ok: true, rule: '', next: '', unauthorized: false, recordId: String(asObject(reply.data.result).record_id ?? '') }
    : { ok: false, ...errorCopy(reply.error), unauthorized: requiresSignIn(reply.error), recordId: '' };
}

function readJson(value: string): unknown {
  try {
    return JSON.parse(value);
  } catch {
    return undefined;
  }
}

function invalidProposal(rule: string) {
  return { ok: false, rule, next: '', unauthorized: false, recordId: '' };
}

function explainTemplate(result: TemplateResult): TemplateResult {
  if (result.ok || result.localOnly || result.rule !== '') return result;
  const copy = ownerErrorCopy({ status: 0, code: result.code, rule: '', next: '' });
  return copy ? { ...result, rule: copy.rule, next: copy.next } : result;
}

const sources: Sources = {
  labels: () => strings,
  domainFilter: async ([project]) => {
    if (!project) return { ok: true, options: [] };
    const reply = await api.domainCatalog(project);
    return {
      ok: reply.ok,
      options: reply.ok ? reply.data.domains.map(({ name, title }) => ({
        name, label: sanitizeText(title || name),
      })) : [],
    };
  },
  deviceRows: async () => {
    const reply = await api.devices();
    if (!reply.ok) return {
      ok: false, unavailable: reply.error.status === 404, unauthorized: requiresSignIn(reply.error), rows: [],
    };
    return {
      ok: true, unavailable: false, unauthorized: false,
      rows: (reply.data.result ?? []).map(device => ({
        id: device.id, label: sanitizeText(device.label || device.id),
        created: relativeAge(device.created), lastSeen: device.last_seen ? relativeAge(device.last_seen) : '',
        revoked: Boolean(device.revoked),
      })),
    };
  },
  revokeDevice: async ([id]) => {
    const reply = await api.revoke(id);
    return reply.ok
      ? { ok: true, unavailable: false, unauthorized: false, rule: '' }
      : { ok: false, unavailable: reply.error.status === 404, unauthorized: requiresSignIn(reply.error), rule: errorMessage(reply.error) };
  },
  pairDevice: async () => {
    const reply = await api.pairCode();
    if (!reply.ok) return {
      ok: false, unavailable: reply.error.status === 404, unauthorized: requiresSignIn(reply.error),
      rule: errorMessage(reply.error), link: '', expiresAt: 0,
    };
    return { ok: true, unavailable: false, unauthorized: false, rule: '', ...presentPairing(reply.data, Date.now()) };
  },
  formKey: ([instance]) => ({ key: instance > 0 ? crypto.randomUUID() : '' }),
  fileRecord: async ([project, key, title, criterion, kind, workflow, cited, source, tags, dependsId, dependsNew, relatedId, relatedNew]) => {
    const labels = String(tags ?? '').split('\n').map(tag => tag.trim().toLowerCase()).filter(Boolean);
    const bad = labels.find(tag => tag.length > 32 || !tagPattern.test(tag));
    const links: { type: string; target?: string; new?: { title: string; kind: string; criterion: string } }[] = [];
    const named: { title?: string }[] = [];
    const addExisting = (type: string, id: string) => {
      if (!id.trim()) return;
      links.push({ type, target: id.trim() });
      named.push({ title: id.trim() });
    };
    const addNew = (type: string, raw: string) => {
      for (const line of String(raw ?? '').split('\n').map(item => item.trim()).filter(Boolean)) {
        links.push({ type, new: { title: line, kind: kind.trim() || 'task', criterion: line } });
        named.push({ title: line });
      }
    };
    addExisting('depends_on', dependsId ?? '');
    addNew('depends_on', dependsNew ?? '');
    addExisting('related_to', relatedId ?? '');
    addNew('related_to', relatedNew ?? '');
    if (bad) {
      return { ok: false, rule: `The tag “${bad}” is not valid.`, next: 'Use 1 to 32 characters from a-z, 0-9, hyphen, underscore, slash, and colon.', unauthorized: false, recordId: '', created: '' };
    }
    const reply = await ownerJson('/v1/records?' + new URLSearchParams({ project }), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key },
      body: JSON.stringify({
        title: title.trim(), criterion: criterion.trim(),
        ...(kind.trim() && { kind: kind.trim() }),
        ...((workflow.trim() || (links.length ? 'coding-task' : '')) && { workflow: workflow.trim() || 'coding-task' }),
        ...(cited.trim() && { cited: cited.split(',').map(id => id.trim()).filter(Boolean).join(',') }),
        ...(source.trim() && { source: source.trim() }),
        ...(labels.length > 0 && { fields: { tags: labels } }),
        ...(links.length > 0 && { links }),
      }),
    });
    const result = reply.ok ? asObject(reply.data.result) : {};
    const recordId = typeof result.record_id === 'string' ? result.record_id : '';
    const created = Array.isArray(result.created) ? result.created.filter((id): id is string => typeof id === 'string').join(', ') : '';
    return reply.ok
      ? { ok: true, rule: '', next: '', unauthorized: false, recordId, created }
      : { ok: false, ...linkFailure(reply.error, named), unauthorized: requiresSignIn(reply.error), recordId: '', created: '' };
  },
  linkChoices: async ([project]) => {
    if (!project) return { rows: [] };
    const board = await readBoard(project);
    return { rows: board.ok ? board.data.rows.map(record => ({ id: record.id, title: recordTitle(record) })) : [] };
  },
  ownerFlag: async ([project]) => {
    if (!project) return { owner: false };
    try {
      const response = await fetch(`/v1/owner/devices?view=links&project=${encodeURIComponent(project)}`, { credentials: 'same-origin', cache: 'no-store' });
      return { owner: response.ok };
    } catch {
      return { owner: false };
    }
  },
  tagClass: ([draft, list]) => {
    const next = String(draft ?? '').trim().toLowerCase();
    const count = String(list ?? '').split('\n').filter(line => line.trim() !== '').length;
    if (!next) return { kind: 'empty', label: '' };
    if (count >= 12) return { kind: 'limit', label: next };
    if (!/^[a-z0-9\-_/:]+$/u.test(next) || next.length > 32) return { kind: 'invalid', label: next };
    return { kind: 'ok', label: next };
  },
  saveRecordLinks: async ([project, id, key, tags, target, mode]) => {
    const labels = String(tags ?? '').split('\n').map(tag => tag.trim().toLowerCase()).filter(Boolean);
    const bad = labels.find(tag => tag.length > 32 || !tagPattern.test(tag));
    const body: JsonObject = {};
    let outgoing: { type: string; target: string }[] = [];
    let named: { title?: string }[] = [];
    if (mode === 'tags') {
      if (bad) {
        return { ok: false, rule: `The tag “${bad}” is not valid.`, next: 'Use 1 to 32 characters from a-z, 0-9, hyphen, underscore, slash, and colon.', unauthorized: false, recordId: id, created: '' };
      }
      body.tags = labels;
    } else if (mode === 'links' && target.trim()) {
      const current = await api.record(project, id);
      if (!current.ok) {
        return { ok: false, ...linkFailure(current.error, []), unauthorized: requiresSignIn(current.error), recordId: id, created: '' };
      }
      outgoing = (Array.isArray((current.data.record as BoardRecord & { links?: unknown }).links)
        ? ((current.data.record as BoardRecord & { links?: unknown[] }).links ?? [])
        : []).map(asObject).filter(link => link.direction !== 'in' && link.type !== 'blocks' && typeof link.target === 'string')
        .map(link => ({ type: String(link.type), target: String(link.target) }));
      outgoing.push({ type: 'depends_on', target: target.trim() });
      named = outgoing.map(link => ({ title: link.target }));
      body.links = outgoing;
    } else {
      return { ok: false, rule: 'Nothing to save.', next: 'Change tags or add a dependency first.', unauthorized: false, recordId: id, created: '' };
    }
    const reply = await ownerJson(`/v1/records/${encodeURIComponent(id)}/links-tags?` + new URLSearchParams({ project }), {
      method: 'PATCH',
      headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key },
      body: JSON.stringify(body),
    });
    return reply.ok
      ? { ok: true, rule: '', next: '', unauthorized: false, recordId: id, created: '' }
      : { ok: false, ...linkFailure(reply.error, named), unauthorized: requiresSignIn(reply.error), recordId: id, created: '' };
  },
  roadmapView: async ([project, domain, tag]) => {
    if (!project) {
      const view = presentRoadmap();
      return {
        ...view, tagOptions: [], contextError: '', releasesError: '',
        horizons: view.horizons.map(horizon => ({
          ...horizon,
          phases: horizon.phases.map(phase => ({
            ...phase,
            epics: phase.epics.map(epic => ({ ...epic, ...cardMeta() })),
          })),
        })),
        milestones: view.milestones.map(milestone => ({ ...milestone, ...cardMeta() })),
      };
    }
    const [roadmap, board, releases, tags] = await Promise.all([
      ownerJson('/v1/roadmap?' + filteredQuery(project, domain, tag)), readBoard(project, Infinity, domain, tag), api.releases(project, domain), tagOptions(project, domain),
    ]);
    const rows = board.ok ? board.data.rows : [];
    const view = presentRoadmap(roadmap, rows, releases);
    const byId = new Map(rows.map(record => [record.id, record]));
    return {
      ...view,
      tagOptions: tags,
      horizons: view.horizons.map(horizon => ({
        ...horizon,
        phases: horizon.phases.map(phase => ({
          ...phase,
          epics: phase.epics.map(epic => ({ ...epic, ...cardMeta(byId.get(epic.id)) })),
        })),
      })),
      milestones: view.milestones.map(milestone => ({ ...milestone, ...cardMeta(byId.get(milestone.id)) })),
      unauthorized: view.unauthorized || (!board.ok && requiresSignIn(board.error)) ||
        (!releases.ok && requiresSignIn(releases.error)),
      contextError: board.ok ? '' : 'Could not load milestones and dependencies.',
      releasesError: releases.ok ? '' : 'Could not load the release filter.',
    };
  },
  releasesView: async ([project]) => presentReleases(project ? await api.releases(project) : undefined),
  releaseView: async ([project, id]) => {
    if (!project || !id) return { ...presentReleasePage(), contextError: '' };
    const [release, board] = await Promise.all([api.releasePage(project, id), readBoard(project)]);
    const view = presentReleasePage(release, board.ok ? board.data.rows : []);
    return {
      ...view, unauthorized: view.unauthorized || (!board.ok && requiresSignIn(board.error)),
      contextError: board.ok ? '' : 'Could not load dependencies.',
    };
  },
  documentsView: async ([project]) => presentDocuments(project ? await api.documents(project) : undefined),
  documentView: async ([project, id, includeHistory]) => {
    if (!project || !id) return presentDocument();
    const [document, revisions, record] = await Promise.all([
      api.document(project, id), includeHistory ? api.revisions(project, id) : undefined,
      includeHistory ? api.record(project, id) : undefined,
    ]);
    return presentDocument(document, revisions, !includeHistory, record?.ok ? record.data.inherited_by : undefined);
  },
  themeView: async ([project, id]) => presentTheme(project && id ? await api.document(project, id) : undefined),
  pmDraft: async ([project, id]) => presentPmDraft(project && id ? await api.record(project, id) : undefined),
  documentTemplate: ([kind]) => ({ fields: JSON.stringify(documentTemplates[kind] ?? {}, null, 2) }),
  fileProposal: async ([project, key, product, id, kind, title, criterion, body, rawFields, rawLinks, workflow, supersedes]) => {
    const invalid = (rule: string) => ({ ...invalidProposal(rule), proposalKey: key });
    const result = (reply: Awaited<ReturnType<typeof api.proposeDocument>>) =>
      ({ ...proposalResult(reply), proposalKey: key });
    const fields = readJson(rawFields);
    if (!fields || typeof fields !== 'object' || Array.isArray(fields)) {
      return invalid('Fields must be a JSON object.');
    }
    const input: JsonObject = { kind, fields };
    if (product) {
      input.body = body;
      if (id) input.record_id = id;
      if (supersedes) input.fields = { ...fields, supersedes };
      return result(await api.proposeDocument(project, input, key));
    }

    const links = readJson(rawLinks);
    if (!Array.isArray(links) || links.some(link => typeof link !== 'string' &&
      (typeof asObject(link).type !== 'string' || typeof asObject(link).target !== 'string'))) {
      return invalid('Links must be a JSON array of record IDs or objects with a type and target.');
    }
    if (!id && (!title.trim() || !criterion.trim())) return invalid('Fill in both the title and criterion.');
    return result(await api.proposePm(project, id, {
      ...input, title: title.trim(), criterion: criterion.trim(), links, workflow: workflow.trim(),
    }, key));
  },
  board: async ([project, limit, domain, tag]) => {
    const empty = {
      hasMore: false,
      groups: [] as { status: string; label: string; offset: number; rows: { id: string; title: string; workflow: string; held: boolean; tags: string[]; tagsMore: string; blocked: string; related: string }[] }[],
      tagOptions: [] as { name: string; label: string }[],
    };
    if (!project) return { ok: true, unauthorized: false, rule: '', next: '', ...empty };
    // Keep filtered column counts independent of the number of cards revealed.
    const result = await readBoard(project, domain || tag ? Infinity : limit, domain, tag);
    const catalog = await tagOptions(project, domain);
    if (!result.ok) return {
      ok: false, unauthorized: requiresSignIn(result.error), ...errorCopy(result.error), ...empty, tagOptions: catalog,
    };
    return {
      ok: true, unauthorized: false, rule: '', next: '', tagOptions: catalog,
      hasMore: domain || tag ? result.data.rows.length > limit : result.data.hasMore,
      groups: decorateGroups(presentBoard(result.data.rows), result.data.rows),
    };
  },
  record: async ([project, id]) => {
    const empty = { id, title: '', status: '', fields: [], links: [], steps: [], questions: [], verdicts: [], held: false, linkGroups: [], tagNames: [] as string[], tagText: '' };
    if (!project || !id) return { ok: true, missing: false, unauthorized: false, ...empty };
    const reply = await api.record(project, id);
    if (!reply.ok) return {
      ok: false, missing: reply.error.status === 404, unauthorized: requiresSignIn(reply.error), ...empty,
    };
    return {
      ok: true, missing: false, unauthorized: false,
      ...presentRecord(reply.data.record, reply.data.verdicts ?? [], reply.data.steps, reply.data.questions),
      linkGroups: presentLinks(reply.data.record),
      tagNames: recordTags(reply.data.record),
      tagText: recordTags(reply.data.record).join('\n'),
    };
  },
  questionAnswer: ([project, id, answerText]) => runAnswer(api, project, id, answerText),
  decision: ([project, key, id, action, hash, note, nextKey]) =>
    runDecision(api, project, key, id, action, hash, note, nextKey),
  verdict: async ([project, recordId]) => {
    const empty = { decision: '', note: '', criterion: '', body: '' };
    if (!project || !recordId) return empty;
    const reply = await api.record(project, recordId);
    if (!reply.ok) return empty;
    const latest = (reply.data.verdicts ?? []).slice().sort((a, b) => b.created_at.localeCompare(a.created_at))[0];
    const fields = parseObject(reply.data.record?.fields_json ?? '');
    const text = (value: unknown) => typeof value === 'string' ? sanitizeText(value) : '';
    return { decision: text(latest?.decision), note: text(latest?.note), criterion: text(fields.criterion), body: text(fields.body) };
  },
  inbox: async ([project, allProjects, domain]) => {
    if (!project) return emptyInbox;
    if (allProjects && !aggregateUnavailable) {
      const all = await api.needsYouAll();
      if (all.ok) return { ...emptyInbox, aggregate: true, ...presentInboxAll(all.data) };
      if (all.error.status !== 404) return {
        ...emptyInbox, ok: false, unauthorized: requiresSignIn(all.error), ...errorCopy(all.error),
      };
      aggregateUnavailable = true;
    }
    const reply = await api.needsYou(project, domain);
    if (!reply.ok) return {
      ...emptyInbox, ok: false, unauthorized: requiresSignIn(reply.error), ...errorCopy(reply.error),
    };
    const titles = new Map<string, string>();
    if (reply.data.holds?.some(hold => !hold.record && hold.target.startsWith(project + '#'))) {
      const board = await api.board(project, undefined, domain);
      if (board.ok) for (const row of board.data.records ?? []) titles.set(row.id, recordTitle(row));
    }
    return { ...emptyInbox, fallback: allProjects && aggregateUnavailable, ...presentInbox(reply.data, project, titles), loadedAt: Date.now() };
  },
  poll: async ([project, now, force]) => {
    const current = polls.get(project) ?? startPolling(now);
    const since = (at: number | null) => at === null ? '' : new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
    if (!force && now < current.nextPoll) {
      return { project, refreshInbox: false, unauthorized: false, lastSuccess: current.lastSuccess ?? -1, unreachableSince: since(current.unreachableSince) };
    }
    const reply = await collectPages<BoardEvent>(async page => {
      const response = await api.events(project, current.cursor, page);
      return response.ok
        ? { ok: true, data: { rows: response.data.events ?? [], next_after: response.data.next_after } }
        : response;
    });
    const cursor = reply.ok ? reply.data.rows.reduce((high, event) => Math.max(high, event.seq), current.cursor) : null;
    const state = finishPoll(current, now, cursor);
    polls.set(project, state);
    return {
      project, refreshInbox: reply.ok && (force || current.unreachableSince !== null || state.revision > current.revision),
      unreachableSince: since(state.unreachableSince),
      unauthorized: !reply.ok && requiresSignIn(reply.error), lastSuccess: state.lastSuccess ?? -1,
    };
  },
  session: async ([requested]) => {
    const reply = await api.status();
    if (!reply.ok) {
      return {
        state: requiresSignIn(reply.error) ? 'signed_out' : 'error',
        signedIn: false, project: '', projects: [], devices: false, agents: false,
        message: ownerErrorCopy(reply.error) ? errorMessage(reply.error) : '',
      };
    }
    const projects = (Array.isArray(reply.data.projects) ? reply.data.projects : [])
      .map(project => project.name).filter(name => typeof name === 'string');
    const project = projects.includes(requested) ? requested : (projects[0] ?? '');
    const deviceList = await api.devices();
    const agentList = await api.agents(project);
    return {
      state: 'signed_in',
      signedIn: true,
      project,
      projects,
      devices: deviceList.ok,
      agents: agentList.ok || agentList.error.status !== 404,
      message: '',
    };
  },
  settingsView: async ([flag]) => flag === '' ? {
    ok: true, unavailable: false, unauthorized: false, rule: '', next: '',
    listen: '', savedListen: '', savedUrl: '', savedPort: '', addressFile: '',
    publicUrl: '', reachable: false, phoneOrigin: '', projects: [],
    version: '', commit: '', schema: '', appSource: '', uptime: '', rolesLibrary: '',
    timingKnown: false, timingError: '', timing: [],
  } : presentSettings(await api.settings(), await api.about()),
  focusLost: () => {
    const root = (globalThis as { document?: { activeElement: unknown, body: unknown } }).document;
    const active = root?.activeElement ?? null;
    return { lost: active == null || active === root?.body };
  },
  savePort: async ([port]) => {
    const empty = { command: '', url: '', port: '', localOnly: false, unauthorized: false };
    const value = Number(port);
    if (!Number.isSafeInteger(value)) {
      return { ok: false, rule: 'Enter a whole number from 1024 to 65535.', next: 'Choose a port from 1024 to 65535.', ...empty };
    }
    const fingerprint = JSON.stringify({ port: value });
    const label = addressSaving.fingerprint === fingerprint && addressSaving.label !== ''
      ? addressSaving.label
      : crypto.randomUUID();
    addressSaving = { fingerprint, label };
    const reply = await api.saveAddress(value, label);
    if (reply.ok) {
      addressSaving = { fingerprint: '', label: '' };
      const data = asObject(reply.data);
      return {
        ok: true, rule: '', next: '', unauthorized: false, localOnly: false,
        command: typeof data.restart_command === 'string' && data.restart_command !== '' ? data.restart_command : 'hboard restart',
        url: typeof data.url === 'string' ? data.url : '',
        port: String(value),
      };
    }
    if (reply.error.code !== 'connection_failed') addressSaving = { fingerprint: '', label: '' };
    if (reply.error.code === 'local_owner_required') {
      return {
        ok: false, localOnly: true, unauthorized: false, command: '', url: '', port: '',
        rule: 'The port can only be changed from the machine that runs hboard.',
        next: 'Use hboard init --port on that machine before the daemon file exists, or open Settings there and save the port.',
      };
    }
    return {
      ok: false, ...addressRefusal(reply.error), ...empty,
      unauthorized: requiresSignIn(reply.error),
    };
  },
  saveTiming: async ([names, values]) => {
    const keys = names.split(',').filter(Boolean);
    const raw = values.split(',');
    const changes: Record<string, number | null> = {};
    for (const [index, key] of keys.entries()) {
      const value = raw[index] === 'null' ? null : Number(raw[index]);
      if (value !== null && !Number.isSafeInteger(value)) {
        return { ok: false, ...timingRefusal({ status: 0, code: 'setting_type', rule: '', next: '', key }), key, unauthorized: false };
      }
      changes[key] = value;
    }
    // One label per request body: a retry of the same body replays, a different body gets a fresh label.
    const fingerprint = JSON.stringify(changes);
    const label = saving.fingerprint === fingerprint ? saving.label : crypto.randomUUID();
    saving = { fingerprint, label };
    const reply = await api.saveSettings(changes, label);
    if (reply.ok) {
      saving = { fingerprint: '', label: '' };
      return { ok: true, rule: '', next: '', key: '', unauthorized: false };
    }
    return { ok: false, ...(ownerErrorCopy(reply.error) ?? timingRefusal(reply.error)), key: reply.error.key ?? '',
      unauthorized: requiresSignIn(reply.error) };
  },
  // Each field is "" for unchanged, "r" to go back to the configuration text, or "s:" and the new text.
  saveRole: async ([project, name, title, description]) => {
    const changes: Record<string, string | null> = {};
    for (const [field, value] of [['title', title], ['description', description]] as const) {
      if (value === 'r') changes[field] = null;
      else if (value.startsWith('s:')) changes[field] = value.slice(2);
    }
    const fingerprint = project + '\u0000' + name + '\u0000' + JSON.stringify(changes);
    const label = saving.fingerprint === fingerprint ? saving.label : crypto.randomUUID();
    saving = { fingerprint, label };
    const reply = await api.saveRole(project, name, changes, label);
    if (reply.ok) {
      saving = { fingerprint: '', label: '' };
      return { ok: true, rule: '', next: '', key: '', unauthorized: false };
    }
    return { ok: false, ...(ownerErrorCopy(reply.error) ?? roleRefusal(reply.error)), key: reply.error.key ?? '',
      unauthorized: requiresSignIn(reply.error) };
  },
  domainsView: ([project, id, tab]) => presentDomains(String(project ?? ''), String(id ?? ''), String(tab ?? 'overview')),
  domainTemplates: ([project]) => loadTemplates(String(project ?? '')),
  previewTemplate: async ([project, id, spec, lines, token]) => ({
    ...explainTemplate(await runTemplate(String(project ?? ''), String(id ?? ''), 'preview', String(spec ?? ''), String(lines ?? ''), String(token ?? ''), '')),
    project: String(project ?? ''),
  }),
  commitTemplate: async ([project, id, action, spec, lines, token]) => {
    const fingerprint = [project, id, action, spec, lines].join('\u0000');
    const reuse = templateKey.fingerprint === fingerprint && templateKey.key !== '';
    templateKey = nextTemplateKey(templateKey, fingerprint, reuse);
    const reply = {
      ...explainTemplate(await runTemplate(String(project ?? ''), String(id ?? ''), action === 'remove' ? 'deactivate' : 'activate', String(spec ?? ''), String(lines ?? ''), String(token ?? ''), templateKey.key)),
      project: String(project ?? ''),
    };
    if (reply.code !== 'connection_failed') templateKey = { fingerprint: '', key: '' };
    return reply;
  },
  validatorUsage: ([project, domain, period]) => validatorUsage(String(project ?? ''), String(domain ?? ''), String(period ?? '')),
  agentsView: async ([project]) => {
    if (!project) return { ok: true, unavailable: false, unauthorized: false, rule: '', next: '',
      quietLine: '', projectOnly: false, roles: [], identities: [],
      upCount: '0', sessionCount: '0', hostCount: '0', stuckCount: '0' };
    const [local, all] = await Promise.all([api.agents(project), api.allAgents()]);
    return presentAgents(local, Date.now(), all, project);
  },
  login: async ([secret]) => {
    const reply = await api.login(secret);
    return { ok: reply.ok, message: reply.ok ? '' : signInMessage(reply.error), isLogout: false };
  },
  logout: async () => {
    const reply = await api.logout();
    return { ok: reply.ok, message: reply.ok ? '' : errorMessage(reply.error), isLogout: true };
  },
};

export const answer: Answer = (source, args, store, files, native) =>
  sources[source](args, store, files, native);
