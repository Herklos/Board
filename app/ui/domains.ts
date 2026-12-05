// Sketch of the Domains screens (plan 13). Every value here is sample data written for the sketch:
// nothing is read from the daemon and nothing is saved.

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
  usage: string;
  href: string;
}
export interface DomainDetail {
  id: string;
  title: string;
  summary: string;
  ready: string;
  done: string;
  stats: DomainStat[];
  tasks: DomainItem[];
  roadmap: DomainItem[];
  decisions: DomainItem[];
  goals: DomainItem[];
  memory: DomainItem[];
  usageRows: DomainStat[];
  configRows: DomainStat[];
  hasDocuments: boolean;
}
export interface DomainsView {
  ok: boolean;
  cards: DomainCard[];
  details: DomainDetail[];
}

interface Seed {
  id: string;
  title: string;
  icon: string;
  summary: string;
  ready: string;
  done: string;
  tasks: [string, string][];
  roadmap: [string, string][];
  decisions: [string, string][];
  goals: [string, string][];
  memory: [string, string][];
  tools: string;
  reads: string;
  writes: string;
  mcp: string;
  credentials: string;
  workflows: string;
  serving: string;
  numbers: [number, number, number, number, number];
}

const seeds: Seed[] = [
  {
    id: 'code', title: 'Code', icon: '</>', summary: 'Build and maintain the product.',
    ready: 'The spec row is approved and has acceptance criteria.', done: 'Tests pass and the validator reproduced the evidence.',
    tasks: [['Fix the login redirect', 'In review'], ['Add retry to the sync job', 'In progress'], ['Remove the old export', 'Ready']],
    roadmap: [['Phase now: stabilise sync', 'Now'], ['Phase next: offline mode', 'Next']],
    decisions: [['Use SQLite for local state', 'Approved'], ['No new runtime dependencies', 'Approved']],
    goals: [['Keep the main branch green', 'On track'], ['Cut the build to 5 minutes', 'At risk']],
    memory: [['How the test suite is organised', 'Approved'], ['Where the release script lives', 'Approved']],
    tools: 'read, write, shell, test', reads: 'spec_row, task, decision, design', writes: 'task', mcp: 'hboard', credentials: 'none',
    workflows: 'coding-task', serving: 'manager, executor, validator', numbers: [12, 3, 2, 1840, 9],
  },
  {
    id: 'product', title: 'Product', icon: '◫', summary: 'Vision, decisions, personas, design and experience.',
    ready: 'The change names the document it touches and why.', done: 'The owner approved the new text and the validator checked it against the vision.',
    tasks: [['Rewrite the vision paragraph', 'Waiting for you'], ['Add a persona for solo owners', 'In progress']],
    roadmap: [['Phase now: brand and tokens', 'Now']],
    decisions: [['Lifetime pricing stays', 'Approved'], ['One accent colour', 'Approved']],
    goals: [['A clear vision a newcomer can read in two minutes', 'On track']],
    memory: [['Words we do not use in the product', 'Approved']],
    tools: 'read, write', reads: 'vision, decision, persona, design, experience', writes: 'vision, decision, persona, design, experience', mcp: 'hboard', credentials: 'none',
    workflows: 'product-change', serving: 'manager, executor, validator', numbers: [4, 2, 1, 420, 3],
  },
  {
    id: 'growth', title: 'Growth', icon: '↗', summary: 'Actions and agents that help the project reach more people.',
    ready: 'The audience and the channel are named and the text is drafted.', done: 'The post is published and the link is recorded.',
    tasks: [['Announce version 0.9', 'Waiting for you'], ['Answer questions on the forum', 'Ready']],
    roadmap: [['Phase next: launch week', 'Next']],
    decisions: [['No paid ads this quarter', 'Approved']],
    goals: [['100 new readers of the changelog', 'On track']],
    memory: [['Tone for public posts', 'Approved']],
    tools: 'read, write', reads: 'release, task, vision', writes: 'task', mcp: 'hboard, social', credentials: 'SOCIAL_ACCOUNT_NAME',
    workflows: 'announce-release', serving: 'manager, executor, validator', numbers: [3, 1, 1, 260, 2],
  },
  {
    id: 'security', title: 'Security', icon: '◈', summary: 'Legal, cyber and compliance work.',
    ready: 'The scope and the standard to check against are named.', done: 'Every finding has an owner and the evidence is attached.',
    tasks: [['Check dependency licences', 'Ready'], ['Review the token handling', 'In progress'], ['Update the privacy text', 'Waiting for you']],
    roadmap: [['Phase now: licence audit', 'Now']],
    decisions: [['Report findings privately first', 'Approved']],
    goals: [['No open high findings older than 14 days', 'On track']],
    memory: [['Licences we accept', 'Approved'], ['Where secrets are allowed to live', 'Approved']],
    tools: 'read, test', reads: 'task, decision, release', writes: 'task', mcp: 'hboard, scanner', credentials: 'SCANNER_KEY_NAME',
    workflows: 'security-review', serving: 'manager, executor, validator', numbers: [5, 2, 1, 610, 4],
  },
  {
    id: 'ops', title: 'Ops', icon: '⟳', summary: 'Deploy, publish, maintain and supervise.',
    ready: 'The release is approved and the checklist is green.', done: 'The deploy is verified in the target environment.',
    tasks: [['Deploy 0.9 to staging', 'Ready'], ['Rotate the deploy key', 'Waiting for you']],
    roadmap: [['Phase now: automated deploys', 'Now'], ['Phase later: backups restore test', 'Later']],
    decisions: [['Production deploys need your approval', 'Approved']],
    goals: [['Restore from backup in under 30 minutes', 'Not measured']],
    memory: [['Deploy runbook', 'Approved']],
    tools: 'read, write, shell', reads: 'release, task', writes: 'task', mcp: 'hboard', credentials: 'DEPLOY_KEY_NAME',
    workflows: 'deploy-release', serving: 'manager, executor (ops profile), validator', numbers: [4, 2, 1, 330, 2],
  },
];

