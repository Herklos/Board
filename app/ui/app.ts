import type { Answer, Sources } from './app.contract.d.ts';
import { createApi } from './api';
import { runDecision } from './decisions';
import { sanitizeText } from './text';
import { presentInbox, recordTitle } from './inbox';
import { finishPoll, startPolling, type PollState } from './polling';
import { signInMessage, strings } from './strings';

export const grants = 'net.fetch self';

const api = createApi((path, options) => fetch(path, options));

const polls = new Map<string, PollState>();
const emptyInbox = {
  ok: true, unauthorized: false, rule: '', next: '', items: [], waiting: [],
  allCount: 0, approvalCount: 0, holdCount: 0,
};

const sources: Sources = {
  labels: () => strings,
  decision: ([project, key, id, action, hash, note, nextKey]) =>
    runDecision(api, project, key, id, action, hash, note, nextKey),
  verdict: async ([project, recordId]) => {
    const empty = { decision: '', note: '' };
    if (!project || !recordId) return empty;
    const reply = await api.record(project, recordId);
    if (!reply.ok) return empty;
    const latest = (reply.data.verdicts ?? []).slice().sort((a, b) => b.created_at.localeCompare(a.created_at))[0];
    return latest ? { decision: sanitizeText(latest.decision), note: sanitizeText(latest.note ?? '') } : empty;
  },
  inbox: async ([project]) => {
    if (!project) return emptyInbox;
    const reply = await api.needsYou(project);
    if (!reply.ok) return {
      ...emptyInbox, ok: false, unauthorized: reply.error.status === 401, rule: reply.error.rule, next: reply.error.next,
    };
    const titles = new Map<string, string>();
    if (reply.data.holds?.some(hold => !hold.record && hold.target.startsWith(project + '#'))) {
      const board = await api.board(project);
      if (board.ok) for (const row of board.data.records ?? []) titles.set(row.id, recordTitle(row));
    }
    return { ...emptyInbox, ...presentInbox(reply.data, project, titles) };
  },
  poll: async ([project, now, force]) => {
    const current = polls.get(project) ?? startPolling(now);
    if (!force && now < current.nextPoll) {
      return { project, refreshInbox: false, unauthorized: false, lastSuccess: current.lastSuccess ?? -1 };
    }
    const reply = await api.events(project, current.cursor);
    const cursor = reply.ok ? (reply.data.events ?? []).reduce((high, event) => Math.max(high, event.seq), current.cursor) : null;
    const state = finishPoll(current, now, cursor);
    polls.set(project, state);
    return {
      project, refreshInbox: force || state.revision > current.revision,
      unauthorized: !reply.ok && reply.error.status === 401, lastSuccess: state.lastSuccess ?? -1,
    };
  },
  session: async ([requested]) => {
    const reply = await api.status();
    if (!reply.ok) {
      return {
        state: reply.error.status === 401 ? 'signed_out' : 'error',
        signedIn: false, project: '', projects: [], devices: false,
      };
    }
    const projects = (Array.isArray(reply.data.projects) ? reply.data.projects : [])
      .map(project => project.name).filter(name => typeof name === 'string');
    const deviceList = await api.devices();
    return {
      state: 'signed_in',
      signedIn: true,
      project: projects.includes(requested) ? requested : (projects[0] ?? ''),
      projects,
      devices: deviceList.ok,
    };
  },
  login: async ([secret]) => {
    const reply = await api.login(secret);
    return { ok: reply.ok, message: reply.ok ? '' : signInMessage(reply.error), isLogout: false };
  },
  logout: async () => {
    const reply = await api.logout();
    return { ok: reply.ok, message: reply.ok ? '' : reply.error.rule, isLogout: true };
  },
};

export const answer: Answer = (source, args, store, files, native) =>
  sources[source](args, store, files, native);
