// Stands in for the backend when `npm run dev` runs outside Tauri, so the UI
// can be previewed without a game folder. Pick a scenario with `?s=<name>`.
import { mockIPC } from '@tauri-apps/api/mocks';
import type {
  LauncherState,
  LogsView,
  NetworkCheck,
  SettingItem,
  UpdateInfo,
} from '../lib/api';

const s = new URLSearchParams(location.search).get('s') ?? 'update';

const choice = (pairs: [string, string][]) => pairs.map(([value, label]) => ({ value, label }));

const items: SettingItem[] = [
  { key: 'fullscreen', label: 'Fullscreen', choices: [], value: true, default: true, setInFile: false, editable: true, note: null, raw: null },
  { key: 'monitor', label: 'Monitor', choices: choice([['0', 'Default'], ['1', '1'], ['2', '2']]), value: '0', default: '0', setInFile: false, editable: true, note: null, raw: null },
  { key: 'window_size', label: 'Window Size', choices: choice([['', 'Default'], ['1920x1080', '1920x1080'], ['maximized', 'Maximized']]), value: '1920x1080', default: '', setInFile: true, editable: true, note: null, raw: null },
  { key: 'display_aspect', label: 'Aspect Ratio', choices: choice([['original', '16:9'], ['16:10', '16:10'], ['auto', 'Ultrawide']]), value: 'original', default: 'original', setInFile: false, editable: true, note: null, raw: null },
  { key: 'resolution_scale', label: 'Render Resolution', choices: choice([['0', 'Auto'], ['1', '1280x720'], ['2', '2560x1440'], ['3', '3840x2160']]), value: '1', default: '1', setInFile: false, editable: true, note: null, raw: null },
  { key: 'vsync', label: 'VSync', choices: [], value: true, default: true, setInFile: false, editable: true, note: null, raw: null },
  { key: 'present_effect', label: 'Upscaling', choices: choice([['bilinear', 'Bilinear'], ['fsr', 'FSR'], ['fsr3', 'FSR 3']]), value: 'fsr3', default: 'bilinear', setInFile: true, editable: true, note: null, raw: null },
  { key: 'swap_post_effect', label: 'Anti-Aliasing', choices: choice([['none', 'Off'], ['fxaa', 'FXAA']]), value: 'none', default: 'none', setInFile: false, editable: s !== 'odd', note: s === 'odd' ? 'Set to a value the launcher does not offer. Change it in F1.' : null, raw: s === 'odd' ? '"smaa"' : null },
  { key: 'game_language', label: 'Language', choices: choice([['1', 'English'], ['3', 'Deutsch'], ['4', 'Fran\u00e7ais']]), value: '1', default: '1', setInFile: false, editable: true, note: null, raw: null },
  { key: 'button_icons', label: 'Button Icons', choices: choice([['auto', 'Auto'], ['xbox', 'Xbox'], ['playstation', 'PlayStation'], ['keyboard', 'Keyboard']]), value: 'auto', default: 'auto', setInFile: false, editable: true, note: null, raw: null },
  { key: 'skip_intro_movie', label: 'Skip Intro', choices: [], value: true, default: false, setInFile: true, editable: true, note: null, raw: null },
];

let profiles = { names: ['speedrun', 'online'], selected: 'default' };

const state = (): LauncherState => ({
  folder: {
    path: s === 'unix' ? '/games/ReRevved' : 'C:\\Games\\ReRevved',
    gamePresent: s !== 'nogame',
    version: s === 'nogame' ? null : '1.4.0',
    manifestProblem: s === 'manifest' ? 'rerevved-release.json is missing, so updates and repair are off.' : null,
  },
  running: s === 'running',
  runningUnknown: false,
  profiles,
  windowsTools: s !== 'unix',
  nativeRenderingAvailable: s !== 'nogame' && s !== 'legacy' && s !== 'unix',
});

const update = (): UpdateInfo => ({
  installed: '1.4.0',
  cannotUpdate: s === 'manifest' ? 'This folder has no rerevved-release.json.' : null,
  latest: s === 'current' ? '1.4.0' : '1.5.0',
  available: s === 'current' || s === 'manifest' ? null : '1.5.0',
  notesUrl: 'https://example.invalid/notes',
  notes: s === 'nonotes' ? null : [
    '- Retail DLC support: copy your own Xbox 360 DLC package files into the new `dlc` folder beside `rerevved.exe` and restart. ReRevved ships no DLC, so use only content you own. See `dlc\\README.txt`',
    '',
    '**Bug Fixes**',
    '- Apollo Program first discovery bonuses now arrive as soon as Apollo is built, instead of turns later',
    '- The end of game replay screen and the unit panel\'s Move icon now follow the `button_icons` setting: PlayStation players see the circle, keyboard players see their bound keys (Space for Quit, W A S D for Move)',
  ].join('\n'),
  note: null,
  previous: '1.3.2',
  busy: s === 'busy',
  restartNeeded: false,
  pending: false,
});

const network: NetworkCheck =
  s === 'netok'
    ? { status: 'open', port: 30100, summary: 'Your router opened port 30100.', detail: 'Friends can join you directly.', address: '203.0.113.24', outsidePort: 30100 }
    : { status: 'problem', port: 30100, summary: 'Your router did not open port 30100.', detail: 'UPnP and NAT-PMP did not answer. Host with the script, or forward UDP 30100 by hand.', address: null, outsidePort: null };

const logs: LogsView = {
  lastRun: {
    status: s === 'crash' ? 'unfinished' : 'normal',
    phase: s === 'crash' ? 'gpu_init' : 'shutdown',
    log: 'rerevved-2026-11-30_18-02-11.log',
    text: s === 'crash' ? 'The last run did not finish (stopped during gpu_init).' : 'The last run ended normally.',
  },
  redacted: true,
};

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

mockIPC(async (cmd, args) => {
  const a = (args ?? {}) as Record<string, unknown>;
  switch (cmd) {
    case 'get_state':
      return state();
    case 'select_profile':
      profiles = { ...profiles, selected: String(a.id) };
      return profiles;
    case 'create_profile':
      profiles = { names: [...profiles.names, String(a.id)], selected: String(a.id) };
      return profiles;
    case 'get_settings':
      return { running: s === 'running', runningUnknown: false, profile: profiles.selected, configPath: 'C:\\Games\\ReRevved\\userdata\\rerevved.toml', fileExists: true, items };
    case 'save_settings':
      return { running: false, runningUnknown: false, profile: profiles.selected, configPath: 'C:\\Games\\ReRevved\\userdata\\rerevved.toml', fileExists: true, items };
    case 'launch_game':
      await wait(600);
      return null;
    case 'update_status':
    case 'update_check':
      await wait(300);
      return update();
    case 'update_progress':
      return { busy: s === 'busy', text: 'Downloading 41 of 212 MB' };
    case 'update_apply':
      await wait(1500);
      return { version: '1.5.0', message: 'Updated to 1.5.0.', restart: false };
    case 'update_revert':
      await wait(800);
      return { version: '1.3.2', message: 'Reverted to 1.3.2.', restart: false };
    case 'update_verify':
      await wait(800);
      return { checked: 212, missing: [], changed: s === 'repair' ? ['rerevved.exe'] : [] };
    case 'update_repair':
      return { version: '1.4.0', message: 'Repaired 1 file.', restart: false };
    case 'check_network':
      await wait(1200);
      return network;
    case 'export_logs':
      return { path: 'C:\\Users\\player\\Desktop\\rerevved-logs.zip', files: 3 };
    case 'get_last_run':
      return logs;
    default:
      return null;
  }
});
