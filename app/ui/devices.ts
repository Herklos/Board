import type { PairCode } from './api';

export function presentPairing(result: PairCode, now: number) {
  const expiresAt = Date.parse(result.expires_at ?? '');
  return {
    link: result.url || (result.code ? '/pair?code=' + encodeURIComponent(result.code) : ''),
    expiresAt: Number.isFinite(expiresAt) ? expiresAt : now + 300_000,
  };
}
