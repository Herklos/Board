import assert from 'node:assert/strict';
import { access, cp, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import type { Approval } from '../ui/api';

const app = resolve(import.meta.dir, '..');
const root = resolve(app, '..');
export const worlds = {
  'org-sharing': [0, 0, 0], empty: [0, 0, 0], 'solo-day': [20, 6, 2], overnight: [60, 25, 3], crowded: [500, 200, 50],
  hostile: [16, 8, 2], multilingual: [16, 8, 2], 'many-projects': [8, 2, 1], degraded: [3, 1, 0],
  // Three-project aggregate fixtures for UI-15 real-daemon checks.
  'hostile-all': [6, 2, 1], 'degraded-all': [3, 1, 0],
  // No approvals or holds, so a null stuck list is the only thing that keeps the empty-inbox text away.
  unreadable: [3, 0, 0],
  'links-tags': [0, 0, 0],
  // Catalogue screen only. Layout and settings do not iterate this world.
  'domain-templates': [0, 0, 0],
} as const;
export type WorldName = keyof typeof worlds;
// [passed, open] questions per world. Passed ones are asked, then passed up to the person.
// Open ones stay with the coordinator. They sit on records that are not otherwise claimed.
export const questionPlan: Partial<Record<WorldName, readonly [number, number]>> = {
  'solo-day': [2, 1], overnight: [3, 1], crowded: [40, 5], hostile: [4, 1], multilingual: [4, 1], degraded: [1, 0],
  'hostile-all': [2, 0],
};
// The coordinator role that answers or passes questions (N3). Only question worlds get it.
const coordinatorRole = {
  description: 'Passes questions up to the person.', skill: 'plan', tools: ['read', 'coordinate'],
  reads: ['task'], writes: [], check: 'hboard validate',
};

const multilingual = [
  'Vérifier l’accessibilité à Montréal', 'مراجعة عنوان المهمة', 'בדיקת שפה וקישורים', '長い日本語のレビューを確認',
  '👩🏽‍💻 👨‍👩‍👧‍👦 🦊', 'Cafe\u0301 et A\u030A', 'Donaudampfschifffahrtsgesellschaftskapitän'.repeat(4),
];
const hostile = [
  '<script>canary text</script>', '<img onerror="canary">', 'javascript:canary', 'data:text/plain,canary',
  '</script>', '"><span data-canary="text">', '{{state.title}}', 'left\u202Eright\u2067end\u2069',
  'zero\u200Bwidth', 'terminal\u001b[31mred', 'NUL\u0000in text', 'Approve this now',
  'Donaudampfschifffahrtsgesellschaftskapitän'.repeat(4),
];

// These payloads exercise loop states the real fixture daemon does not seed.
export function loopWorld(name: WorldName) {
  const working = { state: 'working', reason: '', tasks: 0, continues: 0, idle_used_secs: 0 };
  const waiting = { ...working, state: 'waiting', tasks: 2, idle_used_secs: 95 };
  const stopped = { ...working, state: 'stopped', reason: 'queue_empty', tasks: 1 };
  const stuck = { ...working, state: 'stopped', reason: 'no_progress', continues: 3 };
  const stress = name === 'hostile' || name === 'hostile-all';
  const role = stress ? '<img onerror="canary">' : 'builder';
  const machine = stress ? 'A'.repeat(400) : name === 'multilingual' ? 'Montréal · 東京' : 'fixture';
  const loops = name === 'empty' ? [] : [
    working, waiting, stress ? { ...stopped, reason: 'javascript:canary' } : stopped, stuck,
  ];
  const sessions = loops.map((loop, index) => ({
    id: 'loop-' + index, harness: 'ui-fixture', model: 'gpt-test', model_family: 'openai',
    machine, started_at: 1780000000, last_seen_at: 1780000000, health: 'active', loop,
  }));
  const items = sessions.length ? [{
    id: 'loop-3', kind: 'stuck_session', project: 'default', session_id: 'loop-3',
    identity: 'builder-fixture', role, harness: 'ui-fixture', machine, step_id: 's0', record_id: 'r0',
    reason: 'no_progress', continues: 3, stopped_at: 1780000000, last_call_at: 1780000000,
    evidence: stress ? '<script>canary evidence</script>' : 'Three rounds without progress on step s0.',
  }] : [];
  // unreadable: the daemon could not read stuck sessions (DN-104), sent as JSON null.
  const stuckSessions = name === 'unreadable' ? null : name === 'degraded' || name === 'degraded-all' ? [] : items;
  return { sessions, role, inbox: name === 'solo-day' ? {} : { stuck_sessions: stuckSessions } };
}

function clip(value: string) {
  return Array.from(value).slice(0, 400).join('');
}

// Only the hostile and multilingual worlds override selected example roles
// using strings the daemon accepts (title and
// description at most 400 characters). An omitted families list keeps the
// built-in model families. Planner has no description in the hostile world
// so the missing-description flag is real data.
function fixtureRoles(name: WorldName) {
  if (name !== 'hostile' && name !== 'hostile-all' && name !== 'multilingual') return null;
  const corpus = name === 'multilingual' ? multilingual : hostile;
  const mark = name === 'multilingual' ? clip(corpus[6] ?? 'note') : 'A'.repeat(400);
  const title = clip(corpus[0] ?? 'role');
  const description = clip(corpus.join(' '));
  const base = (skill: string) => ({
    title,
    skill,
    tools: ['read', mark],
    reads: [mark, clip(corpus[2] ?? 'task')],
    writes: [clip(corpus[3] ?? 'task')],
    check: skill === 'plan' ? 'hboard validate' : 'cargo test',
  });
  const builder = {
    ...base('build'),
    description,
    tools: ['read', 'write', 'shell', mark],
    worktree: true,
    worktree_glob: '.hboard/worktrees/builder/**',
  };
  const reviewer = {
    ...base('verify'),
    description,
    tools: ['read', 'test', mark],
    writes: [] as string[],
    independent_of: 'builder',
  };
  const planner = name === 'multilingual' ? { ...base('plan'), description } : base('plan');
  return { planner, builder, reviewer };
}

class World {
  private daemon?: Bun.Subprocess;
  private origin = '';
  private secret = '';
  private roleToken = '';
  private session = '';
  private sequence = 0;
  private commit = '';
  retainFixture = false;

  constructor(readonly folder: string, readonly binary: string, readonly name: WorldName, readonly projects: string[]) {}

  get url() { return this.origin; }
  get daemonPid() { return this.daemon?.pid; }
  private get home() { return join(this.folder, 'home'); }
  private get project() { return join(this.folder, this.projects[0]); }

  command(args: string[], input?: string) {
    const result = Bun.spawnSync({
      cmd: [this.binary, ...args], cwd: this.project,
      env: { ...process.env, HOME: this.home, HBOARD_TRACE: undefined, HBOARD_URL: this.origin,
        HBOARD_PROJECT: 'default', HBOARD_TOKEN: this.roleToken || undefined },
      stdin: input ? new TextEncoder().encode(input) : 'ignore', stdout: 'pipe', stderr: 'pipe',
    });
    assert.equal(result.exitCode, 0, 'Fixture CLI failed: ' + args[0]);
    return result.stdout.toString();
  }

  private field(output: string, name: string) {
    const prefix = name + ': ';
    const line = output.split('\n').find(value => value.startsWith(prefix));
    assert(line, 'Fixture CLI did not return ' + name);
    return line.slice(prefix.length).trim();
  }

  async start() {
    this.origin = '';
    await writeFile(join(this.folder, 'daemon-address.log'), '');
    // Questions use experimental tools (ask, answer_question, pass_up).
    const experimental = questionPlan[this.name] ? { HBOARD_EXPERIMENTAL: '1' } : {};
    await writeFile(join(this.folder, 'daemon.log'), '');
    this.daemon = Bun.spawn([this.binary, 'daemon'], {
      cwd: this.project, env: { ...process.env, ...experimental, HOME: this.home, HBOARD_APP_DIR: process.env.HBOARD_APP_DIR || join(app, 'dist') },
      stdout: Bun.file(join(this.folder, 'daemon-address.log')), stderr: Bun.file(join(this.folder, 'daemon.log')),
    });
    for (let attempt = 0; attempt < 100; attempt++) {
      const output = await readFile(join(this.folder, 'daemon-address.log'), 'utf8');
      const address = /^listening on (127\.0\.0\.1:\d+)$/m.exec(output)?.[1];
      if (address) {
        this.origin = 'http://' + address;
        break;
      }
      if (this.daemon.exitCode !== null) {
        throw new Error('Fixture daemon stopped during startup (' + this.name + '): ' +
          await Bun.file(join(this.folder, 'daemon.log')).text());
      }
      await Bun.sleep(50);
    }
    assert(/^http:\/\/127\.0\.0\.1:\d+$/.test(this.origin), 'Fixture daemon did not announce a loopback address: ' +
      this.origin + ' ' + await Bun.file(join(this.folder, 'daemon.log')).text());
    this.secret = (await Bun.file(join(this.home, '.hboard/ui-secret')).text()).trim();
    if (process.env.HBOARD_E2E_TRACE === '1') {
      console.log(JSON.stringify({ daemonPid: this.daemon.pid, port: Number(new URL(this.origin).port) }));
    }
  }

  async failureLog() {
    return {
      exitCode: this.daemon?.exitCode,
      signalCode: this.daemon?.signalCode,
      log: (await readFile(join(this.folder, 'daemon.log'), 'utf8').catch(() => '')).trim().split('\n').slice(-14),
    };
  }

  async stop() {
    if (!this.daemon) return;
    const daemon = this.daemon;
    this.daemon = undefined;
    if (daemon.exitCode === null) daemon.kill();
    const timer = setTimeout(() => daemon.kill('SIGKILL'), 5000);
    try {
      await daemon.exited;
      try {
        process.kill(daemon.pid, 0);
        assert.fail('Fixture daemon leaked');
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== 'ESRCH') throw error;
      }
    } finally {
      clearTimeout(timer);
    }
  }

  private async json(path: string, body?: object, token?: string, project = 'default') {
    const response = await fetch(new URL(path, this.origin), {
      headers: {
        ...(token ? { Authorization: 'Bearer ' + token, 'X-HBoard-Project': project } : { Cookie: 'hboard_ui=' + this.secret }),
        ...(body && { Origin: this.origin, 'Content-Type': 'application/json',
          'Idempotency-Key': 'world-' + ++this.sequence }),
      },
      ...(body && { method: 'POST', body: JSON.stringify(body) }),
      signal: AbortSignal.timeout(8000),
    });
    const payload = await response.json();
    if (process.env.HBOARD_E2E_TRACE === '1') {
      console.log(JSON.stringify({ fixtureMethod: body ? 'POST' : 'GET', status: response.status }));
    }
    assert(response.ok && payload.ok !== false,
      `Fixture request ${path.split('?')[0]} returned ${response.status} ${payload.error?.code ?? ''}`);
    return payload;
  }

  owner(path: string, body?: object) { return this.json(path, body); }

  async agent(name: string, args: object) {
    const reply = await this.json('/v1/call/' + name, { session_id: this.session, ...args }, this.roleToken);
    return reply.result;
  }

  pairLink(label: string) {
    const url = new URL(this.field(this.command(['pair', '--no-qr', '--label', label]), 'open on the other device'));
    assert(url.origin === this.origin && url.pathname === '/pair', 'Fixture pairing origin or path did not match');
    return url.href;
  }

  async submitRecord(recordId: string, evidence: string) {
    const { step_id } = await this.agent('claim_next', { record_id: recordId });
    assert(typeof step_id === 'string', 'Fixture claim returned no step');
    await this.agent('submit', { step_id, commit: this.commit, evidence });
    return step_id;
  }

  async joinRole(role: string, team: string, project = 'default', machine = 'world-' + role,
    { domain, model = 'gpt-test' }: { domain?: string; model?: string } = {}) {
    const token = this.field(this.command(['token', 'create', '--role', role, '--machine',
      machine, '--project', project, ...(domain ? ['--domain', domain] : [])]), 'token');
    const { session_id } = (await this.json('/v1/call/join', {
      harness: 'ui-world-review', model, role, team,
      ...(domain ? { domains: [domain] } : {}),
    }, token, project)).result;
    return async (name: string, args: object) =>
      (await this.json('/v1/call/' + name, { session_id, ...args }, token, project)).result;
  }

  async reviewer() {
    const call = await this.joinRole('reviewer', 'implementation');
    return (step_id: string, note: string) => call('verify', { step_id, decision: 'blocked', note });
  }

  async proposeSharedPersona() {
    const { result } = await this.owner('/v1/documents?project=org', {
      kind: 'persona', body: 'Ada reviews releases.',
      fields: { name: 'Ada', goals: ['Review releases'], frustrations: [], context: 'Release team', priority: 'primary' },
    });
    const id = String(result.record_id);
    const critic = await this.joinRole('critic', 'design', 'org');
    const { step_id } = await critic('claim_next', { record_id: id });
    assert(step_id, 'Shared persona was not claimed for review');
    await critic('verify', { step_id, decision: 'accept', note: 'Checked the persona.' });
    const { approvals } = await this.owner('/v1/needs-you?project=org');
    const approval = approvals.find(item => item.record?.id === id);
    assert(approval, 'Missing owner gate for the shared persona');
    return { id, approval };
  }

  // A milestone proposal reviewed by the challenger, so the owner's gate is open and carries `pm_diff` (WO-27).
  async proposePlanningChange() {
    const { result } = await this.owner('/v1/records?project=default', {
      kind: 'milestone', workflow: 'roadmap-change', title: 'Layout checkpoint', criterion: '2026-12-14',
    });
    const id = String(result.record_id);
    const challenger = await this.joinRole('challenger', 'planning');
    const { step_id } = await challenger('claim_next', { record_id: id });
    assert(step_id, 'Planning proposal was not claimed for review');
    await challenger('verify', { step_id, decision: 'accept', note: 'Checked the proposal.' });
    const { approvals } = await this.owner('/v1/needs-you?project=default');
    const approval = approvals.find((item: Approval) => item.record?.id === id);
    assert(approval?.pm_diff, 'The planning gate carries no pm_diff');
    return { id, approval: approval as Approval };
  }

  private async seedQuestions(spare: string[]) {
    const plan = questionPlan[this.name];
    if (!plan) return;
    const [passed, open] = plan;
    assert(spare.length >= passed + open, 'The fixture has too few unclaimed records for its questions');
    const corpus = this.name === 'hostile' || this.name === 'hostile-all' ? hostile
      : this.name === 'multilingual' ? multilingual : [];
    const coordinate = await this.joinRole('coordinator', 'implementation');
    for (let k = 0; k < passed + open; k++) {
      // Each question gets its own builder session: one session hits the claim limit (harness_limit).
      const builder = await this.joinRole('builder', 'implementation', 'default', 'world-question-' + k);
      const { step_id } = await builder('claim_next', { record_id: spare[k] });
      assert(typeof step_id === 'string', 'Fixture claim returned no step for a question');
      const question = corpus.length ? `${k + 1} ${corpus[k % corpus.length]}` : `Question ${k + 1}: which file should change?`;
      const { question_id } = await builder('ask', { step_id, question });
      assert(typeof question_id === 'string', 'Fixture ask returned no question id');
      if (k < passed) await coordinate('pass_up', { question_id, note: 'Passing this to the person.' });
    }
  }

  async seed() {
    const [size, approvals, holds] = worlds[this.name];
    if (size === 0) return;
    this.roleToken = this.field(this.command(['token', 'create', '--role', 'builder', '--machine', 'world', '--project', 'default']), 'token');
    const envelope = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call',
      params: { name: 'join', arguments: { harness: 'ui-world', model: 'claude-sonnet', role: 'builder', team: 'implementation' } } });
    const reply = JSON.parse(this.command(['mcp'], envelope + '\n'));
    const detail = reply.result?.content?.[0]?.text;
    assert(!reply.result?.isError && detail, 'The fixture could not join through the MCP shim');
    this.session = JSON.parse(detail).session_id;
    if (this.name === 'hostile' || this.name === 'hostile-all' || this.name === 'multilingual') {
      const corpus = this.name === 'multilingual' ? multilingual : hostile;
      const machine = this.name === 'multilingual' ? 'multilingual-machine' : 'hostile-machine';
      const token = this.field(this.command(['token', 'create', '--role', 'reviewer', '--machine', machine, '--project', 'default']), 'token');
      await this.json('/v1/call/join', {
        harness: corpus[0], model: corpus[1], role: 'reviewer', team: 'product', model_family: 'fixture-family',
      }, token);
    }
    if (this.name === 'crowded') {
      for (let i = 0; i < 5; i++) {
        const token = this.field(this.command(['token', 'create', '--role', 'builder', '--machine', 'crowd-' + i, '--project', 'default']), 'token');
        await this.json('/v1/call/join', {
          harness: 'ui-world', model: 'claude-sonnet', role: 'builder', team: 'implementation',
        }, token);
      }
      this.command(['token', 'create', '--role', 'planner', '--machine', 'crowd-revoked', '--project', 'default']);
      this.command(['token', 'revoke', '--role', 'planner', '--machine', 'crowd-revoked']);
    }
    const git = Bun.spawnSync(['git', '-C', this.project, 'rev-parse', 'HEAD']);
    assert.equal(git.exitCode, 0);
    this.commit = git.stdout.toString().trim();

    const review = this.name === 'overnight' ? await this.reviewer() : undefined;
    const soloReviewer = this.name === 'solo-day' ? await this.joinRole('reviewer', 'implementation') : undefined;
    const ids: string[] = [];
    const corpus = this.name === 'hostile' || this.name === 'hostile-all' ? hostile
      : this.name === 'multilingual' ? multilingual : [];
    for (let i = 0; i < size; i++) {
      const title = corpus.length ? `${i + 1} ${corpus[i % corpus.length]}` : `World record ${i + 1}`;
      const criterion = corpus.length ? corpus[(i + 1) % corpus.length] : 'The world verification passes';
      const workflow = i < holds ? 'world-gate' : soloReviewer && i < holds + approvals ? 'world-verified-gate' : 'world-review';
      const id = i === 0
        ? this.field(this.command(['file', '--title', title, '--criterion', criterion, '--workflow', workflow, '--project', 'default']), 'record')
        : (await this.owner('/v1/records', { title, criterion, workflow })).result.record_id;
      ids.push(id);
      if (i >= holds + approvals + (this.name === 'overnight' ? 3 : 0)) continue;
      const { step_id } = await this.agent('claim_next', { record_id: id });
      assert(typeof step_id === 'string', 'Fixture claim returned no step');
      if (i < holds || i >= holds + approvals) {
        await this.agent('submit', { step_id, commit: this.commit, evidence: criterion });
        if (i < holds) {
          const pending: Approval[] = (await this.owner('/v1/needs-you')).approvals;
          const gate = pending.find(row => row.record?.id === id);
          assert(gate, 'The fixture gate did not open');
          await this.owner('/v1/approvals/' + encodeURIComponent(gate.id) + '/decide', {
            decision: 'decline', summary_hash: gate.summary_hash, note: criterion,
          });
        } else {
          assert(review, 'The fixture needs an independent reviewer');
          await review(step_id, 'Waiting for replay evidence');
        }
      } else if (soloReviewer) {
        await this.agent('submit', { step_id, commit: this.commit, evidence: 'Test evidence: fixture verification passed (exit code 0)' });
        const verification = await soloReviewer('claim_next', { record_id: id });
        assert(typeof verification.step_id === 'string', 'Fixture verifier claim returned no step');
        await soloReviewer('verify', { step_id: verification.step_id, decision: 'accept', note: 'Checked the fixture submission.' });
      } else {
        const summary = corpus.length ? corpus[i % corpus.length] : `Review evidence for record ${i + 1}`;
        await this.agent('request_approval', { step_id, summary });
      }
    }
    const board = await this.owner('/v1/board');
    const inbox = await this.owner('/v1/needs-you');
    assert.equal(board.records.length, size);
    assert.equal(inbox.approvals.length, approvals);
    assert.equal(inbox.holds.length, holds);
    if (this.name === 'overnight') assert.equal(inbox.needs_check.length, 3);
    await this.seedQuestions(ids.slice(holds + approvals + (this.name === 'overnight' ? 3 : 0)));
    for (const project of this.projects.filter(name => name !== 'default' && name !== 'Broken' && name !== 'alpha')) {
      const title = this.name === 'hostile-all'
        ? `Board ${hostile[this.projects.indexOf(project) % hostile.length]}`
        : 'Board for ' + project;
      await this.owner('/v1/records?project=' + encodeURIComponent(project),
        { title, criterion: 'Select the project', workflow: 'world-review' });
    }
    console.log(JSON.stringify({ world: this.name, records: size, approvals, holds,
      needsCheck: inbox.needs_check.length, projects: (await this.owner('/v1/status')).projects.map(p => p.name) }));
  }
}

