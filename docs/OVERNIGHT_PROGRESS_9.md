# Work order 9 progress

Base `0277c16c5fd0249c18d151f059cbf1b3186fa9fd`.
Start UTC 2026-12-02T09:33:35Z.

W9-1 checks the policy on the native forms and their refusal response. The pairing link must keep its code out of the referrer.

Baseline gate passed with 684 tests (359 default, 325 failpoint), fmt clean, and no Clippy warnings.

- 2026-12-02T09:37:14Z W9-1 (`checkpoint/W9-1`). The HTTP regression failed on all four old headers. Chrome changed from 403 `foreign_origin` with a null origin to 303 with the same origin. The test passed three times after the fix.

- 2026-12-02T09:45:49Z W9-2 (`checkpoint/W9-2`). Added the 500/5,000-approval measurements, streamlined response serialization, constrained legacy forms, updated the temp marker check, exercised 1,000 sockets, and removed the two largest fixture leaks. The existing app fixture cleanup is larger than this item permits.

- 2026-12-02T09:49:24Z W9-3 (`checkpoint/W9-3`). Removed the completed work order 7 material and closed finding F-002. F-001 and the work order 2 operating rules remain. DN-36 records the cleanup.

- 2026-12-02T09:53:08Z Report (`checkpoint/end-9`). Replayed the Rust and browser checks at the pushed item revision, then recorded the outputs and remaining limits.
