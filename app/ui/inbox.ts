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

function evidenceFrom(summary: string): string {
  const structured = parseObject(summary).evidence;
  return typeof structured === 'string'
    ? sanitizeText(structured)
    : /^test evidence:\s*(.+)$/im.exec(summary)?.[1]?.trim() ?? '';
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

export function presentInbox(
  inbox: Inbox, project: string, records: ReadonlyMap<string, string>, now: () => number = Date.now,
) {
  const approvals = (inbox.approvals ?? []).map(approval => {
    const summary = sanitizeText(approval.summary);
    const title = contextTitle(approval.record) ?? sliceTitle(summary);
    const why = first(summary.slice(summary.indexOf('\n') + 1).trim());
    return {
      key: 'approval:' + approval.id, id: approval.id, kind: 'approval', title, why: why === title ? '' : why,
      flow: sanitizeText(approval.step?.name || approval.step_id),
      age: approval.created_at ? relativeAge(approval.created_at, now) : '',
      summary, hash: approval.summary_hash, recordId: approval.record?.id ?? '',
      evidence: evidenceFrom(summary), impact: inheritedBy(approval.inherited_by),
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
