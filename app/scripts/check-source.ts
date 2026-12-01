import { readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';

const source = process.argv[2];
const names = await readdir(source, { withFileTypes: true });
for (const file of names.filter(entry => entry.isFile() && /\.(ts|contract)$/.test(entry.name))) {
  const contents = await readFile(join(source, file.name), 'utf8');
  if (/\b(?:localStorage|sessionStorage|document\s*\.\s*cookie)\b/.test(contents)) {
    throw new Error('Forbidden session storage in ' + file.name);
  }
}

const forma = await readFile(join(source, 'app.forma'), 'utf8');
const colors = new Map(Array.from(forma.matchAll(/^\s*([\w-]+) = #([a-f0-9]{6})\b/gim), match => [match[1], match[2]]));
const pairs = [
  ['ink', 'ground', 4.5], ['ink', 'surface', 4.5], ['surface', 'ink', 4.5],
  ['ink-2', 'ground', 4.5], ['ink-2', 'surface', 4.5], ['ink-3', 'surface', 4.5],
  ['muted', 'ground', 4.5], ['accent-ink', 'ground', 4.5], ['accent-ink', 'surface', 4.5],
  ['accent-ink', 'accent-wash', 4.5], ['accent', 'ground', 3],
  ['danger', 'surface', 4.5], ['danger', 'red-wash', 4.5], ['red-ink', 'red-wash', 4.5],
  ['amber', 'amber-wash', 4.5], ['amber-ink', 'amber-wash', 4.5],
  ['control-edge', 'surface', 3], ['control-edge', 'ground', 3],
] as const;
function luminance(token: string): number {
  const color = colors.get(token);
  if (!color) throw new Error('Missing color ' + token);
  const channel = (offset: number) => {
    const s = Number.parseInt(color.slice(offset, offset + 2), 16) / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4);
}
for (const [ink, surface, minimum] of pairs) {
  const [a, b] = [luminance(ink), luminance(surface)];
  const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  if (ratio < minimum) throw new Error(`${ink} on ${surface}: ${ratio.toFixed(2)} requires ${minimum}`);
}
console.log(`Matched WCAG contrast for ${pairs.length} token pairs.`);
