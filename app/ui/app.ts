import type { Answer, Sources } from './app.contract.d.ts';
import { createApi } from './api';
import { signInMessage, strings } from './strings';

export const grants = 'net.fetch self';

const api = createApi((path, options) => fetch(path, options));

const sources: Sources = {
  labels: () => strings,
  session: async ([requested]) => {
    const reply = await api.status();
    if (!reply.ok) {
      return {
        state: reply.error.status === 401 ? 'signed_out' : 'error',
        signedIn: false, project: '', projects: [], devices: false,
      };
    }
    const projects = (Array.isArray(reply.data.projects) ? reply.data.projects : [])
      .map(project => project.name).filter(name => typeof name === 'string');
    const deviceList = await api.devices();
    return {
      state: 'signed_in',
      signedIn: true,
      project: projects.includes(requested) ? requested : (projects[0] ?? ''),
      projects,
      devices: deviceList.ok,
    };
  },
  login: async ([secret]) => {
    const reply = await api.login(secret);
    return { ok: reply.ok, message: reply.ok ? '' : signInMessage(reply.error), isLogout: false };
  },
  logout: async () => {
    const reply = await api.logout();
    return { ok: reply.ok, message: reply.ok ? '' : reply.error.rule, isLogout: true };
  },
};

export const answer: Answer = (source, args, store, files, native) =>
  sources[source](args, store, files, native);
