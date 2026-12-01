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
