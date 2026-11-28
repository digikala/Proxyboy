import { Channel, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open } from '@tauri-apps/plugin-dialog';
import type { Backend } from './backend';
import type { DeviceList, FlowEvent, ProxyStatus, Rules } from './types';

export function createTauriBackend(): Backend {
  return {
    isMock: false,

    log(level, message) {
      void invoke('frontend_log', { level, message }).catch(() => undefined);
    },

    setWindowTheme: (theme) => getCurrentWindow().setTheme(theme),

    getStatus: () => invoke('get_status'),

    async subscribeFlows(onEvent) {
      const channel = new Channel<FlowEvent[]>();
      channel.onmessage = (events) => {
        for (const event of events) onEvent(event);
      };
      const subscriptionId = await invoke<number>('subscribe_flows', { channel });
      return () => {
        void invoke('unsubscribe_flows', { subscriptionId });
      };
    },

    getFlow: (id) => invoke('get_flow', { id }),
    searchFlows: (query, scope) => invoke('search_flows', { query, scope }),
    clearFlows: (ids) => invoke('clear_flows', { ids: ids ?? null }),
    setCapturing: (capturing) => invoke('set_capturing', { capturing }),

    getRules: () => invoke('get_rules'),
    saveRules: (rules) => invoke('save_rules', { rules }),
    readTextFile: (path) => invoke('read_text_file', { path }),
    previewRedirect: (rule, url) => invoke('preview_redirect', { rule, url }),
    writeMockFile: (ruleId, content, extension) =>
      invoke('write_mock_file', { ruleId, content, extension }),

    async pickFile() {
      const picked = await open({ multiple: false, directory: false });
      return typeof picked === 'string' ? picked : null;
    },
    async pickDirectory() {
      const picked = await open({ multiple: false, directory: true });
      return typeof picked === 'string' ? picked : null;
    },

    getDevices: () => invoke('get_devices'),
    removeDevice: (ip) => invoke('remove_device', { ip }),
    resetPairingToken: () => invoke('reset_pairing_token'),

    getScriptLogs: (after) => invoke('get_script_logs', { after }),
    clearScriptLogs: () => invoke('clear_script_logs'),

    getSettings: () => invoke('get_settings'),
    saveSettings: (settings) => invoke('save_settings', { settings }),

    getCaInfo: () => invoke('get_ca_info'),
    installCaOnMac: () => invoke('install_ca_on_mac'),
    revealCa: () => invoke('reveal_ca'),
    setSystemProxy: (enabled) => invoke('set_system_proxy', { enabled }),

    listAndroidDevices: () => invoke('list_android_devices'),
    setAndroidProxy: (serial, enabled) => invoke('set_android_proxy', { serial, enabled }),
    installCaOnAndroid: (serial) => invoke('install_ca_on_android', { serial }),

    listIosSimulators: () => invoke('list_ios_simulators'),
    installCaOnIosSimulator: (udid) => invoke('install_ca_on_ios_simulator', { udid }),

    getAppVersion: () => invoke('get_app_version'),
    getUpdatePrefs: () => invoke('get_update_prefs'),
    saveUpdatePrefs: (prefs) => invoke('save_update_prefs', { prefs }),
    checkForUpdate: (endpoint) => invoke('check_for_update', { endpoint }),
    downloadUpdate: (download) => invoke('download_update', { download }),
    revealDownloadedUpdate: (path) => invoke('reveal_downloaded_update', { path }),

    getMcpStatus: () => invoke('get_mcp_status'),
    saveMcpPrefs: (prefs) => invoke('save_mcp_prefs', { prefs }),

    // Event names and payloads mirror RULES_CHANGED / CAPTURING_CHANGED / DEVICES_CHANGED in src-tauri/src/lib.rs.
    async onExternalChange(handler) {
      const stops = await Promise.all([
        listen<{ rules: Rules; status: ProxyStatus }>('rules-changed', (event) => handler({ type: 'rules', ...event.payload })),
        listen<boolean>('capturing-changed', (event) => handler({ type: 'capturing', capturing: event.payload })),
        listen<DeviceList>('devices-changed', (event) => handler({ type: 'devices', list: event.payload })),
      ]);
      return () => stops.forEach((stop) => stop());
    },

    setMenuState: (menuState) => invoke('set_menu_state', { menuState }),
    // The event name mirrors MENU_EVENT in src-tauri/src/menu.rs.
    onMenu: (handler) => listen<string>('menu', (event) => handler(event.payload)),
  };
}
