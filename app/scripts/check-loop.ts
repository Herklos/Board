import { chromium } from '../.exact/node_modules/playwright-core/index.mjs';
import { serveApp } from './app-static';
import { checkLoopAccessibility, checkStuckUnknownAccessibility } from './check-accessibility';
import { mockDaemon } from './mock-daemon';

const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
try {
  for (const world of ['overnight', 'hostile', 'unreadable'] as const) {
    const server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      async fetch(request) {
        return await serveApp(request, new URL('../dist', import.meta.url).pathname) ?? mockDaemon(request, world);
      },
    });
    try {
      if (world === 'unreadable') await checkStuckUnknownAccessibility(browser, server.url);
      else await checkLoopAccessibility(browser, server.url, world === 'hostile');
    } finally {
      await server.stop(true);
    }
  }
} finally {
  await browser.close();
}
