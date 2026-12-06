import { requiresSignIn, type ApiResult, type BoardRecord } from './api';
import { asObject, parseObject, sanitizeText } from './text';

export const displayText = (value: unknown) => typeof value === 'string' ? sanitizeText(value) : '';

export function readProblem(reply: Extract<ApiResult<unknown>, { ok: false }>) {
  return {
    ok: false as const,
    missing: reply.error.status === 404,
    unauthorized: requiresSignIn(reply.error),
    rule: displayText(reply.error.rule),
    next: displayText(reply.error.next),
  };
}

export const readOk = { ok: true, missing: false, unauthorized: false, rule: '', next: '' };

const rows = (value: unknown) => Array.isArray(value) ? value.map(asObject) : [];
const text = displayText;

function progress(value: unknown): string {
  const { done, total } = asObject(value);
  return (typeof done === 'number' ? done : 0) + '/' + (typeof total === 'number' ? total : 0);
}

function releaseRow(value: unknown) {
  const release = asObject(value);
  const id = text(release.id);
  return {
    id,
    version: text(release.version) || id,
    state: text(release.state),
    date: text(release.target_date),
    checklist: progress(release.checklist),
  };
}

export function presentReleases(reply?: ApiResult<unknown>) {
  const state = reply && !reply.ok ? readProblem(reply) : readOk;
  return { ...state, rows: reply?.ok ? rows(asObject(reply.data).releases).map(releaseRow) : [] };
}

function typedLinks(record: BoardRecord, type: string): string[] {
  try {
    return rows(JSON.parse(record.links_json))
      .filter(link => link.type === type).map(link => text(link.target)).filter(Boolean);
  } catch {
    return [];
  }
}

export function planningTitle(record: BoardRecord) {
  const fields = parseObject(record.fields_json);
  return text(fields.goal) || text(fields.version) || text(fields.owner_note) || text(fields.title) || record.id;
}

function dependencies(records: BoardRecord[]) {
  const titles = new Map(records.map(record => [record.id, planningTitle(record)]));
  return records.flatMap(record => [...new Set(typedLinks(record, 'depends_on'))].map(target => ({
    key: JSON.stringify([record.id, target]), from: record.id, to: target,
    title: planningTitle(record), target: titles.get(target) ?? target,
  })));
}

export function presentRoadmap(reply?: ApiResult<unknown>, records: BoardRecord[] = [], release?: ApiResult<unknown>) {
  const state = reply && !reply.ok ? readProblem(reply) : readOk;
  const body = reply?.ok ? asObject(reply.data) : {};
  const epicSizes = new Map(records.filter(record => record.kind === 'epic')
    .map(record => [record.id, text(parseObject(record.fields_json).size)]));
  const releaseRows = release?.ok ? rows(asObject(release.data).releases) : [];
  const targets = new Map<string, string[]>();
  for (const item of releaseRows) {
    for (const epic of rows(asObject(item.content).epics)) {
      const id = text(epic.id);
      targets.set(id, [...(targets.get(id) ?? []), text(item.id)]);
    }
  }
  const horizons = ['now', 'next', 'later'].map(horizon => ({
    id: horizon,
    label: horizon[0].toUpperCase() + horizon.slice(1),
    phases: rows(body[horizon]).map(phase => ({
      key: text(phase.id) || 'unassigned',
      id: text(phase.id),
      goal: text(phase.goal) || text(phase.id) || 'Unassigned epics',
      epics: rows(phase.epics).map(epic => {
        const id = text(epic.id);
        return {
          id, goal: text(epic.goal) || id, status: epic.done === true ? 'done' : text(epic.status),
          size: epicSizes.get(id) ?? '', progress: progress(epic.progress),
          releaseIds: targets.get(id) ?? [],
          blockers: rows(epic.blockers).map(blocker => ({ id: text(blocker.id) })),
        };
      }),
    })),
  }));
  return {
    ...state, horizons, releases: releaseRows.map(releaseRow),
    empty: horizons.every(horizon => horizon.phases.length === 0),
    milestones: records.filter(record => record.kind === 'milestone').map(record => ({
      id: record.id, title: planningTitle(record), status: text(record.status),
      when: text(parseObject(record.fields_json).date_or_condition),
    })),
    dependencies: dependencies(records),
  };
}

export function presentReleasePage(reply?: ApiResult<unknown>, records: BoardRecord[] = []) {
  const state = reply && !reply.ok ? readProblem(reply) : readOk;
  const release = reply?.ok ? asObject(asObject(reply.data).release) : {};
  const summary = releaseRow(release);
  const content = asObject(release.content);
  const titles = new Map(records.map(record => [record.id, planningTitle(record)]));
  const linked = (value: unknown) => rows(value).map(record => {
    const id = text(record.id);
    return { id, title: titles.get(id) ?? id, status: text(record.status) };
  });
  return {
    ...summary, ...state, notes: text(release.notes_ref), tasks: linked(content.tasks), epics: linked(content.epics),
    dependencies: dependencies(records).filter(link => link.from === summary.id),
  };
}

export function presentPmDraft(reply?: ApiResult<{ record: BoardRecord }>) {
  const empty = { ...readOk, id: '', kind: '', title: '', fields: '{}', links: '[]', workflow: '' };
  if (!reply) return empty;
  if (!reply.ok) return { ...empty, ...readProblem(reply) };
  const record = reply.data.record;
  let links = '[]';
  try {
    const parsed: unknown = JSON.parse(record.links_json);
    // Older records use an empty object for the absence of links.
    if (Array.isArray(parsed)) links = JSON.stringify(parsed, null, 2);
    else if (Object.keys(asObject(parsed)).length) {
      return { ...empty, ok: false, rule: 'The record has links this form cannot preserve.' };
    }
  } catch {
    return { ...empty, ok: false, rule: 'The record has links this form cannot read.' };
  }
  const kind = record.kind;
  if (!['roadmap_phase', 'epic', 'release', 'milestone', 'risk', 'idea'].includes(kind)) {
    return { ...empty, ok: false, rule: 'This record does not use a planning proposal.' };
  }
  const fields = parseObject(record.fields_json);
  // Frozen and released are workflow states. Keep them out of the editable fields.
  if (kind === 'release' && (fields.state === 'frozen' || fields.state === 'released')) delete fields.state;
  if (kind === 'epic' && fields.done === true) delete fields.done;
  return {
    ...empty, id: record.id, kind, title: planningTitle(record),
    fields: JSON.stringify(fields, null, 2), links, workflow: text(record.workflow),
  };
}
