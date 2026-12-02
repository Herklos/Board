import assert from 'node:assert/strict';
import type { Page } from '../.exact/node_modules/playwright-core';

export async function nativeForm(page: Page, pathname: string, click: () => Promise<void>) {
  const submitted = page.waitForResponse(response =>
    new URL(response.url()).pathname === pathname && response.request().method() === 'POST', { timeout: 7500 });
  await click();
  return submitted;
}

export async function nativePair(page: Page, link: string, site = new URL(link).origin, beforeClick?: () => Promise<void>) {
  const url = new URL(link);
  assert(url.pathname === '/pair' && url.searchParams.has('code'), 'The daemon did not issue a pairing link');
  const confirmation = await page.goto(site + url.pathname + url.search);
  assert.equal(confirmation?.status(), 200, 'The daemon refused its pairing confirmation');
  await beforeClick?.();
  const result = await nativeForm(page, '/pair', () => page.getByRole('button', { name: 'Pair', exact: true }).click());
  return { result, referrerPolicy: confirmation?.headers()['referrer-policy'] };
}

export async function pairForTest(page: Page, link: string, site?: string) {
  const { result } = await nativePair(page, link, site);
  assert.equal(result.status(), 303, 'The daemon refused its native pairing form');
  assert.equal(new URL(result.headers().location, result.url()).pathname, '/app/');
  await page.waitForURL(url => url.pathname === '/app/', { timeout: 7500 });
  assert(await page.context().cookies(result.url()).then(cookies => cookies.some(cookie => cookie.name === 'hboard_ui' && cookie.httpOnly)));
}
