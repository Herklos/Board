import { sanitizeText } from './text';

export interface TemplateRole {
  id: string;
  description: string;
  recommended: boolean;
  installed: boolean;
}
export interface TemplateParam {
  name: string;
  description: string;
  required: boolean;
  suggested: string;
}
export interface TemplateWorkflow {
  id: string;
  playableWith: string;
}
export interface TemplateCard {
  id: string;
  title: string;
  summary: string;
  activated: boolean;
  roleCount: string;
  workflowCount: string;
  workflowNames: string;
  roles: TemplateRole[];
  parameters: TemplateParam[];
  workflows: TemplateWorkflow[];
}
export interface TemplatesView {
  ok: boolean;
  rule: string;
  next: string;
  templates: TemplateCard[];
}
export interface TemplateLine { key: string; text: string }
export interface TemplateResult {
  ok: boolean;
  valid: boolean;
  localOnly: boolean;
  code: string;
  rule: string;
  next: string;
  command: string;
  status: string;
  token: string;
  templateId: string;
  more: string;
  lines: TemplateLine[];
  records: TemplateLine[];
}

export interface TemplateKey {
  fingerprint: string;
  key: string;
}

// A network retry of the same request reuses the key. Any other attempt gets a new one.
export function nextTemplateKey(state: TemplateKey, fingerprint: string, reuseNetwork: boolean): TemplateKey {
  if (reuseNetwork && state.fingerprint === fingerprint && state.key !== '') return state;
  return { fingerprint, key: crypto.randomUUID() };
}

const emptyResult = (token: string, templateId: string): TemplateResult => ({
  ok: false, valid: false, localOnly: false, code: '', rule: '', next: '', command: '', status: '',
  token, templateId, more: '', lines: [], records: [],
});

function text(value: unknown) {
  return typeof value === 'string' ? value : '';
}

function stringList(value: unknown) {
  return Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];
}

function rolesBody(spec: string): string | string[] {
  if (spec === 'all' || spec === 'none' || spec === '') return spec === '' ? 'none' : spec;
  return spec.split(',').filter(item => item !== '');
}

function paramsBody(lines: string) {
  const params: Record<string, string> = {};
  for (const line of lines.split('\n')) {
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    params[line.slice(0, eq)] = line.slice(eq + 1);
  }
  return params;
}

function unplayable(id: string, missing: string[], reason: string) {
  const name = sanitizeText(id);
  if (reason === 'independence_same_family') return `${name}: reviewer is in the same model family as the builder`;
  if (reason === 'independence_unassigned') return `${name}: a model family is not assigned, so independence cannot be checked`;
  const names = missing.map(item => sanitizeText(item)).filter(Boolean);
  if (names.includes('reviewer')) return `${name}: reviewer needed so builder can work independently`;
  if (names.length === 0) return '';
  return `${name}: ${names.join(', ')} needed so the selected agents can work independently`;
}

function planLines(plan: Record<string, unknown>): TemplateLine[] {
  const lines: TemplateLine[] = [];
  const writes = Array.isArray(plan.writes) ? plan.writes : [];
  writes.forEach((row, index) => {
    if (!row || typeof row !== 'object') return;
    const entry = row as Record<string, unknown>;
    const action = text(entry.action) || 'keep';
    const path = sanitizeText(text(entry.path));
    if (!path) return;
    const verb = action === 'create' ? 'Create' : action === 'merge' ? 'Merge' : 'Keep';
    lines.push({ key: `write-${index}`, text: `${verb} ${path}` });
  });
  const written = stringList(plan.written);
  written.forEach((path, index) => lines.push({ key: `written-${index}`, text: `Wrote ${sanitizeText(path)}` }));
  const conflicts = Array.isArray(plan.conflicts) ? plan.conflicts : [];
  conflicts.forEach((row, index) => {
    if (!row || typeof row !== 'object') return;
    const entry = row as Record<string, unknown>;
    const name = sanitizeText(text(entry.name) || text(entry.kind));
    const path = sanitizeText(text(entry.path));
    lines.push({ key: `conflict-${index}`, text: `In conflict: ${name}${path ? ` (${path})` : ''}` });
  });
  const blocked = Array.isArray(plan.workflows_not_playable) ? plan.workflows_not_playable : [];
  blocked.forEach((row, index) => {
    if (!row || typeof row !== 'object') return;
    const entry = row as Record<string, unknown>;
    const line = unplayable(text(entry.id), stringList(entry.missing), text(entry.reason));
    if (line) lines.push({ key: `blocked-${index}`, text: line });
  });
  const playable = stringList(plan.workflows_playable);
  if (playable.length) lines.push({ key: 'playable', text: `Playable: ${playable.map(id => sanitizeText(id)).join(', ')}` });
  const added = stringList(plan.roles_added);
  if (added.length) lines.push({ key: 'added', text: `Agents added: ${added.map(id => sanitizeText(id)).join(', ')}` });
  const keptRoles = stringList(plan.roles_kept);
  if (keptRoles.length) lines.push({ key: 'kept-roles', text: `Agents kept: ${keptRoles.map(id => sanitizeText(id)).join(', ')}` });
  return lines;
}

function keptLines(payload: Record<string, unknown>): TemplateLine[] {
  const lines: TemplateLine[] = [];
  stringList(payload.removed).forEach((path, index) => {
    lines.push({ key: `removed-${index}`, text: `Delete ${sanitizeText(path)}` });
  });
  const kept = Array.isArray(payload.kept) ? payload.kept : [];
  kept.forEach((row, index) => {
    if (!row || typeof row !== 'object') return;
    const entry = row as Record<string, unknown>;
    const path = sanitizeText(text(entry.path));
    const reason = sanitizeText(text(entry.reason));
    if (!path) return;
    lines.push({ key: `kept-${index}`, text: `Keep ${path}${reason ? ` (${reason})` : ''}` });
  });
  return lines;
}

