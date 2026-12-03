import { inheritedBy } from './inheritance';
import type { BoardRecord, Inbox, RecordContext } from './api';
import { parseObject, sanitizeText } from './text';
import { holdExplanation } from './strings';
import { relativeAge } from './time';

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
    waiting: [
      ...(inbox.needs_check ?? []).map(step => ({ id: 'step:' + step.id, title: sanitizeText(step.name || step.id) })),
      ...(inbox.waiting_spec_rows ?? []).map(record => ({ id: 'record:' + record.id, title: recordTitle(record) })),
    ],
    approvalCount: approvals.length,
    holdCount: holds.length,
    allCount: approvals.length + holds.length,
  };
}
