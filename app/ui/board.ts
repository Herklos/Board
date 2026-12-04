import type { BoardRecord, Step, Verdict } from './api';
import { recordTitle } from './inbox';
import { parseObject, sanitizeText } from './text';
import { statusLabels } from './strings';
import { presentRecordQuestions } from './questions';

function statusName(status: string) {
  return Object.hasOwn(statusLabels, status) ? statusLabels[status] : sanitizeText(status.replaceAll('_', ' '));
}

export function presentBoard(records: BoardRecord[]) {
  const groups = new Map<string, BoardRecord[]>();
  for (const record of records) {
    const group = groups.get(record.status);
    if (group) group.push(record);
    else groups.set(record.status, [record]);
  }
  const known = Object.keys(statusLabels);
  const keys = [...known.filter(key => groups.has(key) || ['open', 'in_progress', 'done'].includes(key)), ...[...groups.keys()].filter(key => !known.includes(key)).sort()];
  let offset = 0;
  return keys.map(status => {
    const rows = (groups.get(status) ?? []).sort((a, b) => b.updated_at.localeCompare(a.updated_at)).map(record => ({
      id: record.id, title: recordTitle(record), workflow: sanitizeText(record.workflow ?? ''),
      held: Object.keys(parseObject(record.hold_json)).length > 0,
    }));
    const group = { status, label: statusName(status), offset, rows };
    offset += rows.length;
    return group;
  });
}

function entries(value: Record<string, unknown>) {
  return Object.entries(value).map(([name, text], index) => ({
    id: String(index),
    name: sanitizeText(name),
    value: sanitizeText(typeof text === 'string' ? text : JSON.stringify(text)),
  }));
}

export function presentRecord(record: BoardRecord, verdicts: Verdict[], steps: Step[] = [], questions: unknown[] = []) {
  const stepNames = new Map(steps.map(step => [step.id, sanitizeText(step.name || step.id)] as const));
  return {
    id: record.id, title: recordTitle(record), status: statusName(record.status),
    fields: entries(parseObject(record.fields_json)),
    links: entries(parseObject(record.links_json)),
    held: Object.keys(parseObject(record.hold_json)).length > 0,
    steps: steps.map(step => ({ id: step.id, title: sanitizeText(step.name || step.id), state: sanitizeText(step.state).replaceAll('_', ' ') })),
    questions: presentRecordQuestions(questions, stepNames),
    verdicts: verdicts.slice().sort((a, b) => b.created_at.localeCompare(a.created_at)).map(verdict => ({
      id: verdict.id, title: sanitizeText(verdict.decision), state: sanitizeText(verdict.note ?? ''),
    })),
  };
}
