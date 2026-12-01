import { cp, mkdir, rename, rm, stat } from 'node:fs/promises';
import { basename, resolve } from 'node:path';
import { mountShell } from './mount-web';

const raw = resolve(process.argv[2]);
const dist = resolve(process.argv[3]);
const stage = dist + '.stage';
const previous = dist + '.previous';
const routing = await Bun.file(resolve(raw, 'routes.json')).json();
if (routing.base !== '/app/') throw new Error('Exact must build for /app/.');
const files = Object.values(routing.files) as string[];
await mkdir(stage);
try {
  const clean = mountShell(await Bun.file(resolve(raw, 'shell.html')).text());
  if (/<script\b(?![^>]*\bsrc\s*=)[^>]*>/i.test(clean)) {
    throw new Error('The Exact shell still contains inline script.');
  }
  await Bun.write(resolve(stage, 'index.html'), clean);
  for (const name of new Set(files)) {
    if (name !== basename(name)) throw new Error('Unexpected published asset path: ' + name);
    await cp(resolve(raw, name), resolve(stage, name));
  }
  const assets = resolve(raw, 'assets');
  if (await stat(assets).then(info => info.isDirectory(), () => false)) {
    await cp(assets, resolve(stage, 'assets'), { recursive: true });
  }
  const hadPrevious = await rename(dist, previous).then(() => true, error => {
    if (error.code !== 'ENOENT') throw error;
    return false;
  });
  try {
    await rename(stage, dist);
  } catch (error) {
    if (hadPrevious) await rename(previous, dist);
    throw error;
  }
  if (hadPrevious) await rm(previous, { recursive: true, force: true });
} finally {
  await rm(stage, { recursive: true, force: true });
}