async function readPayload(response: Response) {
  try {
    const parsed = await response.json();
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return parsed as Record<string, unknown>;
  } catch {
    // The caller maps this to an invalid response.
  }
  return null;
}

async function postTemplate(project: string, id: string, action: 'preview' | 'activate' | 'deactivate', spec: string, lines: string, key: string, request: typeof fetch) {
  const body = action === 'deactivate' ? {} : { roles: rolesBody(spec), params: paramsBody(lines) };
  try {
    return await request(`/v1/domain-templates/${encodeURIComponent(id)}/${action}?${new URLSearchParams({ project })}`, {
      method: 'POST',
      credentials: 'same-origin',
      cache: 'no-store',
      headers: {
        'Content-Type': 'application/json',
        ...(action === 'preview' ? {} : { 'Idempotency-Key': key }),
      },
      body: JSON.stringify(body),
    });
  } catch {
    return null;
  }
}

function failed(token: string, templateId: string, status: number, code: string): TemplateResult {
  const result = emptyResult(token, templateId);
  result.code = code || (status === 0 ? 'connection_failed' : 'template_failed');
  return result;
}

export async function loadTemplates(project: string, request: typeof fetch = fetch): Promise<TemplatesView> {
  if (!project) return { ok: true, rule: '', next: '', templates: [] };
  let response: Response;
  try {
    response = await request(`/v1/domain-templates?${new URLSearchParams({ project })}`, { credentials: 'same-origin', cache: 'no-store' });
  } catch {
    return { ok: false, rule: 'Could not reach HBoard. Check the connection and try again.', next: '', templates: [] };
  }
  const payload = await readPayload(response);
  if (!response.ok || !payload) {
    return { ok: false, rule: 'Domain templates are unavailable.', next: '', templates: [] };
  }
  const rows = Array.isArray(payload.templates) ? payload.templates : [];
  const templates: TemplateCard[] = [];
  for (const row of rows) {
    if (!row || typeof row !== 'object') continue;
    const entry = row as Record<string, unknown>;
    const id = text(entry.id);
    if (!id) continue;
    const roles = Array.isArray(entry.roles) ? entry.roles.flatMap(role => {
      if (!role || typeof role !== 'object') return [];
      const item = role as Record<string, unknown>;
      const roleId = text(item.id);
      if (!roleId) return [];
      return [{
        id: sanitizeText(roleId),
        description: sanitizeText(text(item.description)),
        recommended: item.recommended === true,
        installed: item.installed === true,
      }];
    }) : [];
    const parameters = Array.isArray(entry.parameters) ? entry.parameters.flatMap(param => {
      if (!param || typeof param !== 'object') return [];
      const item = param as Record<string, unknown>;
      const name = text(item.name);
      if (!name) return [];
      return [{
        name: sanitizeText(name),
        description: sanitizeText(text(item.description)),
        required: item.required === true,
        suggested: sanitizeText(text(item.suggested)),
      }];
    }) : [];
    const workflows = Array.isArray(entry.workflows) ? entry.workflows.flatMap(workflow => {
      if (!workflow || typeof workflow !== 'object') return [];
      const item = workflow as Record<string, unknown>;
      const workflowId = text(item.id);
      if (!workflowId) return [];
      return [{ id: sanitizeText(workflowId), playableWith: stringList(item.playable_with).map(name => sanitizeText(name)).join(', ') }];
    }) : [];
    templates.push({
      id: sanitizeText(id),
      title: sanitizeText(text(entry.title) || id),
      summary: sanitizeText(text(entry.summary)),
      activated: entry.activated === true,
      roleCount: String(roles.length),
      workflowCount: String(workflows.length),
      workflowNames: workflows.map(workflow => workflow.id).join(', '),
      roles, parameters, workflows,
    });
  }
  return { ok: true, rule: '', next: '', templates };
}

export async function runTemplate(project: string, id: string, action: 'preview' | 'activate' | 'deactivate', spec: string, lines: string, token: string, key: string, request: typeof fetch = fetch): Promise<TemplateResult> {
  const response = await postTemplate(project, id, action, spec, lines, key, request);
  if (!response) return failed(token, id, 0, 'connection_failed');
  const payload = await readPayload(response);
  if (!payload) return failed(token, id, response.status, 'invalid_response');
  const error = payload.error && typeof payload.error === 'object' ? payload.error as Record<string, unknown> : {};
  const code = text(error.code);
  if (!response.ok || payload.ok === false) {
    const result = failed(token, id, response.status, code);
    result.localOnly = code === 'local_owner_required' || code === 'wrong_credential';
    const records = stringList(error.open_records).slice(0, 20);
    const count = typeof error.count === 'number' && Number.isFinite(error.count) ? error.count : records.length;
    result.records = records.map(record => ({ key: sanitizeText(record), text: sanitizeText(record) }));
    result.more = count > records.length ? String(count - records.length) : '';
    return result;
  }
  const plan = action === 'deactivate' ? payload : (payload.result && typeof payload.result === 'object' ? payload.result as Record<string, unknown> : payload.plan && typeof payload.plan === 'object' ? payload.plan as Record<string, unknown> : {});
  const result = emptyResult(token, id);
  result.ok = true;
  result.valid = action === 'preview' || action === 'activate';
  result.command = text(payload.restart_command);
  result.status = action === 'activate' ? 'activated' : action === 'deactivate' ? 'removed' : '';
  result.lines = action === 'deactivate' ? keptLines(payload) : planLines(plan as Record<string, unknown>);
  return result;
}
