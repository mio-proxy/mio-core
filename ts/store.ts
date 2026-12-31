import fs from "fs/promises";
import os from "os";
import path from "path";
import process from "process";
import { Clipboard, Picker, batch, computed, effect, linkedSignal, openUrl, platform, setColorScheme, signal, type ImageAsset } from "nsh";
import { AlertDialog } from "nsh/base";
import { Application, type WindowProgress } from "nsh/desktop";
import {
  DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES,
  DOWNLOAD_MIRROR_OPTIONS,
  LOCAL_PREFERENCE_KEYS,
  PLATFORM_PREFERENCE_KEYS,
  SYNCED_PREFERENCE_KEYS,
  buildDefaultPreferences,
  buildProxyShellCommand,
  collectUniqueLeafTargets,
  extractOtherPlatformPreferences,
  getKernelDisplayName,
  mergeAppPreferences,
  normalizePlatformKey,
  pickDefaultGlobalExit,
  recalculateEffectiveDelays,
  serializePersistedPreferences,
  shouldClearKernelCache,
  shouldRefreshRemoteProfile,
  splitAppPreferences,
} from "./config";
import { DEFAULT_CONNECTIVITY_TARGETS, probeAllTargets } from "./connectivity";
import { fetchOutboundIp } from "./outboundIp";
import { formatBytes } from "./format";
import { translate, type TranslationKey } from "./i18n";
import { parseExternalImportInput } from "./importLink";
import {
  BUILTIN_RULE_TEMPLATES,
  DEFAULT_RULE_TEMPLATE_ID,
  buildConvertTemplateSpec,
  resolveRuleTemplate,
} from "./ruleTemplates";
import {
  APP_UPDATE_AUTO_COOLDOWN_MS,
  APP_UPDATE_QUIET_RETRY_COOLDOWN_MS,
  checkAppUpdateWithMirrors,
  downloadAppUpdateWithMirrors,
  getAppShellMetadata,
  installAppUpdateAndRestart,
  installAppUpdateOnQuit,
  isAppUpdateAbortError,
  shouldThrottleAutoUpdateCheck,
  type AppUpdate,
  type AppUpdateStatus,
  type UpdateProgress,
} from "./updater";
import type {
  AndroidInstalledApp,
  AppBrandConfig,
  AppPreferences,
  BackupPreview,
  BackupRestoreReport,
  BackupSummary,
  CloudSyncPublicConfig,
  CloudTestReport,
  CloudUploadReport,
  ConnectionItem,
  ConnectivityResult,
  CopyShellFormat,
  CoreCapabilities,
  CustomRuleItem,
  CustomRuleMatchType,
  CustomRulePosition,
  DataDirInfo,
  DnsOverrideConfig,
  InboundOutboundSummary,
  KernelDownloadProgress,
  KernelInfo,
  KernelLatestCheckResult,
  KernelType,
  LocalPreferences,
  LogEntry,
  LogLevel,
  LogSource,
  NavTab,
  OutboundGroup,
  OutboundIpState,
  OutboundMode,
  OutboundNode,
  OverrideItem,
  OverrideKind,
  OverrideLogLine,
  OverridePipelineResult,
  OverrideScope,
  OverrideSourceType,
  PersistedPreferencesFile,
  PlatformKey,
  PlatformPreferences,
  PreparedRuntime,
  PrivilegeStatus,
  ProfileConvertConfig,
  ProfileItem,
  ProfileRuntimeOverrides,
  ProfileType,
  ProxyCoreAdapter,
  ProxyProviderItem,
  RuleProviderItem,
  RuleTemplateItem,
  RuntimeRuleItem,
  SaveCloudSyncInput,
  ServiceStatus,
  SettingsCategory,
  SubscriptionUserinfo,
  TerminalShell,
  ToastItem,
  TrafficStats,
  UwpLoopbackStatus,
} from "./types";

const HISTORY_LEN = 48;
const MAX_UI_LOGS = 1000;
const SKIP_LOG_DRAIN = 0xffffffff;
const VALID_LOG_LEVELS = new Set<LogLevel>(["trace", "debug", "info", "warn", "error", "fatal", "panic"]);

function emptyHistory(): number[] {
  return Array.from({ length: HISTORY_LEN }, () => 0);
}

export function appendTrafficSample(history: number[], nextVal: number): number[] {
  if (nextVal <= 0 && history.every((v) => v <= 0)) {
    return history;
  }
  return [...history.slice(1), nextVal];
}

function normalizeLogLevel(raw: string): LogLevel {
  const lower = raw.toLowerCase() as LogLevel;
  return VALID_LOG_LEVELS.has(lower) ? lower : "info";
}

