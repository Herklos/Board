import { inheritedBy } from './inheritance';
import type { ApiResult } from './api';
import { displayText as text, readOk, readProblem } from './roadmap';
import { asObject, sanitizeText, type JsonObject } from './text';

const kinds = [
  ['vision', 'Vision'],
  ['decision', 'Decisions'],
  ['persona', 'Personas'],
  ['design', 'Design'],
  ['experience', 'Experience'],
] as const;

export const documentTemplates: Record<string, JsonObject> = {
  vision: { statement: '', principles: [], non_goals: [] },
  decision: { title: '', context: '', decision: '', consequences: [] },
  persona: { name: '', goals: [], frustrations: [], context: '', priority: '' },
  design: {
    title: '', principles: [], components_notes: [],
    tokens: {
      color: {
        light: { background: '#ffffff', surface: '#f4f4f5', text: '#111111', accent: '#1d4ed8', danger: '#b91c1c' },
        dark: { background: '#111111', surface: '#1c1c1f', text: '#f5f5f5', accent: '#93c5fd', danger: '#fca5a5' },
      },
      type: { scale: { body: 16, title: 24 } }, space: { md: 12 }, radius: { sm: 8 }, elevation: {}, motion: {},
    },
  },
  experience: { journey: '', steps: [], states: { empty: '', error: '', loading: '' }, copy_rules: [] },
};

export function presentDocuments(reply?: ApiResult<unknown>) {
  const state = reply && !reply.ok ? readProblem(reply) : readOk;
  const listed = reply?.ok ? asObject(reply.data).documents : [];
  const groups = new Map<string, { id: string; title: string; status: string }[]>();
  for (const item of Array.isArray(listed) ? listed : []) {
    const row = asObject(item);
    const kind = text(row.kind);
    const id = text(row.id);
    const group = groups.get(kind) ?? [];
    group.push({ id, title: text(row.title) || id, status: text(row.status) });
    groups.set(kind, group);
  }
  return {
    ...state,
    groups: kinds.map(([id, label]) => ({ id, label, rows: groups.get(id) ?? [] })),
    empty: groups.size === 0,
  };
}

export function presentDocument(document?: ApiResult<unknown>, history?: ApiResult<unknown>, editing = false, impact?: unknown) {
  const body = document?.ok ? asObject(document.data) : {};
  const fields = asObject(body.fields);
  const id = text(body.id);
  const kind = text(body.kind);
  const approved = typeof body.revision_id === 'string' && body.revision_id !== '';
  const immutable = kind === 'decision' && approved;
  const listed = history?.ok ? asObject(history.data).revisions : [];
  const rawBody = typeof body.body === 'string' ? body.body : '';
  const fieldsJson = JSON.stringify(fields, null, 2);
  const revisions = (Array.isArray(listed) ? listed : []).map(item => {
    const row = asObject(item);
    return { id: text(row.revision_id), when: text(row.created_at), author: text(row.author), diff: text(row.diff) };
  }).reverse();
  const state = document && !document.ok ? readProblem(document) : readOk;
  return {
    ...state,
    unauthorized: state.unauthorized || Boolean(history && !history.ok && readProblem(history).unauthorized),
    id, kind, approved, immutable, impact: inheritedBy(impact), status: text(body.status),
    title: text(fields.title) || text(fields.name) || text(fields.statement) || id,
    body: editing ? rawBody : text(rawBody), fields: editing ? fieldsJson : text(fieldsJson),
    historyError: history && !history.ok ? text(history.error.rule) || 'Could not load revision history.' : '',
    revisions,
  };
}

const hex = /^#[0-9a-f]{6}$/i;
const clampSize = (value: unknown, fallback: number, min: number, max: number) =>
  typeof value === 'number' && Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback;

