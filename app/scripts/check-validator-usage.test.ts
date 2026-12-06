import { expect, test } from 'bun:test';
import { validatorUsage } from '../ui/validator-usage';

test('selects API totals or daily values without aggregating, and encodes domain filters', async () => {
  const name = '<tag "quoted">\n&?#';
  const calls: string[] = [];
  const counts = (n: number) => ({ verdicts: n, accepted_then_owner_rejected: n + 1, reversals: n + 2 });
  const request = (async (url: string, init?: RequestInit) => {
    expect(init?.method ?? 'GET').toBe('GET');
    const parsed = new URL(url, 'https://example.test');
    calls.push(parsed.pathname);
    expect(parsed.searchParams.get('project')).toBe('test & project');
    if (parsed.pathname === '/v1/domains') return Response.json({ domains: [{ name }, { name: 'other' }] });
    expect(parsed.searchParams.get('domain')).toBe(name);
    return Response.json({ domain: name, totals: { counts: counts(19) },
      days: [{ date: '2026-01-01', metrics: { counts: counts(3) } }] });
  }) as typeof fetch;
  const daily = await validatorUsage('test & project', name, '2026-01-01', request);
  expect(daily.domain).toBe(name);
  expect(daily.domains.map(row => row.name)).toEqual([name, 'other']);
  expect(daily.rows.map(row => row.value)).toEqual(['3', '4', '5']);
  const total = await validatorUsage('test & project', name, 'invalid', request);
  expect(total.period).toBe('total');
  expect(total.rows.map(row => row.value)).toEqual(['19', '20', '21']);
  expect(calls).toEqual(['/v1/domains', '/v1/domains/validator-metrics', '/v1/domains', '/v1/domains/validator-metrics']);
});

test('distinguishes empty metrics, unknown domain, and unavailable API', async () => {
  const request = (response: () => Response) => (async (url: string) =>
    url.startsWith('/v1/domains?') ? Response.json({ domains: [] }) : response()) as typeof fetch;
  const empty = await validatorUsage('test', 'empty', 'total', request(() => Response.json({
    domain: 'empty', days: [], totals: { counts: { verdicts: 0, accepted_then_owner_rejected: 0, reversals: 0 } },
  })));
  expect(empty.state).toBe('empty');
  expect(empty.rows.map(row => row.value)).toEqual(['0', '0', '0']);
  expect((await validatorUsage('test', 'absent', '', request(() =>
    Response.json({ error: { code: 'unknown_domain' } }, { status: 404 })))).state).toBe('unknown');
  expect((await validatorUsage('test', 'empty', '', request(() =>
    new Response(null, { status: 503 })))).state).toBe('unavailable');
});
