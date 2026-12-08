import { inheritanceRows } from './inheritance';
import type { ApiResult } from './api';
import { asObject, sanitizeText } from './text';
import { formatUptime } from './time';
import { listenPort } from './address';
import { presentTiming, type TimingRow } from './timing';

export interface SettingsPath {
  key: string;
  kind: string;
  value: string;
}

export interface SettingsProject {
  key: string;
  name: string;
  engine: string;
  content: string;
  paths: SettingsPath[];
  inherits: ReturnType<typeof inheritanceRows>;
  inheritedBy: ReturnType<typeof inheritanceRows>;
}

export interface SettingsView {
  ok: boolean;
  unavailable: boolean;
  unauthorized: boolean;
  rule: string;
  next: string;
  listen: string;
  savedListen: string;
  savedUrl: string;
  savedPort: string;
  addressFile: string;
  publicUrl: string;
  reachable: boolean;
  phoneOrigin: string;
  projects: SettingsProject[];
  version: string;
  commit: string;
  schema: string;
  appSource: string;
  uptime: string;
  rolesLibrary: string;
  // Timing settings (WO-28). `timingKnown` is false for a daemon that does not send them.
  timingKnown: boolean;
  timingError: string;
  timing: TimingRow[];
}

const empty = (): SettingsView => ({
  ok: true, unavailable: false, unauthorized: false, rule: '', next: '',
  listen: '', savedListen: '', savedUrl: '', savedPort: '', addressFile: '',
  publicUrl: '', reachable: false, phoneOrigin: '', projects: [],
  version: '', commit: '', schema: '', appSource: '', uptime: '', rolesLibrary: '',
  timingKnown: false, timingError: '', timing: [],
});

const text = (value: unknown) => typeof value === 'string' ? sanitizeText(value) : '';

function versions(value: unknown) {
  const row = asObject(value);
  const schema = row.schema_version;
  return {
    version: text(row.binary_version) || 'unknown',
    commit: text(row.commit) || 'unknown',
    schema: typeof schema === 'number' && Number.isFinite(schema) ? String(schema) : 'unknown',
  };
}

export function presentSettings(
  settings: ApiResult<unknown>,
  about: ApiResult<unknown>,
  now = Date.now(),
): SettingsView {
  if (!settings.ok) {
    return {
      ...empty(), ok: false, unavailable: settings.error.status === 404,
      unauthorized: settings.error.status === 401 || settings.error.code === 'device_expired',
      rule: settings.error.rule, next: settings.error.next,
    };
  }
  const body = asObject(settings.data);
  const listed = Array.isArray(body.projects) ? body.projects : [];
  const projects = listed.map((item, index) => {
    const project = asObject(item);
    const adapters = Array.isArray(project.content_adapters)
      ? project.content_adapters.map(text).filter(Boolean).join(', ')
      : '';
    const paths: SettingsPath[] = [];
    if (typeof project.config_dir === 'string' && project.config_dir !== '') {
      paths.push({ key: 'config', kind: 'config', value: sanitizeText(project.config_dir) });
    }
    if (typeof project.db_path === 'string' && project.db_path !== '') {
      paths.push({ key: 'db', kind: 'db', value: sanitizeText(project.db_path) });
    }
    return {
      key: 'p' + index,
      name: text(project.name) || 'unknown',
      engine: text(project.engine_adapter) || 'unknown',
      content: adapters || 'unknown',
      paths,
      inherits: inheritanceRows(project.inherits, 'from'),
      inheritedBy: inheritanceRows(project.inherited_by),
    };
  });
  const library = asObject(body.roles_library);
  const roles = Array.isArray(library.roles) ? library.roles.map(text).filter(Boolean).join(', ') : '';
  const rolesLibrary = [text(library.path), roles].filter(Boolean).join(' · ');
  const info = versions(body.versions);
  const aboutBody = about.ok ? asObject(about.data) : {};
  const aboutVersions = versions(aboutBody.versions);
  const publicUrl = typeof body.public_url === 'string' ? sanitizeText(body.public_url) : '';
  const listen = text(body.listen) || 'unknown';
  const address = asObject(body.daemon_address);
  const savedListen = text(address.listen) || listen;
  const reachable = body.listen_all_interfaces === true || publicUrl !== '';
  return {
    ok: true, unavailable: false, unauthorized: false, rule: '', next: '',
    listen, savedListen, savedUrl: text(address.url), savedPort: listenPort(savedListen),
    addressFile: text(address.file),
    publicUrl, reachable,
    phoneOrigin: publicUrl || listen,
    projects, rolesLibrary,
    version: info.version === 'unknown' ? aboutVersions.version : info.version,
    commit: info.commit === 'unknown' ? aboutVersions.commit : info.commit,
    schema: info.schema === 'unknown' ? aboutVersions.schema : info.schema,
    appSource: text(aboutBody.app_source) || 'unknown',
    uptime: about.ok ? formatUptime(aboutBody.started_at, now) : 'unknown',
    timingKnown: typeof body.timing === 'object' && body.timing !== null && !Array.isArray(body.timing),
    timingError: text(body.timing_error),
    timing: presentTiming(body.timing),
  };
}
