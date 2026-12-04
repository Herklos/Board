import type { ApiError } from './api';

export const loopCopy = {
  working: 'Working',
  waiting: (elapsed: string) => 'Waiting for work (' + elapsed + ' so far)',
  stopped: (reason: string) => reason ? 'Stopped: ' + reason : 'Stopped',
  counters: (tasks: number, continues: number) => tasks + ' submitted, ' + continues + ' rounds without progress',
  unknown: 'Loop state unavailable',
};

export const loopReasons = new Map([
  ['queue_empty', 'queue empty'],
  ['task_limit', 'task limit reached'],
  ['no_progress', 'no progress'],
  ['idle_expired', 'idle wait expired'],
  ['daemon_down', 'daemon unavailable'],
  ['daemon_down_never_recorded', 'daemon unavailable'],
]);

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
  agents: 'Agents',
  settings: 'Settings',
  account: 'Account',
  projects: 'Projects',
  network: 'Network',
  about: 'About',
  timing: 'Timing',
  notAvailable: 'Not available from this daemon.',
  unavailable: 'This information is unavailable.',
  settingsFailed: 'Could not load settings.',
  agentsFailed: 'Could not load agents.',
  loadingSettings: 'Loading settings…',
  loadingAgents: 'Loading agents…',
  noRoles: 'No roles are configured for this project.',
  noIdentities: 'No identities are enrolled for this project.',
  rolesHeading: 'Roles',
  identitiesHeading: 'Identities',
  tools: 'Tools',
  reads: 'Reads',
  writes: 'Writes',
  independentOf: 'Independent of',
  liveSessions: 'Live sessions',
  machines: 'Machines',
  sessions: 'Sessions',
  harness: 'Harness',
  model: 'Model',
  modelFamily: 'Model family',
  health: 'Health',
  unknownRole: 'Unknown role',
  thisDevice: 'This browser is signed in. The daemon does not say which device this is.',
  listen: 'Listen',
  publicUrl: 'Public URL',
  none: 'None',
  reachable: 'Other devices can reach this daemon.',
  localOnly: 'Other devices cannot reach this daemon.',
  phoneOrigin: 'A phone must open',
  version: 'Version',
  commitLabel: 'Commit',
  schema: 'Schema',
  appSource: 'App source',
  uptime: 'Uptime',
  engine: 'Engine',
  content: 'Content',
  configDir: 'Config directory',
  database: 'Database',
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
  inboxSubtitle: 'Approvals, holds, and questions waiting on you.',
  allInboxSubtitle: 'Everything waiting on you, across every project this daemon hosts.',
  stuck: 'Stuck',
  noFilterItems: 'Nothing matches this filter.',
  reportedEvidence: 'Reported by the agent. HBoard does not run the tests again.',
  approvals: 'Approvals',
  holds: 'Holds',
  approval: 'Approval',
  hold: 'Hold',
  waiting: 'Also waiting',
  loadingInbox: 'Loading Needs you…',
  slowInbox: 'This is taking longer than usual.',
  emptyInbox: 'Nothing needs you right now.',
  stuckUnknown: 'Could not load stuck sessions.',
  thisProject: 'This project',
  allProjects: 'All projects',
  inboxAllUnavailable: 'All projects is unavailable on this daemon. Showing this project.',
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
  questions: 'Questions',
  answerButton: 'Answer',
  answerText: 'Answer',
  sendAnswer: 'Send answer',
  answerRequired: 'Write an answer before sending.',
  answerLimit: 'Answers can be up to 8 KiB (8192 bytes).',
  storedAnswer: 'Stored answer',
  askedBy: 'Asked by',
};

// Copy used only by the question code, not by the contract's Labels shape.
export const questionCopy = {
  answerSaved: 'Answer sent. The agent can read it now.',
  answerAlreadyGiven: 'This question was already answered. The stored answer is shown below and the list is reloaded.',
  answerTooLarge: 'This answer is over 8 KiB. Shorten it and send again.',
  answerFailed: 'The answer could not be saved.',
  questionEmpty: 'The question text is empty.',
  stepUnavailable: 'Step unavailable',
  recordUnavailable: 'Record unavailable',
  unknownSessionName: 'Unknown session',
  questionStates: {
    open: 'Open with a coordinator',
    passed: 'Waiting for you in Needs you',
    answered: 'Answered',
    withdrawn: 'Withdrawn',
  } as Record<string, string>,
};

const ownerErrors: Record<string, { rule: string; next: string }> = {
  pair_required: {
    rule: 'This device needs to be paired.',
    next: 'Run hboard pair on the daemon host and open its link here.',
  },
  source_not_allowed: {
    rule: 'HBoard cannot accept connections from this network.',
    next: 'Connect from the daemon host or over your tailnet.',
  },
  device_expired: {
    rule: 'Your device session has ended.',
    next: 'Pair this device again from the daemon host.',
  },
  foreign_origin: {
    rule: 'HBoard rejected the address this request came from.',
    next: 'Open HBoard at the daemon’s address and try again.',
  },
};

export function ownerErrorCopy(error: ApiError): { rule: string; next: string } | undefined {
  if (error.code === 'rate_limited' || error.status === 429) {
    return {
      rule: 'Too many attempts.',
      next: error.retryAfter === undefined
        ? 'Wait and try again.'
        : `Try again in ${error.retryAfter} ${error.retryAfter === 1 ? 'second' : 'seconds'}.`,
    };
  }
  return Object.hasOwn(ownerErrors, error.code) ? ownerErrors[error.code] : undefined;
}

export function signInMessage(error: ApiError): string {
  const copy = ownerErrorCopy(error);
  if (copy) return copy.rule + ' ' + copy.next;
  if (error.code === 'bad_secret') return 'That UI secret did not match.';
  if (error.code === 'connection_failed') return 'Could not reach HBoard. Check the connection and try again.';
  return 'Could not sign in. Try again.';
}

export const decisionCopy = {
  approve: 'Approved. The run moves to its next step.',
  decline: 'Rejected. The agent gets your reason.',
  release: 'Hold released.',
  reopen: 'Item reopened.',
  withdraw: 'Item withdrawn.',
  summary_changed: 'This changed while you were reading it.',
  already_decided: 'This item has already been decided.',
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
