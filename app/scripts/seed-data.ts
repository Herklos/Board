import assert from 'node:assert/strict';
import { join } from 'node:path';
import type { Approval, Hold } from '../ui/api';

const [binary, demo, address] = process.argv.slice(2);
assert(binary && demo && address, 'Expected a daemon binary, fixture directory and address.');
const origin = new URL(address).origin;
const home = join(demo, 'home');
const secret = (await Bun.file(join(home, '.hboard/ui-secret')).text()).trim();

function command(args: string[], options: { input?: string; token?: string } = {}) {
  const result = Bun.spawnSync({
    cmd: [binary, ...args],
    cwd: join(demo, 'project'),
    env: { ...process.env, HOME: home, HBOARD_TRACE: undefined,
      HBOARD_URL: origin, HBOARD_PROJECT: 'default', HBOARD_TOKEN: options.token },
    stdin: options.input ? new TextEncoder().encode(options.input) : 'ignore',
    stdout: 'pipe', stderr: 'pipe',
  });
  assert.equal(result.exitCode, 0, 'Fixture command failed: ' + args[0]);
  return result.stdout.toString();
}

function value(output: string, label: string) {
  const match = output.split('\n').find(line => line.startsWith(label + ': '));
  assert(match, 'Missing fixture CLI field ' + label);
  return match.slice(label.length + 2).trim();
}

async function owner(path: string, body?: object) {
  const response = await fetch(new URL(path, origin), {
    headers: {
      Cookie: 'hboard_ui=' + secret,
      ...(body && { Origin: origin, 'Content-Type': 'application/json' }),
    },
    ...(body && { method: 'POST', body: JSON.stringify(body) }),
  });
  assert(response.ok, 'Fixture owner request failed: ' + path + ' (' + response.status + ')');
  return response.json();
}

const token = value(command(['token', 'create', '--role', 'builder', '--machine', 'ui-demo']), 'token');
function call(name: string, args: object) {
  const request = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call',
    params: { name, arguments: args } }) + '\n';
  const reply = JSON.parse(command(['mcp'], { input: request, token }));
  const detail = reply.result?.content?.[0]?.text;
  if (reply.result?.isError || typeof detail !== 'string') {
    const code = typeof detail === 'string' && detail.startsWith('{') ? JSON.parse(detail).code : '';
    throw new Error('Fixture MCP call failed: ' + name + (code ? ' (' + code + ')' : ''));
  }
  return JSON.parse(detail);
}

const { session_id } = call('join', {
  harness: 'ui-demo', model: 'claude-sonnet', role: 'builder', team: 'implementation',
});
const reviewerToken = value(command(['token', 'create', '--role', 'reviewer', '--machine', 'ui-demo-reviewer']), 'token');
const reviewerReply = JSON.parse(command(['mcp'], {
  input: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call',
    params: { name: 'join', arguments: { harness: 'ui-demo-review', model: 'gpt-test', role: 'reviewer', team: 'implementation' } } }) + '\n',
  token: reviewerToken,
}));
assert(!reviewerReply.result?.isError && typeof reviewerReply.result?.content?.[0]?.text === 'string',
  'The demo reviewer could not join');
const seen = new Set<string>();
const items: { record: string; approval: string; title: string }[] = [];
const commitProcess = Bun.spawnSync({
  cmd: ['git', '-C', join(demo, 'project'), 'rev-parse', 'HEAD'],
  stdout: 'pipe', stderr: 'pipe',
});
assert.equal(commitProcess.exitCode, 0, 'Fixture Git commit was missing.');
const commit = commitProcess.stdout.toString().trim();
function claimDemo(title: string) {
  const record = value(command([
    'file', '--title', title, '--criterion', '[test] The demo check passes',
    '--kind', 'task', '--workflow', 'ui-demo-review', '--url', origin,
  ]), 'record');
  const { step_id } = call('claim_next', { session_id, record_id: record });
  assert(typeof step_id === 'string' && step_id, 'Fixture claim returned no step');
  return { record, step_id };
}

for (const title of ['Approve the demo item', 'Decline the demo item', 'Release this demo hold', 'Reopen this demo hold']) {
  const { record, step_id } = claimDemo(title);
  call('submit', { session_id, step_id, commit, evidence: 'Test evidence: demo checks passed' });
  const result = await owner('/v1/needs-you') as { approvals: Approval[] };
  const approval = result.approvals.find(row => !seen.has(row.id));
  assert(approval, 'Seeded run did not reach its human gate.');
  seen.add(approval.id);
  if (items.length >= 2) {
    await owner('/v1/approvals/' + encodeURIComponent(approval.id) + '/decide', {
      decision: 'decline', summary_hash: approval.summary_hash, note: 'Fixture hold for UI testing',
    });
  }
  items.push({ record, approval: approval.id, title });
}
const title = 'Review the dated demo item';
const fallbackTitle = 'Confirm the demo review criteria';
const { record, step_id } = claimDemo(title);
const { approval_id } = call('request_approval', { session_id, step_id, summary: fallbackTitle });
items.push({ record, approval: approval_id, title });

const final = await owner('/v1/needs-you') as { approvals: Approval[]; holds: Hold[] };
assert.equal(final.approvals.length, 3);
assert.equal(final.holds.length, 2);
await Bun.write(join(demo, 'fixture.json'), JSON.stringify(items));
console.log('Seeded three pending approvals and two holds through the CLI and MCP shim.');
