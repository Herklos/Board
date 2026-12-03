import type { ApiResult } from './api';
import { asObject, sanitizeText } from './text';
import { loopCopy, loopReasons } from './strings';
import { shownTime } from './time';

export interface AgentFlag { text: string }
export interface AgentRole {
  key: string;
  name: string;
  title: string;
  description: string;
  tools: string;
  reads: string;
  writes: string;
  independentOf: string;
  liveSessions: string;
  flags: AgentFlag[];
}
export interface AgentMachine {
  key: string;
  name: string;
  lastSeen: string;
  revoked: boolean;
}
export interface AgentSession {
  key: string;
  harness: string;
  model: string;
  modelFamily: string;
  machine: string;
  started: string;
  lastSeen: string;
  health: string;
  healthKey: string;
  loopState: string;
  loopCounters: string;
  stuck: boolean;
}
export interface AgentProject {
  key: string;
  project: string;
  role: string;
  unknownRole: boolean;
  sessions: AgentSession[];
}
export interface AgentIdentity {
  key: string;
  id: string;
  liveSessions: string;
  machines: AgentMachine[];
  projects: AgentProject[];
}
export interface AgentsView {
  ok: boolean;
  unavailable: boolean;
  unauthorized: boolean;
  rule: string;
  next: string;
  quietLine: string;
  projectOnly: boolean;
  roles: AgentRole[];
  identities: AgentIdentity[];
}

const text = (value: unknown) => typeof value === 'string' ? sanitizeText(value) : '';
const list = (value: unknown) => Array.isArray(value) ? value.map(text).filter(Boolean).join(', ') : '';
const count = (value: unknown) => typeof value === 'number' && Number.isFinite(value) ? String(value) : '0';

const empty = (): AgentsView => ({
  ok: true, unavailable: false, unauthorized: false, rule: '', next: '',
  quietLine: '', projectOnly: false, roles: [], identities: [],
});

export function quietLine(value: unknown): string {
  const seconds = typeof value === 'number' ? value : typeof value === 'string' && /^\d+$/.test(value) ? Number(value) : NaN;
  if (!Number.isFinite(seconds) || seconds < 0) return 'A session is quiet after an unknown time without a call.';
  const minutes = Math.max(1, Math.round(seconds / 60));
  return 'A session is quiet after ' + minutes + ' min without a call.';
}

function health(value: unknown): { health: string; healthKey: string } {
  if (value === 'active') return { health: 'Active', healthKey: 'active' };
  if (value === 'quiet') return { health: 'Quiet', healthKey: 'quiet' };
  if (value === 'at_risk') return { health: 'At risk', healthKey: 'at_risk' };
  const shown = text(value);
  return { health: shown || 'unknown', healthKey: 'other' };
}

export function presentLoop(value: unknown) {
  const loop = asObject(value);
  const number = (input: unknown) => typeof input === 'number' && Number.isSafeInteger(input) && input >= 0 ? input : 0;
  const seconds = number(loop.idle_used_secs);
  const elapsed = seconds < 60 ? seconds + ' sec' : Math.floor(seconds / 60) + ' min ' + seconds % 60 + ' sec';
  const reason = text(loop.reason);
  const state = text(loop.state);
  let loopState = loopCopy.unknown;
  if (state === 'working') loopState = loopCopy.working;
  if (state === 'waiting') loopState = loopCopy.waiting(elapsed);
  if (state === 'stopped') loopState = loopCopy.stopped(loopReasons.get(reason) ?? reason);
  return {
    loopState,
    loopCounters: loopCopy.counters(number(loop.tasks), number(loop.continues)),
    stuck: state === 'stopped' && reason === 'no_progress',
  };
}

export function presentAgents(result: ApiResult<unknown>, now = Date.now(), all?: ApiResult<unknown>, selected = ''): AgentsView {
  const projectOnly = all?.ok === false && all.error.status === 404;
  if (all?.ok === false && !projectOnly) return presentAgents(all, now);
  if (!result.ok) {
    return {
      ...empty(), ok: false, unavailable: result.error.status === 404,
      unauthorized: result.error.status === 401 || result.error.code === 'device_expired',
      rule: result.error.rule, next: result.error.next,
    };
  }
  const body = asObject(result.data);
  const roles = (Array.isArray(body.roles) ? body.roles : []).map((item, index) => {
    const role = asObject(item);
    const flags: AgentFlag[] = [];
    const health = asObject(role.health);
    if (health.missing_description === true) flags.push({ text: 'Missing description' });
    if (health.no_live_session === true) flags.push({ text: 'No live session' });
    return {
      key: 'r' + index,
      name: text(role.name) || 'unknown',
      title: text(role.title) || text(role.name) || 'unknown',
      description: text(role.description),
      tools: list(role.tools),
      reads: list(role.reads),
      writes: list(role.writes),
      independentOf: text(role.independent_of),
      liveSessions: count(role.live_session_count),
      flags,
    };
  });
  const roster = all?.ok ? asObject(all.data).identities : body.identities;
  const identities = (Array.isArray(roster) ? roster : []).filter(item => {
    if (!all?.ok || !selected) return true;
    const memberships = asObject(item).projects;
    return Array.isArray(memberships) && memberships.some(row => asObject(row).project === selected);
  }).map((item, index) => {
    const identity = asObject(item);
    const machines = (Array.isArray(identity.machines) ? identity.machines : []).map((row, machineIndex) => {
      const machine = asObject(row);
      return {
        key: 'm' + machineIndex,
        name: text(machine.name) || 'unknown',
        lastSeen: shownTime(machine.last_seen_at, now),
        revoked: machine.revoked_at !== null && machine.revoked_at !== undefined && machine.revoked_at !== '',
      };
    });
    const projects = (Array.isArray(identity.projects) ? identity.projects : []).map((row, projectIndex) => {
      const project = asObject(row);
      const sessions = (Array.isArray(project.sessions) ? project.sessions : []).map((sessionRow, sessionIndex) => {
        const session = asObject(sessionRow);
        return {
          key: 's' + sessionIndex,
          harness: text(session.harness) || 'unknown',
          model: text(session.model) || 'unknown',
          modelFamily: text(session.model_family) || 'unknown',
          machine: text(session.machine) || 'unknown',
          started: shownTime(session.started_at, now),
          lastSeen: shownTime(session.last_seen_at, now),
          ...health(session.health),
          ...presentLoop(session.loop),
        };
      });
      return {
        key: 'j' + projectIndex,
        project: text(project.project) || 'unknown',
        role: text(project.role) || 'unknown',
        unknownRole: project.unknown_role === true,
        sessions,
      };
    });
    return {
      key: 'i' + index,
      id: text(identity.id) || 'unknown',
      liveSessions: count(all?.ok ? identity.total_live_sessions : identity.live_session_count),
      machines,
      projects,
    };
  });
  return { ...empty(), projectOnly, quietLine: quietLine(body.quiet_after_secs), roles, identities };
}
