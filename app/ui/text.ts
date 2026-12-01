export type JsonObject = Record<string, unknown>;

export function asObject(value: unknown): JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? value as JsonObject : {};
}

export function parseObject(value: string | null | undefined): JsonObject {
  if (!value) return {};
  try {
    return asObject(JSON.parse(value));
  } catch {
    return {};
  }
}

export function sanitizeText(value: string): string {
  const clean = value.replace(/[\u061c\u180e\u200b\u200c\u200e\u200f\u202a-\u202e\u2060-\u2069\ufeff]/g, '');
  return clean.replace(
    /(\p{Extended_Pictographic}[\ufe0e\ufe0f]?\p{Emoji_Modifier}?\u200d(?=\p{Extended_Pictographic}))|\u200d/gu,
    (_match, emojiJoiner?: string) => emojiJoiner ?? '',
  );
}
