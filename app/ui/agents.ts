import type { ApiResult } from './api';
import { asObject, sanitizeText } from './text';
import { loopCopy, loopReasons } from './strings';
import { formatUptime, parseInstant, shownTime } from './time';

const DAY = 86_400_000;

export interface AgentFlag { text: string }
export interface AgentRole {
  driveMode: string;
  runnerState: string;
  openCodeStatus: string;
  acpStatus: string;
  runnerCaps: string;
  startCommand: string;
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
  toolItems: string[];
  readItems: string[];
  writeItems: string[];
  teams: string;
  summary: string;
  titleSource: string;
  descriptionSource: string;
}
export interface AgentMachine {
  key: string;
  name: string;
  lastSeen: string;
  revoked: boolean;
  details: string;
}
export interface UpSegment { key: string; up: boolean; grow: number }
export interface UsageTool { key: string; name: string; count: string; grow: number }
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
  uptime: string;
  tasks: string;
  calls: string;
  tokens: string;
  hostDetails: string;
}
export interface AgentProject {
  key: string;
  project: string;
  role: string;
  unknownRole: boolean;
  sessions: AgentSession[];
  roleConfig: AgentRole[];
}
export interface AgentIdentity {
  key: string;
  id: string;
  liveSessions: string;
  machines: AgentMachine[];
  projects: AgentProject[];
  status: string;
  statusKey: string;
  host: string;
  uptime: string;
  lastActive: string;
  tasks: string;
  models: string;
  roleLine: string;
  stuck: boolean;
  online: boolean;
  initial: string;
  uptimeKnown: boolean;
  since: string;
  up24: string;
  up7: string;
  up30: string;
  strip: UpSegment[];
  usageKnown: boolean;
  calls24: string;
  calls7: string;
  submits7: string;
  tools: UsageTool[];
  tokensKnown: boolean;
  tokensIn: string;
  tokensOut: string;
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
  upCount: string;
  sessionCount: string;
  hostCount: string;
  stuckCount: string;
}

const text = (value: unknown) => typeof value === 'string' ? sanitizeText(value) : '';
const list = (value: unknown) => Array.isArray(value) ? value.map(text).filter(Boolean).join(', ') : '';
const count = (value: unknown) => typeof value === 'number' && Number.isFinite(value) ? String(value) : '0';


const whole = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const grouped = (value: number) => value.toLocaleString('en-US');
export function shownDuration(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  if (minutes < 1) return seconds > 0 ? 'Under 1 min' : '0 min';
  if (minutes < 60) return minutes + ' min';
  const hours = Math.floor(minutes / 60);
  if (hours < 48) return hours + ' h' + (minutes % 60 > 0 && hours < 10 ? ' ' + minutes % 60 + ' min' : '');
  return Math.floor(hours / 24) + ' d ' + hours % 24 + ' h';
}
const share = (seconds: unknown, window: number) => whole(seconds)
  ? shownDuration(seconds) + ' · ' + Math.min(100, Math.round(seconds / window * 100)) + '%' : 'unknown';

// The last 30 days as alternating up and down stretches, weighted by minutes, for one strip.
export function uptimeStrip(intervals: unknown, now: number): UpSegment[] {
  const start = now - 30 * DAY;
  const spans = (Array.isArray(intervals) ? intervals : []).flatMap(row => {
    const item = asObject(row);
    const from = parseInstant(item.from);
    const to = item.to === null || item.to === undefined ? now : parseInstant(item.to);
    if (from === null || to === null) return [];
    const low = Math.max(from, start);
    const high = Math.min(to, now);
    return high > low ? [[low, high] as const] : [];
  }).sort((a, b) => a[0] - b[0]);
  const parts: UpSegment[] = [];
  let at = start;
  const push = (up: boolean, from: number, to: number) => {
    const grow = Math.round((to - from) / 60_000);
    if (grow >= 1) parts.push({ key: 'u' + parts.length, up, grow });
  };
  for (const [low, high] of spans) {
    if (low > at) push(false, at, low);
    if (high > Math.max(at, low)) push(true, Math.max(at, low), high);
    at = Math.max(at, high);
  }
  if (now > at) push(false, at, now);
  return parts.length > 0 ? parts : [{ key: 'u0', up: false, grow: 1 }];
}
const hostLine = (item: Record<string, unknown>) =>
  [text(item.os), text(item.arch), text(item.harness_version) ? 'v' + text(item.harness_version) : ''].filter(Boolean).join(' · ');
const tokenLine = (value: unknown) => {
  const tokens = asObject(value);
  const parts = [whole(tokens.input) ? 'in ' + grouped(tokens.input) : '', whole(tokens.output) ? 'out ' + grouped(tokens.output) : ''];
  return parts.filter(Boolean).join(' · ');
};

