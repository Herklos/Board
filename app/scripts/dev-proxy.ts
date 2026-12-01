import { homedir } from 'node:os';
import { resolve } from 'node:path';
import { serveApp } from './app-static';

export function daemonOrigin(value: string): URL {
  const url = new URL(value.includes('://') ? value : 'http://' + value);
  if (url.protocol !== 'http:' || !['127.0.0.1', '[::1]', 'localhost'].includes(url.hostname)
      || url.username || url.password || url.pathname !== '/' || url.search || url.hash) {
    throw new Error('The daemon address must be a loopback HTTP origin.');
  }
  return url;
}

export async function forwardToDaemon(request: Request, daemon: URL): Promise<Response> {
  const browser = new URL(request.url);
  const target = new URL(daemon);
  target.pathname = browser.pathname;
  target.search = browser.search;
  const headers = new Headers(request.headers);
  headers.set('Host', daemon.host);
  if (headers.has('Origin')) {
    if (headers.get('Origin') !== browser.origin) return new Response('Foreign origin', { status: 403 });
    headers.set('Origin', daemon.origin);
  }
  const response = await fetch(target, {
    method: request.method,
    body: request.body,
    headers,
    redirect: 'manual',
  });
  const replyHeaders = new Headers(response.headers);
  // Bun's fetch decompresses a response before exposing the stream.
  if (replyHeaders.has('Content-Encoding')) {
    replyHeaders.delete('Content-Encoding');
    replyHeaders.delete('Content-Length');
  }
  const redirect = replyHeaders.get('Location');
  if (redirect) {
    const location = new URL(redirect, target);
    if (location.origin === daemon.origin) {
      replyHeaders.set('Location', browser.origin + location.pathname + location.search + location.hash);
    }
  }
  return new Response(response.body, { status: response.status, headers: replyHeaders });
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  const at = args.indexOf('--daemon');
  const stored = Bun.file(resolve(homedir(), '.hboard/daemon.addr'));
  const daemon = daemonOrigin(at >= 0
    ? args[at + 1]
    : (await stored.exists() ? (await stored.text()).trim() : 'http://127.0.0.1:7878'));
  const directory = resolve(import.meta.dir, '../dist');
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const staticResponse = await serveApp(request, directory);
      if (staticResponse) return staticResponse;
      try {
        return await forwardToDaemon(request, daemon);
      } catch {
        return new Response('Could not reach the daemon', { status: 502 });
      }
    },
  });
  console.log(server.url.href);
}
