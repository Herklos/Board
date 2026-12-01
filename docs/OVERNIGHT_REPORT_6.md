# Overnight report 6

| Item | Checkpoint | Result |
|---|---|---|
| W6-1 | `checkpoint/W6-1` | Each `s2_up` process test owns a temporary directory, including the test that copies the installed binary. Cleanup stops the daemon before removing the directory. The verification gate rejects leftover `hboard-s2-bin-*` entries in both `/tmp` and `TMPDIR`. |

## Verification

A full run of `bash scripts/verify.sh` returned
`VERIFY OK 652 tests (default 342 + failpoint 310)`. The unwind regression
test started a real daemon, triggered a panic, and confirmed that the daemon
stopped listening and the fixture directory was removed.

The entry count was measured with `ls /tmp | wc -l`.

| Measurement | Before | After | Difference |
|---|---:|---:|---:|
| Entries in `/tmp` | 455 | 455 | 0 |
| `hboard-s2-bin-*` entries in `/tmp` and `TMPDIR` | 0 | 0 | 0 |

Before the measured run, the gate detected 158 copies from earlier runs in
macOS's separate `TMPDIR`. Those test artifacts were removed before taking
the baseline. Their binary files totaled 5,018,555,936 bytes.
