import type { BoardRecord } from './api';
import { recordTitle } from './inbox';
import { planningTitle } from './roadmap';
import { sanitizeText } from './text';

export interface DomainStat { key: string; label: string; value: string }
export interface DomainItem { key: string; title: string; meta: string }
export interface DomainCard {
  id: string;
  title: string;
  icon: string;
  summary: string;
  open: string;
  approvals: string;
  agents: string;
  total: string;
  papercuts: string;
}
export interface DomainDetail {
  id: string;
  title: string;
  summary: string;
  ready: string;
  done: string;
  stats: DomainStat[];
  waiting: DomainItem[];
  tasks: DomainItem[];
  roadmap: DomainItem[];
  decisions: DomainItem[];
  goals: DomainItem[];
  memory: DomainItem[];
  readError: boolean;
  configRows: DomainStat[];
  hasDocuments: boolean;
}
export interface DomainsView {
  ok: boolean;
  cards: DomainCard[];
  details: DomainDetail[];
}

type CatalogEntry = {
  name: string; title: string; summary: string; icon: string; ready: string; done: string;
  items_open: number; items_total: number; waiting_approvals: number;
  sessions_live: number; papercuts_open: number;
  skills: Record<string, string>; workflows: string[]; mcp: string[]; credentials: string[];
  grants: { tools: string[]; reads: string[]; writes: string[] };
};
type Document = { id: string; title: string; status: string };
type Phase = { id: string | null; goal: string; epics: (Omit<Document, 'title'> & { goal: string })[] };
type WaitingRecord = { id: string; title: string };
type Usage = { days: Record<string, { runs: number; roles: Record<string, {
  calls: number; tokens_input: number; tokens_output: number;
}> }> };

const stat = (key: string, label: string, value: string | number): DomainStat =>
  ({ key, label, value: sanitizeText(String(value)) });
const item = (key: string, title: string, meta: string): DomainItem =>
  ({ key, title: sanitizeText(title || key), meta: sanitizeText(meta) });
const glyphs = new Map([
  ['code', '</>'], ['layers', '◫'], ['chart', '↗'], ['shield', '◈'], ['cycle', '⟳'],
]);

export async function presentDomains(project: string, id: string, tab: string, request: typeof fetch = fetch): Promise<DomainsView> {
  const view: DomainsView = { ok: true, cards: [], details: [] };
  if (!project) return view;
  const read = async <T>(path: string, params: Record<string, string> = {}): Promise<T> => {
    const response = await request(`/v1/${path}?${new URLSearchParams({ project, ...params })}`);
    if (!response.ok) throw new Error(`Domain read failed: ${response.status}`);
    return response.json() as Promise<T>;
  };
  try {
    const { domains } = await read<{ domains: CatalogEntry[] }>('domains');
    view.cards = domains.map(domain => ({
      id: domain.name, title: sanitizeText(domain.title || domain.name),
      summary: sanitizeText(domain.summary), icon: glyphs.get(domain.icon) ?? '◈',
      open: String(domain.items_open), approvals: String(domain.waiting_approvals),
      agents: String(domain.sessions_live), total: String(domain.items_total),
      papercuts: String(domain.papercuts_open),
    }));
    const domain = domains.find(entry => entry.name === id);
    const card = view.cards.find(entry => entry.id === id);
    if (!domain || !card) return view;
    const config = (key: string, label: string, values: string[]) =>
      stat(key, label, values.join(', ') || 'None listed');
    const detail: DomainDetail = {
      id, title: card.title, summary: card.summary, ready: sanitizeText(domain.ready),
      done: sanitizeText(domain.done), readError: false, waiting: [], tasks: [], roadmap: [],
      decisions: [], goals: [], memory: [], hasDocuments: id === 'product',
      stats: [
        stat('open', 'Open items', card.open), stat('approvals', 'Waiting for you', card.approvals),
        stat('sessions', 'Live sessions', card.agents), stat('total', 'Total items', card.total),
        stat('papercuts', 'Open papercuts', card.papercuts),
      ],
      configRows: [
        config('skills', 'Skills by role', Object.entries(domain.skills).map(([role, skill]) => `${role}: ${skill}`)),
        config('workflows', 'Workflows', domain.workflows), config('tools', 'Tool grants', domain.grants.tools),
        config('reads', 'Read grants', domain.grants.reads), config('writes', 'Write grants', domain.grants.writes),
        config('mcp', 'MCP servers', domain.mcp), config('credentials', 'Credential names', domain.credentials),
      ],
    };
    view.details.push(detail);
    const filter = { domain: id };
    const records = async () => {
      const { records } = await read<{ records: BoardRecord[] }>('board', filter);
      return (kind: string) => records.filter(row => row.kind === kind)
        .map(row => item(row.id, kind === 'milestone' ? planningTitle(row) : recordTitle(row), row.status));
    };
    const documents = async (kind: string) => {
      const { documents } = await read<{ documents: Document[] }>('documents', { ...filter, kind });
      return documents.map(row => item(row.id, row.title, row.status));
    };
    const usage = async () => {
      const { days } = await read<Usage>('domains/usage', filter);
      let runs = 0, calls = 0, tokens = 0;
      for (const day of Object.values(days)) {
        runs += day.runs;
        for (const role of Object.values(day.roles)) {
          calls += role.calls;
          tokens += role.tokens_input + role.tokens_output;
        }
      }
      detail.stats.push(stat('calls', 'Calls, 30 UTC days', calls),
        stat('runs', 'Runs, 30 UTC days', runs), stat('tokens', 'Tokens, 30 UTC days', tokens));
    };
    const reads: Promise<unknown>[] = [];
    if (tab === 'tasks') reads.push(records().then(rows => { detail.tasks = rows('task'); }));
    if (tab === 'overview' || tab === 'decisions') reads.push(documents('decision').then(rows => { detail.decisions = rows; }));
    if (tab === 'overview' || tab === 'goals') reads.push(documents('goal').then(rows => { detail.goals = rows; }));
    if (tab === 'memory') reads.push(documents('memory').then(rows => { detail.memory = rows; }));
    if (tab === 'overview') reads.push(usage(), (async () => {
      const { approvals, holds } = await read<{
        approvals: { id: string; record?: WaitingRecord }[];
        holds: { target: string; record?: WaitingRecord }[];
      }>('needs-you', filter);
      detail.waiting = [
        ...approvals.flatMap(row => row.record ? [item(`approval:${row.id}`, row.record.title || row.record.id, 'Approval')] : []),
        ...holds.flatMap(row => row.record ? [item(`hold:${row.target}`, row.record.title || row.record.id, 'Hold')] : []),
      ];
    })());
    if (tab === 'roadmap') reads.push((async () => {
      const [roadmap, { releases }, rows] = await Promise.all([
        read<Record<'now' | 'next' | 'later', Phase[]>>('roadmap', filter),
        read<{ releases: { id: string; version: string; state: string }[] }>('releases', filter),
        records(),
      ]);
      detail.roadmap = (['now', 'next', 'later'] as const).flatMap(horizon =>
        roadmap[horizon].flatMap(phase => [
          ...(phase.id ? [item(phase.id, phase.goal, horizon)] : []),
          ...phase.epics.map(epic => item(epic.id, epic.goal, epic.status)),
        ]));
      detail.roadmap.push(...rows('milestone'), ...releases.map(row => item(row.id, row.version, row.state)));
    })());
    detail.readError = (await Promise.allSettled(reads)).some(result => result.status === 'rejected');
    return view;
  } catch {
    return { ok: false, cards: [], details: [] };
  }
}
