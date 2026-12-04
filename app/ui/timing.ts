import type { ApiError } from './api';
import { asObject, sanitizeText } from './text';

// The six editable keys of docs/SETTINGS_UI_CONTRACT.md, in the order the page lists them. The copy is
// the app's; the daemon sends each key's value, source, unit, range and running value.
const keys = [
  ['lease_build_minutes', 'Build lease', 'How long a builder step stays leased.', 'Applies at restart to new builder leases.', 10_080],
  ['lease_review_minutes', 'Review lease', 'How long a reviewer step stays leased.', 'Applies at restart to new review leases.', 10_080],
  ['inactivity_minutes', 'Inactivity', 'A leased step with no activity for this long moves to Needs check.', 'Applies at restart to the inactivity sweeper.', 10_080],
  ['max_leased_per_harness', 'Leases per harness', 'Most steps one harness may hold leased at once.', 'Applies at restart to the next claim check.', 100],
  ['approval_reminder_hours', 'Approval reminder', 'How long a pending approval may wait before it counts as overdue.', 'Applies at restart to approval reminder ordering.', 8_760],
  ['device_idle_days', 'Idle device', 'A paired device unused for this long has its session expire.', 'Applies at restart to device session expiry.', 365],
] as const;

export interface TimingRow {
  key: string;
  label: string;
  help: string;
  unit: string;
  value: number;
  min: number;
  max: number;
  source: string;
  sourceLabel: string;
  editable: boolean;
  running: number;
  restartRequired: boolean;
  note: string;
  original: string;
  draft: string;
  changed: boolean;
  invalid: string;
}

const text = (value: unknown) => typeof value === 'string' ? sanitizeText(value) : '';
const whole = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value);
const sources: Record<string, string> = { app: 'Set in app', file: 'File', default: 'Default' };

export function presentTiming(body: unknown) {
  const timing = asObject(body);
  const known = new Set<string>(keys.map(([key]) => key));
  const extra = Object.keys(timing).filter(key => !known.has(key)).sort();
  const seen = new Set<string>();
  const rows = [...keys.map(([key, label, help, note, max]) => ({ key, label, help, note, max: max as number, known: true })),
    ...extra.map(key => ({ key, label: text(key) || 'Unnamed setting', help: '', note: '', max: 0, known: false }))]
    .flatMap(({ key, label, help, note, max, known: listed }) => {
      const entry = asObject(timing[key]);
      if (!whole(entry.value)) return [];
      const shown = listed ? key : label;
      if (seen.has(shown)) return [];
      seen.add(shown);
      const unit = text(entry.unit);
      const source = text(entry.source);
      const low = whole(entry.min) ? entry.min : 1;
      const high = whole(entry.max) ? entry.max : max;
      const running = whole(entry.running_value) ? entry.running_value : entry.value;
      // Only the six listed keys can be edited, whatever else the daemon marks editable.
      const editable = listed && entry.editable === true && high >= low;
      return [{
        key: listed ? key : label, label, help, unit, value: entry.value, min: low, max: high,
        source, sourceLabel: sources[source] ?? (source || 'Unknown source'),
        editable, running, restartRequired: entry.restart_required === true,
        note: listed ? note : 'Read only.',
        original: String(entry.value), draft: String(entry.value), changed: false, invalid: '',
      } satisfies TimingRow];
    });
  return rows;
}

// The daemon refuses with a code and the setting's name and no sentence of its own, so the page words it.
export function timingRefusal(error: ApiError): { rule: string; next: string } {
  const row = keys.find(([key]) => key === error.key);
  const name = row ? row[1] : error.key ? sanitizeText(error.key) : 'This setting';
  const copy: Record<string, [string, string]> = {
    setting_range: [name + ' is outside its allowed range.',
      row ? 'Use a whole number from 1 to ' + row[4].toLocaleString('en-US') + '.' : 'Use a whole number in its range.'],
    setting_type: [name + ' needs a whole number.', 'Remove any text or decimals and save again.'],
    setting_not_editable: [name + ' cannot be changed here.', 'It stays in the daemon file.'],
    invalid_settings_object: ['There was nothing to save.', 'Change a value and save again.'],
    bad_idempotency_key: ['The app could not label this save.', 'Reload the page and try again.'],
    idempotency_conflict: ['This save was already used for different values.', 'Review the values and save again.'],
  };
  const known = copy[error.code];
  if (known) return { rule: known[0], next: known[1] };
  return { rule: error.rule || 'The timing settings could not be saved.', next: error.next };
}
