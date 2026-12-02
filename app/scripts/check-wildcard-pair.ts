import assert from 'node:assert/strict';
import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { pairForTest } from './native-pair';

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
const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
try {
  const page = await browser.newPage();
  await pairForTest(page, url.href, loopback);
} finally {
  await browser.close();
}
console.log('Loopback hboard pair issued a public_url link on the wildcard daemon.');
