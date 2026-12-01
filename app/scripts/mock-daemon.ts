const fixtureSecret = 'fake-ui-secret';

export function mockDaemon(request: Request): Response | Promise<Response> {
  const { pathname } = new URL(request.url);
  const fakeSession = request.headers.get('Cookie')?.split('; ').includes('hboard_ui=fake-session');
  const error = (status: number, code: string) => Response.json({
    ok: false,
    error: { code, rule: 'The fixture rejected the request.', next: 'Check the fixture inputs.' },
  }, { status });

  if (request.method === 'GET' && pathname === '/v1/status') {
    return fakeSession
      ? Response.json({ ok: true, projects: [{ name: 'default' }] })
      : error(401, 'no_ui_cookie');
  }
  if (request.method === 'POST' && pathname === '/login') {
    return (async () => {
      const type = request.headers.get('Content-Type');
      const secret = type?.startsWith('application/json')
        ? (await request.json()).secret
        : new URLSearchParams(await request.text()).get('secret');
      return secret === fixtureSecret
        ? Response.json({ ok: true }, { headers: {
          'Set-Cookie': 'hboard_ui=fake-session; HttpOnly; SameSite=Strict; Path=/',
        } })
        : error(401, 'bad_secret');
    })();
  }
  return error(404, 'not_found');
}

if (import.meta.main) {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: mockDaemon });
  console.log(server.url.href);
}