const items = (domain: string, kind: string, rows: [string, string][]): DomainItem[] =>
  rows.map(([title, meta], index) => ({ key: domain + '-' + kind + index, title, meta }));

export function presentDomains(): DomainsView {
  const cards: DomainCard[] = [];
  const details: DomainDetail[] = [];
  for (const seed of seeds) {
    const [open, approvals, agents, calls, runs] = seed.numbers;
    cards.push({
      id: seed.id, title: seed.title, icon: seed.icon, summary: seed.summary,
      open: String(open), approvals: String(approvals), agents: String(agents), usage: calls.toLocaleString('en-US'),
      href: '/domains/' + seed.id,
    });
    details.push({
      id: seed.id, title: seed.title, summary: seed.summary, ready: seed.ready, done: seed.done,
      stats: [
        { key: 'open', label: 'Open items', value: String(open) },
        { key: 'approvals', label: 'Waiting for you', value: String(approvals) },
        { key: 'agents', label: 'Live sessions', value: String(agents) },
        { key: 'calls', label: 'Calls, 7 days', value: calls.toLocaleString('en-US') },
      ],
      tasks: items(seed.id, 'task', seed.tasks),
      roadmap: items(seed.id, 'road', seed.roadmap),
      decisions: items(seed.id, 'decision', seed.decisions),
      goals: items(seed.id, 'goal', seed.goals),
      memory: items(seed.id, 'memory', seed.memory),
      usageRows: [
        { key: 'calls', label: 'Calls, 7 days', value: calls.toLocaleString('en-US') },
        { key: 'runs', label: 'Runs, 7 days', value: String(runs) },
        { key: 'tokens', label: 'Tokens, 7 days', value: 'Not reported' },
      ],
      configRows: [
        { key: 'roles', label: 'Roles that serve it', value: seed.serving },
        { key: 'workflows', label: 'Workflows', value: seed.workflows },
        { key: 'tools', label: 'Tools', value: seed.tools },
        { key: 'reads', label: 'Reads', value: seed.reads },
        { key: 'writes', label: 'Writes', value: seed.writes },
        { key: 'mcp', label: 'MCP servers', value: seed.mcp },
        { key: 'credentials', label: 'Credential names', value: seed.credentials },
      ],
      hasDocuments: seed.id === 'product',
    });
  }
  return { ok: true, cards, details };
}
