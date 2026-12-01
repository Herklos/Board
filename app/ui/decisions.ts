import type { createApi } from './api';
import { decisionCopy, strings } from './strings';

type Api = ReturnType<typeof createApi>;

export async function runDecision(
  api: Api, project: string, key: string, id: string, intent: string, hash: string, note: string, nextKey: string,
) {
  const base = { project, key, id, intent, hash, note, nextKey, retry: false, unauthorized: false, refresh: false, next: '' };
  const cleanNote = note.trim();
  if (['decline', 'reopen', 'withdraw'].includes(intent) && !cleanNote) {
    return { ...base, ok: false, message: strings.noteRequired };
  }
  const reply = intent === 'approve' ? await api.decide(project, id, 'approve', hash)
    : intent === 'decline' ? await api.decide(project, id, 'decline', hash, cleanNote)
    : intent === 'release' ? await api.release(project, id)
    : intent === 'reopen' ? await api.reopen(project, id, cleanNote)
    : intent === 'withdraw' ? await api.withdraw(project, id, cleanNote)
    : null;

  if (reply?.ok) {
    return { ...base, ok: true, refresh: true, message: decisionCopy[intent as 'approve'] };
  }
  const error = reply?.error;
  const code = error?.code ?? 'request_failed';
  const known = decisionCopy[code as keyof typeof decisionCopy];
  const retryMessage = error?.status === 429 && error.retryAfter !== undefined
    ? 'Try again in ' + error.retryAfter + ' seconds.' : '';
  return {
    ...base,
    ok: code === 'already_decided',
    retry: error?.status === 0 || (error?.status ?? 0) >= 500,
    unauthorized: error?.status === 401,
    refresh: code === 'summary_changed' || code === 'already_decided',
    message: known || error?.rule || decisionCopy.request_failed,
    next: retryMessage || error?.next || '',
  };
}
