import type { Browser, Page } from 'playwright';

// Only report methods and process IDs; pairing URLs can contain credentials.
export async function traceBrowser(browser: Browser, pages: Page[], origin: string) {
  if (process.env.HBOARD_E2E_TRACE !== '1') return;
  const cdp = await browser.newBrowserCDPSession();
  try {
    const { processInfo } = await cdp.send('SystemInfo.getProcessInfo');
    console.log(JSON.stringify({ chromePid: processInfo.find(process => process.type === 'browser')?.id }));
  } finally {
    await cdp.detach();
  }
  const methods = new Set<string>();
  const record = (request: { url(): string; method(): string }) => {
    if (new URL(request.url()).origin !== origin || methods.has(request.method())) return;
    methods.add(request.method());
    console.log(JSON.stringify({ browserMethod: request.method() }));
  };
  for (const context of new Set(pages.map(page => page.context()))) context.on('request', record);
}
