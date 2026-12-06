import { cp, mkdir, rename, rm, stat } from 'node:fs/promises';
import { basename, resolve } from 'node:path';
import { mountShell } from './mount-web';

// Starts the two first reads. warm.js is a module in the shell head, so it runs
// when the document is parsed, while the entry chunk is still downloading.
// The same guard at the top of the entry covers a shell that has no warm.js.
const warmSource = `/* hboard-warm */
(() => {
  if (globalThis.__hboardWarm) return;
  const query = new URLSearchParams(location.search);
  const requested = query.get('project');
  const project = requested && requested.trim() ? requested : 'default';
  const init = { credentials: 'same-origin', cache: 'no-store' };
  const status = fetch('/v1/status', init);
  const inbox = query.get('domain') ? null : fetch('/v1/needs-you?project=' + encodeURIComponent(project), init);
  status.catch(() => {});
  inbox?.catch(() => {});
  globalThis.__hboardWarm = { project, status, inbox };
})();
`;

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
  const shell = clean.includes('src="/app/warm.js"')
    ? clean
    : clean.replace('<meta charset="utf-8">', '<meta charset="utf-8">\n<script type="module" src="/app/warm.js"></script>');
  await Bun.write(resolve(stage, 'index.html'), shell);
  await Bun.write(resolve(stage, 'warm.js'), warmSource);
  const entry = /<script type="module" data-entry src="\/app\/([^"]+)"/.exec(clean)?.[1];
  if (!entry) throw new Error('Exact shell has no entry script.');
  for (const name of new Set(files)) {
    if (name !== basename(name)) throw new Error('Unexpected published asset path: ' + name);
    await cp(resolve(raw, name), resolve(stage, name));
  }
  const assets = resolve(raw, 'assets');
  if (await stat(assets).then(info => info.isDirectory(), () => false)) {
    await cp(assets, resolve(stage, 'assets'), { recursive: true });
  }
  const entryPath = resolve(stage, entry);
  const source = await Bun.file(entryPath).text();
  if (!source.includes('/* hboard-warm */')) {
    const directive = source.startsWith('//#') ? source.slice(0, source.indexOf('\n') + 1) : '';
    await Bun.write(entryPath, directive + warmSource + source.slice(directive.length));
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
