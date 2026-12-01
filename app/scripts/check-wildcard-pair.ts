import assert from 'node:assert/strict';

const [binary, loopback, publicUrl] = process.argv.slice(2);
assert(binary && loopback && publicUrl, 'Expected a daemon binary, loopback URL and public URL.');

const pairing = Bun.spawnSync({
  cmd: [binary, 'pair', '--no-qr', '--label', 'Wildcard phone fixture', '--url', loopback],
  stdout: 'pipe', stderr: 'pipe', stdin: 'ignore',
});
assert.equal(pairing.exitCode, 0, 'Loopback hboard pair failed against the wildcard daemon.');
const link = /^open on the other device: (\S+)$/m.exec(pairing.stdout.toString())?.[1];
assert(link && URL.canParse(link), 'The CLI did not print a valid pairing link.');
const url = new URL(link);
assert(url.origin === new URL(publicUrl).origin && url.pathname === '/pair', 'The pairing link did not use public_url.');
const code = url.searchParams.get('code');
assert(code, 'The pairing link did not include a code.');

const response = await fetch(new URL('/pair', loopback), {
  method: 'POST',
  // Exercise the configured phone origin without DNS or a tailnet address.
  headers: { Origin: url.origin },
  body: new URLSearchParams({ code }),
  redirect: 'manual',
  signal: AbortSignal.timeout(8000),
});
assert.equal(response.status, 303, 'The daemon did not accept the pairing code.');
assert.equal(response.headers.get('Location'), '/app/');
assert(response.headers.getSetCookie().some(cookie => cookie.startsWith('hboard_ui=')), 'The pairing response did not set a session cookie.');
console.log('Loopback hboard pair issued a public_url link on the wildcard daemon.');
