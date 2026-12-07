# DN-UI-01: Confirm approval after reviewing the item

Status: Accepted

An approval can advance the workflow. The first activation of **Approve** opens an inline confirmation identifying the item and its consequence. Focus moves to **Cancel**; either Cancel or Escape dismisses the confirmation and returns focus to Approve. Only **Confirm approval** submits a decision.

The confirmation is tied to the selected item and the displayed summary hash. A refreshed summary requires a new confirmation. The daemon still checks the hash on submission, including changes the UI has not yet received.

The detail uses the existing record read for the criterion and any stored spec text, and shows the proposal diff when available. Evidence, prose and diffs are displayed as untrusted text.
