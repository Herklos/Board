import { inheritedBy } from './inheritance';
import type { ApiResult } from './api';
import { displayText as text, readOk, readProblem } from './roadmap';
import { asObject, type JsonObject } from './text';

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

export function presentTheme(reply?: ApiResult<unknown>) {
  const document = presentDocument(reply);
  const fields = reply?.ok ? asObject(asObject(reply.data).fields) : {};
  const tokens = asObject(fields.tokens);
  const palettes = asObject(tokens.color);
  const type = asObject(tokens.type);
  const scale = asObject(type.scale);
  const size = (value: unknown, fallback: number, min: number, max: number) =>
    typeof value === 'number' && Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback;
  const modes = ['light', 'dark'].flatMap(id => {
    const palette = asObject(palettes[id]);
    const colors = Object.entries(palette)
      .filter((entry): entry is [string, string] => typeof entry[1] === 'string' && /^#[0-9a-f]{6}$/i.test(entry[1]))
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
  // Restrict the family to a local font name. No CSS functions or URLs are accepted.
  const family = text(type.family);
  return {
    ok: document.ok, missing: document.missing, unauthorized: document.unauthorized,
    rule: document.rule, next: document.next, id: document.id, title: document.title, status: document.status,
    modes: document.approved && document.kind === 'design' && modes.length === 2 ? modes : [],
    family: /^[\p{L}\p{N} _-]{1,80}$/u.test(family) ? '"' + family + '", system-ui' : 'system-ui',
    bodySize: size(scale.body, 16, 12, 24), titleSize: size(scale.title, 24, 16, 36),
    spacing: size(asObject(tokens.space).md, 12, 4, 24),
    radius: size(asObject(tokens.radius).sm, 8, 0, 20),
    elevation: size(asObject(tokens.elevation).raised, 0, 0, 16),
  };
}
