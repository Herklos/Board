import { requiresSignIn, type createApi } from './api';
import { ownerErrorCopy, questionCopy, strings } from './strings';
import { asObject, sanitizeText } from './text';
import { relativeAge } from './time';

type Api = ReturnType<typeof createApi>;

export const answerLimitBytes = 8192;

export function answerBytes(text: string): number {
  return new TextEncoder().encode(text).length;
}

const text = (value: unknown) => typeof value === 'string' ? sanitizeText(value) : '';

// Needs-you carries passed questions only. Malformed rows are dropped, not shown.
// The daemon sends no pass-up note and no role for the asker (see UI_API_REQUESTS.md).
export function presentQuestions(value: unknown, project: string, now: number) {
  if (!Array.isArray(value)) return [];
  const projectQuery = '?project=' + encodeURIComponent(project.toWellFormed());
  return value.flatMap(row => {
    const item = asObject(row);
    if (item.kind !== 'question' || typeof item.id !== 'string' || !item.id || item.state !== 'passed') return [];
    const step = asObject(item.step);
    const record = asObject(item.record);
    const recordId = typeof item.record_id === 'string' ? item.record_id : '';
    const session = text(item.asked_by_session);
    return [{
      key: 'question:' + item.id,
      id: item.id,
      who: session ? strings.askedBy + ' ' + session : questionCopy.unknownSessionName,
      step: text(step.name) || text(step.id) || text(item.step_id) || questionCopy.stepUnavailable,
      record: text(record.title) || recordId || questionCopy.recordUnavailable,
      recordId,
      projectQuery,
      age: typeof item.created_at === 'string' ? relativeAge(item.created_at, () => now) : '',
      question: text(item.question) || questionCopy.questionEmpty,
    }];
  });
}

// Record detail. The owner record endpoint does not send questions yet (UI_API_REQUESTS.md),
// so this returns [] for the current daemon. Read only: the owner answers in Needs you.
export function presentRecordQuestions(value: unknown, stepNames: ReadonlyMap<string, string>) {
  if (!Array.isArray(value)) return [];
  return value.flatMap(row => {
    const item = asObject(row);
    if (typeof item.id !== 'string' || !item.id) return [];
    const state = text(item.state);
    const stepId = text(item.step_id);
    return [{
      id: item.id,
      step: stepNames.get(stepId) ?? (stepId || questionCopy.stepUnavailable),
      stateLabel: Object.hasOwn(questionCopy.questionStates, state) ? questionCopy.questionStates[state] : state,
      question: text(item.question) || questionCopy.questionEmpty,
      answer: text(item.answer),
    }];
  });
}

// Sends the answer as the question is displayed. The daemon returns the first stored answer
// for a question already answered, so a different stored answer means it was answered elsewhere.
export async function runAnswer(api: Api, project: string, id: string, answer: string) {
  const base = {
    project, id, ok: false, message: '', next: '', retry: false, unauthorized: false, refresh: false,
    stored: '', alreadyAnswered: false,
  };
  if (answer.trim() === '') return { ...base, message: strings.answerRequired };
  if (answerBytes(answer) > answerLimitBytes) return { ...base, message: questionCopy.answerTooLarge };
  const reply = await api.answerQuestion(project, id, answer);
  if (reply.ok) {
    const stored = sanitizeText(typeof reply.data.answer === 'string' ? reply.data.answer : '');
    const same = stored.trim() === sanitizeText(answer).trim();
    return {
      ...base, ok: true, refresh: true, stored, alreadyAnswered: !same,
      message: same ? questionCopy.answerSaved : questionCopy.answerAlreadyGiven,
    };
  }
  const { error } = reply;
  const copy = ownerErrorCopy(error);
  return {
    ...base,
    retry: error.status === 0 || error.status >= 500,
    unauthorized: requiresSignIn(error),
    refresh: error.code === 'wrong_state' || error.code === 'no_question',
    message: copy?.rule || error.rule || questionCopy.answerFailed,
    next: copy?.next || error.next,
  };
}
