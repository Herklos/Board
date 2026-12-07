import { inheritedBy } from './inheritance';
import type { BoardRecord, Inbox, RecordContext } from './api';
import { asObject, parseObject, sanitizeText } from './text';
import { holdExplanation } from './strings';
import { shownTime, relativeAge } from './time';
import { presentQuestions } from './questions';

export function recordTitle(record: BoardRecord): string {
  const title = parseObject(record.fields_json).title;
  return sanitizeText(typeof title === 'string' && title.trim() ? title : record.id);
}

function contextTitle(record: RecordContext | undefined): string | undefined {
  const title = record?.title;
  return typeof title === 'string' && title.trim() ? sanitizeText(title) : undefined;
}

const first = (value: string) => value.split(/\r?\n/, 1)[0].trim();
const sliceTitle = (value: string) => [...sanitizeText(first(value))].slice(0, 90).join('');

function approvalRequest(title: string, role: string, workflow: unknown): string {
  const requester = role && role !== 'gate' && role !== 'human' ? role
    : typeof workflow === 'string' && workflow ? `The ${workflow} workflow` : 'The workflow';
  return sanitizeText(`${requester} requests approval for “${title}”.`);
}

function approvalNotes(summary: string): { evidence: string; notes: string } {
  const parsed = parseObject(summary);
  if (Object.keys(parsed).length) {
    return { evidence: typeof parsed.evidence === 'string' ? sanitizeText(parsed.evidence) : '',
      notes: typeof parsed.notes === 'string' ? sanitizeText(parsed.notes) : '' };
  }
  const line = /^test evidence:[^\S\r\n]*(.+)$/im;
  return { evidence: line.exec(summary)?.[1]?.trim() ?? '', notes: summary.replace(line, '').trim() };
}

// `null` (DN-104) and malformed values both give no rows here. presentInbox
// reads `null` separately as "unknown"; a malformed value stays an empty list.
export function presentStuckSessions(value: unknown, project: string, now: number) {
  if (!Array.isArray(value)) return [];
  const text = (input: unknown) => typeof input === 'string' ? sanitizeText(input) : '';
  return value.flatMap((row, index) => {
    const item = asObject(row);
    if (item.kind !== 'stuck_session' || typeof item.id !== 'string' || !item.id) return [];
    const record = typeof item.record_id === 'string' ? item.record_id : '';
    const source = typeof item.project === 'string' && item.project ? item.project : project;
    return [{
      key: 'stuck:' + index,
      who: [item.identity, item.role, item.harness, item.machine].map(text).filter(Boolean).join(' · ') || 'Unknown session',
      step: text(item.step_id),
      record: text(record),
      recordId: record,
      projectQuery: '?project=' + encodeURIComponent(source.toWellFormed()),
      age: shownTime(item.stopped_at, now),
      evidence: text(item.evidence),
    }];
  });
}

export interface DiffLine { key: string; kind: string; mark: string; text: string }

const diffLineLimit = 300;
const diffTextLimit = 4000;

// The daemon sends changed lines only, each starting `- ` or `+ `, and at most one
// `[truncated: ...]` line. The text is data: it is cleaned and never interpreted.
export function presentDiff(value: unknown) {
  if (typeof value !== 'string') return { has: false, lines: [] as DiffLine[], summary: '', more: '' };
  const raw = value === '' ? [] : sanitizeText(value).split(/\r?\n/);
  const kinds = raw.map(line => line.startsWith('- ') ? 'removed' : line.startsWith('+ ') ? 'added' : 'same');
  const lines = raw.slice(0, diffLineLimit).map((line, index) => {
    const kind = kinds[index];
    const body = kind === 'same' ? line : line.slice(2);
    return {
      key: 'diff:' + index, kind, mark: kind === 'removed' ? '-' : kind === 'added' ? '+' : '',
      text: [...body].length > diffTextLimit ? [...body].slice(0, diffTextLimit).join('') + '…' : body,
    };
  });
  const count = (kind: string) => kinds.filter(item => item === kind).length;
  const plural = (n: number, noun: string) => n + ' ' + noun + (n === 1 ? '' : 's');
  const summary = raw.length === 0 ? 'No lines differ from the approved revision.'
    : plural(count('removed'), 'line') + ' removed, ' + plural(count('added'), 'line') + ' added.';
  const hidden = raw.length - lines.length;
  return { has: true, lines, summary, more: hidden > 0 ? plural(hidden, 'more line') + ' not shown here.' : '' };
}