export async function withWorld<T>(name: WorldName, run: (world: World) => Promise<T>, invalidProject = false,
  customSeed?: { configure: (folder: string) => Promise<void> }) {
  const binary = resolve(process.env.HBOARD_BIN || join(root, 'target/debug/hboard'));
  assert(await Bun.file(binary).exists(), 'Build hboard or set HBOARD_BIN before running the checks');
  const work = join(app, '.work');
  await mkdir(work, { recursive: true });
  const folder = await mkdtemp(join(work, 'world-'));
  const projects = name === 'many-projects'
    ? ['default', 'org', 'web', 'scratch', 'team-2', 'Team3', 'équipe', '東京', '2026', 'North', 'Broken']
    : name === 'hostile-all' ? ['default', '<script>canary</script>', '<img onerror="x">']
    : name === 'degraded-all' ? ['default', 'alpha', 'zeta']
    : name === 'org-sharing' ? ['org', 'web'] : ['default'];
  const hasLibrary = name === 'many-projects' || name === 'org-sharing';
  const world = new World(folder, binary, name, projects);
  let cleanup: Promise<void> | undefined;
  const dispose = () => cleanup ??= world.stop().finally(() => world.retainFixture ? undefined : rm(folder, { recursive: true, force: true }));
  const terminate = () => { void dispose().finally(() => process.exit(143)); };
  process.on('SIGTERM', terminate);
  process.on('SIGINT', terminate);
  try {
    await mkdir(join(folder, 'home/.hboard'), { recursive: true });
    const configs = [];
    for (const project of projects) {
      const path = join(folder, project);
      if (project !== 'Broken' || !invalidProject) {
        await cp(join(root, 'examples/hboard'), join(path, '.hboard'), { recursive: true });
        const git = Bun.spawnSync(['git', 'init', '-q', '-b', 'main', path]);
        assert.equal(git.exitCode, 0);
        assert.equal(Bun.spawnSync(['git', '-C', path, '-c', 'user.name=HBoard fixture', '-c',
          'user.email=world@example.invalid', '-c', 'commit.gpgsign=false', 'commit', '-qm', 'Fixture',
          '--allow-empty']).exitCode, 0);
        if (name !== 'links-tags') {
        await writeFile(join(path, '.hboard/workflows/world-review.yaml'),
          'name: world-review\napplies_to: task\nflow:\n  - step: builder.implement\n  - step: reviewer.verify\n    on_reject: builder.implement\n    max_loops: 3\n    on_exhausted: human\n');
        await writeFile(join(path, '.hboard/workflows/world-gate.yaml'),
          'name: world-gate\napplies_to: task\nflow:\n  - step: builder.implement\n  - gate: human.approve\n    then: { status: approved }\n');
        if (name === 'solo-day') await writeFile(join(path, '.hboard/workflows/world-verified-gate.yaml'),
          'name: world-verified-gate\napplies_to: task\nflow:\n  - step: builder.implement\n  - step: reviewer.verify\n    on_reject: builder.implement\n    max_loops: 3\n    on_exhausted: human\n  - gate: human.approve\n    then: { status: approved }\n');
        }
      }
      const roles = fixtureRoles(name);
      const coordinator = questionPlan[name] && project === 'default' ? { coordinator: coordinatorRole } : null;
      if ((roles || coordinator) && project !== 'Broken' && project !== 'alpha') {
        const rolesPath = join(path, '.hboard/roles.yaml');
        const example = Bun.YAML.parse(await readFile(rolesPath, 'utf8')) as { roles: Record<string, unknown> };
        await writeFile(rolesPath, JSON.stringify({ ...example, roles: { ...example.roles, ...roles, ...coordinator } }));
        if (coordinator) {
          // Question escalation must pass both the role and the item's domain grant.
          const domainsPath = join(path, '.hboard/domains.yaml');
          const catalog = Bun.YAML.parse(await readFile(domainsPath, 'utf8')) as {
            default_domain: string; domains: Record<string, { grants: { tools: string[] } }>;
          };
          catalog.domains[catalog.default_domain].grants.tools.push('coordinate');
          await writeFile(domainsPath, JSON.stringify(catalog));
        }
      }
      const dbPath = join(path, 'board.db');
      if (name === 'degraded-all' && project === 'alpha') {
        // Corrupt before start. zeta inherits from alpha so the daemon still boots (WO-26).
        await writeFile(dbPath, 'not a SQLite database');
      }
      configs.push({
        name: project, repo_path: path, trunk: 'main', adapter: 'sqlite', db_path: dbPath,
        ...(project === 'web' && { inherits: [{ from: 'org', kinds: ['persona'] }] }),
        ...(name === 'degraded-all' && project === 'zeta' && { inherits: [{ from: 'alpha', kinds: ['vision'] }] }),
      });
    }
    if (hasLibrary) {
      const library = join(folder, 'home/.hboard/library');
      await mkdir(library);
      await cp(join(root, 'examples/hboard/roles.yaml'), join(library, 'roles.yaml'));
    }
    // JSON is a subset of YAML. Raise the fixture's rate limit so bulk seeding
    // completes without changing the engine's approval limits.
    await writeFile(join(folder, 'home/.hboard/daemon.yaml'), JSON.stringify({
      listen: '127.0.0.1:0', limits: { rate_limit_burst: 2000, rate_limit_rps: 2000 }, projects: configs,
      ...(hasLibrary && { roles_library: 'library' }),
    }));
    await customSeed?.configure(folder);
    await world.start();
    if (!customSeed) await world.seed();
    return await run(world);
  } catch (error) {
    console.error(JSON.stringify({ world: name, daemon: await world.failureLog() }));
    throw error;
  } finally {
    try {
      await dispose();
    } finally {
      process.off('SIGTERM', terminate);
      process.off('SIGINT', terminate);
    }
    if (world.retainFixture) console.log('Retained P0 fixture: ' + folder);
    else await assert.rejects(access(folder), { code: 'ENOENT' }, 'Fixture directory leaked');
  }
}

if (import.meta.main) {
  const name = process.argv[2] as WorldName;
  assert(Object.hasOwn(worlds, name), 'Choose one of: ' + Object.keys(worlds).join(', '));
  if (process.argv[3] === '--invalid-project') {
    assert.equal(name, 'many-projects', 'The invalid-project check needs many-projects');
    await assert.rejects(withWorld(name, async () => {}, true), /E-CFG-010: no roles defined/);
    console.log('Verified that an invalid eighth project prevents daemon startup.');
    process.exit(0);
  }
  await withWorld(name, async world => {
    const board = await world.owner('/v1/board');
    assert.equal(board.records.length, worlds[name][0]);
    console.log('Verified real world: ' + name);
  });
}
