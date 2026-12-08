import type { Answer, Sources } from './app.contract.d.ts';
import { presentAgents, roleRefusal } from './agents';
import { presentDomains } from './domains';
import { validatorUsage } from './validator-usage';
import { collectPages, createApi, requiresSignIn, type ApiError, type BoardEvent, type BoardRecord } from './api';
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

const api = createApi(warmTransport(takeWarm(), (path, options) => fetch(path, options)));

const errorCopy = (error: ApiError) => ownerErrorCopy(error) ?? { rule: error.rule, next: error.next };
const errorMessage = (error: ApiError) => {
  const { rule, next } = errorCopy(error);
  return [rule, next].filter(Boolean).join(' ');
};
const polls = new Map<string, PollState>();
let saving = { fingerprint: '', label: '' };
let addressSaving = { fingerprint: '', label: '' };
const scrollSpots = new Map<string, { content: number; windowY: number }>();
let scrollUrl = '';
type ScrollNode = {
  scrollTop: number;
  contains: (node: unknown) => boolean;
  scrollIntoView: (options: { block: string; inline: string }) => void;
  setAttribute: (name: string, value: string) => void;
};
const browser = globalThis as {
  document?: {
    getElementById: (id: string) => ScrollNode | null;
    addEventListener: (type: string, listener: (event: { target: unknown }) => void, capture?: boolean) => void;
  };
  location?: { pathname: string; search: string };
  history?: {
    state?: unknown;
    scrollRestoration?: string;
    pushState: (data: unknown, unused: string, url?: string | URL | null) => void;
    replaceState: (data: unknown, unused: string, url?: string | URL | null) => void;
  };
  window?: {
    scrollY: number;
    scrollTo: (x: number, y: number) => void;
    addEventListener: (type: string, listener: (event: { state?: unknown }) => void, capture?: boolean) => void;
  };
  performance?: { now: () => number };
  queueMicrotask?: (callback: () => void) => void;
  requestAnimationFrame?: (callback: () => void) => number;
  cancelAnimationFrame?: (handle: number) => void;
};
if (browser.document && browser.location && browser.history && browser.window && browser.queueMicrotask) {
  const document = browser.document;
  const location = browser.location;
  const history = browser.history;
  const view = browser.window;
  const later = browser.queueMicrotask;
  history.scrollRestoration = 'manual';
  const here = () => location.pathname + location.search;
  scrollUrl = here();
  // A navigation click scrolls its target into view in the same turn. That scroll
  // must not replace the position the reader had already settled on.
  let committedTop = 0;
  let committedY = 0;
  let pendingTop = 0;
  let pendingY = 0;
  let clicked = false;
  let restoring = 0;
  let frozenUntil = 0;
  let previousTop = 0;
  let changedAt = 0;
  let settleQueued = false;
  const scroller = () => document.getElementById('page-content');
  const writeSpot = (key: string) => {
    scrollSpots.set(key, { content: committedTop, windowY: committedY });
  };
  const settle = () => {
    settleQueued = false;
    if (!clicked) {
      committedTop = pendingTop;
      committedY = pendingY;
      writeSpot(here());
    }
    clicked = false;
  };
  const place = (restore: boolean) => {
    const content = scroller();
    const key = here();
    if (restore) {
      const saved = scrollSpots.get(key);
      if (content && saved) {
        content.scrollTop = saved.content;
        committedTop = saved.content;
      }
      if (saved) {
        view.scrollTo(0, saved.windowY);
        committedY = saved.windowY;
      }
    } else if (key !== scrollUrl) {
      if (content) content.scrollTop = 0;
      view.scrollTo(0, 0);
      committedTop = 0;
      committedY = 0;
    }
    scrollUrl = key;
  };
  const push = history.pushState.bind(history);
  const replace = history.replaceState.bind(history);
  history.pushState = (data, unused, url) => {
    clicked = true;
    writeSpot(scrollUrl);
    push(data, unused, url);
    later(() => place(false));
  };
  history.replaceState = (data, unused, url) => {
    replace(data, unused, url);
    later(() => place(false));
  };
  document.addEventListener('scroll', () => {
    const content = scroller();
    if (!content) return;
    pendingTop = content.scrollTop;
    pendingY = view.scrollY;
    if (!settleQueued) {
      settleQueued = true;
      later(settle);
    }
  }, true);
  const now = () => browser.performance?.now() ?? 0;
  const freeze = () => { frozenUntil = now() + 400; };
  const watch = () => {
    if (!clicked && restoring === 0 && now() >= frozenUntil) {
      const content = scroller();
      if (content && content.scrollTop !== committedTop) {
        previousTop = committedTop;
        committedTop = content.scrollTop;
        committedY = view.scrollY;
        changedAt = now();
        writeSpot(here());
      }
    }
    browser.requestAnimationFrame?.(watch);
  };
  browser.requestAnimationFrame?.(watch);
  document.addEventListener('click', () => {
    clicked = true;
    freeze();
    if (now() - changedAt < 700) committedTop = previousTop;
    writeSpot(here());
    const state = history.state;
    if (state !== null && typeof state === 'object') {
      replace({ ...state, hboardScroll: committedTop }, '');
    }
  }, true);
  view.addEventListener('popstate', event => {
    clicked = true;
    freeze();
    const state = event.state;
    if (state !== null && typeof state === 'object' && 'hboardScroll' in state && typeof state.hboardScroll === 'number') {
      scrollSpots.set(here(), { content: state.hboardScroll, windowY: view.scrollY });
      committedTop = state.hboardScroll;
    }
    const restore = () => {
      restoring++;
      place(true);
      later(() => { restoring--; });
    };
    restore();
    later(restore);
    browser.requestAnimationFrame?.(() => {
      restore();
      browser.requestAnimationFrame?.(restore);
    });
    const delay = (globalThis as { setTimeout?: (callback: () => void, ms: number) => number }).setTimeout;
    delay?.(restore, 0);
    delay?.(restore, 50);
  });
  document.addEventListener('focusin', event => {
    const target = event.target;
    if (target === null || typeof target !== 'object') return;
    const content = scroller();
    if (!content) return;
    if (target === content) {
      const from = 'relatedTarget' in event ? event.relatedTarget : null;
      const label = from !== null && typeof from === 'object' && 'textContent' in from ? from.textContent : '';
      if (label === 'Skip to content') content.scrollTop = 0;
      return;
    }
    if (!content.contains(target)) return;
    if ('scrollIntoView' in target && typeof target.scrollIntoView === 'function') {
      target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  });
}
let aggregateUnavailable = false;
const emptyInbox = {
  aggregate: false, fallback: false, groups: [], totalsText: '', totalCount: 0, loadedAt: 0,
  ok: true, unauthorized: false, rule: '', next: '', items: [], waiting: [], stuckSessions: [], stuckUnknown: false,
  questions: [], allCount: 0, approvalCount: 0, holdCount: 0,
};

async function readBoard(project: string, limit = Infinity, domain = '') {
  return collectPages<BoardRecord>(async page => {
    const reply = await api.board(project, page, domain);
    return reply.ok
      ? { ok: true, data: { rows: reply.data.records ?? [], next_after: reply.data.next_after } }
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
  fileRecord: async ([project, key, title, criterion, kind, workflow, cited, source]) => {
    const reply = await api.createRecord(project, {
      title: title.trim(), criterion: criterion.trim(),
      ...(kind.trim() && { kind: kind.trim() }),
      ...(workflow.trim() && { workflow: workflow.trim() }),
      ...(cited.trim() && { cited: cited.split(',').map(id => id.trim()).filter(Boolean).join(',') }),
      ...(source.trim() && { source: source.trim() }),
    }, key);
    const recordId = reply.ok && typeof asObject(reply.data.result).record_id === 'string'
      ? asObject(reply.data.result).record_id as string
      : '';
    return reply.ok
      ? { ok: true, rule: '', next: '', unauthorized: false, recordId }
      : { ok: false, ...errorCopy(reply.error), unauthorized: requiresSignIn(reply.error), recordId: '' };
  },
  roadmapView: async ([project, domain]) => {
    if (!project) return { ...presentRoadmap(), contextError: '', releasesError: '' };
    const [roadmap, board, releases] = await Promise.all([
      api.roadmap(project, domain), readBoard(project, Infinity, domain), api.releases(project, domain),
    ]);
    const view = presentRoadmap(roadmap, board.ok ? board.data.rows : [], releases);
    return {
      ...view,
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
  board: async ([project, limit, domain]) => {
    const empty = { hasMore: false, groups: [] };
    if (!project) return { ok: true, unauthorized: false, rule: '', next: '', ...empty };
    // Keep filtered column counts independent of the number of cards revealed.
    const result = await readBoard(project, domain ? Infinity : limit, domain);
    if (!result.ok) return {
      ok: false, unauthorized: requiresSignIn(result.error), ...errorCopy(result.error), ...empty,
    };
    return {
      ok: true, unauthorized: false, rule: '', next: '',
      hasMore: domain ? result.data.rows.length > limit : result.data.hasMore,
      groups: presentBoard(result.data.rows),
    };
  },
  record: async ([project, id]) => {
    const empty = { id, title: '', status: '', fields: [], links: [], steps: [], questions: [], verdicts: [], held: false };
    if (!project || !id) return { ok: true, missing: false, unauthorized: false, ...empty };
    const reply = await api.record(project, id);
    if (!reply.ok) return {
      ok: false, missing: reply.error.status === 404, unauthorized: requiresSignIn(reply.error), ...empty,
    };
    return {
      ok: true, missing: false, unauthorized: false,
      ...presentRecord(reply.data.record, reply.data.verdicts ?? [], reply.data.steps, reply.data.questions),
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
