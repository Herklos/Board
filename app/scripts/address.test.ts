import { expect, test } from 'bun:test';
import { addressRefusal, listenPort } from '../ui/address';
import type { ApiError } from '../ui/api';

const error = (code: string, message = ''): ApiError => ({ status: 409, code, rule: '', next: '', message });

test('listen ports come from the last colon', () => {
  expect(listenPort('127.0.0.1:8123')).toBe('8123');
  expect(listenPort('[::1]:9')).toBe('9');
  expect(listenPort('unknown')).toBe('');
});

test('address refusals name the next step', () => {
  expect(addressRefusal(error('port_in_use')).next).toContain('not changed');
  expect(addressRefusal(error('daemon_config_unavailable', 'Edit the top-level listen line in daemon.yaml by hand, then run hboard restart.')).rule)
    .toContain('daemon.yaml');
  expect(addressRefusal(error('daemon_config_changed')).next).toContain('Review');
  expect(addressRefusal(error('E-CFG-043')).rule.length).toBeGreaterThan(10);
  expect(addressRefusal(error('port_unavailable')).next).toContain('different port');
  expect(addressRefusal(error('invalid_port')).rule).toContain('1024');
  expect(addressRefusal(error('idempotency_conflict')).next).toContain('again');
  expect(addressRefusal({ status: 400, code: 'bad_idempotency_key', rule: '', next: '' }).next).toContain('Reload');
  expect(addressRefusal({ status: 0, code: 'connection_failed', rule: '', next: '' }).next).toContain('same port');
});
