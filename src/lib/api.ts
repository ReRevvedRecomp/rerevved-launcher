import { invoke } from '@tauri-apps/api/core';

export interface FolderInfo {
  path: string;
  gamePresent: boolean;
  version: string | null;
  manifestProblem: string | null;
}

export interface ProfileList {
  names: string[];
  selected: string;
}

export interface LauncherState {
  folder: FolderInfo;
  running: boolean;
  runningUnknown: boolean;
  profiles: ProfileList;
  windowsTools: boolean;
  nativeRenderingAvailable: boolean;
}

export type SettingValue = boolean | string;
export type Renderer = 'xenos' | 'native';

export interface SettingItem {
  key: string;
  label: string;
  choices: { value: string; label: string }[];
  value: SettingValue;
  default: SettingValue;
  setInFile: boolean;
  editable: boolean;
  note: string | null;
  raw: string | null;
}

export interface SettingsState {
  running: boolean;
  runningUnknown: boolean;
  profile: string;
  configPath: string;
  fileExists: boolean;
  items: SettingItem[];
}

export interface LaunchOptions {
  host: boolean;
  inviteCode: string | null;
  gameDataRoot: string | null;
  logLevel: string | null;
  renderer: Renderer | null;
  nativeDiagnostics: boolean;
}

export interface UpdateInfo {
  installed: string | null;
  cannotUpdate: string | null;
  latest: string | null;
  available: string | null;
  notesUrl: string | null;
  notes: string | null;
  note: string | null;
  previous: string | null;
  busy: boolean;
  restartNeeded: boolean;
  pending: boolean;
}

export interface UpdateOutcome {
  version: string;
  message: string;
  restart: boolean;
}

export interface VerifyReport {
  checked: number;
  missing: string[];
  changed: string[];
}

export interface UpdateProgress {
  busy: boolean;
  text: string;
}

export interface NetworkCheck {
  status: 'open' | 'problem' | 'unavailable' | 'error';
  port: number;
  summary: string;
  detail: string;
  address: string | null;
  outsidePort: number | null;
}

export interface Exported {
  path: string;
  files: number;
}

export interface LastRun {
  status: 'normal' | 'unfinished' | 'running' | 'unknown';
  phase: string | null;
  log: string;
  text: string;
}

export interface LogsView {
  lastRun: LastRun | null;
  redacted: boolean;
}

export const LOG_LEVELS = ['trace', 'debug', 'info', 'warn', 'error', 'critical', 'off'] as const;

export function errorText(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : String(e);
}

export const api = {
  getState: () => invoke<LauncherState>('get_state'),
  selectProfile: (id: string) => invoke<ProfileList>('select_profile', { id }),
  createProfile: (id: string, copy: boolean) =>
    invoke<ProfileList>('create_profile', { id, copy }),
  getSettings: () => invoke<SettingsState>('get_settings'),
  saveSettings: (profile: string, updates: Record<string, SettingValue>) =>
    invoke<SettingsState>('save_settings', { profile, updates }),
  launchGame: (options: LaunchOptions) => invoke<void>('launch_game', { options }),
  updateStatus: () => invoke<UpdateInfo>('update_status'),
  updateProgress: () => invoke<UpdateProgress>('update_progress'),
  updateCheck: () => invoke<UpdateInfo>('update_check'),
  updateApply: () => invoke<UpdateOutcome>('update_apply'),
  updateRevert: () => invoke<UpdateOutcome>('update_revert'),
  updateVerify: () => invoke<VerifyReport>('update_verify'),
  updateRepair: () => invoke<UpdateOutcome>('update_repair'),
  openReleaseNotes: () => invoke<void>('open_release_notes'),
  restartLauncher: () => invoke<void>('restart_launcher'),
  checkNetwork: () => invoke<NetworkCheck>('check_network'),
  hostWithScript: (manual: boolean) => invoke<void>('host_with_script', { manual }),
  exportLogs: () => invoke<Exported>('export_logs'),
  getLastRun: () => invoke<LogsView>('get_last_run'),
  windowMinimize: () => invoke<void>('window_minimize'),
  windowClose: () => invoke<void>('window_close'),
  windowStartDrag: () => invoke<void>('window_start_drag'),
};
