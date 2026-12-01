import { expect, test } from 'bun:test';
import { checkPeerLogin } from './check-peer-login';

test('a machine without a tailnet address skips before reading a secret', async () => {
  expect(await checkPeerLogin('0', '', {})).toBe('NOT RUN: no tailnet address');
});