function nowHms(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function uint8ToBase64(bytes: Uint8Array): string {
  const step = 0x8000;
  const parts: string[] = [];
  for (let i = 0; i < bytes.length; i += step) {
    const sub = bytes.subarray(i, Math.min(i + step, bytes.length));
    parts.push(String.fromCharCode(...sub));
  }
  return btoa(parts.join(""));
}

const DEFAULT_BRAND: AppBrandConfig = {
  appName: "MioBox",
  appId: "com.mioproxy.miobox",
  appSlug: "miobox",
  version: "1.0.0",
  kernelName: "sing-box",
  configFormat: "json",
  defaultAccent: "blue",
  defaultMixedPort: 7890,
  defaultApiPort: 9091,
  defaultSubscriptionUa: "sing-box miobox",
  minKernelLabel: "1.14.0",
  kernelTypes: ["stable", "prerelease", "ref1nd-stable", "ref1nd-prerelease"],
  orgUrl: "https://github.com/mio-proxy",
  githubUrl: "https://github.com/mio-proxy/miobox",
  telegramUrl: "https://t.me/+fwutL7igOTk3ZmFl",
  subtitleKey: "brandSubtitleDefault",
};

let activeBrand: AppBrandConfig = DEFAULT_BRAND;
let activeAdapter: ProxyCoreAdapter | null = null;
let activeAppIcon: ImageAsset | string = "";
let activeTrayIcon: ImageAsset | string = "";
let activeMacosTrayIcon: ImageAsset | string = "";

export function getAppBrand(): AppBrandConfig {
  return activeBrand;
}

export function getAppAssets(): {
  appIcon: ImageAsset | string;
  trayIcon: ImageAsset | string;
  macosTrayIcon: ImageAsset | string;
} {
  return {
    appIcon: activeAppIcon,
    trayIcon: activeTrayIcon,
    macosTrayIcon: activeMacosTrayIcon,
  };
}

export function getCoreCapabilities(): CoreCapabilities {
  return (
    activeAdapter?.capabilities ?? {
      hotReloadConfig: false,
      hotPatchOverrides: false,
      hotToggleTun: false,
    }
  );
}

export function getAgentApiAdapter() {
  return activeAdapter?.agentApi ?? null;
}

export function markMacosTrayIconTemplate(): boolean {
  return activeAdapter?.markTrayIconTemplate?.() ?? false;
}

function requireAdapter(): ProxyCoreAdapter {
  if (!activeAdapter) {
    throw new Error("ProxyCoreAdapter has not been configured");
  }
  return activeAdapter;
}

export interface AppPaths {
  root: string;
  profilesDir: string;
  overridesDir: string;
  localDir: string;
  binDir: string;
  runtimeDir: string;
  cacheDir: string;
  preferencesFile: string;
  localsFile: string;
  cloudSyncFile: string;
  subscriptionMetaFile: string;
  profilesIndexFile: string;
  overridesIndexFile: string;
  ruleTemplatesFile: string;
}

function resolveDefaultDataRoot(): string {
  let root = process.dataDir ?? "";
  if (!root) {
    const dirId = activeBrand.appId || activeBrand.appSlug || "com.mioproxy.miobox";
    if (process.platform === "windows") {
      const base = process.env.APPDATA || process.env.LOCALAPPDATA || process.env.USERPROFILE || ".";
      root = path.join(base, dirId);
    } else if (process.platform === "macos") {
      root = path.join(os.homedir(), "Library", "Application Support", dirId);
    } else {
      const base = process.env.XDG_DATA_HOME || path.join(os.homedir(), ".local", "share");
      root = path.join(base, dirId);
    }
  }
  return root;
}

let androidVpnMemoryBytes = 0;
let androidVpnMemoryFetchedAt = 0;
let androidVpnMemoryInFlight = false;

function refreshAndroidVpnMemoryBytes(): void {
  if (platform.os !== "android" || androidVpnMemoryInFlight) return;
  const now = Date.now();
  if (androidVpnMemoryBytes > 0 && now - androidVpnMemoryFetchedAt < 1800) {
    return;
  }
  androidVpnMemoryFetchedAt = now;
  androidVpnMemoryInFlight = true;
  const root = getAppPaths().root;
  const candidates = Array.from(
    new Set([
      path.join(root, "vpn-memory"),
      path.join(path.dirname(root), "vpn-memory"),
      path.join(path.dirname(path.dirname(root)), "vpn-memory"),
      `/data/user/0/${activeBrand.appId}/files/vpn-memory`,
    ]),
  );
  void (async () => {
    try {
      for (const file of candidates) {
        try {
          const text = activeAdapter?.readDataFile
            ? await activeAdapter.readDataFile(file)
            : await fs.readFile(file, "utf8");
          if (text == null) continue;
          const parsed = Number(text.trim());
          if (Number.isFinite(parsed) && parsed > 0) {
            androidVpnMemoryBytes = parsed;
            if (serviceStatus() === "running") {
              trafficStats.update((prev) =>
                prev.memoryBytes === parsed ? prev : { ...prev, memoryBytes: parsed },
              );
            }
            return;
          }
        } catch {
          // Try next candidate
        }
      }
    } finally {
      androidVpnMemoryInFlight = false;
    }
  })();
}

export function getAppPaths(): AppPaths {
  const defaultRoot = resolveDefaultDataRoot();
  let root = dataDirInfo().activeDir;
  if (!root) {
    if (activeAdapter?.getDataDirInfo) {
      const info = activeAdapter.getDataDirInfo(defaultRoot);
      if (info && typeof (info as Promise<DataDirInfo>).then !== "function") {
        const syncInfo = info as DataDirInfo;
        dataDirInfo.set(syncInfo);
        root = syncInfo.activeDir || defaultRoot;
      } else {
        root = defaultRoot;
      }
    } else {
      root = defaultRoot;
    }
  }
  const localDir = path.join(root, "local");
  return {
    root,
    profilesDir: path.join(root, "profiles"),
    overridesDir: path.join(root, "overrides"),
    localDir,
    binDir: path.join(localDir, "bin"),
    runtimeDir: path.join(localDir, "runtime"),
    cacheDir: path.join(localDir, "cache"),
    preferencesFile: path.join(root, "preferences.json"),
    localsFile: path.join(localDir, "locals.json"),
    cloudSyncFile: path.join(localDir, "cloud_sync.json"),
    subscriptionMetaFile: path.join(localDir, "subscription_meta.json"),
    profilesIndexFile: path.join(root, "profiles.json"),
    overridesIndexFile: path.join(root, "overrides.json"),
    ruleTemplatesFile: path.join(root, "rule_templates.json"),
  };
}

async function ensureDir(dirPath: string): Promise<void> {
  if (dataDirInfo().isPortable && activeAdapter?.ensureDataDir) {
    await activeAdapter.ensureDataDir(dirPath);
    return;
  }
  await fs.mkdir(dirPath, { recursive: true });
}

async function readTextFile(filePath: string): Promise<string | null> {
  if (dataDirInfo().isPortable && activeAdapter?.readDataFile) {
    return await activeAdapter.readDataFile(filePath);
  }
  if (!(await fs.exists(filePath))) return null;
  return await fs.readFile(filePath, "utf8");
}

async function writeTextFile(filePath: string, content: string): Promise<void> {
  if (dataDirInfo().isPortable && activeAdapter?.writeDataFile) {
    await activeAdapter.writeDataFile(filePath, content);
    return;
  }
  await fs.writeFile(filePath, content);
}

async function removeFile(filePath: string): Promise<void> {
  if (dataDirInfo().isPortable && activeAdapter?.removeDataFile) {
    await activeAdapter.removeDataFile(filePath);
    return;
  }
  await fs.unlink(filePath);
}

export async function ensureAppDirs(): Promise<AppPaths> {
  const p = getAppPaths();
  try {
    await ensureDir(p.root);
    await ensureDir(p.profilesDir);
    await ensureDir(p.overridesDir);
    await ensureDir(p.localDir);
    await ensureDir(p.binDir);
    await ensureDir(p.runtimeDir);
    await ensureDir(p.cacheDir);
  } catch {
    // Headless test runs may run without filesystem permissions
  }
  return p;
}

// Reactive State Signals
export const activeTab = signal<NavTab>("dashboard");
export const settingsActiveTab = signal<SettingsCategory>(platform.desktop ? "kernel" : "general");
export const windowVisible = signal<boolean>(true);
export const windowFocused = signal<boolean>(true);
export const serviceStatus = signal<ServiceStatus>("stopped");
export const uptimeSeconds = signal<number>(0);

export const dataDirInfo = signal<DataDirInfo>({
  activeDir: "",
  defaultDir: "",
  portableDir: "",
  isPortable: false,
  canTogglePortable: false,
});
export const appUpdateStatus = signal<AppUpdateStatus>(
  getAppShellMetadata().hasPackagedShell ? "idle" : "development",
);
export const availableAppUpdate = signal<AppUpdate | null>(null);
export const appUpdateProgress = signal<UpdateProgress | null>(null);
export const appUpdateSource = signal<string>("");
export const appUpdateError = signal<string>("");
export const appUpdateLastCheckedAt = signal<number | null>(null);
export const hasAppUpdateBadge = computed<boolean>(() => {
  const s = appUpdateStatus();
  if (s === "available" || s === "downloading" || s === "ready" || s === "installing") {
    return true;
  }
  return s === "error" && availableAppUpdate() !== null;
});
export const uwpLoopbackStatus = signal<UwpLoopbackStatus>({
  supported: false,
  exemptCount: 0,
  totalCount: 0,
});
export const uwpLoopbackBusy = signal<boolean>(false);
export const cloudSyncConfig = signal<CloudSyncPublicConfig | null>(null);
export const backupBusy = signal<boolean>(false);
export const uiRevision = signal<number>(0);

export const preferences = signal<AppPreferences>(buildDefaultPreferences(DEFAULT_BRAND));
export const profiles = signal<ProfileItem[]>([]);
export const overrides = signal<OverrideItem[]>([]);
export const customRuleTemplates = signal<RuleTemplateItem[]>([]);
export const allRuleTemplates = computed<RuleTemplateItem[]>(() => [
  ...BUILTIN_RULE_TEMPLATES,
  ...customRuleTemplates(),
]);
export const subscriptionMetaMap = signal<Record<string, SubscriptionUserinfo>>({});
export const kernelInfo = signal<KernelInfo>({
  installed: false,
  version: "",
  path: "",
  source: "none",
  supported: true,
  versionError: null,
});
export const kernelBusy = signal<boolean>(false);
export const kernelChecking = signal<boolean>(false);
export const geoUpdating = signal<boolean>(false);
export const latestKernelCheck = signal<KernelLatestCheckResult | null>(null);
export const kernelBusyMessage = signal<string>("");
export const kernelDownloadProgress = signal<KernelDownloadProgress | null>(null);
export const windowTaskbarProgress = computed<WindowProgress | null>(() => {
  const p = kernelDownloadProgress();
  if (p && p.active) {
    if (p.phase === "downloading" && p.totalBytes && p.totalBytes > 0) {
      return {
        state: "normal",
        value: Math.max(0, Math.min(1, p.downloadedBytes / p.totalBytes)),
      } satisfies WindowProgress;
    }
    return { state: "indeterminate" } satisfies WindowProgress;
  }
  if (appUpdateStatus() === "downloading") {
    const up = appUpdateProgress();
    if (up && typeof up.total === "number" && up.total > 0) {
      return {
        state: "normal",
        value: Math.max(0, Math.min(1, up.received / up.total)),
      } satisfies WindowProgress;
    }
    return { state: "indeterminate" } satisfies WindowProgress;
  }
  return null;
});

export const trafficStats = signal<TrafficStats>({
  uploadSpeed: 0,
  downloadSpeed: 0,
  uploadTotal: 0,
  downloadTotal: 0,
  memoryBytes: 0,
  goroutines: 0,
  uploadHistory: emptyHistory(),
  downloadHistory: emptyHistory(),
});
export const processIcons = signal<Record<string, string | null>>({});
export const privacyMode = computed<boolean>(() => Boolean(preferences().privacyMode));

export async function togglePrivacyMode(): Promise<void> {
  await updatePreferences({ privacyMode: !preferences().privacyMode });
}

export const ioSummary = signal<InboundOutboundSummary>({ inboundCount: 0, outboundCount: 0 });
export const connectivityResults = signal<ConnectivityResult[]>(
  DEFAULT_CONNECTIVITY_TARGETS.map((t) => ({ ...t })),
);
export const outboundIp = signal<OutboundIpState>({
  loading: false,
  info: null,
  error: null,
});

export const groups = signal<OutboundGroup[]>([]);
const connectionsStreaming = computed(
  () => serviceStatus() === "running" && activeTab() === "connections" && windowVisible(),
);
const logsStreaming = computed(
  () => serviceStatus() === "running" && activeTab() === "logs" && windowVisible(),
);
export const connections = linkedSignal<ConnectionItem[]>(() => {
  connectionsStreaming();
  return [];
});
export const logs = signal<LogEntry[]>([]);
export const toasts = signal<ToastItem[]>([]);
export const privilegeStatus = signal<PrivilegeStatus>({
  isElevated: false,
  platform: process.platform,
  arch: process.arch,
  canUseTun: false,
  supportsUacRelaunch: process.platform === "windows",
  helperAvailable: false,
  helperRegistered: false,
  elevationMode: "unsupported",
});
export const lastStartError = signal<string>("");
export const availableModes = signal<string[]>(["rule", "global", "direct"]);
export const runtimeRules = signal<RuntimeRuleItem[]>([]);
export const proxyProviders = signal<ProxyProviderItem[]>([]);
export const ruleProviders = signal<RuleProviderItem[]>([]);
export const rulesProvidersLoading = signal<boolean>(false);
export const updatingProviderName = signal<string | null>(null);
export const pendingProfilesSegment = signal<"profiles" | "templates" | "overrides" | "liveRules" | null>(null);
export const pendingOpenDns = signal<boolean>(false);

export const selectedProfile = computed<ProfileItem | null>(() => {
  const list = profiles();
  const id = preferences().selectedProfileId;
  return list.find((p) => p.id === id) ?? list[0] ?? null;
});

export const t = (key: TranslationKey, vars?: Record<string, string>): string => {
  return translate(preferences().language, key, activeBrand, {
    kernelName: getKernelDisplayName(activeBrand, preferences().kernelType),
    ...vars,
  });
};

export function reportGuiCrash(source: string, error: unknown): string | null {
  let message = "";
  let stack = "";
  if (error instanceof Error) {
    message = `${error.name}: ${error.message}`;
    stack = error.stack ?? "";
  } else if (error && typeof error === "object") {
    const rec = error as Record<string, unknown>;
    const inner = rec.reason ?? rec.error;
    if (inner instanceof Error) {
      message = `${inner.name}: ${inner.message}`;
      stack = inner.stack ?? "";
    } else if (typeof rec.message === "string") {
      message = rec.message;
      stack = typeof rec.stack === "string" ? rec.stack : "";
    } else {
      try {
        message = JSON.stringify(error);
      } catch {
        message = String(error);
      }
    }
  } else {
    message = String(error ?? "Unknown error");
  }

  try {
    return activeAdapter?.recordGuiCrash?.(source, message, stack) ?? null;
  } catch {
    return null;
  }
}

let guiCrashHandlersInstalled = false;

function installGlobalGuiCrashHandlers(): void {
  try {
    activeAdapter?.setCrashLogDir?.(getAppPaths().root);
  } catch {
    // Ignore early crash-dir binding errors
  }

  if (guiCrashHandlersInstalled) return;
  guiCrashHandlersInstalled = true;

  const g = globalThis as Record<string, unknown>;
  if (typeof g.addEventListener === "function") {
    const addListener = g.addEventListener as (type: string, listener: (evt: unknown) => void) => void;
    addListener("error", (evt) => {
      reportGuiCrash("JS.UncaughtError", evt);
    });
    addListener("unhandledrejection", (evt) => {
      reportGuiCrash("JS.UnhandledRejection", evt);
    });
  }
}

export function configureMioApp(opts: {
  brand: AppBrandConfig;
  adapter: ProxyCoreAdapter;
  appIcon: ImageAsset | string;
  trayIcon: ImageAsset | string;
  macosTrayIcon?: ImageAsset | string;
}): void {
  activeBrand = opts.brand;
  activeAdapter = opts.adapter;
  activeAppIcon = opts.appIcon;
  activeTrayIcon = opts.trayIcon;
  activeMacosTrayIcon = opts.macosTrayIcon ?? "";
  installGlobalGuiCrashHandlers();
  preferences.set(buildDefaultPreferences(opts.brand));
  privilegeStatus.set(opts.adapter.getPrivilegeStatus());
}

let toastSeq = 1;
let uiLogSeq = 1;
let lastCoreLogId = 0;
let lastConnectionsRaw: string | null = null;
let activeRuntimeEndpoint: PreparedRuntime | null = null;
let runningCoreElevated = false;
let uptimeBaselineSecs: number | null = null;
const inFlightProcessIcons = new Set<string>();
const PROCESS_ICON_CACHE_LIMIT = 128;
const PROCESS_ICON_BATCH_SIZE = 8;

export function requestProcessIcons(rawPaths: readonly string[]): void {
  const resolver = activeAdapter?.resolveProcessIcons;
  if (!resolver) return;
  const current = processIcons();
  const pending: string[] = [];
  const seen = new Set<string>();
  for (const raw of rawPaths) {
    const key = raw.trim();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    if (key in current || inFlightProcessIcons.has(key)) continue;
    pending.push(key);
    if (pending.length >= PROCESS_ICON_BATCH_SIZE) break;
  }
  if (pending.length === 0) return;
  for (const key of pending) {
    inFlightProcessIcons.add(key);
  }
  void resolver(pending)
    .then((resolved) => {
      processIcons.update((prev) => {
        const next: Record<string, string | null> = { ...prev };
        for (const key of pending) {
          const val = resolved[key];
          next[key] = typeof val === "string" && val.length > 0 ? val : null;
        }
        const keys = Object.keys(next);
        if (keys.length > PROCESS_ICON_CACHE_LIMIT) {
          const dropCount = keys.length - PROCESS_ICON_CACHE_LIMIT;
          for (let i = 0; i < dropCount; i++) {
            delete next[keys[i]!];
          }
        }
        return next;
      });
    })
    .catch(() => {
      processIcons.update((prev) => {
        const next: Record<string, string | null> = { ...prev };
        for (const key of pending) {
          if (!(key in next)) next[key] = null;
        }
        return next;
      });
    })
    .finally(() => {
      for (const key of pending) {
        inFlightProcessIcons.delete(key);
      }
    });
}
let pollTimer: ReturnType<typeof setInterval> | null = null;
let autoUpdateTimer: ReturnType<typeof setInterval> | null = null;
let appUpdatePeriodicTimer: ReturnType<typeof setInterval> | null = null;
let appUpdateStartupTimer: ReturnType<typeof setTimeout> | null = null;
let appUpdateConnectTimer: ReturnType<typeof setTimeout> | null = null;
let boundAppUpdateSource: string | null = null;
let appUpdateCheckInFlight = false;
let appUpdateDownloadInFlight = false;
let lastQuietUpdateFailureAt: number | null = null;
let lastNotifiedUpdateVersion: string | null = null;
let trayTrimTimer: ReturnType<typeof setTimeout> | null = null;
let connectivityProbeTimer: ReturnType<typeof setTimeout> | null = null;
let connectivityTestSeq = 0;
let outboundIpProbeTimer: ReturnType<typeof setTimeout> | null = null;
let outboundIpSeq = 0;
let initialized = false;

function cancelScheduledConnectivityProbe(): void {
  if (connectivityProbeTimer !== null) {
    clearTimeout(connectivityProbeTimer);
    connectivityProbeTimer = null;
  }
}

function scheduleConnectivityProbe(delayMs = 450): void {
  cancelScheduledConnectivityProbe();
  connectivityProbeTimer = setTimeout(() => {
    connectivityProbeTimer = null;
    if (serviceStatus() === "running") {
      void testConnectivityAll();
    }
  }, delayMs);
}

function cancelScheduledOutboundIpProbe(): void {
  if (outboundIpProbeTimer !== null) {
    clearTimeout(outboundIpProbeTimer);
    outboundIpProbeTimer = null;
  }
}

function scheduleOutboundIpProbe(delayMs = 600): void {
  cancelScheduledOutboundIpProbe();
  outboundIpProbeTimer = setTimeout(() => {
    outboundIpProbeTimer = null;
    if (serviceStatus() === "running" && windowVisible()) {
      void refreshOutboundIp({ silent: true });
    }
  }, delayMs);
}
let connectionsSyncWired = false;
let logsSyncWired = false;

export function appendLogsBatch(
  entries: Array<{ timestamp?: string; tsMs?: number; level: string; message: string; source: LogSource }>,
): void {
  if (entries.length === 0) return;
  const fallbackNow = Date.now();
  const mapped: LogEntry[] = entries.map((e) => ({
    id: uiLogSeq++,
    timestamp: e.timestamp || nowHms(),
    tsMs: typeof e.tsMs === "number" && e.tsMs > 0 ? e.tsMs : fallbackNow,
    level: normalizeLogLevel(e.level),
    message: e.message,
    source: e.source,
  }));
  logs.update((prev) => {
    let next: LogEntry[];
    if (prev.length === 0 || mapped[0]!.tsMs! >= (prev[prev.length - 1]!.tsMs ?? 0)) {
      next = [...prev, ...mapped];
    } else {
      next = [...prev, ...mapped].sort((a, b) => (a.tsMs ?? 0) - (b.tsMs ?? 0) || a.id - b.id);
    }
    return next.length > MAX_UI_LOGS ? next.slice(next.length - MAX_UI_LOGS) : next;
  });
}

export function appendAppLog(level: LogLevel, message: string): void {
  appendLogsBatch([{ timestamp: nowHms(), level, message, source: "app" }]);
}

export function addToast(
  kind: ToastItem["kind"],
  title: string,
  message = "",
  options?: { actionLabel?: string; onAction?: () => void; durationMs?: number },
): void {
  const id = toastSeq++;
  toasts.update((prev) => [
    ...prev.slice(-3),
    {
      id,
      kind,
      title,
      message,
      actionLabel: options?.actionLabel,
      onAction: options?.onAction,
    },
  ]);
  setTimeout(() => {
    toasts.update((prev) => prev.filter((item) => item.id !== id));
  }, options?.durationMs ?? 4200);
}

export function dismissToast(id: number): void {
  toasts.update((prev) => prev.filter((item) => item.id !== id));
}

function stopCorePolling(): void {
  if (pollTimer !== null) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

function pollOnce(forceDrainLogs = false): void {
  if (serviceStatus() !== "running" || !activeAdapter) return;
  try {
    const shouldDrainLogs = forceDrainLogs || (activeTab() === "logs" && windowVisible());
    const snap = activeAdapter.pollCoreState(shouldDrainLogs ? lastCoreLogId : SKIP_LOG_DRAIN);
    if (snap.newLogs.length > 0) {
      lastCoreLogId = snap.newLogs[snap.newLogs.length - 1]!.id;
      appendLogsBatch(
        snap.newLogs.map((l) => ({
          timestamp: l.timestamp,
          tsMs: l.tsMs,
          level: l.level,
          message: l.message,
          source: "core" as const,
        })),
      );
    }

    if (snap.runningElevated !== undefined) {
      runningCoreElevated = snap.runningElevated;
    }

    if (snap.unexpectedExit) {
      runningCoreElevated = false;
      androidVpnMemoryBytes = 0;
      androidVpnMemoryFetchedAt = 0;
      resetGroupTestState();
      uptimeBaselineSecs = null;
      activeRuntimeEndpoint = null;
      stopCorePolling();
      batch(() => {
        serviceStatus.set("stopped");
        uptimeSeconds.set(0);
      });
      if (preferences().systemProxyEnabled) {
        activeAdapter.setSystemProxy(false, preferences().mixedPort).catch(() => undefined);
      }
      appendAppLog("fatal", `${t("startFailed")}: ${snap.unexpectedExit}`);
      addToast("error", t("startFailed"), snap.unexpectedExit);
      return;
    }

    if (uptimeBaselineSecs === null) {
      uptimeBaselineSecs = snap.uptimeSecs;
    }
    const nextUptime = Math.max(0, snap.uptimeSecs - uptimeBaselineSecs);
    if (nextUptime !== uptimeSeconds()) {
      uptimeSeconds.set(nextUptime);
    }

    let effectiveMemoryBytes = snap.memoryBytes;
    if (platform.os === "android") {
      refreshAndroidVpnMemoryBytes();
      effectiveMemoryBytes = androidVpnMemoryBytes;
    }

    const onDashboard = activeTab() === "dashboard";
    trafficStats.update((prev) => {
      const nextUploadSpeed = snap.uploadSpeed >= 0 ? snap.uploadSpeed : prev.uploadSpeed;
      const nextDownloadSpeed = snap.downloadSpeed >= 0 ? snap.downloadSpeed : prev.downloadSpeed;
      const nextUploadTotal = snap.uploadTotal >= 0 ? snap.uploadTotal : prev.uploadTotal;
      const nextDownloadTotal = snap.downloadTotal >= 0 ? snap.downloadTotal : prev.downloadTotal;
      const nextUploadHistory =
        onDashboard && snap.uploadSpeed >= 0
          ? appendTrafficSample(prev.uploadHistory, snap.uploadSpeed)
          : prev.uploadHistory;
      const nextDownloadHistory =
        onDashboard && snap.downloadSpeed >= 0
          ? appendTrafficSample(prev.downloadHistory, snap.downloadSpeed)
          : prev.downloadHistory;

      if (
        nextUploadSpeed === prev.uploadSpeed &&
        nextDownloadSpeed === prev.downloadSpeed &&
        nextUploadTotal === prev.uploadTotal &&
        nextDownloadTotal === prev.downloadTotal &&
        effectiveMemoryBytes === prev.memoryBytes &&
        snap.goroutines === prev.goroutines &&
        nextUploadHistory === prev.uploadHistory &&
        nextDownloadHistory === prev.downloadHistory
      ) {
        return prev;
      }

      return {
        uploadSpeed: nextUploadSpeed,
        downloadSpeed: nextDownloadSpeed,
        uploadTotal: nextUploadTotal,
        downloadTotal: nextDownloadTotal,
        memoryBytes: effectiveMemoryBytes,
        goroutines: snap.goroutines,
        uploadHistory: nextUploadHistory,
        downloadHistory: nextDownloadHistory,
      };
    });

    if (
      typeof snap.groupsRevision === "number" &&
      snap.groupsRevision > 0 &&
      snap.groupsRevision !== lastGroupsRevision
    ) {
      lastGroupsRevision = snap.groupsRevision;
      scheduleGroupsRefresh();
    }

    if (
      activeTab() === "connections" &&
      snap.connectionsJson &&
      snap.connectionsJson !== lastConnectionsRaw
    ) {
      lastConnectionsRaw = snap.connectionsJson;
      try {
        const parsed = JSON.parse(snap.connectionsJson) as { connections?: ConnectionItem[] };
        if (Array.isArray(parsed.connections)) {
          connections.set(
            parsed.connections.map((c) => ({
              ...c,
              active: c.active ?? true,
              chains: Array.isArray(c.chains) ? c.chains : [],
              metadata: {
                network: c.metadata?.network ?? "tcp",
                type: c.metadata?.type ?? "",
                sourceIP: c.metadata?.sourceIP ?? "",
                destinationIP: c.metadata?.destinationIP ?? "",
                sourcePort: String(c.metadata?.sourcePort ?? ""),
                destinationPort: String(c.metadata?.destinationPort ?? ""),
                host: c.metadata?.host ?? "",
                dnsMode: c.metadata?.dnsMode ?? "",
                protocol: c.metadata?.protocol ?? c.metadata?.dnsMode ?? "",
                processPath: c.metadata?.processPath ?? "",
              },
            })),
          );
        }
      } catch {
        // Ignore malformed snapshot frame
      }
    }
  } catch {
    // Ignore transient poll error
  }
}

function drainCoreLogsOnce(): void {
  if (serviceStatus() !== "running" || !activeAdapter) return;
  try {
    const snap = activeAdapter.pollCoreState(lastCoreLogId);
    if (snap.newLogs.length > 0) {
      lastCoreLogId = snap.newLogs[snap.newLogs.length - 1]!.id;
      appendLogsBatch(
        snap.newLogs.map((l) => ({
          timestamp: l.timestamp,
          tsMs: l.tsMs,
          level: l.level,
          message: l.message,
          source: "core" as const,
        })),
      );
    }
  } catch {
    // Ignore transient poll error
  }
}

function startCorePolling(): void {
  stopCorePolling();
  pollTimer = setInterval(pollOnce, 1000);
}

function startAutoUpdateTimer(): void {
  stopAutoUpdateTimer();
  autoUpdateTimer = setInterval(() => {
    if (!windowVisible()) return;
    void refreshDueRemoteProfiles();
  }, 60_000);
}

function stopAutoUpdateTimer(): void {
  if (autoUpdateTimer !== null) {
    clearInterval(autoUpdateTimer);
    autoUpdateTimer = null;
  }
}

function startAppUpdatePeriodicTimer(): void {
  stopAppUpdatePeriodicTimer();
  appUpdatePeriodicTimer = setInterval(() => {
    if (!preferences().autoCheckAppUpdate) return;
    void checkAppUpdate(true);
  }, APP_UPDATE_AUTO_COOLDOWN_MS);
}

function stopAppUpdatePeriodicTimer(): void {
  if (appUpdatePeriodicTimer !== null) {
    clearInterval(appUpdatePeriodicTimer);
    appUpdatePeriodicTimer = null;
  }
}

function clearAppUpdateStartupTimer(): void {
  if (appUpdateStartupTimer !== null) {
    clearTimeout(appUpdateStartupTimer);
    appUpdateStartupTimer = null;
  }
  if (appUpdateConnectTimer !== null) {
    clearTimeout(appUpdateConnectTimer);
    appUpdateConnectTimer = null;
  }
}

function scheduleQuietUpdateCheckAfterConnect(): void {
  if (appUpdateConnectTimer !== null) {
    clearTimeout(appUpdateConnectTimer);
    appUpdateConnectTimer = null;
  }
  if (
    preferences().autoCheckAppUpdate &&
    appUpdateLastCheckedAt() === null &&
    getAppShellMetadata(activeBrand.version).hasPackagedShell
  ) {
    lastQuietUpdateFailureAt = null;
    appUpdateConnectTimer = setTimeout(() => {
      appUpdateConnectTimer = null;
      void checkAppUpdate(true);
    }, 1500);
  }
}

export function openAppUpdateSettings(): void {
  activeTab.set("settings");
  settingsActiveTab.set("about");
  windowVisible.set(true);
}

export function onAboutTabOpened(): void {
  if (
    preferences().autoCheckAppUpdate &&
    appUpdateStatus() === "idle" &&
    getAppShellMetadata(activeBrand.version).hasPackagedShell
  ) {
    void checkAppUpdate(true);
  }
}

export function onWindowFocusChanged(focused: boolean): void {
  windowFocused.set(focused);
  if (focused && preferences().autoCheckAppUpdate) {
    void checkAppUpdate(true);
  }
}

export function onWindowVisibilityChanged(visible: boolean): void {
  windowFocused.set(visible);
  if (trayTrimTimer !== null) {
    clearTimeout(trayTrimTimer);
    trayTrimTimer = null;
  }

  activeAdapter?.setUiActive?.(visible);
  activeAdapter?.setDockVisible?.(visible);

  if (!visible) {
    stopCorePolling();
    stopAutoUpdateTimer();
    lastConnectionsRaw = null;
    if (connections().length > 0) connections.set([]);
    if (Object.keys(processIcons()).length > 0) {
      processIcons.set({});
    }
    trayTrimTimer = setTimeout(() => {
      trayTrimTimer = null;
      if (!windowVisible()) {
        activeAdapter?.trimWorkingSet();
      }
    }, 350);
  } else {
    if (serviceStatus() === "running") {
      pollOnce();
      startCorePolling();
      if (!outboundIp().info && !outboundIp().loading) {
        scheduleOutboundIpProbe(300);
      }
    }
    startAutoUpdateTimer();
    if (preferences().autoCheckAppUpdate) {
      void checkAppUpdate(true);
    }
  }
}

let otherPlatformPreferences: Partial<Record<PlatformKey, Partial<PlatformPreferences>>> = {};

function currentPlatformKey(): PlatformKey {
  if (platform.os === "android") return "android";
  return normalizePlatformKey(process.platform);
}

async function readPersistedPreferenceFiles(
  paths: AppPaths,
  defaults: AppPreferences,
): Promise<{
  syncedMissing: boolean;
  localMissing: boolean;
}> {
  let syncedLoaded: PersistedPreferencesFile | null = null;
  let localLoaded: Partial<LocalPreferences> | null = null;
  try {
    const raw = await readTextFile(paths.preferencesFile);
    if (raw !== null) syncedLoaded = JSON.parse(raw) as PersistedPreferencesFile;
  } catch {
    syncedLoaded = null;
  }
  try {
    const raw = await readTextFile(paths.localsFile);
    if (raw !== null) localLoaded = JSON.parse(raw) as Partial<LocalPreferences>;
  } catch {
    localLoaded = null;
  }
  const platform = currentPlatformKey();
  otherPlatformPreferences = extractOtherPlatformPreferences(syncedLoaded, platform);
  preferences.set(mergeAppPreferences(defaults, syncedLoaded, localLoaded, activeBrand, platform));
  return { syncedMissing: syncedLoaded === null, localMissing: localLoaded === null };
}

async function persistPreferences(scope: "all" | "synced" | "local" = "all"): Promise<void> {
  const paths = await ensureAppDirs();
  const prefs = preferences();
  if (scope === "all" || scope === "synced") {
    const persisted = serializePersistedPreferences(
      prefs,
      currentPlatformKey(),
      otherPlatformPreferences,
    );
    await writeTextFile(paths.preferencesFile, JSON.stringify(persisted, null, 2)).catch(() => undefined);
  }
  if (scope === "all" || scope === "local") {
    const { local } = splitAppPreferences(prefs);
    await writeTextFile(paths.localsFile, JSON.stringify(local, null, 2)).catch(() => undefined);
  }
}

async function persistProfilesIndex(): Promise<void> {
  const paths = await ensureAppDirs();
  await writeTextFile(paths.profilesIndexFile, JSON.stringify(profiles(), null, 2)).catch(() => undefined);
}

async function persistOverridesIndex(): Promise<void> {
  const paths = await ensureAppDirs();
  await writeTextFile(paths.overridesIndexFile, JSON.stringify(overrides(), null, 2)).catch(() => undefined);
}

export async function readOverrideContent(item: OverrideItem | null): Promise<string> {
  if (!item) return "";
  try {
    const paths = await ensureAppDirs();
    const content = await readTextFile(path.join(paths.overridesDir, item.fileName));
    return content ?? "";
  } catch {
    return "";
  }
}

export function getDefaultOverrideTemplate(kind: OverrideKind): string {
  if (kind === "script") {
    return [
      "// Clash Verge Rev / Mihomo Party compatible override script",
      "function main(config, profileName) {",
      '  console.log("Applying override for:", profileName);',
      "  return config;",
      "}",
      "",
    ].join("\n");
  }
  return activeBrand.configFormat === "yaml"
    ? [
        "# Merge override (supports prepend-rules / append-rules / deep merge)",
        "prepend-rules: []",
        "#  - DOMAIN-SUFFIX,example.com,DIRECT",
        "",
      ].join("\n")
    : JSON.stringify({ "prepend-rules": [], "append-rules": [] }, null, 2) + "\n";
}

async function loadOverridesIndex(paths: AppPaths): Promise<void> {
  try {
    const raw = await readTextFile(paths.overridesIndexFile);
    if (raw !== null) {
      const parsed = JSON.parse(raw) as OverrideItem[];
      overrides.set(Array.isArray(parsed) ? parsed : []);
    } else {
      overrides.set([]);
    }
  } catch {
    overrides.set([]);
  }
}

async function loadCustomRuleTemplates(paths: AppPaths): Promise<void> {
  try {
    const raw = await readTextFile(paths.ruleTemplatesFile);
    if (raw !== null) {
      const parsed = JSON.parse(raw) as RuleTemplateItem[];
      customRuleTemplates.set(Array.isArray(parsed) ? parsed.filter((t) => !t.builtin) : []);
    } else {
      customRuleTemplates.set([]);
    }
  } catch {
    customRuleTemplates.set([]);
  }
}

async function persistCustomRuleTemplates(): Promise<void> {
  const paths = await ensureAppDirs();
  await writeTextFile(
    paths.ruleTemplatesFile,
    JSON.stringify(customRuleTemplates(), null, 2),
  ).catch(() => undefined);
}

export async function saveCustomRuleTemplate(
  input: Omit<RuleTemplateItem, "id" | "builtin" | "updatedAt"> & { id?: string },
): Promise<RuleTemplateItem> {
  const now = new Date().toISOString();
  const id =
    input.id && !BUILTIN_RULE_TEMPLATES.some((b) => b.id === input.id)
      ? input.id
      : `tpl-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
  const item: RuleTemplateItem = {
    id,
    name: input.name.trim() || "Custom Template",
    description: input.description.trim(),
    builtin: false,
    primaryGroupName: input.primaryGroupName.trim() || (activeBrand.configFormat === "yaml" ? "Proxy" : "proxy"),
    autoGroupName: input.autoGroupName.trim() || (activeBrand.configFormat === "yaml" ? "Auto" : "auto"),
    extraGroups: input.extraGroups.filter((g) => g.name.trim().length > 0),
    ruleSets: input.ruleSets.map((r, idx) => ({
      ...r,
      id: r.id || `rs-${Date.now().toString(36)}-${idx}`,
      tag: r.tag.trim(),
      clashUrl: r.clashUrl.trim(),
      singboxUrl: r.singboxUrl.trim(),
      target: r.target.trim() || "PROXY",
    })),
    inlineRules: (input.inlineRules ?? [])
      .map((r, idx) => ({
        ...r,
        id: r.id || `ir-${Date.now().toString(36)}-${idx}`,
        value: r.value.trim(),
        target: r.target.trim() || "PROXY",
        position: r.position === "append" ? ("append" as const) : ("prepend" as const),
      }))
      .filter((r) => r.value.length > 0),
    finalTarget: input.finalTarget.trim() || "PROXY",
    updatedAt: now,
  };
  const exists = customRuleTemplates().some((t) => t.id === id);
  customRuleTemplates.update((list) =>
    exists ? list.map((t) => (t.id === id ? item : t)) : [...list, item],
  );
  await persistCustomRuleTemplates();
  return item;
}

export async function duplicateRuleTemplate(sourceId: string): Promise<RuleTemplateItem | null> {
  const src = allRuleTemplates().find((t) => t.id === sourceId);
  if (!src) return null;
  const suffix = t("copySuffix");
  return await saveCustomRuleTemplate({
    name: `${src.name} (${suffix})`,
    description: src.description,
    primaryGroupName: src.primaryGroupName,
    autoGroupName: src.autoGroupName,
    extraGroups: src.extraGroups.map((g) => ({ ...g })),
    ruleSets: src.ruleSets.map((r, idx) => ({
      ...r,
      id: `rs-${Date.now().toString(36)}-${idx}`,
    })),
    inlineRules: (src.inlineRules ?? []).map((r, idx) => ({
      ...r,
      id: `ir-${Date.now().toString(36)}-${idx}`,
    })),
    finalTarget: src.finalTarget,
  });
}

export async function deleteCustomRuleTemplate(id: string): Promise<void> {
  if (BUILTIN_RULE_TEMPLATES.some((b) => b.id === id)) return;
  customRuleTemplates.update((list) => list.filter((t) => t.id !== id));
  await persistCustomRuleTemplates();
  await pruneOrphanProfileTemplateIds();
}

async function pruneOrphanProfileTemplateIds(): Promise<void> {
  const validIds = new Set(allRuleTemplates().map((t) => t.id));
  let changed = false;
  profiles.update((list) =>
    list.map((p) => {
      const tid = p.convertConfig?.templateId;
      if (!tid || validIds.has(tid)) return p;
      changed = true;
      return {
        ...p,
        convertConfig: {
          ...p.convertConfig!,
          templateId: DEFAULT_RULE_TEMPLATE_ID,
        },
      };
    }),
  );
  if (changed) {
    await persistProfilesIndex();
  }
}

async function pruneOrphanProfileOverrideIds(): Promise<void> {
  const validIds = new Set(overrides().map((o) => o.id));
  let changed = false;
  profiles.update((list) =>
    list.map((p) => {
      if (!p.overrideIds?.length) return p;
      const filtered = p.overrideIds.filter((oid) => validIds.has(oid));
      if (filtered.length === p.overrideIds.length) return p;
      changed = true;
      return { ...p, overrideIds: filtered };
    }),
  );
  if (changed) {
    await persistProfilesIndex();
  }
}

async function loadSubscriptionMeta(paths: AppPaths): Promise<void> {
  try {
    const raw = await readTextFile(paths.subscriptionMetaFile);
    if (raw !== null) {
      const parsed = JSON.parse(raw) as Record<string, SubscriptionUserinfo>;
      subscriptionMetaMap.set(parsed && typeof parsed === "object" ? parsed : {});
    } else {
      subscriptionMetaMap.set({});
    }
  } catch {
    subscriptionMetaMap.set({});
  }
}

async function persistSubscriptionMeta(): Promise<void> {
  const paths = await ensureAppDirs();
  await writeTextFile(
    paths.subscriptionMetaFile,
    JSON.stringify(subscriptionMetaMap(), null, 2),
  ).catch(() => undefined);
}

async function pruneOrphanSubscriptionMeta(): Promise<void> {
  const validIds = new Set(profiles().map((p) => p.id));
  const current = subscriptionMetaMap();
  const next: Record<string, SubscriptionUserinfo> = {};
  let changed = false;
  for (const [key, val] of Object.entries(current)) {
    if (validIds.has(key)) {
      next[key] = val;
    } else {
      changed = true;
    }
  }
  if (changed) {
    subscriptionMetaMap.set(next);
    await persistSubscriptionMeta();
  }
}

export function getDefaultSystemProxyBypass(): string[] {
  return activeAdapter?.defaultSystemProxyBypass?.() ?? [];
}

function collectActiveOverridesForProfile(profile: ProfileItem | null): OverrideItem[] {
  const all = overrides();
  if (all.length === 0) return [];
  const boundSet = new Set(profile?.overrideIds ?? []);
  const out: OverrideItem[] = [];
  const seen = new Set<string>();
  for (const item of all) {
    if (!item.enabled || seen.has(item.id)) continue;
    if (item.scope === "global" || boundSet.has(item.id)) {
      seen.add(item.id);
      out.push(item);
    }
  }
  return out;
}

async function buildEffectiveProfileContent(
  profile: ProfileItem | null,
  rawContent: string,
  prefs: AppPreferences,
  emitLogs = true,
): Promise<OverridePipelineResult> {
  const activeItems = collectActiveOverridesForProfile(profile);
  const profileRules = (profile?.customRules ?? []).filter((r) => r.enabled && r.value.trim().length > 0);
  const globalRules = (prefs.customRules ?? []).filter((r) => r.enabled && r.value.trim().length > 0);
  const enabledRules = [...profileRules, ...globalRules];
  const needsDns = prefs.dnsOverride?.mode === "anti-leak" || prefs.dnsOverride?.mode === "custom";
  if (!needsDns && activeItems.length === 0 && enabledRules.length === 0) {
    return {
      content: rawContent,
      logs: [],
      appliedOverrides: 0,
      appliedRules: 0,
    };
  }
  const adapter = activeAdapter;
  if (!adapter?.applyProfileOverrides) {
    return {
      content: rawContent,
      logs: [],
      appliedOverrides: 0,
      appliedRules: 0,
    };
  }

  const steps = await Promise.all(
    activeItems.map(async (item) => ({
      id: item.id,
      name: item.name,
      kind: item.kind,
      content: await readOverrideContent(item),
    })),
  );

  const res = await adapter.applyProfileOverrides({
    format: activeBrand.configFormat,
    rawContent,
    profileName: profile?.name ?? "",
    dnsPreset: prefs.dnsOverride,
    items: steps,
    customRules: enabledRules,
    downloadMirror: prefs.downloadMirror,
  });

  if (emitLogs && res.logs.length > 0) {
    for (const line of res.logs) {
      const lvl = line.level === "error" ? "error" : line.level === "warn" ? "warn" : "info";
      appendAppLog(lvl, `[override:${line.source}] ${line.message}`);
    }
  }
  return res;
}

export async function previewRuntimeConfig(
  profile?: ProfileItem | null,
): Promise<{
  content: string;
  logs: OverrideLogLine[];
  appliedOverrides: number;
  appliedRules: number;
  error?: string;
}> {
  const target = profile ?? selectedProfile();
  if (!target) {
    return {
      content: "",
      logs: [],
      appliedOverrides: 0,
      appliedRules: 0,
      error: t("profileNone"),
    };
  }
  try {
    const raw = await readProfileContent(target);
    const effective = await buildEffectiveProfileContent(target, raw, preferences(), false);
    const adapter = requireAdapter();
    const prepared = await adapter.prepareRuntimeConfig(effective.content, preferences());
    return {
      content: prepared.runtimeContent,
      logs: effective.logs,
      appliedOverrides: effective.appliedOverrides,
      appliedRules: effective.appliedRules,
    };
  } catch (err) {
    return {
      content: "",
      logs: [],
      appliedOverrides: 0,
      appliedRules: 0,
      error: err instanceof Error ? err.message : String(err),
    };
  }
}

export async function saveOverrideItem(input: {
  id?: string;
  name: string;
  kind: OverrideKind;
  sourceType: OverrideSourceType;
  scope: OverrideScope;
  enabled?: boolean;
  url?: string;
  content?: string;
}): Promise<OverrideItem> {
  const paths = await ensureAppDirs();
  const now = new Date().toISOString();
  const existing = input.id ? overrides().find((o) => o.id === input.id) : undefined;
  const id = existing?.id ?? `ov-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
  const ext = input.kind === "script" ? "js" : activeBrand.configFormat === "yaml" ? "yaml" : "json";
  const fileName = existing && existing.kind === input.kind ? existing.fileName : `${id}.${ext}`;
  const content =
    input.content !== undefined
      ? input.content
      : existing
        ? await readOverrideContent(existing)
        : getDefaultOverrideTemplate(input.kind);

  await writeTextFile(path.join(paths.overridesDir, fileName), content);
  if (existing && existing.fileName !== fileName) {
    await removeFile(path.join(paths.overridesDir, existing.fileName)).catch(() => undefined);
  }

  const item: OverrideItem = {
    id,
    name: input.name.trim() || (input.kind === "script" ? "Script" : "Merge"),
    kind: input.kind,
    sourceType: input.sourceType,
    scope: input.scope,
    enabled: input.enabled ?? existing?.enabled ?? true,
    url: input.sourceType === "remote" ? input.url?.trim() || undefined : undefined,
    updatedAt: now,
    fileName,
  };

  if (existing) {
    overrides.update((list) => list.map((o) => (o.id === id ? item : o)));
  } else {
    overrides.update((list) => [...list, item]);
  }
  await persistOverridesIndex();
  if (item.scope === "global") {
    let profilesChanged = false;
    profiles.update((list) =>
      list.map((p) => {
        if (!p.overrideIds?.includes(id)) return p;
        profilesChanged = true;
        return { ...p, overrideIds: p.overrideIds.filter((oid) => oid !== id) };
      }),
    );
    if (profilesChanged) {
      await persistProfilesIndex();
    }
  }
  if (serviceStatus() === "running" && item.enabled) {
    void applyLiveConfigReload();
  }
  return item;
}

export async function toggleOverrideItem(id: string, enabled: boolean): Promise<void> {
  overrides.update((list) => list.map((o) => (o.id === id ? { ...o, enabled } : o)));
  await persistOverridesIndex();
  if (serviceStatus() === "running") {
    void applyLiveConfigReload();
  }
}

export async function moveOverrideItem(id: string, direction: "up" | "down"): Promise<void> {
  const list = [...overrides()];
  const idx = list.findIndex((o) => o.id === id);
  if (idx < 0) return;
  const swapIdx = direction === "up" ? idx - 1 : idx + 1;
  if (swapIdx < 0 || swapIdx >= list.length) return;
  const tmp = list[idx]!;
  list[idx] = list[swapIdx]!;
  list[swapIdx] = tmp;
  overrides.set(list);
  await persistOverridesIndex();
  if (serviceStatus() === "running") {
    void applyLiveConfigReload();
  }
}

export async function deleteOverrideItem(id: string): Promise<void> {
  const target = overrides().find((o) => o.id === id);
  if (!target) return;
  const paths = await ensureAppDirs();
  await removeFile(path.join(paths.overridesDir, target.fileName)).catch(() => undefined);
  overrides.update((list) => list.filter((o) => o.id !== id));
  await persistOverridesIndex();
  let profilesChanged = false;
  profiles.update((list) =>
    list.map((p) => {
      if (!p.overrideIds?.includes(id)) return p;
      profilesChanged = true;
      return { ...p, overrideIds: p.overrideIds.filter((oid) => oid !== id) };
    }),
  );
  if (profilesChanged) {
    await persistProfilesIndex();
  }
  if (serviceStatus() === "running" && target.enabled) {
    void applyLiveConfigReload();
  }
}

export async function syncRemoteOverride(id: string): Promise<void> {
  const target = overrides().find((o) => o.id === id);
  if (!target || target.sourceType !== "remote" || !target.url) return;
  const text = await fetchRemoteSubscription(target.url);
  await saveOverrideItem({
    ...target,
    content: text,
  });
  addToast("success", t("overridesSyncedOk"), target.name);
}

export async function setProfileOverrides(profileId: string, overrideIds: string[]): Promise<void> {
  const cleaned = Array.from(new Set(overrideIds.filter(Boolean)));
  profiles.update((list) =>
    list.map((p) => (p.id === profileId ? { ...p, overrideIds: cleaned } : p)),
  );
  await persistProfilesIndex();
  if (serviceStatus() === "running" && selectedProfile()?.id === profileId) {
    void applyLiveConfigReload();
  }
}

export async function extractProfileGroupNames(
  profile: ProfileItem | null | undefined,
): Promise<string[]> {
  if (!profile) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  const push = (name: string) => {
    const clean = name.trim();
    if (!clean || clean.toUpperCase() === "GLOBAL" || seen.has(clean)) return;
    seen.add(clean);
    out.push(clean);
  };
  try {
    if (activeAdapter) {
      const raw = await readProfileContent(profile);
      const inspected = await activeAdapter.inspectProfile(raw);
      for (const g of inspected.groupNames ?? []) push(g);
    }
  } catch {
    // Ignore read/parse errors when populating group dropdown
  }
  if (selectedProfile()?.id === profile.id && groups().length > 0) {
    for (const g of groups()) push(g.name);
  }
  return out;
}

export async function addCustomRule(
  input: {
    matchType: CustomRuleMatchType;
    value: string;
    target: string;
    position?: CustomRulePosition;
  },
  options?: { profileId?: string; notify?: boolean; reload?: boolean },
): Promise<CustomRuleItem | null> {
  const value = input.value.trim();
  if (!value) return null;
  const target = input.target.trim() || "DIRECT";
  const position: CustomRulePosition = input.position === "append" ? "append" : "prepend";
  const targetProfile = options?.profileId
    ? profiles().find((p) => p.id === options.profileId)
    : undefined;

  const current = [...((targetProfile ? targetProfile.customRules : preferences().customRules) ?? [])];
  const existingIdx = current.findIndex(
    (r) => r.matchType === input.matchType && r.value.toLowerCase() === value.toLowerCase(),
  );
  let rule: CustomRuleItem;
  if (existingIdx >= 0) {
    rule = { ...current[existingIdx]!, target, position, enabled: true };
    current[existingIdx] = rule;
  } else {
    rule = {
      id: `cr-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
      enabled: true,
      matchType: input.matchType,
      value,
      target,
      position,
    };
    if (position === "prepend") {
      current.unshift(rule);
    } else {
      current.push(rule);
    }
  }

  if (targetProfile) {
    profiles.update((list) =>
      list.map((p) => (p.id === targetProfile.id ? { ...p, customRules: current } : p)),
    );
    await persistProfilesIndex();
    if (options?.notify !== false) {
      addToast(
        "success",
        `${t("customRuleAddedToast")} (${targetProfile.name})`,
        `${input.matchType}, ${value} → ${target}`,
      );
    }
    if (options?.reload !== false && serviceStatus() === "running" && selectedProfile()?.id === targetProfile.id) {
      void applyLiveConfigReload();
    }
  } else {
    await updatePreferences({ customRules: current });
    if (options?.notify !== false) {
      addToast("success", t("customRuleAddedToast"), `${input.matchType}, ${value} → ${target}`);
    }
    if (options?.reload !== false && serviceStatus() === "running") {
      void applyLiveConfigReload();
    }
  }
  return rule;
}

export async function toggleCustomRule(id: string, enabled: boolean, profileId?: string): Promise<void> {
  if (profileId) {
    const prof = profiles().find((p) => p.id === profileId);
    if (!prof) return;
    const next = (prof.customRules ?? []).map((r) => (r.id === id ? { ...r, enabled } : r));
    profiles.update((list) =>
      list.map((p) => (p.id === profileId ? { ...p, customRules: next } : p)),
    );
    await persistProfilesIndex();
    if (serviceStatus() === "running" && selectedProfile()?.id === profileId) {
      void applyLiveConfigReload();
    }
    return;
  }
  const next = (preferences().customRules ?? []).map((r) => (r.id === id ? { ...r, enabled } : r));
  await updatePreferences({ customRules: next });
  if (serviceStatus() === "running") {
    void applyLiveConfigReload();
  }
}

export async function deleteCustomRule(id: string, profileId?: string): Promise<void> {
  if (profileId) {
    const prof = profiles().find((p) => p.id === profileId);
    if (!prof) return;
    const next = (prof.customRules ?? []).filter((r) => r.id !== id);
    profiles.update((list) =>
      list.map((p) => (p.id === profileId ? { ...p, customRules: next } : p)),
    );
    await persistProfilesIndex();
    if (serviceStatus() === "running" && selectedProfile()?.id === profileId) {
      void applyLiveConfigReload();
    }
    return;
  }
  const next = (preferences().customRules ?? []).filter((r) => r.id !== id);
  await updatePreferences({ customRules: next });
  if (serviceStatus() === "running") {
    void applyLiveConfigReload();
  }
}

export async function updateDnsOverride(patch: Partial<DnsOverrideConfig>): Promise<void> {
  const next: DnsOverrideConfig = {
    ...preferences().dnsOverride,
    ...patch,
  };
  await updatePreferences({ dnsOverride: next });
  if (serviceStatus() === "running") {
    void applyLiveConfigReload();
  }
}

export async function readProfileContent(profile: ProfileItem | null): Promise<string> {
  const sample = activeAdapter?.sampleProfileContent() ?? "{}";
  if (!profile) return "";
  try {
    const paths = await ensureAppDirs();
    const fullPath = path.join(paths.profilesDir, profile.fileName);
    const content = await readTextFile(fullPath);
    return content !== null ? content : sample;
  } catch {
    return sample;
  }
}

async function refreshSummaryFromSelectedProfile(): Promise<void> {
  const prof = selectedProfile();
  if (!prof || !activeAdapter) {
    ioSummary.set({ inboundCount: 0, outboundCount: 0 });
    return;
  }
  try {
    const raw = await readProfileContent(prof);
    const info = await activeAdapter.inspectProfile(raw);
    ioSummary.set({ inboundCount: info.inboundCount, outboundCount: info.outboundCount });
  } catch {
    ioSummary.set({ inboundCount: 0, outboundCount: 0 });
  }
}

async function loadSyncedWorkspaceState(
  paths: AppPaths,
  options?: {
    persistMissingPreferences?: boolean;
    logUnsupportedKernel?: boolean;
  },
): Promise<void> {
  const defaults = buildDefaultPreferences(activeBrand);
  const { syncedMissing, localMissing } = await readPersistedPreferenceFiles(paths, defaults);
  if (options?.persistMissingPreferences && (syncedMissing || localMissing)) {
    await persistPreferences(
      syncedMissing && localMissing
        ? "all"
        : syncedMissing
          ? "synced"
          : "local",
    );
  }
  setColorScheme(preferences().theme);

  try {
    const raw = await readTextFile(paths.profilesIndexFile);
    if (raw !== null) {
      const parsed = JSON.parse(raw) as ProfileItem[];
      profiles.set(Array.isArray(parsed) ? parsed : []);
    } else {
      profiles.set([]);
    }
  } catch {
    profiles.set([]);
  }
  await loadOverridesIndex(paths);
  await loadCustomRuleTemplates(paths);
  await loadSubscriptionMeta(paths);
  await pruneOrphanProfileOverrideIds();
  await pruneOrphanProfileTemplateIds();
  await pruneOrphanSubscriptionMeta();

  if (profiles().length === 0) {
    if (preferences().selectedProfileId !== null) {
      preferences.update((p) => ({ ...p, selectedProfileId: null }));
      await persistPreferences("local");
    }
  } else if (!selectedProfile()) {
    preferences.update((p) => ({ ...p, selectedProfileId: profiles()[0]?.id ?? null }));
    await persistPreferences("local");
  }

  const activeProf = selectedProfile();
  if (activeProf) {
    const profileOv = await loadOrInitProfileOverrides(activeProf);
    preferences.update((p) => ({
      ...p,
      mixedPort: profileOv.mixedPort,
      allowLan: profileOv.allowLan,
      coreLogLevel: profileOv.coreLogLevel,
    }));
  }

  if (activeAdapter) {
    const info = await activeAdapter.detectKernel(paths.root, preferences().kernelType);
    kernelInfo.set(info);
    if (options?.logUnsupportedKernel && info.installed && info.supported === false && info.versionError) {
      appendAppLog("warn", info.versionError);
    }
  }
  await refreshSummaryFromSelectedProfile();
}

export async function initializeApp(): Promise<void> {
  if (initialized) return;
  initialized = true;

  const adapter = requireAdapter();
  if (adapter.getDataDirInfo) {
    try {
      const info = await adapter.getDataDirInfo(resolveDefaultDataRoot());
      dataDirInfo.set(info);
    } catch {
      // Ignore probe error in mock test runs
    }
  }
  const paths = await ensureAppDirs();
  adapter.setCrashLogDir?.(paths.root);

  // Wire P1-1 connection tracking pause/resume reactively without writing signals inside effect()
  if (!connectionsSyncWired) {
    connectionsSyncWired = true;
    effect(() => {
      const shouldStream = connectionsStreaming();
      adapter.setConnectionsActive(shouldStream);
      if (!shouldStream) {
        lastConnectionsRaw = null;
      }
    });
  }
  if (!logsSyncWired) {
    logsSyncWired = true;
    effect(() => {
      if (logsStreaming()) {
        queueMicrotask(() => {
          if (logsStreaming()) {
            drainCoreLogsOnce();
          }
        });
      }
    });
  }

  privilegeStatus.set(adapter.getPrivilegeStatus());
  await loadSyncedWorkspaceState(paths, {
    persistMissingPreferences: true,
    logUnsupportedKernel: true,
  });

  if (adapter.wasLaunchedHidden?.()) {
    windowVisible.set(false);
  }
  adapter.setUiActive?.(windowVisible());

  void refreshPrivilegeStatus();
  void refreshUwpLoopbackStatus();
  void loadCloudSyncConfigAction();
  startAutoUpdateTimer();

  const reattached = await tryReattachExistingCore(paths.root);
  if (!reattached) {
    // P1-3: Clean up stale OS system proxy left from previous ungraceful shutdown
    try {
      const cleaned = await adapter.cleanupStaleSystemProxy(preferences().mixedPort);
      if (cleaned) {
        appendAppLog("warn", t("appStartupStaleProxyCleaned"));
      }
    } catch {
      // Ignore probe errors
    }

    const kInfo = kernelInfo();
    if (preferences().autoConnect && kInfo.installed && kInfo.supported !== false && selectedProfile()) {
      void startService();
    }
  }

  // P2: Optional quiet startup + periodic check via NSH native updater
  if (!getAppShellMetadata(activeBrand.version).hasPackagedShell) {
    if (appUpdateStatus() === "idle") {
      appUpdateStatus.set("development");
    }
  } else if (preferences().autoCheckAppUpdate) {
    clearAppUpdateStartupTimer();
    appUpdateStartupTimer = setTimeout(() => {
      appUpdateStartupTimer = null;
      void checkAppUpdate(true);
    }, 1200);
    startAppUpdatePeriodicTimer();
  }

  // Start local AI HTTP API bridge (auto-binds only when persisted enabled=true)
  void import("./agentApiBridge")
    .then(({ startAgentApiBridge }) => startAgentApiBridge(paths.root))
    .catch(() => undefined);
}

export async function shutdownCleanup(): Promise<void> {
  void import("./agentApiBridge")
    .then(({ stopAgentApiBridge }) => stopAgentApiBridge())
    .catch(() => undefined);
  uptimeBaselineSecs = null;
  activeRuntimeEndpoint = null;
  runningCoreElevated = false;
  androidVpnMemoryBytes = 0;
  androidVpnMemoryFetchedAt = 0;
  stopCorePolling();
  stopAutoUpdateTimer();
  clearAppUpdateStartupTimer();
  stopAppUpdatePeriodicTimer();
  cancelScheduledConnectivityProbe();
  connectivityTestSeq++;
  cancelScheduledOutboundIpProbe();
  outboundIpSeq++;
  outboundIp.set({ loading: false, info: null, error: null });
  if (activeAdapter) {
    if (serviceStatus() === "running") {
      await activeAdapter.stopCore().catch(() => undefined);
    }
    await activeAdapter.shutdownHelper?.().catch(() => false);
    if (preferences().systemProxyEnabled) {
      await activeAdapter.setSystemProxy(false, preferences().mixedPort).catch(() => undefined);
    }
  }
}

async function ensureMixedPortAvailable(
  desiredPort: number,
  activeKernelLabel: string,
): Promise<number | null> {
  const adapter = requireAdapter();
  if (!adapter.isPortAvailable) {
    return desiredPort;
  }
  let available = true;
  try {
    available = adapter.isPortAvailable(desiredPort);
  } catch {
    return desiredPort;
  }
  if (available) {
    return desiredPort;
  }

  let suggested = desiredPort + 1;
  if (adapter.findFreePort) {
    try {
      const found = adapter.findFreePort(desiredPort + 1, desiredPort);
      if (found > 0) suggested = found;
    } catch {
      // Keep increment fallback
    }
  }

  const desc = t("portInUseDesc", {
    port: String(desiredPort),
    kernelName: activeKernelLabel,
  });
  lastStartError.set(desc);
  appendAppLog("warn", desc);

  const actions: Array<{ id: string; label: string; role: "cancel" | "default" }> = [
    { id: "cancel", label: t("cancel"), role: "cancel" },
  ];
  if (suggested > 0 && suggested !== desiredPort && suggested <= 65535) {
    actions.push({
      id: "switch",
      label: t("portInUseSwitchAndStart", { port: String(suggested) }),
      role: "default",
    });
  }

  try {
    const res = await AlertDialog.show({
      title: t("portInUseTitle"),
      description: desc,
      actions,
    });
    if (res.action === "switch" && suggested > 0 && suggested !== desiredPort) {
      preferences.update((p) => ({ ...p, mixedPort: suggested }));
      await persistPreferences("synced");
      const active = selectedProfile();
      if (active) {
        const nextOverrides: ProfileRuntimeOverrides = {
          mixedPort: suggested,
          allowLan: preferences().allowLan,
          coreLogLevel: preferences().coreLogLevel,
        };
        profiles.update((list) =>
          list.map((p) => (p.id === active.id ? { ...p, runtimeOverrides: nextOverrides } : p)),
        );
        await persistProfilesIndex();
      }
      lastStartError.set("");
      return suggested;
    }
  } catch {
    addToast("error", t("portInUseTitle"), desc);
  }
  return null;
}

export async function startService(): Promise<boolean> {
  const adapter = requireAdapter();
  const status = serviceStatus();
  if (status === "starting" || status === "running" || status === "stopping") return false;

  const paths = await ensureAppDirs();
  lastStartError.set("");
  const kernel = await adapter.detectKernel(paths.root, preferences().kernelType);
  kernelInfo.set(kernel);

  if (!kernel.installed) {
    const missingMsg = t("kernelMissing");
    lastStartError.set(missingMsg);
    appendAppLog("warn", missingMsg);
    addToast("warning", missingMsg, t("settingsSectionKernel"));
    return false;
  }

  // P0/P1 KernelVersionGuard check
  if (kernel.supported === false) {
    const errMsg =
      kernel.versionError ||
      t("kernelUnsupported", { min: activeBrand.minKernelLabel ?? "1.14.0" });
    lastStartError.set(errMsg);
    appendAppLog("error", errMsg);
    addToast("error", t("startFailed"), errMsg);
    return false;
  }

  const prof = selectedProfile();
  if (!prof) {
    const noneMsg = t("profileNoMatch");
    lastStartError.set(noneMsg);
    addToast("warning", t("profileNone"), noneMsg);
    return false;
  }

  const activeKernelLabel = getKernelDisplayName(activeBrand, preferences().kernelType);
  if (platform.os === "android") {
    await adapter.stopCore().catch(() => undefined);
  }
  const availablePort = await ensureMixedPortAvailable(preferences().mixedPort, activeKernelLabel);
  if (availablePort === null) {
    return false;
  }
  serviceStatus.set("starting");
  appendAppLog("info", `Starting ${activeKernelLabel} (${prof.name})...`);
  try {
    const needsRefresh = shouldRefreshRemoteProfile(prof);
    if (needsRefresh && !preferences().useProxyForRemoteUpdates) {
      try {
        await syncRemoteProfile(prof.id, { silent: true, forceProxy: false, skipRestart: true });
      } catch (syncErr) {
        const msg = syncErr instanceof Error ? syncErr.message : String(syncErr);
        appendAppLog("warn", `${t("profilesAutoUpdateFailed")}: ${msg}`);
        addToast("warning", t("profilesAutoUpdateFailed"), msg);
      }
    }

    const latestProf = selectedProfile() ?? prof;
    const rawContent = await readProfileContent(latestProf);
    const effective = await buildEffectiveProfileContent(latestProf, rawContent, preferences());
    const prepared = await adapter.prepareRuntimeConfig(effective.content, preferences());
    lastCoreLogId = 0;
    lastConnectionsRaw = null;
    activeRuntimeEndpoint = prepared;

    await syncAndroidPerAppConfig(preferences());
    await syncAndroidNotificationSpeed(preferences());
    await adapter.startCore({
      binPath: kernel.path,
      dataDir: paths.root,
      prepared,
      logLevel: preferences().coreLogLevel,
      tunEnabled: preferences().tunEnabled,
    });
    await persistLastApiEndpoint(prepared);

    uptimeBaselineSecs = null;
    runningCoreElevated = Boolean(privilegeStatus().isElevated) || preferences().tunEnabled;
    uptimeSeconds.set(0);
    ioSummary.set({ inboundCount: prepared.inboundCount, outboundCount: prepared.outboundCount });
    serviceStatus.set("running");
    scheduleQuietUpdateCheckAfterConnect();
    if (preferences().tunEnabled && !privilegeStatus().isElevated) {
      void refreshPrivilegeStatus();
    }
    if (windowVisible()) {
      startCorePolling();
    }
    appendAppLog(
      "info",
      `${activeKernelLabel} ready (API ${prepared.apiHost}:${prepared.apiPort}, mixed ${prepared.mixedPort})`,
    );

    if (preferences().systemProxyEnabled) {
      try {
        await adapter.setSystemProxy(true, preferences().mixedPort, preferences().systemProxyBypass);
      } catch (proxyErr) {
        const msg = proxyErr instanceof Error ? proxyErr.message : String(proxyErr);
        preferences.update((p) => ({ ...p, systemProxyEnabled: false }));
        await persistPreferences();
        addToast("error", t("switchSystemProxy"), msg);
      }
    }

    const modeCfg = await adapter.fetchModeConfig();
    if (modeCfg?.modeList.length) {
      availableModes.set(modeCfg.modeList);
    }
    if (modeCfg?.mode && modeCfg.mode !== preferences().outboundMode) {
      preferences.update((p) => ({ ...p, outboundMode: modeCfg.mode }));
      await persistPreferences();
    }

    lastGroupsRevision = 0;
    await refreshGroups();
    await restoreProfileSelections(adapter, latestProf, groups());
    scheduleConnectivityProbe();
    scheduleOutboundIpProbe(650);

    if (needsRefresh && preferences().useProxyForRemoteUpdates) {
      const targetId = latestProf.id;
      setTimeout(() => {
        if (serviceStatus() === "running" && selectedProfile()?.id === targetId) {
          void syncRemoteProfile(targetId, { silent: true, forceProxy: true }).catch(() => undefined);
        }
      }, 800);
    }

    return true;
  } catch (err) {
    uptimeBaselineSecs = null;
    activeRuntimeEndpoint = null;
    stopCorePolling();
    uptimeSeconds.set(0);
    serviceStatus.set("stopped");
    const msg = err instanceof Error ? err.message : String(err);
    lastStartError.set(msg);
    if (msg.startsWith("ELEVATION_REQUIRED")) {
      appendAppLog("warn", "TUN mode requires Administrator elevation");
      void promptElevationForTun();
      return false;
    }
    if (msg.startsWith("UAC_CANCELLED")) {
      appendAppLog("info", t("privilegeRelaunchCancelled"));
      addToast("info", t("privilegeRelaunchCancelled"));
      return false;
    }
    appendAppLog("error", `${t("startFailed")}: ${msg}`);
    addToast("error", t("startFailed"), msg);
    return false;
  }
}

export async function stopService(): Promise<void> {
  const adapter = requireAdapter();
  const status = serviceStatus();
  if (status === "stopped" || status === "stopping") return;
  serviceStatus.set("stopping");
  resetGroupTestState();
  uptimeBaselineSecs = null;
  cancelScheduledConnectivityProbe();
  connectivityTestSeq++;
  connectivityResults.update((items) =>
    items.map((item) => (item.testing ? { ...item, testing: false } : item)),
  );
  cancelScheduledOutboundIpProbe();
  outboundIpSeq++;
  outboundIp.set({ loading: false, info: null, error: null });
  stopCorePolling();
  try {
    await adapter.stopCore();
    if (preferences().systemProxyEnabled) {
      await adapter.setSystemProxy(false, preferences().mixedPort).catch(() => undefined);
    }
    appendAppLog("info", `${getKernelDisplayName(activeBrand, preferences().kernelType)} stopped`);
  } finally {
    await persistLastApiEndpoint(null);
    activeRuntimeEndpoint = null;
    runningCoreElevated = false;
    androidVpnMemoryBytes = 0;
    androidVpnMemoryFetchedAt = 0;
    batch(() => {
      serviceStatus.set("stopped");
      uptimeSeconds.set(0);
      availableModes.set(["rule", "global", "direct"]);
      groups.set([]);
      connections.set([]);
      trafficStats.update((prev) => ({
        ...prev,
        uploadSpeed: 0,
        downloadSpeed: 0,
        uploadTotal: 0,
        downloadTotal: 0,
        memoryBytes: 0,
        goroutines: 0,
        uploadHistory: emptyHistory(),
        downloadHistory: emptyHistory(),
      }));
      connectivityResults.set(DEFAULT_CONNECTIVITY_TARGETS.map((item) => ({ ...item })));
    });
  }
}

export async function toggleService(): Promise<void> {
  if (
    serviceStatus() === "running" ||
    serviceStatus() === "starting" ||
    serviceStatus() === "restarting"
  ) {
    await stopService();
  } else {
    await startService();
  }
}

async function cleanupToStoppedState(): Promise<void> {
  uptimeBaselineSecs = null;
  activeRuntimeEndpoint = null;
  runningCoreElevated = false;
  androidVpnMemoryBytes = 0;
  androidVpnMemoryFetchedAt = 0;
  stopCorePolling();
  batch(() => {
    serviceStatus.set("stopped");
    uptimeSeconds.set(0);
    availableModes.set(["rule", "global", "direct"]);
    groups.set([]);
    connections.set([]);
    trafficStats.update((prev) => ({
      ...prev,
      uploadSpeed: 0,
      downloadSpeed: 0,
      uploadTotal: 0,
      downloadTotal: 0,
      memoryBytes: 0,
      goroutines: 0,
      uploadHistory: emptyHistory(),
      downloadHistory: emptyHistory(),
    }));
    connectivityResults.set(DEFAULT_CONNECTIVITY_TARGETS.map((item) => ({ ...item })));
  });
}

/**
 * Carton-style fast seamless restart: keeps the Dashboard on Metrics view (`"restarting"`),
 * avoids clearing OS system proxy mid-swap, skips kernel re-detection and remote sync,
 * and rolls back automatically on failure when `rollbackPrefs` is supplied.
 */
export async function fastRestartCore(options?: {
  rollbackPrefs?: AppPreferences;
  reason?: string;
}): Promise<boolean> {
  const adapter = requireAdapter();
  const status = serviceStatus();
  if (status !== "running") {
    return false;
  }

  const paths = await ensureAppDirs();
  let kernel = kernelInfo();
  if (!kernel.installed || !kernel.path) {
    kernel = await adapter.detectKernel(paths.root, preferences().kernelType);
    kernelInfo.set(kernel);
  }
  const prof = selectedProfile();
  if (!kernel.installed || kernel.supported === false || !prof) {
    return false;
  }

  const activeKernelLabel = getKernelDisplayName(activeBrand, preferences().kernelType);
  if (activeRuntimeEndpoint && preferences().mixedPort !== activeRuntimeEndpoint.mixedPort) {
    const availablePort = await ensureMixedPortAvailable(preferences().mixedPort, activeKernelLabel);
    if (availablePort === null) {
      if (options?.rollbackPrefs) {
        const prev = options.rollbackPrefs;
        preferences.set(prev);
        await persistPreferences("synced");
        const nextOverrides: ProfileRuntimeOverrides = {
          mixedPort: prev.mixedPort,
          allowLan: prev.allowLan,
          coreLogLevel: prev.coreLogLevel,
        };
        profiles.update((list) =>
          list.map((p) => (p.id === prof.id ? { ...p, runtimeOverrides: nextOverrides } : p)),
        );
        await persistProfilesIndex();
        if (prev.systemProxyEnabled) {
          await adapter.setSystemProxy(true, prev.mixedPort, prev.systemProxyBypass).catch(() => undefined);
        }
      }
      return false;
    }
  }
  const t0 = Date.now();
  serviceStatus.set("restarting");
  resetGroupTestState();
  stopCorePolling();
  appendAppLog(
    "info",
    `Fast-restarting ${activeKernelLabel}${options?.reason ? ` (${options.reason})` : ""}...`,
  );

  const rawContent = await readProfileContent(prof);
  try {
    const effective = await buildEffectiveProfileContent(prof, rawContent, preferences());
    const prepared = await adapter.prepareRuntimeConfig(effective.content, preferences());
    await adapter.stopCore().catch(() => false);
    lastCoreLogId = 0;
    lastConnectionsRaw = null;
    activeRuntimeEndpoint = prepared;

    await syncAndroidPerAppConfig(preferences());
    await syncAndroidNotificationSpeed(preferences());
    await adapter.startCore({
      binPath: kernel.path,
      dataDir: paths.root,
      prepared,
      logLevel: preferences().coreLogLevel,
      tunEnabled: preferences().tunEnabled,
    });
    await persistLastApiEndpoint(prepared);

    ioSummary.set({ inboundCount: prepared.inboundCount, outboundCount: prepared.outboundCount });
    runningCoreElevated = Boolean(privilegeStatus().isElevated) || preferences().tunEnabled;
    serviceStatus.set("running");
    scheduleQuietUpdateCheckAfterConnect();
    if (preferences().tunEnabled && !privilegeStatus().isElevated) {
      void refreshPrivilegeStatus();
    }
    if (windowVisible()) {
      startCorePolling();
    }

    if (preferences().systemProxyEnabled) {
      await adapter.setSystemProxy(true, preferences().mixedPort, preferences().systemProxyBypass).catch(() => undefined);
    }

    const modeCfg = await adapter.fetchModeConfig();
    if (modeCfg?.modeList.length) {
      availableModes.set(modeCfg.modeList);
    }
    await refreshGroups();
    await restoreProfileSelections(adapter, prof, groups());
    appendAppLog(
      "info",
      `${activeKernelLabel} fast-restarted in ${Math.max(1, Date.now() - t0)}ms`,
    );
    return true;
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    lastStartError.set(msg);
    appendAppLog("error", `Fast restart failed: ${msg}`);

    if (options?.rollbackPrefs) {
      const prev = options.rollbackPrefs;
      preferences.set(prev);
      await persistPreferences();
      try {
        const fallbackEffective = await buildEffectiveProfileContent(prof, rawContent, prev, false);
        const fallbackPrepared = await adapter.prepareRuntimeConfig(fallbackEffective.content, prev);
        await adapter.stopCore().catch(() => false);
        lastCoreLogId = 0;
        lastConnectionsRaw = null;
        activeRuntimeEndpoint = fallbackPrepared;
        await syncAndroidPerAppConfig(prev);
        await adapter.startCore({
          binPath: kernel.path,
          dataDir: paths.root,
          prepared: fallbackPrepared,
          logLevel: prev.coreLogLevel,
          tunEnabled: prev.tunEnabled,
        });
        ioSummary.set({
          inboundCount: fallbackPrepared.inboundCount,
          outboundCount: fallbackPrepared.outboundCount,
        });
        runningCoreElevated = Boolean(privilegeStatus().isElevated) || prev.tunEnabled;
        serviceStatus.set("running");
        if (windowVisible()) {
          startCorePolling();
        }
        if (prev.systemProxyEnabled) {
          await adapter.setSystemProxy(true, prev.mixedPort, prev.systemProxyBypass).catch(() => undefined);
        }
        await refreshGroups();
        if (msg.startsWith("UAC_CANCELLED")) {
          appendAppLog("info", t("privilegeRelaunchCancelled"));
          addToast("info", t("privilegeRelaunchCancelled"));
        } else {
          appendAppLog("warn", t("tunRestartFailedRestored"));
          addToast("warning", t("startFailed"), t("tunRestartFailedRestored"));
        }
        return false;
      } catch {
        // Fall through to full stopped cleanup if even fallback cannot start
      }
    }

    await adapter.stopCore().catch(() => false);
    if (preferences().systemProxyEnabled) {
      await adapter.setSystemProxy(false, preferences().mixedPort).catch(() => undefined);
    }
    await cleanupToStoppedState();
    addToast("error", t("startFailed"), msg);
    return false;
  }
}

async function persistGroupSelection(groupName: string, nodeName: string | null): Promise<void> {
  const active = selectedProfile();
  if (!active) return;
  const nextMap: Record<string, string> = { ...(active.selectedNodes ?? {}) };
  if (nodeName && nodeName.trim()) {
    nextMap[groupName] = nodeName;
  } else {
    delete nextMap[groupName];
  }
  const hasEntries = Object.keys(nextMap).length > 0;
  profiles.update((list) =>
    list.map((p) => (p.id === active.id ? { ...p, selectedNodes: hasEntries ? nextMap : undefined } : p)),
  );
  await persistProfilesIndex().catch(() => undefined);
}

async function restoreProfileSelections(
  adapter: ProxyCoreAdapter,
  prof: ProfileItem | null,
  currentGroups: readonly OutboundGroup[],
): Promise<void> {
  const saved = prof?.selectedNodes;
  if (!saved || currentGroups.length === 0) return;

  const updates = new Map<string, string>();
  for (const [groupName, nodeName] of Object.entries(saved)) {
    const group = currentGroups.find((g) => g.name === groupName);
    if (!group || (!group.selectable && !group.canFix)) continue;
    if (!group.nodes.some((n) => n.name === nodeName)) continue;
    if (group.now === nodeName && (group.selectable || group.fixed === nodeName)) continue;
    try {
      await adapter.selectOutbound(groupName, nodeName);
      updates.set(groupName, nodeName);
    } catch {
      // Skip stale selection targets after profile structure edits
    }
  }

  if (updates.size > 0) {
    groups.update((list) =>
      recalculateEffectiveDelays(
        list.map((g) => {
          const restored = updates.get(g.name);
          if (!restored) return g;
          return {
            ...g,
            now: restored,
            fixed: g.canFix && !g.selectable ? restored : g.fixed,
          };
        }),
      ),
    );
  }
}

export async function applyLiveConfigReload(options?: { rollbackPrefs?: AppPreferences }): Promise<boolean> {
  const adapter = requireAdapter();
  if (serviceStatus() !== "running") return false;

  if (adapter.capabilities.hotReloadConfig && adapter.hotReloadConfig && activeRuntimeEndpoint) {
    const prof = selectedProfile();
    if (!prof) return false;
    try {
      const paths = await ensureAppDirs();
      const rawContent = await readProfileContent(prof);
      const effective = await buildEffectiveProfileContent(prof, rawContent, preferences());
      const prepared = await adapter.prepareRuntimeConfig(effective.content, preferences(), {
        host: activeRuntimeEndpoint.apiHost,
        port: activeRuntimeEndpoint.apiPort,
        secret: activeRuntimeEndpoint.apiSecret,
      });

      const kernel = kernelInfo();
      if (kernel.installed && kernel.path) {
        const validation = await adapter.checkConfig(kernel.path, paths.root, prepared.runtimeContent);
        if (!validation.ok) {
          appendAppLog("error", `Hot-reload aborted (invalid config): ${validation.message}`);
          addToast("error", t("profilesInvalidSyntax"), validation.message);
          return false;
        }
      }

      await adapter.hotReloadConfig({ dataDir: paths.root, prepared });
      activeRuntimeEndpoint = prepared;
      await persistLastApiEndpoint(prepared);
      ioSummary.set({ inboundCount: prepared.inboundCount, outboundCount: prepared.outboundCount });
      if (preferences().systemProxyEnabled) {
        await adapter.setSystemProxy(true, preferences().mixedPort, preferences().systemProxyBypass).catch(() => undefined);
      }
      const modeCfg = await adapter.fetchModeConfig();
      if (modeCfg?.modeList.length) {
        availableModes.set(modeCfg.modeList);
      }
      await refreshGroups();
      await restoreProfileSelections(adapter, prof, groups());
      appendAppLog("info", `${t("hotReloadSuccess")} (${prof.name})`);
      return true;
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      appendAppLog("warn", `Hot-reload failed, falling back to fast restart: ${msg}`);
    }
  }

  return fastRestartCore(options);
}

export async function listAndroidAppsAction(): Promise<AndroidInstalledApp[]> {
  const adapter = activeAdapter;
  if (!adapter?.listAndroidApps) return [];
  try {
    return await adapter.listAndroidApps();
  } catch {
    return [];
  }
}

export async function syncAndroidPerAppConfig(target?: AppPreferences): Promise<void> {
  if (platform.os !== "android") return;
  const adapter = activeAdapter;
  if (!adapter?.setAndroidPerAppConfig) return;
  const p = target ?? preferences();
  try {
    await adapter.setAndroidPerAppConfig(p.androidPerAppMode, p.androidPerAppPackages);
  } catch {
    // Non-fatal: VPN service will fall back safely if file write fails.
  }
}

export async function syncAndroidNotificationSpeed(target?: AppPreferences): Promise<void> {
  if (platform.os !== "android") return;
  const adapter = activeAdapter;
  if (!adapter?.setAndroidNotificationSpeed) return;
  const p = target ?? preferences();
  try {
    await adapter.setAndroidNotificationSpeed(p.androidNotificationSpeed);
  } catch {
    // Non-fatal on older Android builds
  }
}

export async function setAndroidNotificationSpeedAction(enabled: boolean): Promise<void> {
  await updatePreferences({ androidNotificationSpeed: enabled });
  await syncAndroidNotificationSpeed();
}

export async function scanAndroidQrAndImport(): Promise<void> {
  const adapter = requireAdapter();
  if (!adapter.scanAndroidQrCode) {
    addToast("warning", t("quickImportScanQr"), t("qrScanUnsupported"));
    return;
  }
  try {
    const raw = await adapter.scanAndroidQrCode();
    if (!raw || !raw.trim()) {
      return;
    }
    await importProfileFromRawInput(raw.trim(), { switchTab: true });
  } catch (err) {
    addToast("error", t("qrScanFailed"), err instanceof Error ? err.message : String(err));
  }
}

export async function refreshRulesAndProviders(): Promise<void> {
  const adapter = activeAdapter;
  if (!adapter) return;
  const activeProf = selectedProfile();
  let profileContent = "";
  if (activeProf) {
    try {
      profileContent = await readProfileContent(activeProf);
    } catch {
      profileContent = "";
    }
  }
  rulesProvidersLoading.set(true);
  try {
    const [rulesRes, proxyProvRes, ruleProvRes] = await Promise.allSettled([
      adapter.fetchRules ? adapter.fetchRules(profileContent) : Promise.resolve([]),
      adapter.fetchProxyProviders ? adapter.fetchProxyProviders() : Promise.resolve([]),
      adapter.fetchRuleProviders ? adapter.fetchRuleProviders(profileContent) : Promise.resolve([]),
    ]);
    if (rulesRes.status === "fulfilled") runtimeRules.set(rulesRes.value);
    if (proxyProvRes.status === "fulfilled") proxyProviders.set(proxyProvRes.value);
    if (ruleProvRes.status === "fulfilled") ruleProviders.set(ruleProvRes.value);
  } finally {
    rulesProvidersLoading.set(false);
  }
}

export async function updateProxyProviderAction(name: string): Promise<void> {
  const adapter = activeAdapter;
  if (!adapter?.updateProxyProvider || !name) return;
  updatingProviderName.set(name);
  try {
    await adapter.updateProxyProvider(name);
    addToast("success", t("providerUpdated"), name);
    await Promise.all([refreshRulesAndProviders(), refreshGroups()]);
  } catch (err) {
    addToast("error", t("providerUpdateFailed"), err instanceof Error ? err.message : String(err));
  } finally {
    updatingProviderName.set(null);
  }
}

export async function updateRuleProviderAction(name: string): Promise<void> {
  const adapter = activeAdapter;
  if (!adapter?.updateRuleProvider || !name) return;
  updatingProviderName.set(name);
  try {
    await adapter.updateRuleProvider(name);
    addToast("success", t("providerUpdated"), name);
    await refreshRulesAndProviders();
  } catch (err) {
    addToast("error", t("providerUpdateFailed"), err instanceof Error ? err.message : String(err));
  } finally {
    updatingProviderName.set(null);
  }
}

export async function flushFakeIpCacheAction(): Promise<void> {
  const adapter = activeAdapter;
  if (!adapter?.flushFakeIpCache) {
    addToast("warning", t("dnsFlushFakeIp"), t("dnsFakeIpFlushFailed"));
    return;
  }
  try {
    await adapter.flushFakeIpCache(getAppPaths().root);
    addToast("success", t("dnsFakeIpFlushed"));
  } catch (err) {
    addToast("error", t("dnsFakeIpFlushFailed"), err instanceof Error ? err.message : String(err));
  }
}

export function openDnsOverridesSettings(): void {
  pendingProfilesSegment.set("overrides");
  pendingOpenDns.set(true);
  activeTab.set("profiles");
}

export function supportsProxyProviderUpdate(): boolean {
  return Boolean(activeAdapter?.updateProxyProvider);
}

export function supportsRuleProviderUpdate(): boolean {
  return Boolean(activeAdapter?.updateRuleProvider);
}

export async function updatePreferences(
  patch: Partial<AppPreferences>,
  options?: { restartCore?: boolean },
): Promise<void> {
  const adapter = requireAdapter();
  const prev = preferences();
  const next = { ...prev, ...patch };
  preferences.set(next);

  if (patch.kernelType !== undefined && patch.kernelType !== prev.kernelType) {
    latestKernelCheck.set(null);
    const nextKernelType = next.kernelType;
    void adapter
      .detectKernel(getAppPaths().root, nextKernelType)
      .then((info) => {
        if (preferences().kernelType === nextKernelType) {
          kernelInfo.set(info);
        }
      })
      .catch(() => undefined);
  }
  if (patch.theme && patch.theme !== prev.theme) {
    setColorScheme(patch.theme);
  }
  if (
    (typeof patch.launchAtStartup === "boolean" && patch.launchAtStartup !== prev.launchAtStartup) ||
    (typeof patch.silentStart === "boolean" && patch.silentStart !== prev.silentStart)
  ) {
    const syncLogin = adapter.applyLaunchAtLogin
      ? adapter.applyLaunchAtLogin(next.launchAtStartup, next.silentStart)
      : Application.setLaunchAtLogin(next.launchAtStartup);
    syncLogin.catch((err: unknown) => {
      addToast("warning", t("generalLaunchAtStartup"), err instanceof Error ? err.message : String(err));
    });
  }
  if (patch.autoCheckAppUpdate !== undefined) {
    if (next.autoCheckAppUpdate) {
      startAppUpdatePeriodicTimer();
    } else {
      clearAppUpdateStartupTimer();
      stopAppUpdatePeriodicTimer();
    }
  }
  if (patch.downloadMirror !== undefined) {
    boundAppUpdateSource = null;
    appUpdateSource.set("");
  }
  if (patch.androidPerAppMode !== undefined || patch.androidPerAppPackages !== undefined) {
    await syncAndroidPerAppConfig(next);
  }

  const localKeySet = new Set<string>(LOCAL_PREFERENCE_KEYS);
  const syncedKeySet = new Set<string>([...SYNCED_PREFERENCE_KEYS, ...PLATFORM_PREFERENCE_KEYS]);
  const patchKeys = Object.keys(patch).filter((k) => patch[k as keyof AppPreferences] !== undefined);
  const hasLocal = patchKeys.some((k) => localKeySet.has(k));
  const hasSynced = patchKeys.some((k) => syncedKeySet.has(k));
  if (hasLocal || hasSynced) {
    await persistPreferences(hasSynced && hasLocal ? "all" : hasSynced ? "synced" : "local");
  }

  if (
    patch.mixedPort !== undefined ||
    patch.allowLan !== undefined ||
    patch.coreLogLevel !== undefined
  ) {
    const active = selectedProfile();
    if (active) {
      const nextOverrides: ProfileRuntimeOverrides = {
        mixedPort: next.mixedPort,
        allowLan: next.allowLan,
        coreLogLevel: next.coreLogLevel,
      };
      profiles.update((list) =>
        list.map((p) => (p.id === active.id ? { ...p, runtimeOverrides: nextOverrides } : p)),
      );
      await persistProfilesIndex();
    }
  }

  if (
    typeof patch.systemProxyEnabled === "boolean" ||
    typeof patch.mixedPort === "number" ||
    patch.systemProxyBypass !== undefined
  ) {
    if (serviceStatus() === "running") {
      try {
        await adapter.setSystemProxy(
          next.systemProxyEnabled,
          next.mixedPort,
          next.systemProxyBypass,
        );
      } catch (proxyErr) {
        const msg = proxyErr instanceof Error ? proxyErr.message : String(proxyErr);
        preferences.set(prev);
        await persistPreferences();
        addToast("error", t("switchSystemProxy"), msg);
        return;
      }
    }
  }

  if (patch.outboundMode && patch.outboundMode !== prev.outboundMode && serviceStatus() === "running") {
    try {
      await adapter.setOutboundMode(patch.outboundMode);
      if (patch.outboundMode.trim().toLowerCase() === "global") {
        if (groups().length === 0) {
          await refreshGroups();
        }
        const globalGroup = groups().find((g) => g.name.toUpperCase() === "GLOBAL");
        if (globalGroup && (!globalGroup.now || globalGroup.now.trim().toUpperCase() === "DIRECT")) {
          const nextExit = pickDefaultGlobalExit(globalGroup.nodes);
          if (nextExit) {
            await selectGroupNode(globalGroup.name, nextExit).catch(() => undefined);
          }
        }
      }
      if (next.autoDisconnectOnSwitch) {
        await adapter.closeAllConnections().catch(() => undefined);
      }
      scheduleOutboundIpProbe(500);
    } catch {
      await fastRestartCore({ rollbackPrefs: prev, reason: "mode" });
    }
  }

  if (options?.restartCore && serviceStatus() === "running") {
    if (patch.tunEnabled !== undefined) {
      const canHotToggleNow =
        adapter.capabilities.hotToggleTun &&
        adapter.hotPatchConfig &&
        (!patch.tunEnabled || Boolean(privilegeStatus().isElevated) || runningCoreElevated);
      if (canHotToggleNow && adapter.hotPatchConfig) {
        try {
          await adapter.hotPatchConfig({ tunEnabled: patch.tunEnabled });
          appendAppLog(
            "info",
            `${getKernelDisplayName(activeBrand, next.kernelType)} TUN ${patch.tunEnabled ? "enabled" : "disabled"} via hot-patch`,
          );
          return;
        } catch (err) {
          const msg = err instanceof Error ? err.message : String(err);
          appendAppLog("warn", `TUN hot-patch failed, falling back to fast restart: ${msg}`);
        }
      }
      await fastRestartCore({ rollbackPrefs: prev, reason: `tun=${String(patch.tunEnabled)}` });
      return;
    }

    if (
      patch.mixedPort !== undefined ||
      patch.allowLan !== undefined ||
      patch.coreLogLevel !== undefined
    ) {
      if (patch.mixedPort !== undefined) {
        await fastRestartCore({ rollbackPrefs: prev, reason: "mixed-port" });
        return;
      }
      if (adapter.capabilities.hotPatchOverrides && adapter.hotPatchConfig) {
        try {
          await adapter.hotPatchConfig({
            allowLan: patch.allowLan,
            coreLogLevel: patch.coreLogLevel,
          });
          appendAppLog(
            "info",
            `${getKernelDisplayName(activeBrand, next.kernelType)} runtime overrides applied via hot-patch`,
          );
          return;
        } catch (err) {
          const msg = err instanceof Error ? err.message : String(err);
          appendAppLog("warn", `Override hot-patch failed, falling back to fast restart: ${msg}`);
        }
      }
      await fastRestartCore({ rollbackPrefs: prev, reason: "overrides" });
      return;
    }

    await fastRestartCore({ rollbackPrefs: prev });
  }
}

export async function relaunchAsAdmin(): Promise<void> {
  const adapter = requireAdapter();
  try {
    const launched = await adapter.relaunchElevated();
    if (!launched) {
      addToast("info", t("privilegeRelaunchCancelled"));
      return;
    }
    await shutdownCleanup();
    process.exit(0);
  } catch (err) {
    addToast("error", t("privilegeRelaunchAdmin"), err instanceof Error ? err.message : String(err));
  }
}

export async function promptElevationForTun(): Promise<void> {
  const adapter = requireAdapter();
  const priv = adapter.getPrivilegeStatus();
  privilegeStatus.set(priv);
  if (priv.isElevated) return;

  if (!priv.supportsUacRelaunch) {
    addToast("warning", t("switchTun"), t("tunWarning"));
    return;
  }

  const res = await AlertDialog.show({
    title: t("privilegeTunRequiredTitle"),
    description: t("privilegeTunRequiredDesc"),
    actions: [
      { id: "cancel", label: t("cancel"), role: "cancel" },
      { id: "relaunch", label: t("privilegeRelaunchAdmin"), role: "default" },
    ],
  });
  if (res.action === "relaunch") {
    preferences.update((p) => ({ ...p, tunEnabled: true }));
    await persistPreferences();
    await relaunchAsAdmin();
  }
}

export async function refreshPrivilegeStatus(): Promise<PrivilegeStatus> {
  const adapter = requireAdapter();
  const paths = await ensureAppDirs();
  const priv = adapter.refreshPrivilegeStatus
    ? await adapter.refreshPrivilegeStatus(paths.root)
    : adapter.getPrivilegeStatus();
  privilegeStatus.set(priv);
  return priv;
}

export async function installHelperTask(): Promise<void> {
  const adapter = requireAdapter();
  if (!adapter.installHelperTask) return;
  const isWin = privilegeStatus().platform === "windows";
  const actionLabel = isWin ? t("privilegeInstallHelper") : t("privilegeInstallHelperUnix");
  const installedMsg = isWin ? t("privilegeHelperInstalled") : t("privilegeHelperInstalledUnix");
  const paths = await ensureAppDirs();
  try {
    const res = await adapter.installHelperTask(paths.root);
    await refreshPrivilegeStatus();
    if (res.cancelled) {
      addToast("info", t("privilegeRelaunchCancelled"));
      return;
    }
    if (!res.success) {
      addToast("error", actionLabel, res.error || "Failed to authorize TUN helper");
      return;
    }
    appendAppLog("info", installedMsg);
    addToast("success", actionLabel, installedMsg);
  } catch (err) {
    addToast("error", actionLabel, err instanceof Error ? err.message : String(err));
  }
}

export async function uninstallHelperTask(): Promise<void> {
  const adapter = requireAdapter();
  if (!adapter.uninstallHelperTask) return;
  const isWin = privilegeStatus().platform === "windows";
  const actionLabel = isWin ? t("privilegeUninstallHelper") : t("privilegeUninstallHelperUnix");
  const removedMsg = isWin ? t("privilegeHelperUninstalled") : t("privilegeHelperUninstalledUnix");
  const paths = await ensureAppDirs();
  try {
    const removed = await adapter.uninstallHelperTask(paths.root);
    await refreshPrivilegeStatus();
    if (removed) {
      appendAppLog("info", removedMsg);
      addToast("info", actionLabel, removedMsg);
    } else {
      addToast("info", t("privilegeRelaunchCancelled"));
    }
  } catch (err) {
    addToast("error", actionLabel, err instanceof Error ? err.message : String(err));
  }
}

export async function requestTunToggle(checked: boolean): Promise<void> {
  const adapter = requireAdapter();
  const priv = adapter.getPrivilegeStatus();
  privilegeStatus.set(priv);
  if (checked && !priv.canUseTun) {
    await promptElevationForTun();
    return;
  }
  await updatePreferences({ tunEnabled: checked }, { restartCore: true });
}

export async function openDataDirectory(): Promise<void> {
  const adapter = requireAdapter();
  const paths = await ensureAppDirs();
  await adapter.openDirectory(paths.root);
}

async function loadOrInitProfileOverrides(profile: ProfileItem): Promise<ProfileRuntimeOverrides> {
  if (profile.runtimeOverrides) {
    return profile.runtimeOverrides;
  }
  let defaults: ProfileRuntimeOverrides = {
    mixedPort: activeBrand.defaultMixedPort,
    allowLan: false,
    coreLogLevel: "info",
  };
  if (activeAdapter) {
    try {
      const content = await readProfileContent(profile);
      const inspected = await activeAdapter.inspectProfile(content);
      if (inspected.valid) {
        defaults = {
          mixedPort: inspected.mixedPort,
          allowLan: inspected.allowLan,
          coreLogLevel: inspected.coreLogLevel,
        };
      }
    } catch {
      // Keep base defaults on malformed profile
    }
  }
  profiles.update((list) =>
    list.map((p) => (p.id === profile.id ? { ...p, runtimeOverrides: defaults } : p)),
  );
  await persistProfilesIndex();
  return defaults;
}

export async function resetRuntimeOverrides(): Promise<void> {
  const prof = selectedProfile();
  let defaults: ProfileRuntimeOverrides = {
    mixedPort: activeBrand.defaultMixedPort,
    allowLan: false,
    coreLogLevel: "info",
  };
  if (prof && activeAdapter) {
    try {
      const content = await readProfileContent(prof);
      const inspected = await activeAdapter.inspectProfile(content);
      if (inspected.valid) {
        defaults = {
          mixedPort: inspected.mixedPort,
          allowLan: inspected.allowLan,
          coreLogLevel: inspected.coreLogLevel,
        };
      }
    } catch {
      // Keep base defaults
    }
    profiles.update((list) =>
      list.map((p) => (p.id === prof.id ? { ...p, runtimeOverrides: defaults } : p)),
    );
    await persistProfilesIndex();
  }
  await updatePreferences(defaults, { restartCore: true });
  addToast("success", t("resetOverrides"), t("actionSuccess"));
}

export async function selectProfile(id: string): Promise<void> {
  const prof = profiles().find((p) => p.id === id);
  if (!prof) return;
  lastStartError.set("");
  const overrides = await loadOrInitProfileOverrides(prof);
  preferences.update((p) => ({
    ...p,
    selectedProfileId: id,
    mixedPort: overrides.mixedPort,
    allowLan: overrides.allowLan,
    coreLogLevel: overrides.coreLogLevel,
  }));
  await persistPreferences();
  await refreshSummaryFromSelectedProfile();
  if (serviceStatus() === "running") {
    const reloaded = await applyLiveConfigReload();
    if (reloaded) {
      scheduleConnectivityProbe();
      scheduleOutboundIpProbe(650);
    }
  }
}

export async function saveProfile(input: {
  id?: string;
  name: string;
  type: ProfileType;
  url?: string;
  autoUpdate?: boolean;
  autoUpdateIntervalMinutes?: number;
  convertConfig?: ProfileConvertConfig;
  content?: string;
}): Promise<ProfileItem> {
  const adapter = requireAdapter();
  const paths = await ensureAppDirs();
  const formatted =
    input.content !== undefined ? adapter.formatProfileContent(input.content) : undefined;
  const now = new Date().toISOString();
  const existing = input.id ? profiles().find((p) => p.id === input.id) : undefined;

  if (existing) {
    const updated: ProfileItem = {
      ...existing,
      name: input.name.trim(),
      type: input.type,
      url: input.type === "remote" ? input.url?.trim() : undefined,
      autoUpdate: input.type === "remote" ? (input.autoUpdate ?? existing.autoUpdate ?? true) : undefined,
      autoUpdateIntervalMinutes:
        input.type === "remote"
          ? (input.autoUpdateIntervalMinutes ??
              existing.autoUpdateIntervalMinutes ??
              DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES)
          : undefined,
      convertConfig:
        input.type === "remote" ? (input.convertConfig ?? existing.convertConfig) : undefined,
      updatedAt: formatted !== undefined ? now : existing.updatedAt,
    };
    if (formatted !== undefined) {
      await writeTextFile(path.join(paths.profilesDir, updated.fileName), formatted).catch(() => undefined);
    }
    profiles.update((list) => list.map((p) => (p.id === updated.id ? updated : p)));
    await persistProfilesIndex();
    await refreshSummaryFromSelectedProfile();
    if (formatted !== undefined && selectedProfile()?.id === updated.id && serviceStatus() === "running") {
      await applyLiveConfigReload();
    }
    return updated;
  }

  const ext = activeBrand.configFormat === "yaml" ? "yaml" : "json";
  const id = `prof-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
  const fileName = `${id}.${ext}`;
  const bodyToWrite = formatted ?? adapter.sampleProfileContent();
  const inspected = await adapter.inspectProfile(bodyToWrite);
  const created: ProfileItem = {
    id,
    name: input.name.trim(),
    type: input.type,
    url: input.type === "remote" ? input.url?.trim() : undefined,
    autoUpdate: input.type === "remote" ? (input.autoUpdate ?? true) : undefined,
    autoUpdateIntervalMinutes:
      input.type === "remote"
        ? (input.autoUpdateIntervalMinutes ?? DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES)
        : undefined,
    convertConfig: input.type === "remote" ? input.convertConfig : undefined,
    runtimeOverrides: inspected.valid
      ? {
          mixedPort: inspected.mixedPort,
          allowLan: inspected.allowLan,
          coreLogLevel: inspected.coreLogLevel,
        }
      : { mixedPort: activeBrand.defaultMixedPort, allowLan: false, coreLogLevel: "info" },
    createdAt: now,
    updatedAt: now,
    fileName,
  };
  await writeTextFile(path.join(paths.profilesDir, fileName), bodyToWrite).catch(() => undefined);
  profiles.update((list) => [...list, created]);
  if (!preferences().selectedProfileId) {
    preferences.update((p) => ({ ...p, selectedProfileId: created.id }));
    await persistPreferences();
  }
  await persistProfilesIndex();
  await refreshSummaryFromSelectedProfile();
  return created;
}

export async function openProfileInExternalEditor(profile: ProfileItem): Promise<void> {
  const adapter = requireAdapter();
  const paths = await ensureAppDirs();
  const fullPath = path.join(paths.profilesDir, profile.fileName);
  await adapter.openDirectory(fullPath);
}

export async function copyProfileAsLocal(profile: ProfileItem): Promise<ProfileItem> {
  const content = await readProfileContent(profile);
  const created = await saveProfile({
    name: `${profile.name} (${t("localSuffix")})`,
    type: "local",
    content,
  });
  const clonedRules = (profile.customRules ?? []).map((r, idx) => ({
    ...r,
    id: `cr-${Date.now().toString(36)}-${idx}-${Math.random().toString(36).slice(2, 6)}`,
  }));
  const clonedOverrideIds = profile.overrideIds?.length ? [...profile.overrideIds] : undefined;
  let finalProfile = created;
  if (clonedRules.length > 0 || clonedOverrideIds) {
    finalProfile = {
      ...created,
      ...(clonedRules.length > 0 ? { customRules: clonedRules } : {}),
      ...(clonedOverrideIds ? { overrideIds: clonedOverrideIds } : {}),
    };
    profiles.update((list) => list.map((p) => (p.id === finalProfile.id ? finalProfile : p)));
    await persistProfilesIndex();
  }
  addToast("success", finalProfile.name, t("profilesCopiedAsLocalOk"));
  return finalProfile;
}

export async function deleteProfile(id: string): Promise<void> {
  const existing = profiles().find((p) => p.id === id);
  if (!existing) return;
  const paths = await ensureAppDirs();
  await removeFile(path.join(paths.profilesDir, existing.fileName)).catch(() => undefined);
  const remaining = profiles().filter((p) => p.id !== id);
  profiles.set(remaining);
  await persistProfilesIndex();
  if (id in subscriptionMetaMap()) {
    const nextMeta = { ...subscriptionMetaMap() };
    delete nextMeta[id];
    subscriptionMetaMap.set(nextMeta);
    await persistSubscriptionMeta();
  }
  if (preferences().selectedProfileId === id) {
    const nextId = remaining[0]?.id ?? null;
    preferences.update((p) => ({ ...p, selectedProfileId: nextId }));
    await persistPreferences();
    await refreshSummaryFromSelectedProfile();
    if (serviceStatus() === "running") {
      if (nextId) await applyLiveConfigReload();
      else await stopService();
    }
  }
}

export async function prepareLocalProfileContent(
  rawText: string,
  convertConfig?: ProfileConvertConfig,
): Promise<{ content: string; convertedSummary?: string }> {
  const adapter = requireAdapter();
  if (convertConfig?.enabled && adapter.convertSubscriptionConfig) {
    const ruleMode = convertConfig.ruleMode ?? "preserve";
    const templateSpec =
      ruleMode === "overwrite"
        ? buildConvertTemplateSpec(
            resolveRuleTemplate(convertConfig.templateId ?? DEFAULT_RULE_TEMPLATE_ID, customRuleTemplates()),
            activeBrand.configFormat,
            preferences().downloadMirror,
          )
        : undefined;
    const converted = await adapter.convertSubscriptionConfig({
      rawContent: rawText,
      targetFormat: activeBrand.configFormat,
      ruleMode,
      autoRegionGroups: convertConfig.autoRegionGroups ?? true,
      filterInfoNodes: convertConfig.filterInfoNodes ?? true,
      downloadMirror: preferences().downloadMirror,
      ...(templateSpec ? { template: templateSpec } : {}),
    });
    const skippedCount = converted.skippedRules.length;
    const convertedSummary =
      skippedCount > 0
        ? t("convertSummaryWithSkipped", {
            nodes: String(converted.nodeCount),
            skipped: String(skippedCount),
          })
        : t("convertSummaryOk", { nodes: String(converted.nodeCount) });
    if (skippedCount > 0) {
      appendAppLog(
        "warn",
        `[converter] Skipped ${skippedCount} incompatible rule(s): ${converted.skippedRules.slice(0, 5).join(" | ")}`,
      );
    }
    return {
      content: adapter.formatProfileContent(converted.content),
      convertedSummary,
    };
  }
  const inspected = await adapter.inspectProfile(rawText);
  if (!inspected.valid) {
    throw new Error(
      t("convertFormatMismatchError", { format: activeBrand.configFormat.toUpperCase() }),
    );
  }
  return { content: adapter.formatProfileContent(rawText) };
}

export async function fetchRemoteSubscription(url: string, useProxy = false): Promise<string> {
  const res = await fetchAndPrepareSubscription(url, { useProxy });
  return res.content;
}

export async function fetchAndPrepareSubscription(
  url: string,
  opts?: {
    useProxy?: boolean;
    convertConfig?: ProfileConvertConfig;
    silent?: boolean;
  },
): Promise<{
  content: string;
  userinfo?: SubscriptionUserinfo;
  suggestedName?: string;
  convertedSummary?: string;
}> {
  const adapter = requireAdapter();
  const proxyPort = opts?.useProxy && serviceStatus() === "running" ? preferences().mixedPort : undefined;
  const ua = preferences().subscriptionUserAgent.trim() || activeBrand.defaultSubscriptionUa;

  let rawText = "";
  let userinfo: SubscriptionUserinfo | undefined;
  let suggestedName: string | undefined;

  if (adapter.fetchSubscription) {
    const fetched = await adapter.fetchSubscription(url.trim(), proxyPort, 15000, ua);
    rawText = fetched.content;
    const now = new Date().toISOString();
    if (
      fetched.upload != null ||
      fetched.download != null ||
      fetched.total != null ||
      fetched.expire != null ||
      fetched.webPageUrl ||
      fetched.updateIntervalHours != null
    ) {
      userinfo = {
        ...(fetched.upload != null ? { upload: fetched.upload } : {}),
        ...(fetched.download != null ? { download: fetched.download } : {}),
        ...(fetched.total != null ? { total: fetched.total } : {}),
        ...(fetched.expire != null ? { expire: fetched.expire } : {}),
        ...(fetched.webPageUrl ? { webPageUrl: fetched.webPageUrl } : {}),
        ...(fetched.updateIntervalHours != null
          ? { updateIntervalHours: fetched.updateIntervalHours }
          : {}),
        updatedAt: now,
      };
    }
    if (fetched.suggestedName) {
      suggestedName = fetched.suggestedName.replace(/\.(ya?ml|json|txt)$/i, "").trim() || undefined;
    }
  } else {
    rawText = await adapter.fetchUrlText(url.trim(), proxyPort, 15000, ua);
  }

  let finalContent = rawText;
  let convertedSummary: string | undefined;
  const cfg = opts?.convertConfig;
  const shouldConvert = Boolean(cfg?.enabled);

  if (shouldConvert && adapter.convertSubscriptionConfig) {
    const ruleMode = cfg?.ruleMode ?? "preserve";
    const templateSpec =
      ruleMode === "overwrite"
        ? buildConvertTemplateSpec(
            resolveRuleTemplate(cfg?.templateId ?? DEFAULT_RULE_TEMPLATE_ID, customRuleTemplates()),
            activeBrand.configFormat,
            preferences().downloadMirror,
          )
        : undefined;
    const converted = await adapter.convertSubscriptionConfig({
      rawContent: rawText,
      targetFormat: activeBrand.configFormat,
      ruleMode,
      autoRegionGroups: cfg?.autoRegionGroups ?? true,
      filterInfoNodes: cfg?.filterInfoNodes ?? true,
      downloadMirror: preferences().downloadMirror,
      ...(templateSpec ? { template: templateSpec } : {}),
    });
    finalContent = converted.content;
    const skippedCount = converted.skippedRules.length;
    convertedSummary =
      skippedCount > 0
        ? t("convertSummaryWithSkipped", {
            nodes: String(converted.nodeCount),
            skipped: String(skippedCount),
          })
        : t("convertSummaryOk", { nodes: String(converted.nodeCount) });
    if (!opts?.silent && skippedCount > 0) {
      appendAppLog(
        "warn",
        `[converter] Skipped ${skippedCount} incompatible rule(s): ${converted.skippedRules.slice(0, 5).join(" | ")}`,
      );
    }
  } else {
    const inspected = await adapter.inspectProfile(rawText);
    if (!inspected.valid) {
      throw new Error(
        t("convertFormatMismatchError", { format: activeBrand.configFormat.toUpperCase() }),
      );
    }
  }

  return {
    content: adapter.formatProfileContent(finalContent),
    userinfo,
    suggestedName,
    convertedSummary,
  };
}

export async function recordProfileSubscriptionMeta(
  profileId: string,
  userinfo?: SubscriptionUserinfo,
): Promise<void> {
  if (!userinfo) return;
  subscriptionMetaMap.update((prev) => ({ ...prev, [profileId]: userinfo }));
  await persistSubscriptionMeta();
}

export async function syncRemoteProfile(
  id: string,
  opts?: { silent?: boolean; forceProxy?: boolean; skipRestart?: boolean },
): Promise<boolean> {
  const existing = profiles().find((p) => p.id === id);
  if (!existing || existing.type !== "remote" || !existing.url) return false;

  const prevContent = await readProfileContent(existing);
  const useProxy = opts?.forceProxy ?? preferences().useProxyForRemoteUpdates;
  const fetched = await fetchAndPrepareSubscription(existing.url, {
    useProxy,
    convertConfig: existing.convertConfig,
    silent: opts?.silent,
  });
  const content = fetched.content;
  const changed = content !== prevContent;
  const now = new Date().toISOString();

  if (changed) {
    const paths = await ensureAppDirs();
    await writeTextFile(path.join(paths.profilesDir, existing.fileName), content).catch(() => undefined);
  }

  if (fetched.userinfo) {
    await recordProfileSubscriptionMeta(existing.id, fetched.userinfo);
  }

  const nextInterval =
    !existing.autoUpdateIntervalMinutes && fetched.userinfo?.updateIntervalHours
      ? Math.max(15, fetched.userinfo.updateIntervalHours * 60)
      : existing.autoUpdateIntervalMinutes;

  profiles.update((list) =>
    list.map((p) =>
      p.id === existing.id
        ? { ...p, updatedAt: now, autoUpdateIntervalMinutes: nextInterval }
        : p,
    ),
  );
  await persistProfilesIndex();

  if (changed) {
    await refreshSummaryFromSelectedProfile();
  }

  appendAppLog("info", `Synced remote profile "${existing.name}" (${changed ? "updated" : "unchanged"})`);
  if (!opts?.silent) {
    addToast("success", existing.name, fetched.convertedSummary || t("profilesSyncedOk"));
  }

  if (changed && !opts?.skipRestart && selectedProfile()?.id === existing.id && serviceStatus() === "running") {
    await applyLiveConfigReload();
  }
  return changed;
}

export async function importProfileFromRawInput(
  raw: string,
  opts?: { preferredName?: string; switchTab?: boolean },
): Promise<ProfileItem | null> {
  const parsed = parseExternalImportInput(raw);
  if (!parsed) {
    addToast("warning", t("quickImportTitle"), t("quickImportEmpty"));
    return null;
  }
  const adapter = requireAdapter();
  try {
    if (parsed.kind === "remoteUrl") {
      const fetched = await fetchAndPrepareSubscription(parsed.url, {
        useProxy: preferences().useProxyForRemoteUpdates,
        convertConfig: {
          enabled: false,
          ruleMode: "preserve",
          autoRegionGroups: true,
          filterInfoNodes: true,
        },
      });
      const fallbackName = (() => {
        try {
          return new URL(parsed.url).hostname;
        } catch {
          return "Remote Profile";
        }
      })();
      const name = opts?.preferredName?.trim() || parsed.name || fetched.suggestedName || fallbackName;
      const created = await saveProfile({
        name,
        type: "remote",
        url: parsed.url,
        autoUpdate: true,
        autoUpdateIntervalMinutes: fetched.userinfo?.updateIntervalHours
          ? Math.max(15, fetched.userinfo.updateIntervalHours * 60)
          : DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES,
        content: fetched.content,
      });
      if (fetched.userinfo) {
        await recordProfileSubscriptionMeta(created.id, fetched.userinfo);
      }
      if (opts?.switchTab !== false) activeTab.set("profiles");
      addToast("success", created.name, fetched.convertedSummary || t("profilesSavedOk"));
      return created;
    }

    let content = parsed.content;
    let inspected = await adapter.inspectProfile(content);
    let convertedSummary: string | undefined;
    let uriSuggestedName: string | undefined;
    if (!inspected.valid && adapter.convertSubscriptionConfig) {
      const trimmedInline = content.trim();
      if (!/\r?\n/.test(trimmedInline) && /^[a-z0-9+.-]+:\/\//i.test(trimmedInline)) {
        const hashIdx = trimmedInline.indexOf("#");
        if (hashIdx >= 0 && hashIdx < trimmedInline.length - 1) {
          try {
            uriSuggestedName = decodeURIComponent(trimmedInline.slice(hashIdx + 1)).trim() || undefined;
          } catch {
            uriSuggestedName = trimmedInline.slice(hashIdx + 1).trim() || undefined;
          }
        }
      }
      try {
        const converted = await adapter.convertSubscriptionConfig({
          rawContent: content,
          targetFormat: activeBrand.configFormat,
          ruleMode: "preserve",
          autoRegionGroups: false,
          filterInfoNodes: false,
          downloadMirror: preferences().downloadMirror,
        });
        if (converted.content && converted.nodeCount > 0) {
          const recheck = await adapter.inspectProfile(converted.content);
          if (recheck.valid) {
            content = converted.content;
            inspected = recheck;
            convertedSummary = t("convertSummaryOk", { nodes: String(converted.nodeCount) });
          }
        }
      } catch {
        // Fall through to format mismatch toast below.
      }
    }
    if (!inspected.valid) {
      addToast(
        "error",
        t("quickImportTitle"),
        t("convertFormatMismatchError", { format: activeBrand.configFormat.toUpperCase() }),
      );
      return null;
    }
    const name =
      opts?.preferredName?.trim() ||
      parsed.suggestedName ||
      uriSuggestedName ||
      `Imported ${new Date().toLocaleTimeString()}`;
    const created = await saveProfile({
      name,
      type: "local",
      content: adapter.formatProfileContent(content),
    });
    if (opts?.switchTab !== false) activeTab.set("profiles");
    addToast("success", created.name, convertedSummary || t("profilesSavedOk"));
    return created;
  } catch (err) {
    addToast("error", t("quickImportTitle"), err instanceof Error ? err.message : String(err));
    return null;
  }
}

export async function importProfileFromFilePath(filePath: string): Promise<ProfileItem | null> {
  const cleanPath = filePath.trim();
  if (!cleanPath) return null;
  let text: string | null = null;
  if (activeAdapter?.readDataFile) {
    text = await activeAdapter.readDataFile(cleanPath).catch(() => null);
  }
  if (text === null) {
    text = await fs.readFile(cleanPath, "utf8").catch(() => null);
  }
  if (!text || !text.trim()) return null;
  const preferredName = path.basename(cleanPath).replace(/\.(ya?ml|json|txt)$/i, "");
  return await importProfileFromRawInput(text, { preferredName });
}

let remoteRefreshBusy = false;
async function refreshDueRemoteProfiles(): Promise<void> {
  if (remoteRefreshBusy) return;
  remoteRefreshBusy = true;
  try {
    const due = profiles().filter((p) => shouldRefreshRemoteProfile(p));
    for (const p of due) {
      await syncRemoteProfile(p.id, { silent: true }).catch(() => undefined);
    }
  } finally {
    remoteRefreshBusy = false;
  }
}

export async function validateProfileContent(
  content: string,
): Promise<{ ok: boolean; message: string }> {
  const adapter = requireAdapter();
  const inspected = await adapter.inspectProfile(content);
  if (!inspected.valid) {
    return { ok: false, message: inspected.error || t("profilesInvalidSyntax") };
  }
  const kernel = kernelInfo();
  if (kernel.installed) {
    const paths = await ensureAppDirs();
    return adapter.checkConfig(kernel.path, paths.root, content);
  }
  return { ok: true, message: t("profilesValidOk") };
}

export async function inspectAndFormatDraft(raw: string): Promise<string> {
  const adapter = requireAdapter();
  return adapter.formatProfileContent(raw);
}

export function getSampleProfileText(): string {
  return activeAdapter?.sampleProfileContent() ?? "{}";
}

let lastGroupsRevision = 0;
let groupsRefreshInFlight = false;
let groupsRefreshQueued = false;

function scheduleGroupsRefresh(): void {
  if (groupsRefreshInFlight) {
    groupsRefreshQueued = true;
    return;
  }
  groupsRefreshInFlight = true;
  void (async () => {
    try {
      do {
        groupsRefreshQueued = false;
        await refreshGroups();
      } while (groupsRefreshQueued && serviceStatus() === "running");
    } finally {
      groupsRefreshInFlight = false;
    }
  })();
}

function reconcileGroupsStructurally(
  prev: readonly OutboundGroup[],
  next: readonly OutboundGroup[],
): OutboundGroup[] {
  const prevByName = new Map<string, OutboundGroup>();
  for (const g of prev) {
    prevByName.set(g.name, g);
  }
  let listChanged = prev.length !== next.length;
  const out = next.map((g, gIdx) => {
    const prevGroup = prevByName.get(g.name);
    if (!prevGroup) {
      listChanged = true;
      return g;
    }
    if (prev[gIdx]?.name !== g.name) {
      listChanged = true;
    }
    let nodesChanged = prevGroup.nodes.length !== g.nodes.length;
    const prevNodesByName = new Map<string, OutboundNode>();
    for (const pn of prevGroup.nodes) {
      prevNodesByName.set(pn.name, pn);
    }
    const nextNodes = g.nodes.map((n, nIdx) => {
      const pn = prevGroup.nodes[nIdx]?.name === n.name ? prevGroup.nodes[nIdx]! : prevNodesByName.get(n.name);
      if (
        pn &&
        pn.name === n.name &&
        pn.type === n.type &&
        pn.udp === n.udp &&
        pn.delay === n.delay &&
        (pn.urlTestTime ?? 0) === (n.urlTestTime ?? 0)
      ) {
        return pn;
      }
      nodesChanged = true;
      return n;
    });
    const metaSame =
      prevGroup.type === g.type &&
      prevGroup.now === g.now &&
      prevGroup.selectable === g.selectable &&
      prevGroup.fixed === g.fixed &&
      Boolean(prevGroup.canFix) === Boolean(g.canFix) &&
      prevGroup.expanded === g.expanded;
    if (metaSame && !nodesChanged) {
      return prevGroup;
    }
    listChanged = true;
    return {
      ...g,
      nodes: nodesChanged ? nextNodes : prevGroup.nodes,
    };
  });
  return listChanged ? out : (prev as OutboundGroup[]);
}

export async function refreshGroups(): Promise<void> {
  if (serviceStatus() !== "running" || !activeAdapter) return;
  try {
    const prev = groups();
    const prevMap = new Map(prev.map((g) => [g.name, g.expanded]));
    const next = await activeAdapter.fetchGroups();
    const expandedList = next.map((g, idx) => ({
      ...g,
      expanded: prevMap.has(g.name) ? Boolean(prevMap.get(g.name)) : idx === 0,
    }));
    const reconciled = reconcileGroupsStructurally(prev, expandedList);
    groups.set(applyTestingFlagsStructurally(recalculateEffectiveDelays(reconciled)));
  } catch {
    // Ignore transient fetch errors
  }
}

let groupTestSession = 0;
const testingNodeRefCounts = new Map<string, number>();
const groupTestingRefCounts = new Map<string, number>();
const inFlightNodeTests = new Map<string, Promise<number>>();

function resetGroupTestState(): void {
  groupTestSession++;
  lastGroupsRevision = 0;
  groupsRefreshQueued = false;
  testingNodeRefCounts.clear();
  groupTestingRefCounts.clear();
  inFlightNodeTests.clear();
}

function applyTestingFlagsStructurally(list: OutboundGroup[]): OutboundGroup[] {
  let listChanged = false;
  const nextList = list.map((g) => {
    const shouldGroupTest = (groupTestingRefCounts.get(g.name.toLowerCase()) ?? 0) > 0;
    let nodesChanged = false;
    let nextNodes: OutboundNode[] | null = null;
    for (let i = 0; i < g.nodes.length; i++) {
      const n = g.nodes[i]!;
      const shouldTest = (testingNodeRefCounts.get(n.name.toLowerCase()) ?? 0) > 0;
      if (Boolean(n.testing) !== shouldTest) {
        if (!nextNodes) {
          nextNodes = g.nodes.slice(0, i);
        }
        nextNodes.push({ ...n, testing: shouldTest });
        nodesChanged = true;
      } else if (nextNodes) {
        nextNodes.push(n);
      }
    }
    if (!nodesChanged && Boolean(g.testing) === shouldGroupTest) {
      return g;
    }
    listChanged = true;
    return {
      ...g,
      testing: shouldGroupTest,
      nodes: nextNodes ?? g.nodes,
    };
  });
  return listChanged ? nextList : list;
}

function syncTestingFlagsOnGroups(): void {
  groups.update(applyTestingFlagsStructurally);
}

function acquireTestingGroups(names: readonly string[]): void {
  for (const name of names) {
    const key = name.toLowerCase();
    groupTestingRefCounts.set(key, (groupTestingRefCounts.get(key) ?? 0) + 1);
  }
  syncTestingFlagsOnGroups();
}

function releaseTestingGroups(names: readonly string[], session: number): void {
  if (session !== groupTestSession) return;
  for (const name of names) {
    const key = name.toLowerCase();
    const next = (groupTestingRefCounts.get(key) ?? 0) - 1;
    if (next <= 0) {
      groupTestingRefCounts.delete(key);
    } else {
      groupTestingRefCounts.set(key, next);
    }
  }
  syncTestingFlagsOnGroups();
}

function acquireTestingNodes(tags: readonly string[]): void {
  for (const tag of tags) {
    const key = tag.toLowerCase();
    testingNodeRefCounts.set(key, (testingNodeRefCounts.get(key) ?? 0) + 1);
  }
  syncTestingFlagsOnGroups();
}

async function runDeduplicatedNodeTests(
  targetTags: readonly string[],
  session: number,
  concurrency = 10,
): Promise<void> {
  const adapter = requireAdapter();
  if (targetTags.length === 0 || serviceStatus() !== "running" || session !== groupTestSession) {
    return;
  }

  const remainingAcquire = new Map<string, number>();
  for (const tag of targetTags) {
    const key = tag.toLowerCase();
    remainingAcquire.set(key, (remainingAcquire.get(key) ?? 0) + 1);
  }
  acquireTestingNodes(targetTags);
  let cursor = 0;
  const workerCount = Math.min(concurrency, targetTags.length);
  const pendingDelays = new Map<string, number>();
  const pendingRelease: string[] = [];
  let flushTimer: ReturnType<typeof setTimeout> | null = null;

  const flushPending = () => {
    if (flushTimer !== null) {
      clearTimeout(flushTimer);
      flushTimer = null;
    }
    if (session !== groupTestSession || (pendingDelays.size === 0 && pendingRelease.length === 0)) {
      pendingDelays.clear();
      pendingRelease.length = 0;
      return;
    }
    for (const key of pendingRelease) {
      const next = (testingNodeRefCounts.get(key) ?? 0) - 1;
      if (next <= 0) {
        testingNodeRefCounts.delete(key);
      } else {
        testingNodeRefCounts.set(key, next);
      }
    }
    pendingRelease.length = 0;
    const delayPatch = pendingDelays.size > 0 ? new Map(pendingDelays) : undefined;
    pendingDelays.clear();

    groups.update((list) => {
      const withDelays = delayPatch ? recalculateEffectiveDelays(list, delayPatch) : list;
      return applyTestingFlagsStructurally(withDelays);
    });
  };

  const scheduleFlush = () => {
    if (flushTimer !== null) return;
    flushTimer = setTimeout(flushPending, 120);
  };

  const runOne = async (tag: string) => {
    const key = tag.toLowerCase();
    let probe = inFlightNodeTests.get(key);
    if (!probe) {
      const timeoutMs = Math.max(1000, Math.min(30000, preferences().urlTestTimeoutMs || 5000));
      const testUrl = preferences().urlTestUrl || "https://www.gstatic.com/generate_204";
      probe = adapter.testNodeDelay(tag, timeoutMs, testUrl).finally(() => {
        inFlightNodeTests.delete(key);
      });
      inFlightNodeTests.set(key, probe);
    }
    let delay = 0;
    try {
      delay = await probe;
    } catch {
      delay = 0;
    } finally {
      if (session === groupTestSession) {
        const rem = (remainingAcquire.get(key) ?? 0) - 1;
        if (rem <= 0) remainingAcquire.delete(key);
        else remainingAcquire.set(key, rem);
        pendingRelease.push(key);
        pendingDelays.set(tag, delay);
        scheduleFlush();
      }
    }
  };

  const workers = Array.from({ length: workerCount }, async () => {
    while (cursor < targetTags.length) {
      if (session !== groupTestSession || serviceStatus() !== "running") return;
      const idx = cursor++;
      const tag = targetTags[idx];
      if (!tag) continue;
      await runOne(tag);
    }
  });

  try {
    await Promise.all(workers);
  } finally {
    if (session === groupTestSession) {
      for (const [key, count] of remainingAcquire.entries()) {
        for (let i = 0; i < count; i++) {
          pendingRelease.push(key);
        }
      }
      remainingAcquire.clear();
    }
    flushPending();
  }
}

async function runStreamGroupUrlTest(
  groupNames: readonly string[],
  targetTags: readonly string[],
  session: number,
): Promise<void> {
  const adapter = requireAdapter();
  const trigger = adapter.triggerGroupUrlTest;
  if (!trigger || targetTags.length === 0 || serviceStatus() !== "running" || session !== groupTestSession) {
    return;
  }

  const baselines = new Map<string, { time: number; delay: number }>();
  const tagByKey = new Map<string, string>();
  const remainingAcquire = new Map<string, number>();
  const pendingTargets = new Set<string>();
  const currentByKey = new Map<string, OutboundNode>();
  for (const g of groups()) {
    for (const n of g.nodes) {
      const k = n.name.toLowerCase();
      if (!currentByKey.has(k)) {
        currentByKey.set(k, n);
      }
    }
  }
  for (const tag of targetTags) {
    const key = tag.toLowerCase();
    const node = currentByKey.get(key);
    baselines.set(key, { time: node?.urlTestTime ?? 0, delay: node?.delay ?? -1 });
    tagByKey.set(key, tag);
    pendingTargets.add(key);
    remainingAcquire.set(key, (remainingAcquire.get(key) ?? 0) + 1);
  }

  acquireTestingNodes(targetTags);
  const batches = Math.max(1, Math.ceil(targetTags.length / 10));
  const budgetMs = Math.min(90_000, Math.max(15_000, batches * 15_000));
  const deadline = Date.now() + budgetMs;

  try {
    await Promise.allSettled(groupNames.map((g) => trigger(g)));

    while (
      pendingTargets.size > 0 &&
      session === groupTestSession &&
      serviceStatus() === "running" &&
      Date.now() < deadline
    ) {
      await refreshGroups();
      if (session !== groupTestSession || serviceStatus() !== "running") break;

      const latestByKey = new Map<string, OutboundNode>();
      for (const g of groups()) {
        for (const n of g.nodes) {
          const k = n.name.toLowerCase();
          if (!latestByKey.has(k)) {
            latestByKey.set(k, n);
          }
        }
      }

      let releasedAny = false;
      for (const key of Array.from(pendingTargets)) {
        const latest = latestByKey.get(key);
        const base = baselines.get(key);
        if (!latest || !base) continue;
        const fresh =
          (latest.urlTestTime ?? 0) > base.time ||
          (latest.delay !== base.delay && latest.delay >= 0);
        if (fresh) {
          pendingTargets.delete(key);
          const rem = remainingAcquire.get(key) ?? 0;
          if (rem > 0) {
            remainingAcquire.delete(key);
            const next = (testingNodeRefCounts.get(key) ?? 0) - rem;
            if (next <= 0) testingNodeRefCounts.delete(key);
            else testingNodeRefCounts.set(key, next);
            releasedAny = true;
          }
        }
      }

      if (releasedAny) {
        syncTestingFlagsOnGroups();
      }
      if (pendingTargets.size > 0) {
        await new Promise((r) => setTimeout(r, 150));
      }
    }
  } finally {
    if (session === groupTestSession) {
      const timeoutPatch = new Map<string, number>();
      if (pendingTargets.size > 0) {
        const latestByKey = new Map<string, OutboundNode>();
        for (const g of groups()) {
          for (const n of g.nodes) {
            const k = n.name.toLowerCase();
            if (!latestByKey.has(k)) {
              latestByKey.set(k, n);
            }
          }
        }
        for (const key of pendingTargets) {
          const latest = latestByKey.get(key);
          const base = baselines.get(key);
          const tag = tagByKey.get(key);
          if (
            tag &&
            (!latest || !base || latest.delay < 0 || (latest.urlTestTime ?? 0) === base.time)
          ) {
            timeoutPatch.set(tag, 0);
          }
        }
      }
      for (const [key, count] of remainingAcquire.entries()) {
        const next = (testingNodeRefCounts.get(key) ?? 0) - count;
        if (next <= 0) testingNodeRefCounts.delete(key);
        else testingNodeRefCounts.set(key, next);
      }
      remainingAcquire.clear();
      groups.update((list) =>
        applyTestingFlagsStructurally(
          timeoutPatch.size > 0 ? recalculateEffectiveDelays(list, timeoutPatch) : list,
        ),
      );
    }
  }
}

export async function testSingleNodeDelay(_groupName: string, nodeName: string): Promise<void> {
  if (serviceStatus() !== "running") return;
  const session = groupTestSession;
  const allGroups = groups();
  const isSubGroup = allGroups.some((g) => g.name.toLowerCase() === nodeName.toLowerCase());
  const targets = isSubGroup ? collectUniqueLeafTargets(allGroups, [nodeName]) : [nodeName];
  if (isSubGroup && activeAdapter?.triggerGroupUrlTest) {
    await runStreamGroupUrlTest([nodeName], targets, session);
    return;
  }
  await runDeduplicatedNodeTests(targets, session, 10);
}

export async function selectGroupNode(groupName: string, nodeName: string): Promise<void> {
  const adapter = requireAdapter();
  const group = groups().find((g) => g.name === groupName);
  if (group && !group.selectable && !group.canFix) {
    await testSingleNodeDelay(groupName, nodeName);
    return;
  }
  await adapter.selectOutbound(groupName, nodeName);
  groups.update((list) =>
    recalculateEffectiveDelays(
      list.map((g) =>
        g.name === groupName
          ? {
              ...g,
              now: nodeName,
              fixed: g.canFix && !g.selectable ? nodeName : g.fixed,
            }
          : g,
      ),
    ),
  );
  await persistGroupSelection(groupName, nodeName);
  if (preferences().autoDisconnectOnSwitch) {
    await adapter.closeAllConnections().catch(() => undefined);
  }
  if (serviceStatus() === "running") {
    scheduleOutboundIpProbe(500);
  }
}

export async function unfixGroupNode(groupName: string): Promise<void> {
  const adapter = requireAdapter();
  if (serviceStatus() !== "running" || !adapter.unfixOutbound) return;
  await adapter.unfixOutbound(groupName);
  await persistGroupSelection(groupName, null);
  groups.update((list) =>
    list.map((g) => (g.name === groupName ? { ...g, fixed: undefined } : g)),
  );
  await refreshGroups();
  if (preferences().autoDisconnectOnSwitch) {
    await adapter.closeAllConnections().catch(() => undefined);
  }
  scheduleOutboundIpProbe(500);
}

export async function testGroupNodes(groupName: string): Promise<void> {
  if (serviceStatus() !== "running") return;
  const session = groupTestSession;
  const currentGroup = groups().find((g) => g.name === groupName);
  const targets = collectUniqueLeafTargets(groups(), [groupName]);
  if (targets.length === 0) return;

  acquireTestingGroups([groupName]);
  try {
    if (activeAdapter?.triggerGroupUrlTest) {
      await runStreamGroupUrlTest([groupName], targets, session);
    } else {
      await runDeduplicatedNodeTests(targets, session, 10);
    }
    if (
      session === groupTestSession &&
      currentGroup?.fixed &&
      currentGroup.canFix &&
      !currentGroup.selectable
    ) {
      void persistGroupSelection(groupName, null);
      groups.update((list) =>
        list.map((g) => (g.name === groupName ? { ...g, fixed: undefined } : g)),
      );
    }
  } finally {
    releaseTestingGroups([groupName], session);
  }
}

export async function testAllGroupNodes(): Promise<void> {
  if (serviceStatus() !== "running") return;
  const session = groupTestSession;
  const allGroupNames = groups().map((g) => g.name);
  const uniqueTargets = collectUniqueLeafTargets(groups());
  if (uniqueTargets.length === 0) return;

  acquireTestingGroups(allGroupNames);
  try {
    if (activeAdapter?.triggerGroupUrlTest) {
      await runStreamGroupUrlTest(allGroupNames, uniqueTargets, session);
    } else {
      await runDeduplicatedNodeTests(uniqueTargets, session, 10);
    }
  } finally {
    releaseTestingGroups(allGroupNames, session);
  }
}

export function toggleGroupExpanded(groupName: string): void {
  groups.update((list) => list.map((g) => (g.name === groupName ? { ...g, expanded: !g.expanded } : g)));
}

export function setAllGroupsExpanded(expanded: boolean): void {
  groups.update((list) => list.map((g) => ({ ...g, expanded })));
}

export async function testConnectivityAll(): Promise<void> {
  const adapter = requireAdapter();
  const seq = ++connectivityTestSeq;
  const list = connectivityResults();
  connectivityResults.update((items) => items.map((item) => ({ ...item, testing: true })));
  const activePort = serviceStatus() === "running" ? preferences().mixedPort : undefined;
  try {
    const resultMap = await probeAllTargets(adapter, list, activePort, 4500);
    if (seq !== connectivityTestSeq) return;
    connectivityResults.update((items) =>
      items.map((item) => ({
        ...item,
        latencyMs: resultMap.get(item.id) ?? null,
        testing: false,
      })),
    );
  } catch {
    if (seq !== connectivityTestSeq) return;
    connectivityResults.update((items) =>
      items.map((item) => ({
        ...item,
        latencyMs: null,
        testing: false,
      })),
    );
  }
}

export async function refreshOutboundIp(opts?: { silent?: boolean }): Promise<void> {
  const adapter = requireAdapter();
  const seq = ++outboundIpSeq;
  outboundIp.update((prev) => ({ ...prev, loading: true, error: null }));
  const activePort = serviceStatus() === "running" ? preferences().mixedPort : undefined;
  try {
    const info = await fetchOutboundIp(adapter, activePort, 4500);
    if (seq !== outboundIpSeq) return;
    outboundIp.set({ loading: false, info, error: null });
  } catch (err) {
    if (seq !== outboundIpSeq) return;
    const msg = err instanceof Error ? err.message : String(err);
    outboundIp.update((prev) => ({ loading: false, info: prev.info, error: msg }));
    if (!opts?.silent) {
      addToast("error", t("cardOutboundIp"), msg);
    }
  }
}

export async function copyOutboundIp(): Promise<void> {
  const ip = outboundIp().info?.ip?.trim();
  if (!ip) return;
  await Clipboard.writeText(ip);
  addToast("success", t("outboundIpCopied"));
}

export async function closeConnectionById(id: string): Promise<void> {
  await requireAdapter().closeConnection(id);
}

export async function closeAllConnectionsAction(): Promise<void> {
  await requireAdapter().closeAllConnections();
}

export async function updateGeoDataAction(): Promise<void> {
  const adapter = activeAdapter;
  if (!adapter?.updateGeoData) return;
  if (serviceStatus() !== "running") {
    addToast("info", t("kernelUpdateGeoNeedRunning"));
    return;
  }
  if (geoUpdating()) return;
  geoUpdating.set(true);
  try {
    await adapter.updateGeoData();
    appendAppLog("info", t("kernelUpdateGeoOk"));
    addToast("success", t("kernelUpdateGeoOk"));
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    appendAppLog("error", `Update GeoData failed: ${msg}`);
    addToast("error", t("kernelUpdateGeoBtn"), msg);
  } finally {
    geoUpdating.set(false);
  }
}

export function clearLogsAction(): void {
  if (serviceStatus() === "running" && activeAdapter) {
    try {
      const snap = activeAdapter.pollCoreState(lastCoreLogId);
      if (snap.newLogs.length > 0) {
        lastCoreLogId = snap.newLogs[snap.newLogs.length - 1]!.id;
      }
    } catch {
      // Ignore transient drain error while clearing logs
    }
  }
  logs.set([]);
}

function kernelProgressEqual(a: KernelDownloadProgress | null, b: KernelDownloadProgress): boolean {
  if (!a) return false;
  return (
    a.active === b.active &&
    a.phase === b.phase &&
    a.downloadedBytes === b.downloadedBytes &&
    a.totalBytes === b.totalBytes &&
    a.speedBps === b.speedBps &&
    a.version === b.version &&
    a.source === b.source &&
    a.attempt === b.attempt &&
    a.totalAttempts === b.totalAttempts &&
    a.cancelled === b.cancelled
  );
}

export function cancelKernelDownloadAction(): void {
  activeAdapter?.cancelKernelDownload?.();
  const current = kernelDownloadProgress();
  if (current && current.active && !current.cancelled) {
    kernelDownloadProgress.set({
      ...current,
      phase: "cancelling",
      speedBps: 0,
      cancelled: true,
    });
    kernelBusyMessage.set(t("kernelPhaseCancelling"));
  }
}

async function persistLastApiEndpoint(endpoint: PreparedRuntime | null): Promise<void> {
  const adapter = requireAdapter();
  if (!endpoint) {
    if (!preferences().lastApiPort && !preferences().lastApiSecretProtected && !preferences().lastApiHost) {
      return;
    }
    preferences.update((p) => ({
      ...p,
      lastApiHost: "",
      lastApiPort: 0,
      lastApiSecretProtected: "",
    }));
    await persistPreferences().catch(() => undefined);
    return;
  }

  let protectedSecret = "";
  if (endpoint.apiSecret) {
    try {
      protectedSecret = await adapter.protectSecret(endpoint.apiSecret);
    } catch {
      protectedSecret = "";
    }
  }
  preferences.update((p) => ({
    ...p,
    lastApiHost: endpoint.apiHost,
    lastApiPort: endpoint.apiPort,
    lastApiSecretProtected: protectedSecret,
  }));
  await persistPreferences().catch(() => undefined);
}

async function tryReattachExistingCore(dataRoot: string): Promise<boolean> {
  const adapter = requireAdapter();
  const p = preferences();
  if (!p.lastApiPort || p.lastApiPort <= 0) {
    return false;
  }
  const host = p.lastApiHost || "127.0.0.1";
  let secret = "";
  if (p.lastApiSecretProtected) {
    try {
      secret = await adapter.unprotectSecret(p.lastApiSecretProtected);
    } catch {
      await persistLastApiEndpoint(null);
      return false;
    }
  }
  try {
    await adapter.attachCore({
      dataDir: dataRoot,
      apiHost: host,
      apiPort: p.lastApiPort,
      apiSecret: secret,
      logLevel: p.coreLogLevel,
    });
    activeRuntimeEndpoint = {
      runtimeContent: "",
      apiHost: host,
      apiPort: p.lastApiPort,
      apiSecret: secret,
      mixedPort: p.mixedPort,
      inboundCount: ioSummary().inboundCount,
      outboundCount: ioSummary().outboundCount,
    };
    uptimeBaselineSecs = null;
    runningCoreElevated = Boolean(privilegeStatus().isElevated) || p.tunEnabled;
    uptimeSeconds.set(0);
    serviceStatus.set("running");
    scheduleQuietUpdateCheckAfterConnect();
    if (windowVisible()) {
      startCorePolling();
    }
    appendAppLog(
      "info",
      t("logCoreReattached", {
        kernelName: getKernelDisplayName(activeBrand, p.kernelType),
        host,
        port: String(p.lastApiPort),
      }),
    );
    const modeCfg = await adapter.fetchModeConfig().catch(() => null);
    if (modeCfg?.modeList.length) {
      availableModes.set(modeCfg.modeList);
    }
    lastGroupsRevision = 0;
    await refreshGroups().catch(() => undefined);
    scheduleConnectivityProbe();
    scheduleOutboundIpProbe(450);
    return true;
  } catch {
    await persistLastApiEndpoint(null);
    return false;
  }
}

async function applyKernelCacheCleanupIfNeeded(
  dataRoot: string,
  nextType: KernelType,
  isCustomInstall: boolean,
): Promise<void> {
  const adapter = requireAdapter();
  const prevPrefs = preferences();
  const hadInstalled = Boolean(kernelInfo().installed);
  if (
    shouldClearKernelCache(
      prevPrefs.kernelCacheCleanupPolicy,
      hadInstalled,
      prevPrefs.lastInstalledKernelType,
      nextType,
      isCustomInstall,
    )
  ) {
    try {
      await adapter.clearKernelCache(dataRoot);
    } catch {
      // Non-fatal cache cleanup error
    }
  }
}

export async function checkLatestKernelAction(): Promise<void> {
  const adapter = requireAdapter();
  if (kernelBusy() || kernelChecking()) return;
  kernelChecking.set(true);
  try {
    const paths = await ensureAppDirs();
    const res = await adapter.checkLatestKernel(
      paths.root,
      preferences().kernelType,
      preferences().downloadMirror,
    );
    latestKernelCheck.set(res);
    if (res.hasUpdate) {
      addToast("info", t("kernelUpdateAvailable", { version: res.latestVersion }));
    } else {
      addToast("success", t("kernelUpToDate", { version: res.latestVersion || res.currentVersion }));
    }
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    appendAppLog("error", `Kernel update check failed: ${msg}`);
    addToast("error", t("settingsSectionKernel"), msg);
  } finally {
    kernelChecking.set(false);
  }
}

export async function updateKernelLatest(): Promise<void> {
  const adapter = requireAdapter();
  if (kernelBusy()) return;
  kernelBusy.set(true);
  kernelBusyMessage.set(t("kernelChecking"));
  kernelDownloadProgress.set({
    active: true,
    phase: "checking",
    downloadedBytes: 0,
    totalBytes: null,
    speedBps: 0,
    version: "",
    source: "",
    attempt: 0,
    totalAttempts: 0,
    cancelled: false,
  });

  const pollTimerId = adapter.pollKernelDownloadProgress
    ? setInterval(() => {
        try {
          const snap = adapter.pollKernelDownloadProgress?.();
          if (snap && snap.active && !kernelProgressEqual(kernelDownloadProgress(), snap)) {
            kernelDownloadProgress.set(snap);
          }
        } catch {
          // Ignore transient poll errors
        }
      }, 120)
    : null;

  try {
    const paths = await ensureAppDirs();
    if (serviceStatus() === "running") {
      await stopService();
    }
    await applyKernelCacheCleanupIfNeeded(paths.root, preferences().kernelType, false);
    kernelBusyMessage.set(t("kernelInstalling"));
    const info = await adapter.installLatestKernel(
      paths.root,
      preferences().kernelType,
      preferences().downloadMirror,
    );
    kernelInfo.set(info);
    latestKernelCheck.set(null);
    preferences.update((p) => ({ ...p, lastInstalledKernelType: preferences().kernelType }));
    await persistPreferences().catch(() => undefined);
    appendAppLog("info", t("kernelInstallOk", { version: info.version }));
    addToast("success", t("kernelInstallOk", { version: info.version }), info.path);
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    if (msg.includes("KERNEL_DOWNLOAD_CANCELLED")) {
      appendAppLog("info", t("kernelDownloadCancelled"));
      addToast("info", t("kernelDownloadCancelled"));
    } else {
      appendAppLog("error", `Kernel update failed: ${msg}`);
      addToast("error", t("settingsSectionKernel"), msg);
    }
  } finally {
    if (pollTimerId !== null) clearInterval(pollTimerId);
    kernelDownloadProgress.set(null);
    kernelBusy.set(false);
    kernelBusyMessage.set("");
  }
}

export async function installCustomKernelPicked(): Promise<void> {
  const adapter = requireAdapter();
  const picked = await Picker.pickFiles({ multiple: false });
  const first = picked[0];
  if (!first?.file) return;
  kernelBusy.set(true);
  kernelBusyMessage.set(t("kernelInstalling"));
  try {
    const paths = await ensureAppDirs();
    const buf = new Uint8Array(await first.file.arrayBuffer());
    kernelDownloadProgress.set({
      active: true,
      phase: "downloading",
      downloadedBytes: 0,
      totalBytes: buf.byteLength,
      speedBps: 0,
      version: first.file.name,
      source: "local",
      attempt: 1,
      totalAttempts: 1,
      cancelled: false,
    });
    const stagedPath = path.join(paths.cacheDir, `staged-${Date.now()}.bin`);
    const chunkSize = 1536 * 1024;
    for (let offset = 0, idx = 0; offset < buf.byteLength; offset += chunkSize, idx++) {
      const end = Math.min(offset + chunkSize, buf.byteLength);
      const slice = buf.subarray(offset, end);
      await adapter.writeBinaryChunk(stagedPath, uint8ToBase64(slice), idx > 0);
      kernelDownloadProgress.set({
        active: true,
        phase: "downloading",
        downloadedBytes: end,
        totalBytes: buf.byteLength,
        speedBps: 0,
        version: first.file.name,
        source: "local",
        attempt: 1,
        totalAttempts: 1,
        cancelled: false,
      });
    }
    kernelDownloadProgress.set({
      active: true,
      phase: "extracting",
      downloadedBytes: buf.byteLength,
      totalBytes: buf.byteLength,
      speedBps: 0,
      version: first.file.name,
      source: "local",
      attempt: 1,
      totalAttempts: 1,
      cancelled: false,
    });
    if (serviceStatus() === "running") {
      await stopService();
    }
    await applyKernelCacheCleanupIfNeeded(paths.root, preferences().kernelType, true);
    const info = await adapter.installCustomKernelStaged(
      paths.root,
      stagedPath,
      first.file.name,
      preferences().kernelType,
    );
    kernelInfo.set(info);
    latestKernelCheck.set(null);
    appendAppLog("info", t("kernelInstallOk", { version: info.version }));
    addToast("success", t("kernelInstallOk", { version: info.version }), info.path);
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    appendAppLog("error", `Kernel import failed: ${msg}`);
    addToast("error", t("kernelInstallCustom"), msg);
  } finally {
    kernelDownloadProgress.set(null);
    kernelBusy.set(false);
    kernelBusyMessage.set("");
  }
}

export async function installCustomKernelPath(filePath: string): Promise<void> {
  const adapter = requireAdapter();
  kernelBusy.set(true);
  kernelBusyMessage.set(t("kernelInstalling"));
  try {
    const paths = await ensureAppDirs();
    if (serviceStatus() === "running") {
      await stopService();
    }
    await applyKernelCacheCleanupIfNeeded(paths.root, preferences().kernelType, true);
    const info = await adapter.installCustomKernelPath(paths.root, filePath, preferences().kernelType);
    kernelInfo.set(info);
    latestKernelCheck.set(null);
    appendAppLog("info", t("kernelInstallOk", { version: info.version }));
    addToast("success", t("kernelInstallOk", { version: info.version }), info.path);
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    appendAppLog("error", `Kernel import failed: ${msg}`);
    addToast("error", t("kernelInstallCustom"), msg);
  } finally {
    kernelBusy.set(false);
    kernelBusyMessage.set("");
  }
}

export async function uninstallKernelAction(): Promise<void> {
  const adapter = requireAdapter();
  if (serviceStatus() === "running") {
    await stopService();
  }
  const paths = await ensureAppDirs();
  const next = await adapter.uninstallKernel(paths.root, preferences().kernelType);
  kernelInfo.set(next);
  latestKernelCheck.set(null);
  preferences.update((p) => ({ ...p, lastInstalledKernelType: null }));
  await persistPreferences().catch(() => undefined);
  appendAppLog("info", t("kernelUninstall"));
  addToast("info", t("kernelUninstall"), t("actionSuccess"));
}

export async function copyToClipboard(text: string): Promise<void> {
  await Clipboard.writeText(text);
  addToast("info", t("copied"));
}

export async function openTerminalWithCurrentProxy(shell: TerminalShell = "cmd"): Promise<void> {
  await requireAdapter().openProxyTerminal(
    preferences().mixedPort,
    `${activeBrand.appName} Proxy`,
    shell,
  );
}

export async function copyProxyCommand(format: CopyShellFormat): Promise<void> {
  const cmd = buildProxyShellCommand(preferences().mixedPort, format);
  await Clipboard.writeText(cmd);
  addToast("success", t("copiedProxyCommand"), cmd);
}

export async function openWebUIInBrowser(): Promise<void> {
  const adapter = requireAdapter();
  const ep = activeRuntimeEndpoint;
  const host = ep?.apiHost || "127.0.0.1";
  const port = ep?.apiPort || activeBrand.defaultApiPort;
  const secret = ep?.apiSecret || "";
  if (adapter.configureWebUiBootstrap) {
    try {
      const boot = await adapter.configureWebUiBootstrap(host, port, secret, activeBrand.appName);
      if (boot?.url) {
        await openUrl(boot.url);
        return;
      }
    } catch (err) {
      appendAppLog(
        "warn",
        `Local WebUI bootstrap fallback: ${err instanceof Error ? err.message : String(err)}`,
      );
    }
  }
  await openUrl(adapter.buildWebUiUrl(host, port, secret));
}

let updateAbortController: AbortController | null = null;

export async function refreshUwpLoopbackStatus(): Promise<void> {
  const adapter = activeAdapter;
  if (!adapter?.getUwpLoopbackStatus) return;
  try {
    const status = await adapter.getUwpLoopbackStatus();
    uwpLoopbackStatus.set(status);
  } catch {
    // Ignore probe errors on unsupported systems
  }
}

export async function exemptAllUwpLoopbackAction(): Promise<void> {
  const adapter = requireAdapter();
  if (!adapter.exemptAllUwpLoopback || uwpLoopbackBusy()) return;
  uwpLoopbackBusy.set(true);
  try {
    const res = await adapter.exemptAllUwpLoopback();
    await refreshUwpLoopbackStatus();
    if (res.cancelled) {
      addToast("info", t("uwpLoopbackTitle"), t("uwpLoopbackCancelled"));
    } else if (res.success) {
      addToast("success", t("uwpLoopbackTitle"), res.message);
    } else {
      addToast("error", t("uwpLoopbackTitle"), res.message);
    }
  } catch (err) {
    addToast("error", t("uwpLoopbackTitle"), err instanceof Error ? err.message : String(err));
  } finally {
    uwpLoopbackBusy.set(false);
  }
}

export async function clearUwpLoopbackAction(): Promise<void> {
  const adapter = requireAdapter();
  if (!adapter.clearUwpLoopback || uwpLoopbackBusy()) return;
  uwpLoopbackBusy.set(true);
  try {
    const res = await adapter.clearUwpLoopback();
    await refreshUwpLoopbackStatus();
    if (res.cancelled) {
      addToast("info", t("uwpLoopbackTitle"), t("uwpLoopbackCancelled"));
    } else if (res.success) {
      addToast("info", t("uwpLoopbackTitle"), res.message);
    } else {
      addToast("error", t("uwpLoopbackTitle"), res.message);
    }
  } catch (err) {
    addToast("error", t("uwpLoopbackTitle"), err instanceof Error ? err.message : String(err));
  } finally {
    uwpLoopbackBusy.set(false);
  }
}

export async function launchUwpLoopbackToolAction(): Promise<void> {
  const adapter = requireAdapter();
  if (!adapter.launchUwpLoopbackTool || uwpLoopbackBusy()) return;
  uwpLoopbackBusy.set(true);
  try {
    const res = await adapter.launchUwpLoopbackTool();
    if (res.cancelled) {
      addToast("info", t("uwpLoopbackTitle"), t("uwpLoopbackCancelled"));
    } else if (res.success) {
      addToast("success", t("uwpLoopbackTitle"), t("uwpLoopbackLaunched"));
    } else {
      addToast("error", t("uwpLoopbackTitle"), res.message);
    }
  } catch (err) {
    addToast("error", t("uwpLoopbackTitle"), err instanceof Error ? err.message : String(err));
  } finally {
    uwpLoopbackBusy.set(false);
  }
}

export async function checkAppUpdate(quiet = false): Promise<void> {
  const shellMeta = getAppShellMetadata(activeBrand.version);
  if (!shellMeta.hasPackagedShell) {
    appUpdateStatus.set("development");
    if (!quiet) {
      addToast("info", t("settingsSectionUpdate"), t("updateStatusDevelopment"));
    }
    return;
  }

  const currentStatus = appUpdateStatus();
  if (
    appUpdateCheckInFlight ||
    currentStatus === "checking" ||
    currentStatus === "downloading" ||
    currentStatus === "installing"
  ) {
    return;
  }
  if (quiet && currentStatus === "ready") return;
  if (
    quiet &&
    (shouldThrottleAutoUpdateCheck(appUpdateLastCheckedAt()) ||
      shouldThrottleAutoUpdateCheck(
        lastQuietUpdateFailureAt,
        Date.now(),
        APP_UPDATE_QUIET_RETRY_COOLDOWN_MS,
      ))
  ) {
    return;
  }

  const prevStatus = currentStatus;
  appUpdateCheckInFlight = true;
  boundAppUpdateSource = null;
  appUpdateStatus.set("checking");
  appUpdateError.set("");
  try {
    if (!quiet) {
      appendAppLog("info", `Checking ${activeBrand.appName} updates...`);
    }
    const { update, sourceLabel } = await checkAppUpdateWithMirrors({
      githubUrl: activeBrand.githubUrl,
      mirrorMode: preferences().downloadMirror,
      directLabel: t("downloadSourceDirectLabel"),
      locale: preferences().language,
      onSourceAttempt: (label) => appUpdateSource.set(label),
    });
    lastQuietUpdateFailureAt = null;
    appUpdateLastCheckedAt.set(Date.now());
    appUpdateSource.set(sourceLabel);
    if (update) {
      boundAppUpdateSource = sourceLabel;
      availableAppUpdate.set(update);
      appUpdateStatus.set("available");
      if (!quiet || lastNotifiedUpdateVersion !== update.version) {
        lastNotifiedUpdateVersion = update.version;
        addToast(
          "info",
          t("updateFoundVersion", { version: update.version }),
          update.notes?.trim() || t("updateNoNotes"),
          {
            actionLabel: t("updateViewAction"),
            onAction: openAppUpdateSettings,
            durationMs: 7000,
          },
        );
      }
    } else {
      boundAppUpdateSource = null;
      availableAppUpdate.set(null);
      appUpdateStatus.set("upToDate");
      if (!quiet) {
        addToast("success", t("settingsSectionUpdate"), t("updateUpToDate"));
      }
    }
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    if (!quiet) {
      appUpdateLastCheckedAt.set(Date.now());
      appUpdateError.set(msg);
      appUpdateStatus.set("error");
      appendAppLog("warn", `Update check failed: ${msg}`);
      addToast("warning", t("settingsSectionUpdate"), msg);
    } else {
      lastQuietUpdateFailureAt = Date.now();
      const restored =
        prevStatus === "available" ? "available" : prevStatus === "upToDate" ? "upToDate" : "idle";
      if (restored === "idle") {
        appUpdateSource.set("");
      }
      appUpdateStatus.set(restored);
    }
  } finally {
    appUpdateCheckInFlight = false;
  }
}

export async function downloadAppUpdateAction(): Promise<void> {
  const upd = availableAppUpdate();
  const status = appUpdateStatus();
  if (appUpdateDownloadInFlight || !upd || (status !== "available" && status !== "error")) return;
  if (!upd.canInstall) {
    await openUrl(upd.url);
    return;
  }
  updateAbortController?.abort();
  const controller = new AbortController();
  updateAbortController = controller;
  appUpdateDownloadInFlight = true;
  const initialBoundSource = boundAppUpdateSource;
  boundAppUpdateSource = null;
  appUpdateStatus.set("downloading");
  appUpdateProgress.set({ received: 0, total: null });
  appUpdateError.set("");
  try {
    const { sourceLabel } = await downloadAppUpdateWithMirrors({
      githubUrl: activeBrand.githubUrl,
      mirrorMode: preferences().downloadMirror,
      directLabel: t("downloadSourceDirectLabel"),
      locale: preferences().language,
      expectedVersion: upd.version,
      boundSourceLabel: initialBoundSource,
      onSourceChange: (label) => appUpdateSource.set(label),
      onProgress: (progress) => appUpdateProgress.set(progress),
      signal: controller.signal,
    });
    appUpdateSource.set(sourceLabel);
    appUpdateStatus.set("ready");
    addToast("success", t("settingsSectionUpdate"), t("updateReadyToInstall", { version: upd.version }));
  } catch (err) {
    appUpdateProgress.set(null);
    if (isAppUpdateAbortError(err, controller.signal)) {
      appUpdateError.set("");
      appUpdateStatus.set("available");
      return;
    }
    const msg = err instanceof Error ? err.message : String(err);
    appUpdateError.set(msg);
    appUpdateStatus.set("available");
    addToast("error", t("settingsSectionUpdate"), msg);
  } finally {
    if (updateAbortController === controller) {
      updateAbortController = null;
    }
    appUpdateDownloadInFlight = false;
  }
}

export function cancelAppUpdateDownloadAction(): void {
  if (appUpdateStatus() !== "downloading") return;
  updateAbortController?.abort();
  appUpdateProgress.set(null);
  appUpdateError.set("");
  appUpdateStatus.set("available");
}

export async function installAppUpdateNowAction(): Promise<void> {
  if (appUpdateStatus() !== "ready") return;
  appUpdateError.set("");
  appUpdateStatus.set("installing");
  try {
    await shutdownCleanup();
    await installAppUpdateAndRestart();
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    appUpdateError.set(msg);
    appUpdateStatus.set("ready");
    addToast("error", t("settingsSectionUpdate"), msg);
  }
}

export async function installAppUpdateOnQuitAction(): Promise<void> {
  try {
    await installAppUpdateOnQuit();
    addToast("success", t("settingsSectionUpdate"), t("updateQueuedOnQuit"));
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    appUpdateError.set(msg);
    addToast("error", t("settingsSectionUpdate"), msg);
  }
}

export async function setPortableModeAction(enable: boolean): Promise<void> {
  const adapter = requireAdapter();
  if (!adapter.setPortableMode) return;
  try {
    await shutdownCleanup();
    const updated = await adapter.setPortableMode(enable, resolveDefaultDataRoot());
    dataDirInfo.set(updated);
    Application.restart();
  } catch (err) {
    addToast("error", t("dataPortableMode"), err instanceof Error ? err.message : String(err));
  }
}

export async function clearLogsDataAction(): Promise<void> {
  const paths = await ensureAppDirs();
  logs.set([]);
  await activeAdapter?.clearAppLogsFiles?.(paths.root).catch(() => 0);
  addToast("success", t("dataClearLogs"), t("dataClearedLogsOk"));
}

export async function clearKernelCacheAction(): Promise<void> {
  const adapter = requireAdapter();
  const paths = await ensureAppDirs();
  try {
    const count = await adapter.clearKernelCache(paths.root);
    addToast("success", t("dataClearCache"), t("dataClearedCacheOk", { count: String(count) }));
  } catch (err) {
    addToast("error", t("dataClearCache"), err instanceof Error ? err.message : String(err));
  }
}

async function reloadAfterBackupRestore(): Promise<void> {
  const paths = await ensureAppDirs();
  await loadSyncedWorkspaceState(paths, {
    persistMissingPreferences: false,
    logUnsupportedKernel: false,
  });
  uiRevision.update((v) => v + 1);
}

export async function loadCloudSyncConfigAction(): Promise<CloudSyncPublicConfig | null> {
  if (!activeAdapter?.loadCloudSyncConfig) return null;
  try {
    const paths = await ensureAppDirs();
    const cfg = await activeAdapter.loadCloudSyncConfig(paths.root);
    cloudSyncConfig.set(cfg);
    return cfg;
  } catch {
    return null;
  }
}

export async function saveCloudSyncConfigAction(
  input: SaveCloudSyncInput,
): Promise<CloudSyncPublicConfig | null> {
  const adapter = requireAdapter();
  if (!adapter.saveCloudSyncConfig) {
    addToast("error", t("cloudSyncTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  backupBusy.set(true);
  try {
    const paths = await ensureAppDirs();
    const cfg = await adapter.saveCloudSyncConfig(paths.root, input);
    cloudSyncConfig.set(cfg);
    await updatePreferences({ cloudSyncProvider: input.activeProvider });
    addToast("success", t("cloudSyncTitle"), t("cloudSaveOk"));
    return cfg;
  } catch (err) {
    addToast("error", t("cloudSyncTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    backupBusy.set(false);
  }
}

export async function exportLocalBackupAction(): Promise<BackupSummary | null> {
  const adapter = requireAdapter();
  if (!adapter.pickSaveBackupPath || !adapter.exportLocalBackup) {
    addToast("error", t("backupLocalTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  backupBusy.set(true);
  try {
    const destPath = await adapter.pickSaveBackupPath();
    if (!destPath) return null;
    const paths = await ensureAppDirs();
    const summary = await adapter.exportLocalBackup(
      paths.root,
      getAppShellMetadata().version,
      destPath,
    );
    addToast("success", t("backupLocalTitle"), t("backupExportOk", { path: summary.savedPath ?? destPath }));
    return summary;
  } catch (err) {
    addToast("error", t("backupLocalTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    backupBusy.set(false);
  }
}

export async function cleanupStagedBackupFile(stagedPath: string): Promise<void> {
  if (!stagedPath) return;
  await removeFile(stagedPath).catch(() => undefined);
}

export async function pickAndInspectLocalBackupAction(): Promise<{
  preview: BackupPreview;
  stagedPath: string;
} | null> {
  const adapter = requireAdapter();
  if (!adapter.inspectLocalBackup) {
    addToast("error", t("backupLocalTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  const picked = await Picker.pickFiles({
    multiple: false,
    filters: [{ name: "ZIP Backup", extensions: ["zip"] }],
    maxSize: 64 * 1024 * 1024,
  });
  const first = picked[0];
  if (!first) return null;
  if (first.status === "tooLarge" || !first.file) {
    addToast("error", t("backupLocalTitle"), t("backupFileTooLarge"));
    return null;
  }
  backupBusy.set(true);
  const paths = await ensureAppDirs();
  const stagedPath = path.join(paths.cacheDir, `import-${Date.now()}.zip`);
  try {
    const buf = new Uint8Array(await first.file.arrayBuffer());
    const chunkSize = 1536 * 1024;
    for (let offset = 0, idx = 0; offset < buf.byteLength; offset += chunkSize, idx++) {
      const slice = buf.subarray(offset, Math.min(offset + chunkSize, buf.byteLength));
      await adapter.writeBinaryChunk(stagedPath, uint8ToBase64(slice), idx > 0);
    }
    const preview = await adapter.inspectLocalBackup(stagedPath);
    return { preview, stagedPath };
  } catch (err) {
    await cleanupStagedBackupFile(stagedPath);
    addToast("error", t("backupLocalTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    backupBusy.set(false);
  }
}

export async function restoreLocalBackupAction(
  stagedPath: string,
): Promise<BackupRestoreReport | null> {
  const adapter = requireAdapter();
  if (!adapter.restoreLocalBackup) {
    await cleanupStagedBackupFile(stagedPath);
    addToast("error", t("backupLocalTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  backupBusy.set(true);
  try {
    if (serviceStatus() === "running") {
      await stopService();
    }
    const paths = await ensureAppDirs();
    const report = await adapter.restoreLocalBackup(paths.root, stagedPath);
    await reloadAfterBackupRestore();
    addToast("success", t("backupLocalTitle"), t("backupRestoreOk", { count: String(report.profileCount) }));
    return report;
  } catch (err) {
    addToast("error", t("backupLocalTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    await cleanupStagedBackupFile(stagedPath);
    backupBusy.set(false);
  }
}

export async function testCloudSyncAction(
  input: SaveCloudSyncInput,
): Promise<CloudTestReport | null> {
  const adapter = requireAdapter();
  if (!adapter.testCloudSync) {
    addToast("error", t("cloudSyncTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  backupBusy.set(true);
  try {
    const paths = await ensureAppDirs();
    const report = await adapter.testCloudSync(paths.root, input);
    addToast("success", t("cloudSyncTitle"), report.message);
    return report;
  } catch (err) {
    addToast("error", t("cloudSyncTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    backupBusy.set(false);
  }
}

export async function uploadCloudSyncAction(
  input: SaveCloudSyncInput,
): Promise<CloudUploadReport | null> {
  const adapter = requireAdapter();
  if (!adapter.uploadCloudSync) {
    addToast("error", t("cloudSyncTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  backupBusy.set(true);
  try {
    const paths = await ensureAppDirs();
    const report = await adapter.uploadCloudSync(paths.root, getAppShellMetadata().version, input);
    await updatePreferences({ cloudSyncProvider: input.activeProvider });
    await loadCloudSyncConfigAction();
    addToast("success", t("cloudSyncTitle"), t("cloudUploadOk", { size: formatBytes(report.summary.bytes) }));
    return report;
  } catch (err) {
    addToast("error", t("cloudSyncTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    backupBusy.set(false);
  }
}

export async function inspectCloudSyncAction(
  input: SaveCloudSyncInput,
): Promise<BackupPreview | null> {
  const adapter = requireAdapter();
  if (!adapter.inspectCloudSync) {
    addToast("error", t("cloudSyncTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  backupBusy.set(true);
  try {
    const paths = await ensureAppDirs();
    return await adapter.inspectCloudSync(paths.root, input);
  } catch (err) {
    addToast("error", t("cloudSyncTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    backupBusy.set(false);
  }
}

export async function restoreCloudSyncAction(
  input: SaveCloudSyncInput,
): Promise<BackupRestoreReport | null> {
  const adapter = requireAdapter();
  if (!adapter.restoreCloudSync) {
    addToast("error", t("cloudSyncTitle"), t("backupUnsupportedInEnv"));
    return null;
  }
  backupBusy.set(true);
  try {
    if (serviceStatus() === "running") {
      await stopService();
    }
    const paths = await ensureAppDirs();
    const report = await adapter.restoreCloudSync(paths.root, input);
    await updatePreferences({ cloudSyncProvider: input.activeProvider });
    await reloadAfterBackupRestore();
    addToast("success", t("cloudSyncTitle"), t("backupRestoreOk", { count: String(report.profileCount) }));
    return report;
  } catch (err) {
    addToast("error", t("cloudSyncTitle"), err instanceof Error ? err.message : String(err));
    return null;
  } finally {
    backupBusy.set(false);
  }
}

export async function clearCloudSyncAction(input: SaveCloudSyncInput): Promise<boolean> {
  const adapter = requireAdapter();
  if (!adapter.clearCloudSync) {
    addToast("error", t("cloudSyncTitle"), t("backupUnsupportedInEnv"));
    return false;
  }
  backupBusy.set(true);
  try {
    const paths = await ensureAppDirs();
    await adapter.clearCloudSync(paths.root, input);
    await loadCloudSyncConfigAction();
    addToast("success", t("cloudSyncTitle"), t("cloudClearOk"));
    return true;
  } catch (err) {
    addToast("error", t("cloudSyncTitle"), err instanceof Error ? err.message : String(err));
    return false;
  } finally {
    backupBusy.set(false);
  }
}

export async function resetAllDataAction(): Promise<void> {
  cancelScheduledOutboundIpProbe();
  outboundIpSeq++;
  outboundIp.set({ loading: false, info: null, error: null });
  await stopService();
  const paths = await ensureAppDirs();
  for (const p of profiles()) {
    await removeFile(path.join(paths.profilesDir, p.fileName)).catch(() => undefined);
  }
  for (const o of overrides()) {
    await removeFile(path.join(paths.overridesDir, o.fileName)).catch(() => undefined);
  }
  await removeFile(paths.preferencesFile).catch(() => undefined);
  await removeFile(paths.localsFile).catch(() => undefined);
  await removeFile(paths.cloudSyncFile).catch(() => undefined);
  await removeFile(paths.subscriptionMetaFile).catch(() => undefined);
  await removeFile(paths.profilesIndexFile).catch(() => undefined);
  await removeFile(paths.overridesIndexFile).catch(() => undefined);
  await removeFile(paths.ruleTemplatesFile).catch(() => undefined);
  otherPlatformPreferences = {};
  cloudSyncConfig.set(null);
  preferences.set(buildDefaultPreferences(activeBrand));
  profiles.set([]);
  overrides.set([]);
  customRuleTemplates.set([]);
  subscriptionMetaMap.set({});
  setColorScheme("system");
  initialized = false;
  await initializeApp();
  addToast("info", t("dataReset"), t("actionSuccess"));
}

export async function setOutboundModeAction(mode: OutboundMode): Promise<void> {
  await updatePreferences({ outboundMode: mode });
}

export function getAppDataRootPath(): string {
  return getAppPaths().root;
}
