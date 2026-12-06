// The packaged entry script starts these two reads before this module runs.
// The first screen takes each promise once; a later read goes to the network.

export interface WarmReads {
  project: string;
  status: Promise<Response> | null;
  inbox: Promise<Response> | null;
}

type Host = typeof globalThis & { __hboardWarm?: WarmReads };

export function takeWarm(): WarmReads | null {
  const host = globalThis as Host;
  const warm = host.__hboardWarm ?? null;
  if (warm) delete host.__hboardWarm;
  return warm;
}

export function warmTransport(
  warm: WarmReads | null,
  fetchImpl: (path: string, options: RequestInit) => Promise<Response>,
) {
  return (path: string, options: RequestInit) => {
    if (warm?.status && path === '/v1/status') {
      const pending = warm.status;
      warm.status = null;
      return pending;
    }
    if (warm?.inbox && path.startsWith('/v1/needs-you?')) {
      const query = new URLSearchParams(path.slice(path.indexOf('?') + 1));
      if (query.get('project') === warm.project && !query.has('domain')) {
        const pending = warm.inbox;
        warm.inbox = null;
        return pending;
      }
    }
    return fetchImpl(path, options);
  };
}
