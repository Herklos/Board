import { afterAll, expect, test } from 'bun:test';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { appHeaders, serveApp } from './app-static';

const dir = await mkdtemp(join(tmpdir(), 'hboard-static-'));
await Bun.write(join(dir, 'index.html'), '<title>HBoard</title>');
await Bun.write(join(dir, 'entry.js'), 'export {};');
const request = (path: string) => new Request('http://127.0.0.1' + path);
afterAll(() => rm(dir, { recursive: true, force: true }));

test('a nested route uses the shell and sends all app headers', async () => {
  const response = await serveApp(request('/app/board/r12'), dir);
  expect(response?.status).toBe(200);
  expect(await response?.text()).toBe('<title>HBoard</title>');
  for (const [name, value] of Object.entries(appHeaders)) {
    expect(response?.headers.get(name)).toBe(value);
  }
});

test('static assets and missing extension paths are distinct from routes', async () => {
  expect(await (await serveApp(request('/app/entry.js'), dir))?.text()).toBe('export {};');
  expect((await serveApp(request('/app/missing.js'), dir))?.status).toBe(404);
  expect(await serveApp(request('/v1/status'), dir)).toBeUndefined();
});
