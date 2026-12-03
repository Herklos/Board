export function relativeAge(timestamp: string, now: () => number = Date.now): string {
  const elapsed = now() - Date.parse(timestamp);
  if (!Number.isFinite(elapsed)) return '';
  const minutes = Math.max(0, Math.floor(elapsed / 60_000));
  if (minutes === 0) return 'Just now';
  if (minutes < 60) return minutes + ' min ago';
  if (minutes < 24 * 60) return Math.floor(minutes / 60) + ' h ago';
  return Math.floor(minutes / (24 * 60)) + ' d ago';
}

/** Epoch seconds, epoch milliseconds, numeric strings, and RFC 3339. */
export function parseInstant(value: unknown): number | null {
  if (typeof value === 'number' && Number.isFinite(value)) return epochMillis(value);
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  if (trimmed === '') return null;
  if (/^-?\d+(\.\d+)?$/.test(trimmed)) {
    const numeric = Number(trimmed);
    return Number.isFinite(numeric) ? epochMillis(numeric) : null;
  }
  const parsed = Date.parse(trimmed);
  return Number.isFinite(parsed) ? parsed : null;
}

function epochMillis(value: number): number {
  return Math.abs(value) < 1e11 ? value * 1000 : value;
}

export function shownTime(value: unknown, now: number = Date.now()): string {
  const instant = parseInstant(value);
  if (instant === null) return 'unknown';
  const date = new Date(instant);
  return Number.isNaN(date.getTime()) ? 'unknown' : relativeAge(date.toISOString(), () => now);
}

export function formatUptime(value: unknown, now: number = Date.now()): string {
  const instant = parseInstant(value);
  if (instant === null) return 'unknown';
  const minutes = Math.max(0, Math.floor((now - instant) / 60_000));
  if (minutes < 1) return 'Just started';
  if (minutes < 60) return minutes + ' min';
  const hours = Math.floor(minutes / 60);
  if (hours < 48) return hours + ' h';
  return Math.floor(hours / 24) + ' d';
}
