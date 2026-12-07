import { expect, test } from 'bun:test';
import { finishPoll, startPolling } from '../ui/polling';

test('polling preserves the first failed check time until the daemon responds', () => {
  const live = finishPoll(startPolling(0), 100, 4);
  const failed = finishPoll(live, 3_200, null);
  const stillFailed = finishPoll(failed, failed.nextPoll, null);
  expect(stillFailed.unreachableSince).toBe(3_200);
  expect(stillFailed.lastSuccess).toBe(100);
  expect(stillFailed.cursor).toBe(4);
  const recovered = finishPoll(stillFailed, stillFailed.nextPoll, 4);
  expect(recovered.unreachableSince).toBeNull();
  expect(recovered.lastSuccess).toBe(stillFailed.nextPoll);
  expect(recovered.revision).toBe(live.revision);
});
