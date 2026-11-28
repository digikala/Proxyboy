import type {
  AndroidDevice,
  CaInfo,
  DeviceList,
  ExternalChange,
  FlowDetail,
  FlowEvent,
  IosSimulator,
  RedirectRule,
  McpPrefs,
  McpStatus,
  ProxyStatus,
  Rules,
  ScriptLogEntry,
  SearchScope,
  Settings,
  UpdateCheck,
  UpdateDownload,
  UpdatePrefs,
} from './types';
import type { MenuState } from './menu';

/**
 * Everything the UI needs from the host. Two implementations:
 * - backend.tauri.ts: the real proxy engine through Tauri commands.
 * - backend.mock.ts: generated traffic, used when the UI runs in a plain browser.
 */
export interface Backend {
  readonly isMock: boolean;

  /** Sends a diagnostic line to the host's log (the terminal in development). */
  log(level: 'info' | 'error', message: string): void;

  /** Makes the native window (title bar, pop-up menus) light or dark. No-op in a browser. */
  /** Holds the native window to a theme; null lets it follow macOS again. */
  setWindowTheme(theme: 'light' | 'dark' | null): Promise<void>;

  getStatus(): Promise<ProxyStatus>;
  /** Starts streaming flow events. The first event replays everything already captured. */
  subscribeFlows(onEvent: (event: FlowEvent) => void): Promise<() => void>;
  getFlow(id: number): Promise<FlowDetail | null>;
  /** Ids of flows whose headers or (decoded) bodies contain the text, case-insensitively. */
  searchFlows(query: string, scope: SearchScope): Promise<number[]>;
  /** Removes the given flows, or everything when ids is omitted. */
  clearFlows(ids?: number[]): Promise<void>;
  setCapturing(capturing: boolean): Promise<void>;

  getRules(): Promise<Rules>;
  saveRules(rules: Rules): Promise<ProxyStatus>;
  /** Reads a mock file as text. */
  readTextFile(path: string): Promise<string>;
  /** Writes editor content into the managed mocks folder and returns its path. */
  writeMockFile(ruleId: string, content: string, extension: string): Promise<string>;
  /**
   * Where a redirect would send a request for `url`, worked out by the engine with the
   * code its pipeline uses. The rule need not be saved. Rejects when `url` is not a URL.
   */
  previewRedirect(rule: RedirectRule, url: string): Promise<string>;
  pickFile(): Promise<string | null>;
  pickDirectory(): Promise<string | null>;

  /** The pairing token and the devices paired to use exposed ports. */
  getDevices(): Promise<DeviceList>;
  /** Takes a device off the list and returns the list as it is now. */
  removeDevice(ip: string): Promise<DeviceList>;
  /** Makes a new token, so earlier QR codes stop working. Paired devices stay paired. */
  resetPairingToken(): Promise<DeviceList>;

  /** Console output of scripts newer than `after` (a sequence number; 0 for all that is kept). */
  getScriptLogs(after: number): Promise<ScriptLogEntry[]>;
  clearScriptLogs(): Promise<void>;

  getSettings(): Promise<Settings>;
  saveSettings(settings: Settings): Promise<ProxyStatus>;

  getCaInfo(): Promise<CaInfo>;
  /** Adds the root certificate to the login keychain and marks it trusted (macOS asks for a password). */
  installCaOnMac(): Promise<CaInfo>;
  revealCa(): Promise<void>;
  setSystemProxy(enabled: boolean): Promise<ProxyStatus>;

  listAndroidDevices(): Promise<AndroidDevice[]>;
  setAndroidProxy(serial: string, enabled: boolean): Promise<AndroidDevice[]>;
  installCaOnAndroid(serial: string): Promise<string>;

  listIosSimulators(): Promise<IosSimulator[]>;
  installCaOnIosSimulator(udid: string): Promise<void>;

  getAppVersion(): Promise<string>;
  getUpdatePrefs(): Promise<UpdatePrefs>;
  /** Saves the update preferences and returns them as stored. Does not touch the proxy. */
  saveUpdatePrefs(prefs: UpdatePrefs): Promise<UpdatePrefs>;
  /** Asks the given endpoint for the latest release. Rejects with a readable message. */
  checkForUpdate(endpoint: string): Promise<UpdateCheck>;
  /** Downloads the zip into the Downloads folder and returns the path of the saved file. */
  downloadUpdate(download: UpdateDownload): Promise<string>;
  /** Shows a downloaded zip in Finder. */
  revealDownloadedUpdate(path: string): Promise<void>;

  getMcpStatus(): Promise<McpStatus>;
  /** Saves whether agents may connect and starts or stops the endpoint. Does not touch the proxy. */
  saveMcpPrefs(prefs: McpPrefs): Promise<McpStatus>;
  /** Reports changes the window did not make itself: an agent's, and devices that pair. Resolves to a function that stops listening. */
  onExternalChange(handler: (change: ExternalChange) => void): Promise<() => void>;

  /** Tells the menu bar what its labels and check marks show. No-op in a browser. */
  setMenuState(state: MenuState): Promise<void>;
  /** Reports the menu bar items the window acts on, by id (lib/menu.ts). Never called in a browser. */
  onMenu(handler: (id: string) => void): Promise<() => void>;
}

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

let instance: Promise<Backend> | null = null;

export function getBackend(): Promise<Backend> {
  if (!instance) {
    instance = isTauri
      ? import('./backend.tauri').then((m) => m.createTauriBackend())
      : import('./backend.mock').then((m) => m.createMockBackend());
  }
  return instance;
}
