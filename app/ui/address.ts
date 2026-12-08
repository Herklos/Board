import type { ApiError } from './api';

// Sentences for PATCH /v1/settings/address. The daemon remains the authority; these lines say what to do next.
export function addressRefusal(error: ApiError): { rule: string; next: string } {
  const server = error.rule || error.message || '';
  switch (error.code) {
    case 'bad_idempotency_key':
      return { rule: 'The app could not label this save.', next: 'Reload the page and try again.' };
    case 'port_in_use':
      return {
        rule: 'That port is already in use.',
        next: 'Choose a different port. The saved address was not changed.',
      };
    case 'daemon_config_unavailable':
      return {
        rule: server || 'The daemon file cannot be edited in place.',
        next: 'Edit the listen line named in that message, then run hboard restart.',
      };
    case 'daemon_config_changed':
      return {
        rule: 'The daemon file changed while saving.',
        next: 'Review the file, then save the port again.',
      };
    case 'idempotency_conflict':
      return {
        rule: 'This save was already used for a different port.',
        next: 'Save the port again.',
      };
    case 'invalid_port':
      return {
        rule: 'Enter a whole number from 1024 to 65535.',
        next: 'The saved address was not changed.',
      };
    case 'E-CFG-043':
      return {
        rule: 'That port is not allowed for this daemon.',
        next: 'Choose a loopback port, or adjust the listen policy in the daemon file.',
      };
    case 'port_unavailable':
      return {
        rule: 'The daemon could not bind that port.',
        next: 'Choose a different port. The saved address was not changed.',
      };
    case 'connection_failed':
      return {
        rule: 'Could not reach HBoard.',
        next: 'Check the connection and save the same port again.',
      };
    default:
      return { rule: server || 'The port could not be saved.', next: 'Try again.' };
  }
}

export function listenPort(listen: string): string {
  const match = /:(\d+)$/.exec(listen);
  return match?.[1] ?? '';
}
