import assert from 'node:assert/strict';
import { networkInterfaces } from 'node:os';

export async function checkPeerLogin(port: string, secretFile: string, interfaces = networkInterfaces()) {
  const tailnet = Object.values(interfaces).flat().find(item => {
    if (item?.family !== 'IPv4' || item.internal) return false;
    const [first, second] = item.address.split('.').map(Number);
    return first === 100 && second >= 64 && second <= 127;
  });
  if (!tailnet) return 'NOT RUN: no tailnet address';
  const secret = (await Bun.file(secretFile).text()).trim();

  const response = await fetch(`http://${tailnet.address}:${port}/login`, {
    method: 'POST',
    // This daemon has no public_url. The actual TCP connection determines
    // the peer, while the Origin header matches the daemon's bound address.
    headers: { Origin: `http://0.0.0.0:${port}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ secret }),
    redirect: 'manual',
    signal: AbortSignal.timeout(8000),
  });
  assert.equal(response.status, 403);
  assert.equal((await response.json()).error.code, 'pair_required');
  assert.equal(response.headers.get('Set-Cookie'), null);
  return 'The real wildcard daemon returned pair_required from this machine’s tailnet address.';
}

if (import.meta.main) {
  const [port, secretFile] = process.argv.slice(2);
  console.log(await checkPeerLogin(port, secretFile));
}
