import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { serveApp } from './app-static';
import { checkLoopAccessibility } from './check-accessibility';
import { mockDaemon } from './mock-daemon';

const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
try {
  for (const world of ['overnight', 'hostile'] as const) {
    const server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      async fetch(request) {
        return await serveApp(request, new URL('../dist', import.meta.url).pathname) ?? mockDaemon(request, world);
      },
    });
    try {
      await checkLoopAccessibility(browser, server.url, world === 'hostile');
    } finally {
      await server.stop(true);
    }
  }
} finally {
  await browser.close();
}
