import type {
  AccentColor,
  AppPreferences,
  DownloadMirrorMode,
  GeoipDataSourceCode,
  GeositeDataSourceCode,
  KernelCacheCleanupPolicy,
  KernelType,
  LanguageCode,
  LogLevel,
  NavTab,
  SettingsCategory,
  ThemeMode,
  WindowBackdropMode,
} from "../types";
import {
  activeTab,
  allRuleTemplates,
  applyLiveConfigReload,
  checkLatestKernelAction,
  clearKernelCacheAction,
  clearLogsDataAction,
  closeAllConnectionsAction,
  closeConnectionById,
  connections,
  connectivityResults,
  fastRestartCore,
  getAppBrand,
  groups,
  kernelInfo,
  latestKernelCheck,
  logs,
  overrides,
  preferences,
  privacyMode,
  privilegeStatus,
  profiles,
  requestTunToggle,
  selectedProfile,
  serviceStatus,
  setOutboundModeAction,
  settingsActiveTab,
  startService,
  stopService,
  testConnectivityAll,
  togglePrivacyMode,
  toggleService,
  trafficStats,
  updateGeoDataAction,
  updateKernelLatest,
  updatePreferences,
  uptimeSeconds,
  windowVisible,
} from "../store";
import {
  CapabilityError,
  type HandlerResult,
  type JsonObj,
  type PreflightDraft,
  optBool,
  optNumber,
  optStringArray,
  optTrimmedString,
  reqString,
  sanitizePreferencesForAi,
} from "./helpers";

const VALID_NAV_TABS = new Set<NavTab>([
  "dashboard",
  "groups",
  "profiles",
  "connections",
  "logs",
  "settings",
]);
const VALID_SETTINGS_TABS = new Set<SettingsCategory>([
  "kernel",
  "general",
  "appearance",
  "data",
  "ai",
  "about",
]);
const VALID_LOG_LEVELS = new Set<LogLevel>(["trace", "debug", "info", "warn", "error"]);
const VALID_THEMES = new Set<ThemeMode>(["system", "light", "dark"]);
const VALID_BACKDROPS = new Set<WindowBackdropMode>(["window", "hud", "none"]);
const VALID_ACCENTS = new Set<AccentColor>(["blue", "graphite", "purple", "orange", "green"]);
const VALID_LANGS = new Set<LanguageCode>(["zh-CN", "en"]);
const VALID_CACHE_POLICIES = new Set<KernelCacheCleanupPolicy>(["clearOnChange", "never"]);

