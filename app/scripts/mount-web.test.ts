import { expect, test } from 'bun:test';
import { mountShell } from './mount-web';

test('makes the Exact shell work at any depth without an HTML base', () => {
  const html = mountShell(
    '<script data-exact-scheme>setScheme()</script><base href="/app/"><link rel="modulepreload" href="./runtime.js">' +
    '<script type="module" src="./entry.js"></script><link rel="manifest" href="./manifest.json">' +
    '<style>@font-face{src:url("./font.woff2")}</style>',
  );
  expect(html).not.toContain('<base');
  expect(html).not.toContain('setScheme');
  expect(html).not.toContain('manifest.json');
  expect(html).toContain('href="/app/runtime.js"');
  expect(html).toContain('src="/app/entry.js"');
  expect(html).toContain('url("/app/font.woff2")');
});