// One token object as the preview needs it. The look is data: colours must be six-digit hex and the
// family a local font name. No CSS functions or URLs are accepted, so a proposal cannot reach the page.
function tokenSet(value: unknown, title: string) {
  const tokens = asObject(value);
  const palettes = asObject(tokens.color);
  const type = asObject(tokens.type);
  const scale = asObject(type.scale);
  const modes = ['light', 'dark'].flatMap(id => {
    const palette = asObject(palettes[id]);
    const colors = Object.entries(palette)
      .filter((entry): entry is [string, string] => typeof entry[1] === 'string' && hex.test(entry[1]))
      .map(([name, value]) => ({ name: text(name), value }));
    const color = (name: string) => colors.find(item => item.name === name)?.value ?? '';
    const background = color('background');
    const ink = color('text');
    const surface = color('surface');
    const accent = color('accent');
    return background && ink && surface && accent
      ? [{ id, background, ink, surface, accent, colors }]
      : [];
  });
  const family = text(type.family);
  return {
    title,
    family: /^[\p{L}\p{N} _-]{1,80}$/u.test(family) ? '"' + family + '", system-ui' : 'system-ui',
    bodySize: clampSize(scale.body, 16, 12, 24), titleSize: clampSize(scale.title, 24, 16, 36),
    spacing: clampSize(asObject(tokens.space).md, 12, 4, 24),
    radius: clampSize(asObject(tokens.radius).sm, 8, 0, 20),
    elevation: clampSize(asObject(tokens.elevation).raised, 0, 0, 16),
    modes: modes.length === 2 ? modes : [],
  };
}

function flatten(value: unknown, path: string, into: Map<string, string>) {
  const row = asObject(value);
  const keys = Object.keys(row);
  if (typeof value === 'object' && value !== null && !Array.isArray(value) && keys.length > 0) {
    for (const key of keys) flatten(row[key], path ? path + '.' + key : key, into);
  } else {
    into.set(path, typeof value === 'string' ? value : JSON.stringify(value) ?? 'null');
  }
}

const shortText = (value: string) => {
  const clean = sanitizeText(value);
  return [...clean].length > 120 ? [...clean].slice(0, 120).join('') + '…' : clean;
};
const changeLimit = 40;

// A text summary of every token that differs, the previewable ones and the rest.
export function tokenChanges(approved: unknown, proposed: unknown) {
  const before = new Map<string, string>();
  const after = new Map<string, string>();
  flatten(approved, '', before);
  flatten(proposed, '', after);
  const lines = [...new Set([...before.keys(), ...after.keys()])].sort().flatMap(path => {
    const was = before.get(path);
    const now = after.get(path);
    if (was === now) return [];
    const name = shortText(path || 'tokens');
    if (was === undefined) return [name + ': added, ' + shortText(now ?? '')];
    if (now === undefined) return [name + ': removed (was ' + shortText(was) + ')'];
    return [name + ': ' + shortText(was) + ' → ' + shortText(now)];
  });
  const shown = lines.slice(0, changeLimit).map((line, index) => ({ key: 'change:' + index, text: line }));
  return {
    lines: shown,
    summary: lines.length === 0 ? 'The proposed tokens match the approved tokens.'
      : lines.length + (lines.length === 1 ? ' token differs.' : ' tokens differ.'),
    more: lines.length > changeLimit ? (lines.length - changeLimit) + ' more not shown here.' : '',
  };
}

export function presentTheme(reply?: ApiResult<unknown>) {
  const document = presentDocument(reply);
  const body = reply?.ok ? asObject(reply.data) : {};
  const fields = asObject(body.fields);
  const approved = tokenSet(fields.tokens, document.title);
  // `proposed` rides on the document while an unapproved edit is pending or drifted (WO-27). The
  // preview reads it here and sends nothing: a proposal never styles the page, only its own box.
  const proposal = asObject(asObject(body.proposed).fields);
  const hasProposal = document.kind === 'design' && typeof proposal.tokens === 'object' &&
    proposal.tokens !== null && !Array.isArray(proposal.tokens);
  const proposedSet = hasProposal
    ? tokenSet(proposal.tokens, typeof proposal.title === 'string' && proposal.title.trim() ? text(proposal.title) : document.title)
    : undefined;
  const changes = hasProposal ? tokenChanges(fields.tokens, proposal.tokens) : { lines: [], summary: '', more: '' };
  return {
    ok: document.ok, missing: document.missing, unauthorized: document.unauthorized,
    rule: document.rule, next: document.next, id: document.id, title: document.title, status: document.status,
    modes: document.approved && document.kind === 'design' ? approved.modes : [],
    family: approved.family, bodySize: approved.bodySize, titleSize: approved.titleSize,
    spacing: approved.spacing, radius: approved.radius, elevation: approved.elevation,
    proposed: proposedSet ? [proposedSet] : [],
    changes: changes.lines, changesSummary: changes.summary, changesMore: changes.more,
  };
}
