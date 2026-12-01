export function relativeAge(timestamp: string, now: () => number = Date.now): string {
  const elapsed = now() - Date.parse(timestamp);
  if (!Number.isFinite(elapsed)) return '';
  const minutes = Math.max(0, Math.floor(elapsed / 60_000));
  if (minutes === 0) return 'Just now';
  if (minutes < 60) return minutes + ' min ago';
  if (minutes < 24 * 60) return Math.floor(minutes / 60) + ' h ago';
  return Math.floor(minutes / (24 * 60)) + ' d ago';
}
