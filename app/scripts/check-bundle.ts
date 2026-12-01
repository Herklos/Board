import { readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';

const root = process.argv[2];
if (!root) throw new Error('Pass the bundle directory.');
const files = (await readdir(root, { recursive: true, withFileTypes: true }))
  .filter(entry => entry.isFile())
  .map(entry => join(entry.parentPath, entry.name))
  .sort();
let raw = 0;
let compressed = 0;
for (const path of files) {
  const data = await readFile(path);
  const size = gzipSync(data).length;
  raw += data.length;
  compressed += size;
  console.log(path.slice(root.length + 1), data.length, size);
  if (!/\.(html|js|css|json|svg)$/.test(path)) continue;
  const text = data.toString('utf8').replaceAll('http://www.w3.org/2000/svg', '');
  const match = /https?:\/\/[\w.-]+/i.exec(text);
  if (match) throw new Error('External URL in ' + path + ': ' + match[0]);
}
console.log('Bundle bytes (raw/gzip)', raw, compressed);
if (raw > 1_000_000 || compressed > 250_000) throw new Error('Spike bundle budget exceeded.');