export function presentInbox(
  inbox: Inbox, project: string, records: ReadonlyMap<string, string>, now: () => number = Date.now,
) {
  const approvals = (inbox.approvals ?? []).map(approval => {
    const summary = sanitizeText(approval.summary);
    const metadata = parseObject(summary);
    const fallbackTitle = typeof metadata.title === 'string' ? metadata.title : Object.keys(metadata).length ? '' : summary;
    const title = contextTitle(approval.record) ?? (sliceTitle(fallbackTitle) || 'Untitled item');
    const why = approvalRequest(title, approval.step?.role ?? '', metadata.workflow ?? approval.record?.workflow);
    const { evidence, notes } = approvalNotes(summary);
    const diff = presentDiff(approval.pm_diff);
    return {
      key: 'approval:' + approval.id, id: approval.id, kind: 'approval', title, why: why === title ? '' : why,
      flow: sanitizeText(approval.step?.name || approval.step_id),
      age: approval.created_at ? relativeAge(approval.created_at, now) : '',
      summary: notes, hash: approval.summary_hash, recordId: approval.record?.id ?? (typeof metadata.record_id === 'string' ? metadata.record_id : ''),
      evidence, impact: inheritedBy(approval.inherited_by),
      hasDiff: diff.has, diff: diff.lines, diffSummary: diff.summary, diffMore: diff.more,
    };
  });
  const holds = (inbox.holds ?? []).map(hold => {
    const localId = hold.target.startsWith(project + '#') ? hold.target.slice(project.length + 1) : '';
    const id = records.has(hold.target) ? hold.target : localId;
    const reason = holdExplanation(sanitizeText(hold.reason));
    return {
      key: 'hold:' + hold.target, id: hold.target, kind: 'hold',
      title: sanitizeText(contextTitle(hold.record) || records.get(id) || hold.target),
      why: first(reason), flow: '', age: relativeAge(hold.since, now), summary: reason,
      hash: '', evidence: '', impact: '', recordId: hold.record?.id ?? id,
      hasDiff: false, diff: [] as DiffLine[], diffSummary: '', diffMore: '',
    };
  });
  return {
    items: [...approvals, ...holds],
    stuckSessions: presentStuckSessions(inbox.stuck_sessions, project, now()),
    stuckUnknown: inbox.stuck_sessions === null,
    waiting: [
      ...(inbox.needs_check ?? []).map(step => ({ id: 'step:' + step.id, title: sanitizeText(step.name || step.id) })),
      ...(inbox.waiting_spec_rows ?? []).map(record => ({ id: 'record:' + record.id, title: recordTitle(record) })),
    ],
    questions: presentQuestions(inbox.questions, project, now()),
    approvalCount: approvals.length,
    holdCount: holds.length,
    allCount: approvals.length + holds.length,
  };
}

const sections = [
  ['approvals', 'Approvals'], ['holds', 'Holds'], ['needs_check', 'Needs check'],
  ['waiting_spec_rows', 'Waiting spec rows'], ['drift', 'Drift'],
  ['questions', 'Questions'], ['stuck_sessions', 'Stuck sessions'],
] as const;

export function presentInboxAll(value: unknown, now = Date.now) {
  const aggregate = asObject(value);
  const totals = asObject(aggregate.totals);
  const count = (value: unknown) => Number.isSafeInteger(value) && Number(value) >= 0 ? Number(value) : 0;
  const totalCount = sections.reduce((total, [key]) => total + count(totals[key]), 0);
  const totalsText = sections.map(([key, label]) => label + ' ' + count(totals[key])).join(' · ');
  const groups = (Array.isArray(aggregate.projects) ? aggregate.projects : []).flatMap((raw, index) => {
    const slot = asObject(raw);
    if (typeof slot.project !== 'string' || !slot.project) return [];
    const project = slot.project;
    const projectQuery = '?project=' + encodeURIComponent(project.toWellFormed());
    const name = sanitizeText(project);
    const error = typeof slot.error === 'string' ? sanitizeText(slot.error) : '';
    const rows = error ? [] : sections.flatMap(([section, label]) => {
      const values = slot[section];
      if (!Array.isArray(values)) return [];
      return values.flatMap((rawItem, itemIndex) => {
        const item = asObject(rawItem);
        // The slot owns the action route. Ignore rows that claim another project.
        if (typeof item.project === 'string' && item.project !== project) return [];
        const string = (field: unknown) => typeof field === 'string' ? field : '';
        const record = asObject(item.record);
        const id = string(item.id || item.target || item.doc_id);
        let route = 'record';
        let target = string(record.id || item.record_id);
        let title = string(record.title || item.title || first(string(item.summary)) || item.name || id);
        let detail = '';
        if (section === 'approvals' || section === 'holds') {
          if (!id) return [];
          route = 'needsItem';
          target = (section === 'approvals' ? 'approval:' : 'hold:') + id;
          if (section === 'holds') detail = holdExplanation(string(item.reason));
          else {
            const metadata = parseObject(string(item.summary));
            title = string(record.title || item.title || metadata.title) || (Object.keys(metadata).length ? 'Untitled item' : title);
            detail = approvalRequest(title, string(asObject(item.step).role), metadata.workflow ?? record.workflow);
          }
        } else if (section === 'questions') {
          route = 'home';
          target = '';
          title = string(item.question);
          detail = string(item.pass_up_note);
        } else if (section === 'drift') {
          route = 'productPage';
          target = id;
          title = id;
        } else if (section === 'stuck_sessions') {
          title = [item.role, item.harness, item.machine].map(string).filter(Boolean).join(' · ');
          detail = string(item.evidence);
        } else if (section === 'waiting_spec_rows') {
          target = id;
          title = string(parseObject(string(item.fields_json)).title) || title;
        }
        if (!target) route = 'home';
        return [{
          key: section + ':' + itemIndex, label, title: sanitizeText(title || label),
          detail: sanitizeText(detail), route, target: target.toWellFormed(),
        }];
      });
    });
    // Count only rows that survive the project-scope filter. null stays "unavailable".
    const counts = sections.map(([key, label]) => label + ' ' +
      (slot[key] === null ? 'unavailable' : rows.filter(row => row.label === label).length)).join(' · ');
    return [{ key: 'project-' + index, name, projectQuery, error, counts, rows }];
  });
  return { groups, totalsText, totalCount, loadedAt: now() };
}
