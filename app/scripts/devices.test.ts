import { expect, test } from 'bun:test';
import { presentPairing } from '../ui/devices';

test('pairing expiry defaults to five minutes and respects a supplied time', () => {
  const now = Date.parse('2026-12-01T08:18:00Z');
  expect(presentPairing({ code: 'fake-pair' }, now)).toEqual({
    link: '/pair?code=fake-pair', expiresAt: now + 300_000,
  });
  expect(presentPairing({ code: 'fake-pair', expires_at: '2026-12-01T08:19:00Z' }, now).expiresAt).toBe(now + 60_000);
});