export function preflightSystemTool(tool: string, args: JsonObj, ctx: PreflightDraft): boolean {
  switch (tool) {
    case "get_status":
    case "get_preferences":
    case "get_kernel_status":
    case "check_kernel_update":
    case "probe_connectivity":
    case "list_connections":
    case "get_logs":
      return true;
    case "control_service": {
      const action = reqString(args, "action");
      if (!["start", "stop", "restart", "reload", "toggle"].includes(action)) {
        throw new CapabilityError(400, "validation_error", `Unsupported action: ${action}`);
      }
      ctx.mutating = true;
      ctx.dangerous = action === "stop" || action === "restart";
      ctx.wouldChange.push(`service action -> ${action}`);
      return true;
    }
    case "set_outbound_mode": {
      const mode = reqString(args, "mode");
      ctx.mutating = true;
      ctx.wouldChange.push(`outboundMode -> ${mode}`);
      return true;
    }
    case "set_system_proxy": {
      const enabled = optBool(args, "enabled");
      if (enabled === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`systemProxyEnabled -> ${enabled}`);
      return true;
    }
    case "set_tun": {
      const enabled = optBool(args, "enabled");
      if (enabled === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push(`tunEnabled -> ${enabled}`);
      if (enabled && !privilegeStatus().isElevated) {
        ctx.warnings.push("Not running as administrator; enabling TUN may require elevation or helper service.");
      }
      return true;
    }
    case "navigate_ui": {
      ctx.mutating = true;
      const tab = optTrimmedString(args, "tab");
      const stab = optTrimmedString(args, "settings_tab");
      if (tab) {
        if (!VALID_NAV_TABS.has(tab as NavTab)) {
          throw new CapabilityError(400, "validation_error", `Unknown tab: ${tab}`);
        }
        ctx.wouldChange.push(`activeTab -> ${tab}`);
      }
      if (stab) {
        if (!VALID_SETTINGS_TABS.has(stab as SettingsCategory)) {
          throw new CapabilityError(400, "validation_error", `Unknown settings tab: ${stab}`);
        }
        ctx.wouldChange.push(`settingsActiveTab -> ${stab}`);
      }
      if (optBool(args, "window_visible") !== undefined) {
        ctx.wouldChange.push(`windowVisible -> ${args.window_visible}`);
      }
      if (optBool(args, "privacy_mode") !== undefined) {
        ctx.wouldChange.push(`privacyMode -> ${args.privacy_mode}`);
      }
      return true;
    }
    case "update_preferences": {
      const keys = Object.keys(args);
      if (keys.length === 0) {
        throw new CapabilityError(400, "validation_error", "At least one preference field is required");
      }
      buildPreferencePatch(args);
      ctx.mutating = true;
      ctx.wouldChange.push(`update preferences: ${keys.join(", ")}`);
      return true;
    }
    case "switch_kernel": {
      const kt = reqString(args, "kernel_type") as KernelType;
      const allowed = getAppBrand().kernelTypes;
      if (!allowed.includes(kt)) {
        throw new CapabilityError(
          400,
          "validation_error",
          `Kernel "${kt}" is not supported by this app; allowed: ${allowed.join(", ")}`,
        );
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`kernelType -> ${kt}`);
      return true;
    }
    case "install_latest_kernel": {
      ctx.mutating = true;
      ctx.wouldChange.push(`install latest ${preferences().kernelType} kernel`);
      return true;
    }
    case "update_geo_data": {
      ctx.mutating = true;
      ctx.wouldChange.push("update GeoIP / GeoSite data files");
      if (serviceStatus() !== "running") {
        ctx.warnings.push("Core is not running; Geo update requires an active core.");
      }
      return true;
    }
    case "clear_kernel_cache": {
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push("clear kernel runtime cache");
      return true;
    }
    case "close_connections": {
      const connId = optTrimmedString(args, "connection_id");
      const all = optBool(args, "all") === true;
      if (!connId && !all) {
        throw new CapabilityError(400, "validation_error", "connection_id or all: true is required");
      }
      ctx.mutating = true;
      ctx.dangerous = all;
      ctx.wouldChange.push(all ? "close ALL active connections" : `close connection ${connId}`);
      return true;
    }
    case "clear_logs": {
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push("clear in-memory and local log files");
      return true;
    }
    default:
      return false;
  }
}

function buildPreferencePatch(args: JsonObj): Partial<AppPreferences> {
  const patch: Partial<AppPreferences> = {};

  const mixedPort = optNumber(args, "mixedPort");
  if (mixedPort !== undefined) {
    const p = Math.round(mixedPort);
    if (p < 1024 || p > 65535) {
      throw new CapabilityError(400, "validation_error", "mixedPort must be between 1024 and 65535");
    }
    patch.mixedPort = p;
  }

  const allowLan = optBool(args, "allowLan");
  if (allowLan !== undefined) patch.allowLan = allowLan;

  const coreLogLevel = optTrimmedString(args, "coreLogLevel");
  if (coreLogLevel !== undefined) {
    if (!VALID_LOG_LEVELS.has(coreLogLevel as LogLevel)) {
      throw new CapabilityError(400, "validation_error", `Unsupported coreLogLevel: ${coreLogLevel}`);
    }
    patch.coreLogLevel = coreLogLevel as LogLevel;
  }

  const downloadMirror = optNumber(args, "downloadMirror");
  if (downloadMirror !== undefined) {
    if (downloadMirror !== 0 && downloadMirror !== 1) {
      throw new CapabilityError(400, "validation_error", "downloadMirror must be 0 (mirrorFirst) or 1 (directFirst)");
    }
    patch.downloadMirror = downloadMirror as DownloadMirrorMode;
  }

  const geoip = optNumber(args, "geoipDataSource");
  if (geoip !== undefined) {
    if (![0, 1, 2, 3].includes(geoip)) {
      throw new CapabilityError(400, "validation_error", "geoipDataSource must be 0 | 1 | 2 | 3");
    }
    patch.geoipDataSource = geoip as GeoipDataSourceCode;
  }

  const geosite = optNumber(args, "geositeDataSource");
  if (geosite !== undefined) {
    if (![0, 1, 2, 3].includes(geosite)) {
      throw new CapabilityError(400, "validation_error", "geositeDataSource must be 0 | 1 | 2 | 3");
    }
    patch.geositeDataSource = geosite as GeositeDataSourceCode;
  }

  const outboundMode = optTrimmedString(args, "outboundMode");
  if (outboundMode !== undefined) patch.outboundMode = outboundMode;

  const urlTestUrl = optTrimmedString(args, "urlTestUrl");
  if (urlTestUrl !== undefined) patch.urlTestUrl = urlTestUrl;

  const urlTestTimeoutMs = optNumber(args, "urlTestTimeoutMs");
  if (urlTestTimeoutMs !== undefined) {
    patch.urlTestTimeoutMs = Math.max(500, Math.min(30000, Math.round(urlTestTimeoutMs)));
  }

  const bypass = optStringArray(args, "systemProxyBypass");
  if (bypass !== undefined) patch.systemProxyBypass = bypass;

  const subUa = optTrimmedString(args, "subscriptionUserAgent");
  if (subUa !== undefined) patch.subscriptionUserAgent = subUa;

  const cachePolicy = optTrimmedString(args, "kernelCacheCleanupPolicy");
  if (cachePolicy !== undefined) {
    if (!VALID_CACHE_POLICIES.has(cachePolicy as KernelCacheCleanupPolicy)) {
      throw new CapabilityError(400, "validation_error", `Unsupported kernelCacheCleanupPolicy: ${cachePolicy}`);
    }
    patch.kernelCacheCleanupPolicy = cachePolicy as KernelCacheCleanupPolicy;
  }

  const theme = optTrimmedString(args, "theme");
  if (theme !== undefined) {
    if (!VALID_THEMES.has(theme as ThemeMode)) {
      throw new CapabilityError(400, "validation_error", `Unsupported theme: ${theme}`);
    }
    patch.theme = theme as ThemeMode;
  }

  const backdrop = optTrimmedString(args, "windowBackdrop");
  if (backdrop !== undefined) {
    if (!VALID_BACKDROPS.has(backdrop as WindowBackdropMode)) {
      throw new CapabilityError(400, "validation_error", `Unsupported windowBackdrop: ${backdrop}`);
    }
    patch.windowBackdrop = backdrop as WindowBackdropMode;
  }

  const accent = optTrimmedString(args, "accentColor");
  if (accent !== undefined) {
    if (!VALID_ACCENTS.has(accent as AccentColor)) {
      throw new CapabilityError(400, "validation_error", `Unsupported accentColor: ${accent}`);
    }
    patch.accentColor = accent as AccentColor;
  }

  const lang = optTrimmedString(args, "language");
  if (lang !== undefined) {
    if (!VALID_LANGS.has(lang as LanguageCode)) {
      throw new CapabilityError(400, "validation_error", `Unsupported language: ${lang}`);
    }
    patch.language = lang as LanguageCode;
  }

  const editorFontSize = optNumber(args, "editorFontSize");
  if (editorFontSize !== undefined) {
    patch.editorFontSize = Math.max(10, Math.min(24, Math.round(editorFontSize)));
  }

  for (const bKey of [
    "launchAtStartup",
    "silentStart",
    "minimizeToTray",
    "autoConnect",
    "autoCheckAppUpdate",
    "privacyMode",
    "autoDisconnectOnSwitch",
    "useProxyForRemoteUpdates",
  ] as const) {
    const bv = optBool(args, bKey);
    if (bv !== undefined) patch[bKey] = bv;
  }

  return patch;
}

export async function dispatchSystemTool(tool: string, args: JsonObj): Promise<HandlerResult> {
  switch (tool) {
    case "get_status": {
      const prefs = preferences();
      const sel = selectedProfile();
      const k = kernelInfo();
      return {
        handled: true,
        value: {
          service: getAppBrand().appSlug,
          serviceStatus: serviceStatus(),
          uptimeSeconds: uptimeSeconds(),
          outboundMode: prefs.outboundMode,
          systemProxyEnabled: prefs.systemProxyEnabled,
          tunEnabled: prefs.tunEnabled,
          mixedPort: prefs.mixedPort,
          allowLan: prefs.allowLan,
          kernel: {
            type: prefs.kernelType,
            installed: k.installed,
            version: k.version,
            supported: k.supported,
          },
          selectedProfile: sel ? { id: sel.id, name: sel.name, type: sel.type } : null,
          traffic: trafficStats(),
          counts: {
            profiles: profiles().length,
            overrides: overrides().length,
            customRules: prefs.customRules.length,
            ruleTemplates: allRuleTemplates().length,
            groups: groups().length,
            connections: connections().length,
            logs: logs().length,
          },
        },
      };
    }

    case "control_service": {
      const action = reqString(args, "action");
      if (action === "start") {
        const ok = await startService();
        return { handled: true, value: { ok, serviceStatus: serviceStatus() } };
      }
      if (action === "stop") {
        await stopService();
        return { handled: true, value: { ok: true, serviceStatus: serviceStatus() } };
      }
      if (action === "toggle") {
        await toggleService();
        return { handled: true, value: { ok: true, serviceStatus: serviceStatus() } };
      }
      if (action === "restart") {
        if (serviceStatus() === "running") {
          const ok = await fastRestartCore({ reason: "ai-api-restart" });
          return { handled: true, value: { ok, serviceStatus: serviceStatus() } };
        }
        const ok = await startService();
        return { handled: true, value: { ok, serviceStatus: serviceStatus() } };
      }
      if (action === "reload") {
        if (serviceStatus() !== "running") {
          throw new CapabilityError(409, "service_not_running", "Service is not running; cannot hot-reload");
        }
        const ok = await applyLiveConfigReload();
        return { handled: true, value: { ok, serviceStatus: serviceStatus() } };
      }
      throw new CapabilityError(400, "validation_error", `Unsupported action: ${action}`);
    }

    case "set_outbound_mode": {
      const mode = reqString(args, "mode");
      await setOutboundModeAction(mode);
      return { handled: true, value: { outboundMode: preferences().outboundMode } };
    }

    case "set_system_proxy": {
      const enabled = optBool(args, "enabled");
      if (enabled === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      await updatePreferences({ systemProxyEnabled: enabled });
      return { handled: true, value: { systemProxyEnabled: preferences().systemProxyEnabled } };
    }

    case "set_tun": {
      const enabled = optBool(args, "enabled");
      if (enabled === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      await requestTunToggle(enabled);
      return { handled: true, value: { tunEnabled: preferences().tunEnabled } };
    }

    case "navigate_ui": {
      const tab = optTrimmedString(args, "tab");
      const stab = optTrimmedString(args, "settings_tab");
      const vis = optBool(args, "window_visible");
      const priv = optBool(args, "privacy_mode");
      if (tab) {
        if (!VALID_NAV_TABS.has(tab as NavTab)) {
          throw new CapabilityError(400, "validation_error", `Unknown tab: ${tab}`);
        }
        activeTab.set(tab as NavTab);
      }
      if (stab) {
        if (!VALID_SETTINGS_TABS.has(stab as SettingsCategory)) {
          throw new CapabilityError(400, "validation_error", `Unknown settings tab: ${stab}`);
        }
        activeTab.set("settings");
        settingsActiveTab.set(stab as SettingsCategory);
      }
      if (vis !== undefined) {
        windowVisible.set(vis);
      }
      if (priv !== undefined && priv !== privacyMode()) {
        await togglePrivacyMode();
      }
      return {
        handled: true,
        value: {
          activeTab: activeTab(),
          settingsActiveTab: settingsActiveTab(),
          windowVisible: windowVisible(),
          privacyMode: privacyMode(),
        },
      };
    }

    case "probe_connectivity": {
      await testConnectivityAll();
      return { handled: true, value: { results: connectivityResults() } };
    }

    case "get_preferences": {
      return {
        handled: true,
        value: sanitizePreferencesForAi(preferences() as unknown as Record<string, unknown>),
      };
    }

    case "update_preferences": {
      const patch = buildPreferencePatch(args);
      await updatePreferences(patch);
      return {
        handled: true,
        value: sanitizePreferencesForAi(preferences() as unknown as Record<string, unknown>),
      };
    }

    case "get_kernel_status": {
      return {
        handled: true,
        value: {
          kernelType: preferences().kernelType,
          availableTypes: getAppBrand().kernelTypes,
          info: kernelInfo(),
          latestCheck: latestKernelCheck(),
        },
      };
    }

    case "switch_kernel": {
      const kt = reqString(args, "kernel_type") as KernelType;
      const allowed = getAppBrand().kernelTypes;
      if (!allowed.includes(kt)) {
        throw new CapabilityError(
          400,
          "validation_error",
          `Kernel "${kt}" is not supported by this app; allowed: ${allowed.join(", ")}`,
        );
      }
      await updatePreferences({ kernelType: kt });
      return {
        handled: true,
        value: { kernelType: preferences().kernelType, info: kernelInfo() },
      };
    }

    case "check_kernel_update": {
      await checkLatestKernelAction();
      return {
        handled: true,
        value: {
          kernelType: preferences().kernelType,
          info: kernelInfo(),
          latestCheck: latestKernelCheck(),
        },
      };
    }

    case "install_latest_kernel": {
      await updateKernelLatest();
      return {
        handled: true,
        value: {
          kernelType: preferences().kernelType,
          info: kernelInfo(),
        },
      };
    }

    case "update_geo_data": {
      await updateGeoDataAction();
      return { handled: true, value: { ok: true } };
    }

    case "clear_kernel_cache": {
      await clearKernelCacheAction();
      return { handled: true, value: { ok: true } };
    }

    case "list_connections": {
      const search = (optTrimmedString(args, "search") ?? "").toLowerCase();
      const limit = Math.max(1, Math.min(500, Math.round(optNumber(args, "limit") ?? 100)));
      const all = connections();
      const filtered = search
        ? all.filter((c) => {
            const hay = [
              c.metadata.host,
              c.metadata.destinationIP,
              c.metadata.processPath,
              c.rule,
              c.rulePayload,
              ...c.chains,
            ]
              .filter(Boolean)
              .join(" ")
              .toLowerCase();
            return hay.includes(search);
          })
        : all;
      return {
        handled: true,
        value: {
          total: all.length,
          matched: filtered.length,
          connections: filtered.slice(0, limit),
        },
      };
    }

    case "close_connections": {
      const connId = optTrimmedString(args, "connection_id");
      const all = optBool(args, "all") === true;
      if (all) {
        await closeAllConnectionsAction();
        return { handled: true, value: { closedAll: true } };
      }
      if (!connId) {
        throw new CapabilityError(400, "validation_error", "connection_id or all: true is required");
      }
      await closeConnectionById(connId);
      return { handled: true, value: { closedId: connId } };
    }

    case "get_logs": {
      const level = optTrimmedString(args, "level")?.toLowerCase();
      const source = optTrimmedString(args, "source")?.toLowerCase();
      const search = (optTrimmedString(args, "search") ?? "").toLowerCase();
      const limit = Math.max(1, Math.min(500, Math.round(optNumber(args, "limit") ?? 100)));
      const all = logs();
      const filtered = all.filter((entry) => {
        if (level && entry.level.toLowerCase() !== level) return false;
        if (source && entry.source.toLowerCase() !== source) return false;
        if (search && !entry.message.toLowerCase().includes(search)) return false;
        return true;
      });
      return {
        handled: true,
        value: {
          total: all.length,
          matched: filtered.length,
          logs: filtered.slice(-limit),
        },
      };
    }

    case "clear_logs": {
      await clearLogsDataAction();
      return { handled: true, value: { ok: true } };
    }

    default:
      return { handled: false };
  }
}
