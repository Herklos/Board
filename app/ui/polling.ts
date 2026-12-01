export interface PollState {
  cursor: number;
  startedAt: number;
  lastSuccess: number | null;
  nextPoll: number;
  delay: number;
  revision: number;
}

export const pollInterval = 5_000;
const maxDelay = 60_000;

export function startPolling(now: number): PollState {
  return { cursor: 0, startedAt: now, lastSuccess: null, nextPoll: now, delay: pollInterval, revision: 0 };
}

export function finishPoll(state: PollState, now: number, cursor: number | null): PollState {
  if (cursor === null) {
    const delay = Math.min(maxDelay, 2 * state.delay);
    return { ...state, delay, nextPoll: now + delay };
  }
  return {
    startedAt: state.startedAt,
    cursor: Math.max(cursor, state.cursor),
    lastSuccess: now,
    nextPoll: now + pollInterval,
    delay: pollInterval,
    revision: state.revision + (cursor > state.cursor ? 1 : 0),
  };
}

export function pollHealth(state: PollState, now: number) {
  const age = state.lastSuccess === null ? Infinity : now - state.lastSuccess;
  return { live: age < 15_000, stale: now - (state.lastSuccess ?? state.startedAt) >= 30_000 };
}
