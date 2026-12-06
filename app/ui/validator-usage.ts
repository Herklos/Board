const definitions = [
  ['verdicts', 'Verdicts', 'Only recorded verify decisions are verdicts.'],
  ['accepted_then_owner_rejected', 'Accepted then owner rejected', 'An owner decline in a recorded approval or gate decision counts once if a verification acceptance preceded it on the same item. The decline date is used.'],
  ['reversals', 'D9 reversals', 'On a later acceptance of the same step, a pending rejection is a reversal only if the submitted commit and evidence digest are known and never changed in between. It is credited on the UTC rejection date.'],
] as const;

type Counts = Record<(typeof definitions)[number][0], number>;
type Metrics = { counts: Counts };
type Reply = { domain: string; totals: Metrics; days: { date: string; metrics: Metrics }[] };

export async function validatorUsage(project: string, domain: string, period: string, request: typeof fetch = fetch) {
  const result = {
    state: 'loading', domain: '', period: '', domains: [] as { name: string }[],
    periods: [] as { key: string; label: string }[],
    rows: [] as { key: string; label: string; help: string; value: string }[],
  };
  if (!project) return result;
  const query = new URLSearchParams({ project });
  if (domain) query.set('domain', domain);
  try {
    const [catalog, response] = await Promise.all([
      request(`/v1/domains?${new URLSearchParams({ project })}`),
      request(`/v1/domains/validator-metrics?${query}`),
    ]);
    if (catalog.ok) result.domains = (await catalog.json() as { domains: { name: string }[] }).domains
      .map(({ name }) => ({ name }));
    if (!response.ok) {
      result.state = response.status === 404 && (await response.json()).error?.code === 'unknown_domain'
        ? 'unknown' : 'unavailable';
      return result;
    }
    const data = await response.json() as Reply;
    result.domain = data.domain;
    result.periods = [{ key: 'total', label: 'Last 30 UTC days' }, ...data.days.map(({ date }) => ({ key: date, label: date }))];
    const day = data.days.find(({ date }) => date === period);
    result.period = day?.date ?? 'total';
    const counts = (day?.metrics ?? data.totals).counts;
    result.rows = definitions.map(([key, label, help]) => ({ key, label, help, value: String(counts[key]) }));
    result.state = counts.verdicts === 0 ? 'empty' : 'ready';
  } catch {
    result.state = 'unavailable';
  }
  return result;
}
