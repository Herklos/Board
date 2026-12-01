import type { Answer } from './app.contract.d.ts';
export const grants = 'net.fetch self';

export const answer: Answer = async () => {
  const request = (path: string, method: string, headers: HeadersInit, body?: string, exactTimeout = 8000) =>
    fetch(path, { method, headers, body, credentials: 'same-origin', exactTimeout });
  try {
    const rejected = await request('/probe/error', 'GET', {});
    const error = await rejected.json();
    const json = await request('/probe/json', 'POST', {
      'Content-Type': 'application/json', 'Idempotency-Key': 'fixture-key',
    }, JSON.stringify({ fixture: 42 }));
    const form = await request('/probe/form', 'POST', {
      'Content-Type': 'application/x-www-form-urlencoded',
    }, new URLSearchParams({ fixture: '42' }).toString());
    let timedOut = false;
    try {
      await request('/probe/slow', 'GET', {}, undefined, 75);
    } catch (failure) {
      timedOut = String(failure).includes('75 ms');
    }
    const ok = rejected.status === 409 && error.error.code === 'summary_changed'
      && json.status === 201 && form.status === 200 && timedOut;
    return { text: ok ? 'Q4 passed' : 'Q4 probe response differed' };
  } catch (failure) {
    return { text: String(failure) };
  }
};
