import assert from 'node:assert/strict';
import { networkInterfaces } from 'node:os';

const [port, secretFile] = process.argv.slice(2);
const interfaces = Object.values(networkInterfaces()).flat();
const tailnet = interfaces.find(item => {
  if (item?.family !== 'IPv4' || item.internal) return false;
  const [first, second] = item.address.split('.').map(Number);
  return first === 100 && second >= 64 && second <= 127;
});
assert(tailnet, 'No local tailnet IPv4 address is available for the non-loopback login check');
const secret = (await Bun.file(secretFile).text()).trim();

async function login(address: string) {
  return fetch(`http://${address}:${port}/login`, {
    method: 'POST',
    // The test daemon has no public_url. Its bound origin is the wildcard
    // address, while its TCP peer is determined by the actual connection.
    headers: { Origin: `http://0.0.0.0:${port}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ secret }),
    redirect: 'manual',
    signal: AbortSignal.timeout(8000),
  });
}

const response = await login(tailnet.address);
assert.equal(response.status, 403);
assert.equal((await response.json()).error.code, 'pair_required');
assert.equal(response.headers.get('Set-Cookie'), null);
console.log('The real wildcard daemon returned pair_required from this machine’s tailnet address.');
