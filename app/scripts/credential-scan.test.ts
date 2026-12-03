import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { checkCredentials } from './credential-scan';

const sha = (value: string) => createHash('sha256').update(value).digest('hex');
const token = 'hb-builder-' + 'ab'.repeat(16);
const session = 'cd'.repeat(32);

test('a summary hash, record digest and fingerprint are not credentials', () => {
  const summary = sha('approve this change');
  const html = `<p>Summary fingerprint ${summary.slice(0, 12)}</p><p data-hash="${summary}">${sha('record r1')}</p>`;
  expect(() => checkCredentials(html, ['fake-ui-secret', session])).not.toThrow();
});

test('a planted agent token fails without being named', () => {
  expect(() => checkCredentials(`<span>${token}</span>`, [])).toThrow(/agent token/);
});

test('a named secret or its SHA-256 hash fails', () => {
  expect(() => checkCredentials(`<i>${session}</i>`, [session])).toThrow(/fixture credential/);
  expect(() => checkCredentials(`<i>${sha(session)}</i>`, [session])).toThrow(/fixture credential hash/);
  expect(() => checkCredentials('{"token_hash":"x"}', [])).toThrow(/credential hash field/);
});
