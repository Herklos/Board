import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';

export function checkCredentials(html: string, secrets: readonly string[]) {
  assert(!/\bhb-[\w-]+-[a-f0-9]{32}\b/.test(html), 'The DOM contains an agent token');
  assert(!/\b(?:token_hash|device_token_hash|session_token_hash)\b/i.test(html),
    'The DOM contains a credential hash field');
  for (const secret of secrets) {
    if (!secret) continue;
    assert(!html.includes(secret), 'The DOM contains a fixture credential');
    const hash = createHash('sha256').update(secret).digest('hex');
    assert(!html.includes(hash), 'The DOM contains a fixture credential hash');
  }
}
