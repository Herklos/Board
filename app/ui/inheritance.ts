import { asObject, sanitizeText } from './text';

export function inheritanceRows(value: unknown, nameKey: 'from' | 'project' = 'project') {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item, index) => {
    const row = asObject(item);
    const name = row[nameKey];
    if (typeof name !== 'string' || name === '' || !Array.isArray(row.kinds)) return [];
    const kinds = row.kinds.flatMap(kind => typeof kind === 'string' && kind ? [sanitizeText(kind)] : []);
    if (!kinds.length) return [];
    return [{ key: String(index), project: sanitizeText(name), query: '?project=' + encodeURIComponent(name), kinds: kinds.join(', ') }];
  });
}

export function inheritedBy(value: unknown) {
  return inheritanceRows(value).map(row => row.project + ' (' + row.kinds + ')').join(', ');
}
