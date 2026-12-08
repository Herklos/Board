import { stat } from 'node:fs/promises';
import { extname, resolve, sep } from 'node:path';

export const appHeaders = {
  'Content-Security-Policy': "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
};

export async function serveApp(request: Request, directory: string): Promise<Response | undefined> {
  const url = new URL(request.url);
  if (url.pathname === '/favicon.ico') {
    if (request.method !== 'GET' && request.method !== 'HEAD') {
      return new Response(null, { status: 405, headers: { ...appHeaders, Allow: 'GET, HEAD' } });
    }
    return new Response(null, {
      status: 307,
      headers: { ...appHeaders, Location: '/app/assets/favicon-32.png' },
    });
  }
  if (url.pathname === '/app') {
    return new Response(null, { status: 308, headers: { ...appHeaders, Location: '/app/' + url.search } });
  }
  if (!url.pathname.startsWith('/app/')) return;
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return new Response(null, { status: 405, headers: { ...appHeaders, Allow: 'GET, HEAD' } });
  }

  let name: string;
  try {
    name = decodeURIComponent(url.pathname.slice('/app/'.length));
  } catch {
    return new Response(null, { status: 400, headers: appHeaders });
  }
  const root = resolve(directory);
  const target = resolve(root, name);
  if (name.includes('\0') || (target !== root && !target.startsWith(root + sep))) {
    return new Response(null, { status: 404, headers: appHeaders });
  }

  const info = await stat(target).catch(() => undefined);
  const filename = info?.isFile() ? target : extname(name) ? undefined : resolve(root, 'index.html');
  if (filename) {
    const file = Bun.file(filename);
    if (await file.exists()) {
      return new Response(request.method === 'HEAD' ? null : file, {
        headers: { ...appHeaders, 'Content-Type': file.type || 'application/octet-stream' },
      });
    }
  }
  return new Response(null, { status: 404, headers: appHeaders });
}
