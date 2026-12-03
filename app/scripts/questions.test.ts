import { expect, test } from 'bun:test';
import { createApi } from '../ui/api';
import { answerBytes, presentQuestions, presentRecordQuestions, runAnswer } from '../ui/questions';
import { presentInbox } from '../ui/inbox';

const now = Date.parse('2026-12-01T08:30:00Z');
const question = {
  id: 'q-1', kind: 'question', project: 'default', record_id: 'default#1', step_id: 'step-1', state: 'passed',
  question: 'which file?', asked_by_session: 'sess-1', created_at: '2026-12-01T08:18:00Z',
  step: { id: 'step-1', name: 'builder.implement', role: 'builder', flow_index: 0, state: 'leased' },
  record: { id: 'default#1', kind: 'task', status: 'open', title: 'Fix the gate' },
};

test('presents passed questions in daemon order with the record and step', () => {
  const rows = presentQuestions([question, { ...question, id: 'q-2', created_at: undefined }], 'default', now);
  expect(rows.map(row => [row.key, row.record, row.step, row.age, row.question])).toEqual([
    ['question:q-1', 'Fix the gate', 'builder.implement', '12 min ago', 'which file?'],
    ['question:q-2', 'Fix the gate', 'builder.implement', '', 'which file?'],
  ]);
  expect(rows[0].who).toBe('Asked by sess-1');
  expect(rows[0].recordId).toBe('default#1');
  expect(rows[0].projectQuery).toBe('?project=default');
});

test('missing, null and malformed question lists render nothing and do not throw', () => {
  expect(presentQuestions(undefined, 'default', now)).toEqual([]);
  expect(presentQuestions(null, 'default', now)).toEqual([]);
  expect(presentQuestions('not a list', 'default', now)).toEqual([]);
  expect(presentQuestions([null, 3, 'x', [], {}], 'default', now)).toEqual([]);
  expect(presentQuestions([{ ...question, id: '' }, { ...question, id: 7 }], 'default', now)).toEqual([]);
  expect(presentQuestions([{ ...question, state: 'open' }, { ...question, kind: 'approval' }], 'default', now)).toEqual([]);
});

test('missing optional fields fall back to plain placeholders', () => {
  const [row] = presentQuestions([{ id: 'q-9', kind: 'question', state: 'passed', question: 42, record: 'nope', step: null }], 'default', now);
  expect(row.who).toBe('Unknown session');
  expect(row.step).toBe('Step unavailable');
  expect(row.record).toBe('Record unavailable');
  expect(row.recordId).toBe('');
  expect(row.question).toBe('The question text is empty.');
  expect(row.age).toBe('');
});

test('hostile text is sanitised but kept as plain text', () => {
  const [row] = presentQuestions([{ ...question, question: '<img onerror="canary">‮x', asked_by_session: 'a​b' }], 'default', now);
  expect(row.question).toBe('<img onerror="canary">x');
  expect(row.who).toBe('Asked by ab');
});

test('needs-you projection keeps questions and defaults to none', () => {
  const base = { approvals: [], holds: [], needs_check: [], waiting_spec_rows: [] };
  expect(presentInbox(base, 'default', new Map(), () => now).questions).toEqual([]);
  expect(presentInbox({ ...base, questions: null }, 'default', new Map(), () => now).questions).toEqual([]);
  expect(presentInbox({ ...base, questions: [question] }, 'default', new Map(), () => now).questions).toHaveLength(1);
});

test('record detail questions show state labels and answers, and tolerate absence', () => {
  const names = new Map([['step-1', 'Build']]);
  expect(presentRecordQuestions(undefined, names)).toEqual([]);
  expect(presentRecordQuestions([{ id: 'q-1', step_id: 'step-1', state: 'answered', question: 'a?', answer: 'b' }], names)).toEqual([
    { id: 'q-1', step: 'Build', stateLabel: 'Answered', question: 'a?', answer: 'b' },
  ]);
  expect(presentRecordQuestions([{ id: 'q-2', state: 'mystery', question: 'x' }], names)[0].stateLabel).toBe('mystery');
});

test('answer bytes count UTF-8 bytes, not characters', () => {
  expect(answerBytes('a')).toBe(1);
  expect(answerBytes('é')).toBe(2);
  expect(answerBytes('a'.repeat(8192))).toBe(8192);
});

function apiWith(reply: () => Response) {
  const sent: { url: string; body: unknown }[] = [];
  const api = createApi(async (url, init) => {
    sent.push({ url, body: init.body ? JSON.parse(String(init.body)) : undefined });
    return reply();
  });
  return { api, sent };
}

test('a blank or oversize answer is refused before anything is sent', async () => {
  const { api, sent } = apiWith(() => Response.json({ ok: true }));
  const blank = await runAnswer(api, 'default', 'q-1', '  \n ');
  expect(blank.ok).toBe(false);
  const big = await runAnswer(api, 'default', 'q-1', 'a'.repeat(8193));
  expect(big.message).toBe('This answer is over 8 KiB. Shorten it and send again.');
  expect(sent).toEqual([]);
});

test('a first answer is saved and sent to the question id with the project', async () => {
  const { api, sent } = apiWith(() => Response.json({ ok: true, question_id: 'q-1', state: 'answered', answer: 'src/lib.rs' }));
  const result = await runAnswer(api, 'default', 'q-1', 'src/lib.rs');
  expect(result).toMatchObject({ ok: true, refresh: true, alreadyAnswered: false, message: 'Answer sent. The agent can read it now.' });
  expect(sent).toEqual([{ url: '/v1/owner/questions/answer?project=default', body: { question_id: 'q-1', answer: 'src/lib.rs' } }]);
});

test('a second answer returns the first stored answer and says so', async () => {
  const { api } = apiWith(() => Response.json({ ok: true, question_id: 'q-1', state: 'answered', answer: 'first one' }));
  const result = await runAnswer(api, 'default', 'q-1', 'my other text');
  expect(result).toMatchObject({ ok: true, refresh: true, alreadyAnswered: true, stored: 'first one' });
  expect(result.message).toContain('already answered');
});

test('refused answers show the daemon rule and ask for a reload', async () => {
  const conflict = apiWith(() => Response.json({ ok: false, error: { code: 'wrong_state', rule: 'The question is not waiting.', next: 'Reload.' } }, { status: 409 }));
  const refused = await runAnswer(conflict.api, 'default', 'q-1', 'text');
  expect(refused).toMatchObject({ ok: false, refresh: true, retry: false, message: 'The question is not waiting.', next: 'Reload.' });

  const tooLarge = apiWith(() => Response.json({ ok: false, error: { code: 'too_large', rule: 'Too large.', next: '' } }, { status: 413 }));
  expect(await runAnswer(tooLarge.api, 'default', 'q-1', 'text')).toMatchObject({ ok: false, refresh: false, message: 'Too large.' });

  const signedOut = apiWith(() => Response.json({ ok: false, error: { code: 'no_ui_cookie', rule: '', next: '' } }, { status: 401 }));
  expect(await runAnswer(signedOut.api, 'default', 'q-1', 'text')).toMatchObject({ ok: false, unauthorized: true });

  const store = apiWith(() => Response.json({ ok: false, error: { code: 'store', rule: 'The store failed.', next: '' } }, { status: 500 }));
  expect(await runAnswer(store.api, 'default', 'q-1', 'text')).toMatchObject({ ok: false, retry: true });
});
