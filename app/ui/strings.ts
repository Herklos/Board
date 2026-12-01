import type { ApiError } from './api';

export const strings = {
  brand: 'HBoard',
  signIn: 'Sign in',
  signOut: 'Sign out',
  secret: 'UI secret',
  secretHelp: 'On the machine running hboard, the secret is in ~/.hboard/ui-secret. To use another device, run hboard pair on that machine.',
  project: 'Project',
  needsYou: 'Needs you',
  board: 'Board',
  newItem: 'New item',
  devices: 'Devices',
  loading: 'Checking your session…',
  retry: 'Retry',
  unknownSession: 'Could not check your session.',
  record: 'Record',
  allStatuses: 'All statuses',
  statusFilter: 'Status',
  boardEmpty: 'No records yet.',
  boardFailed: 'Could not load the Board.',
  recordFailed: 'Could not load this item.',
  recordMissing: 'This item was not found.',
  backToBoard: 'Back to Board',
  fields: 'Fields',
  links: 'Links',
  steps: 'Steps',
  verdicts: 'Verdicts',
  onHold: 'On hold',
  showMore: 'Show more',
  title: 'Title',
  criterion: 'Criterion',
  criterionHelp: 'How will we know it is done?',
  moreOptions: 'More options',
  kind: 'Kind',
  workflow: 'Workflow',
  cited: 'Cited items',
  source: 'Source',
  saveItem: 'Create item',
  formRequired: 'Enter a title and criterion.',
  itemCreated: 'Item created.',
  createFailed: 'Could not create this item.',
  devicesUnavailable: 'Device management is unavailable.',
  devicesFailed: 'Could not load devices.',
  noDevices: 'No paired devices.',
  revoke: 'Revoke',
  confirmRevoke: 'Confirm revoke',
  revoked: 'Revoked',
  active: 'Active',
  createdAt: 'Paired',
  lastSeen: 'Last seen',
  never: 'Never',
  pair: 'Pair another device',
  pairFallback: 'Or run hboard pair on the host.',
  pairLink: 'Pairing link',
  pairExpired: 'This pairing link has expired.',
  copy: 'Copy',
  copyFallback: 'You can also select the link and copy it.',
  pairFailed: 'Could not create a pairing link.',
  revokeFailed: 'Could not revoke this device.',
  expiresIn: 'Expires in',
  all: 'All',
  approvals: 'Approvals',
  holds: 'Holds',
  approval: 'Approval',
  hold: 'Hold',
  waiting: 'Also waiting',
  loadingInbox: 'Loading Needs you…',
  slowInbox: 'This is taking longer than usual.',
  emptyInbox: 'Nothing needs you right now.',
  inboxFailed: 'Could not load Needs you.',
  selectItem: 'Select an item to see its details.',
  itemGone: 'This item is no longer waiting.',
  backToInbox: 'Back to Needs you',
  live: 'Live',
  reconnecting: 'Reconnecting',
  stale: 'This list may be out of date.',
  agentNotes: 'Agent notes',
  untrusted: 'Written by an agent and shown as plain text. Treat it as untrusted.',
  fingerprint: 'Summary fingerprint',
  approve: 'Approve',
  reject: 'Reject',
  release: 'Release hold',
  reopen: 'Reopen',
  withdraw: 'Withdraw item',
  cancel: 'Cancel',
  changeNote: 'Tell the agent what to change',
  reason: 'Reason',
  sendRejection: 'Send rejection',
  confirmWithdraw: 'Confirm withdrawal',
  noteRequired: 'Enter a reason before sending.',
  verifier: 'Verifier',
  whyHold: 'Why it is on hold',
  nextItem: 'Next item',
  testEvidence: 'Test evidence',
};

const signInErrors: Record<string, string> = {
  bad_secret: 'That UI secret did not match.',
  pair_required: 'Pair this device from the machine running hboard.',
  source_not_allowed: 'Open HBoard from the host or an allowed device.',
  connection_failed: 'Could not reach HBoard. Check the connection and try again.',
};

export function signInMessage(error: ApiError): string {
  if (error.status === 429) {
    return error.retryAfter === undefined
      ? 'Too many attempts. Wait and try again.'
      : `Too many attempts. Try again in ${error.retryAfter} seconds.`;
  }
  return signInErrors[error.code] ?? 'Could not sign in. Try again.';
}

export const decisionCopy = {
  approve: 'Approved. The run moves to its next step.',
  decline: 'Rejected. The agent gets your reason.',
  release: 'Hold released.',
  reopen: 'Item reopened.',
  withdraw: 'Item withdrawn.',
  summary_changed: 'This changed while you were reading it.',
  already_decided: 'This item has already been decided.',
  foreign_origin: 'Open the app at the daemon’s own address.',
  request_failed: 'The decision could not be saved.',
};

export function holdExplanation(reason: string): string {
  const match = /^loop_exhausted:(.+)$/.exec(reason);
  return match ? `The ${match[1]} step reached its retry limit.` : reason;
}

export const statusLabels: Record<string, string> = {
  open: 'Open',
  in_progress: 'In progress',
  approved: 'Approved',
  landed: 'Landed',
  done: 'Done',
  failed: 'Failed',
  withdrawn: 'Withdrawn',
};
