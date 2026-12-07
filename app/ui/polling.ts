export interface PollState {
  cursor: number;
  startedAt: number;
  lastSuccess: number | null;
  unreachableSince: number | null;
  nextPoll: number;
  delay: number;
  revision: number;
}

export const pollInterval = 3_000;
export const pollJitterMs = 300;
const maxDelay = 60_000;

// Foreground gap is 3s plus at most 300ms. Failure keeps doubling from the
// base interval, without jitter, and the hidden tab does not run this clock.
export function foregroundDelay(random: () => number = Math.random): number {
  const unit = Math.min(1, Math.max(0, random()));
  return pollInterval + Math.min(pollJitterMs, Math.floor(unit * (pollJitterMs + 1)));
}

export function startPolling(now: number): PollState {
  return { cursor: 0, startedAt: now, lastSuccess: null, unreachableSince: null, nextPoll: now, delay: pollInterval, revision: 0 };
}

export function finishPoll(
  state: PollState, now: number, cursor: number | null, random: () => number = Math.random,
): PollState {
  if (cursor === null) {
    const delay = Math.min(maxDelay, 2 * state.delay);
    return { ...state, unreachableSince: state.unreachableSince ?? now, delay, nextPoll: now + delay };
  }
  return {
    startedAt: state.startedAt,
    cursor: Math.max(cursor, state.cursor),
    lastSuccess: now,
    unreachableSince: null,
    nextPoll: now + foregroundDelay(random),
    delay: pollInterval,
    revision: state.revision + (cursor > state.cursor ? 1 : 0),
  };
}

export function pollHealth(state: PollState, now: number) {
  const age = state.lastSuccess === null ? Infinity : now - state.lastSuccess;
  return { live: age < 15_000, stale: now - (state.lastSuccess ?? state.startedAt) >= 30_000 };
}