const empty = (): AgentsView => ({
  ok: true, unavailable: false, unauthorized: false, rule: '', next: '',
  quietLine: '', projectOnly: false, roles: [], identities: [],
  upCount: '0', sessionCount: '0', hostCount: '0', stuckCount: '0',
});
const items = (value: unknown) => Array.isArray(value) ? value.map(text).filter(Boolean) : [];
const plural = (count: number, word: string) => count + ' ' + word + (count === 1 ? '' : 's');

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
    tasks: String(number(loop.tasks)),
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
    const runner = asObject(role.runner);
    const instance = text(runner.adapter_instance);
    const state = runner.state;
    const caps = asObject(runner.limits);
    const driven = runner.mode === 'driven';
    const server = runner.server_state;
    const version = runner.version;
    const fresh = state === 'active';
    const serverLabel = fresh && (server === 'up' || server === 'idle' || server === 'down') ? server : 'inconnu';
    const versionLabel = fresh && typeof version === 'string' && version.length <= 32
      && /^[0-9]+\.[0-9]+\.[0-9]+$/.test(version) && !/\s/.test(version) ? version : 'inconnu';
    const flags: AgentFlag[] = [];
    const health = asObject(role.health);
    if (health.missing_description === true) flags.push({ text: 'Missing description' });
    if (health.no_live_session === true) flags.push({ text: 'No live session' });
    return {
      key: 'r' + index,
      driveMode: driven ? `Adapter-driven · ${instance || 'unknown instance'}`
        : runner.mode === 'attach' ? 'Attach' : 'Unknown',
      runnerState: driven && (state === 'active' || state === 'stopped') ? state : 'unknown',
      openCodeStatus: driven && runner.adapter === 'opencode'
        ? `OpenCode · Server: ${serverLabel} · Version: ${versionLabel}`
        : '',
      acpStatus: driven && runner.adapter === 'acp' ? `ACP · Version: ${versionLabel}` : '',
      runnerCaps: driven ? [
        ['daily_starts', 'starts/day'],
        ['cooldown_seconds', 'seconds cooldown'],
        ['consecutive_failures', 'consecutive failures'],
        ['daily_tokens', 'tokens/day'],
      ].flatMap(([key, label]) => whole(caps[key]) ? [`${caps[key]} ${label}`] : []).join(' · ') : '',
      startCommand: driven ? 'hboard runner run' : '',
      name: text(role.name) || 'unknown',
      title: text(role.title) || text(role.name) || 'unknown',
      description: text(role.description),
      tools: list(role.tools),
      reads: list(role.reads),
      writes: list(role.writes),
      independentOf: text(role.independent_of),
      liveSessions: count(role.live_session_count),
      flags,
      toolItems: items(role.tools),
      readItems: items(role.reads),
      writeItems: items(role.writes),
      teams: list(role.teams),
      titleSource: text(asObject(role.sources).title) === 'override' ? 'override' : 'config',
      descriptionSource: text(asObject(role.sources).description) === 'override' ? 'override' : 'config',
      summary: [plural(items(role.tools).length, 'tool'), plural(items(role.reads).length, 'read'),
        plural(items(role.writes).length, 'write')].join(' · '),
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
        details: hostLine(machine),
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
          uptime: formatUptime(session.started_at, now),
          lastSeen: shownTime(session.last_seen_at, now),
          calls: whole(session.calls) ? grouped(session.calls) : '',
          tokens: tokenLine(session.tokens),
          hostDetails: hostLine(session),
          ...health(session.health),
          ...presentLoop(session.loop),
        };
      });
      const roleName = text(project.role) || 'unknown';
      return {
        key: 'j' + projectIndex,
        project: text(project.project) || 'unknown',
        role: roleName,
        unknownRole: project.unknown_role === true,
        sessions,
        roleConfig: roles.filter(role => role.name === roleName),
      };
    });
    const sessions = projects.flatMap(project => project.sessions);
    const rawSessions = (Array.isArray(identity.projects) ? identity.projects : [])
      .flatMap(row => Array.isArray(asObject(row).sessions) ? asObject(row).sessions as unknown[] : []);
    const rawMachines = Array.isArray(identity.machines) ? identity.machines : [];
    const started = rawSessions.map(row => parseInstant(asObject(row).started_at)).filter((value): value is number => value !== null);
    const seen = [...rawSessions.map(row => asObject(row).last_seen_at), ...rawMachines.map(row => asObject(row).last_seen_at)]
      .map(parseInstant).filter((value): value is number => value !== null);
    const worst = ['at_risk', 'quiet', 'active'].find(key => sessions.some(session => session.healthKey === key));
    const statusKey = sessions.length === 0 ? 'offline' : worst ?? 'other';
    const status = ({ at_risk: 'At risk', quiet: 'Quiet', active: 'Active', offline: 'Offline', other: 'Unknown' } as Record<string, string>)[statusKey];
    const liveHosts = [...new Set(sessions.map(session => session.machine))].filter(name => name !== 'unknown');
    const hostNames = liveHosts.length > 0 ? liveHosts
      : machines.filter(machine => !machine.revoked).map(machine => machine.name).filter(name => name !== 'unknown');
    const up = asObject(identity.uptime);
    const uptimeKnown = Object.keys(up).length > 0;
    const usage = asObject(identity.usage);
    const byTool = asObject(usage.by_tool);
    const top = Object.entries(byTool).filter((entry): entry is [string, number] => whole(entry[1]) && entry[1] > 0)
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).slice(0, 8);
    const peak = top.length > 0 ? top[0][1] : 1;
    const tokens = asObject(identity.tokens);
    return {
      key: 'i' + index,
      id: text(identity.id) || 'unknown',
      uptimeKnown,
      since: typeof up.current_since === 'string' ? shownTime(up.current_since, now) : '',
      up24: share(up.up_secs_24h, 86_400),
      up7: share(up.up_secs_7d, 7 * 86_400),
      up30: share(up.up_secs_30d, 30 * 86_400),
      strip: uptimeStrip(up.intervals, now),
      usageKnown: whole(usage.calls_7d),
      calls24: whole(usage.calls_24h) ? grouped(usage.calls_24h) : '0',
      calls7: whole(usage.calls_7d) ? grouped(usage.calls_7d) : '0',
      submits7: whole(usage.submits_7d) ? grouped(usage.submits_7d) : '0',
      tools: top.map(([name, value]) => ({ key: text(name) || 'tool', name: text(name) || 'unknown', count: grouped(value), grow: Math.max(1, Math.round(value / peak * 100)) })),
      tokensKnown: whole(tokens.input) || whole(tokens.output),
      tokensIn: whole(tokens.input) ? grouped(tokens.input) : '',
      tokensOut: whole(tokens.output) ? grouped(tokens.output) : '',
      liveSessions: count(all?.ok ? identity.total_live_sessions : identity.live_session_count),
      machines,
      projects,
      status,
      statusKey,
      host: hostNames.join(', ') || 'unknown',
      uptime: started.length === 0 ? '' : formatUptime(new Date(Math.min(...started)).toISOString(), now),
      lastActive: seen.length === 0 ? 'unknown' : shownTime(Math.max(...seen), now),
      tasks: String(sessions.reduce((total, session) => total + Number(session.tasks), 0)),
      models: [...new Set(sessions.map(session => session.model).filter(model => model !== 'unknown'))]
        .map(model => model.length > 32 ? model.slice(0, 31) + '…' : model).join(', '),
      roleLine: projects.map(project => project.project + ' ' + project.role).join(', '),
      stuck: sessions.some(session => session.stuck),
      online: sessions.length > 0,
      initial: Array.from(text(identity.id) || '?')[0].toUpperCase(),
    };
  });
  const allSessions = identities.flatMap(identity => identity.projects.flatMap(project => project.sessions));
  return {
    ...empty(), projectOnly, quietLine: quietLine(body.quiet_after_secs), roles, identities,
    upCount: String(identities.filter(identity => identity.online).length),
    sessionCount: String(allSessions.length),
    hostCount: String(new Set(allSessions.map(session => session.machine).filter(name => name !== 'unknown')).size),
    stuckCount: String(allSessions.filter(session => session.stuck).length),
  };
}

// The daemon answers a refused role edit with a code and the field's name and no sentence of its own.
export function roleRefusal(error: { code: string; key?: string; rule: string; next: string }): { rule: string; next: string } {
  const field = error.key === 'title' ? 'The title' : error.key === 'description' ? 'The description' : 'This field';
  const copy: Record<string, [string, string]> = {
    role_field_length: [field + ' is the wrong length.', 'Use 1 to 120 characters for the title and at most 400 for the description.'],
    role_field_invalid: [field + ' has a character that is not allowed.', 'Remove control characters and save again.'],
    role_field_type: [field + ' must be text.', 'Reload the page and try again.'],
    role_field_not_editable: [field + ' cannot be changed here.', 'Tools, reads and writes stay in the project configuration.'],
    role_not_found: ['This role is not defined in a hosted project.', 'Reload the page.'],
    bad_idempotency_key: ['The app could not label this save.', 'Reload the page and try again.'],
    idempotency_conflict: ['This save was already used for different text.', 'Review the text and save again.'],
  };
  const known = copy[error.code];
  return known ? { rule: known[0], next: known[1] } : { rule: error.rule || 'The role text could not be saved.', next: error.next };
}
