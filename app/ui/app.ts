import type { Answer } from './app.contract.d.ts';

export const grants = 'net.fetch self';

export const answer: Answer = async () => {
  try {
    const response = await fetch('/v1/status', {
      credentials: 'same-origin',
      cache: 'no-store',
      exactTimeout: 8000,
    });
    if (response.status === 401) return { text: 'signed out' };
    if (response.ok) return { text: 'signed in' };
  } catch {
    return { text: 'Session unavailable' };
  }
  return { text: 'Session unavailable' };
};
