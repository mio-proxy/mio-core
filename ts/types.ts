export type NavTab = "dashboard" | "groups" | "profiles" | "connections" | "logs" | "settings";

export type ThemeMode = "system" | "light" | "dark";
export type WindowBackdropMode = "window" | "hud" | "none";
export type AccentColor = "blue" | "graphite" | "purple" | "orange" | "green";
export type LanguageCode = "zh-CN" | "en";
export type ServiceStatus = "stopped" | "starting" | "running" | "restarting" | "stopping";
export type LogLevel = "trace" | "debug" | "info" | "warn" | "error" | "fatal" | "panic";
export type LogSource = "core" | "app";
export type LogSourceFilter = "all" | "core" | "app";
export type KernelType =
  | "stable"
  | "prerelease"
  | "ref1nd-stable"
  | "ref1nd-prerelease"
  | "concord"
  | "mihomo"
  | "clash-rs"
  | "meow";
export type KernelCacheCleanupPolicy = "clearOnChange" | "never";
export type SettingsCategory = "kernel" | "general" | "appearance" | "data";
export type TerminalShell = "cmd" | "powershell";
export type CopyShellFormat = "cmd" | "powershell" | "bash";
export type OutboundMode = string;
export type ProxyScope = "local" | "lan";
export type ConnectionFilter = "all" | "active" | "closed";
export type ProfileType = "local" | "remote";
export type ConfigFormat = "json" | "yaml";

export interface LocalPreferences {
  language: LanguageCode;
  theme: ThemeMode;
  windowBackdrop: WindowBackdropMode;
  accentColor: AccentColor;
  editorFontSize: number;
  launchAtStartup: boolean;
  silentStart: boolean;
  minimizeToTray: boolean;
  autoConnect: boolean;
  autoCheckAppUpdate: boolean;
  selectedProfileId: string | null;
  lastInstalledKernelType: KernelType | null;
  lastApiHost: string;
  lastApiPort: number;
  lastApiSecretProtected: string;
}

export interface SyncedPreferences {
  kernelType: KernelType;
  kernelCacheCleanupPolicy: KernelCacheCleanupPolicy;
  downloadMirror: string;
  coreLogLevel: LogLevel;
  mixedPort: number;
  allowLan: boolean;
  systemProxyEnabled: boolean;
  tunEnabled: boolean;
  outboundMode: OutboundMode;
  autoDisconnectOnSwitch: boolean;
  useProxyForRemoteUpdates: boolean;
  subscriptionUserAgent: string;
}

export interface AppPreferences extends SyncedPreferences, LocalPreferences {}

export interface ProfileRuntimeOverrides {
  mixedPort: number;
  allowLan: boolean;
  coreLogLevel: LogLevel;
}

export interface ProfileItem {
  id: string;
  name: string;
  type: ProfileType;
  url?: string;
  autoUpdate?: boolean;
  autoUpdateIntervalMinutes?: number;
  runtimeOverrides?: ProfileRuntimeOverrides;
  selectedNodes?: Record<string, string>;
  createdAt: string;
  updatedAt: string;
  fileName: string;
}

export interface KernelInfo {
  installed: boolean;
  version: string;
  path: string;
  source: "managed" | "builtin" | "system" | "none";
  supported?: boolean;
  versionError?: string | null;
}

export interface KernelLatestCheckResult {
  kernelType: KernelType;
  currentVersion: string;
  latestVersion: string;
  assetName: string;
  hasUpdate: boolean;
  checkedAtMs: number;
}

export interface WebUiBootstrapEndpoint {
  url: string;
  port: number;
}

export interface OutboundNode {
  name: string;
  type: string;
  udp: boolean;
  delay: number; // -1 untested, 0 timeout/error, >0 ms
  testing?: boolean;
}

export interface OutboundGroup {
  name: string;
  type: string;
  now: string;
  selectable: boolean;
  fixed?: string;
  canFix?: boolean;
  nodes: OutboundNode[];
  expanded: boolean;
  testing?: boolean;
}

export interface ConnectionMetadata {
  network: string;
  type: string;
  sourceIP: string;
  destinationIP: string;
  sourcePort: string;
  destinationPort: string;
  host: string;
  dnsMode: string;
  protocol?: string;
  processPath: string;
}

export interface ConnectionItem {
  id: string;
  metadata: ConnectionMetadata;
  upload: number;
  download: number;
  start: string;
  chains: string[];
  rule: string;
  rulePayload: string;
  active: boolean;
  closedAt?: string;
}

export interface LogEntry {
  id: number;
  timestamp: string;
  level: LogLevel;
  message: string;
  source: LogSource;
}

export interface ConnectivityResult {
  id: string;
  labelKey: string;
  url: string;
  latencyMs: number | null;
  testing: boolean;
}

export interface ToastItem {
  id: number;
  kind: "info" | "success" | "warning" | "error";
  title: string;
  message: string;
}

export interface TrafficStats {
  uploadSpeed: number;
  downloadSpeed: number;
  uploadTotal: number;
  downloadTotal: number;
  memoryBytes: number;
  goroutines: number;
  uploadHistory: number[];
  downloadHistory: number[];
}

export interface InboundOutboundSummary {
  inboundCount: number;
  outboundCount: number;
}

export interface BackupPayload {
  version: number;
  exportedAt: string;
  preferences: SyncedPreferences;
  profiles: Array<ProfileItem & { content: string }>;
}

export interface PrivilegeStatus {
  isElevated: boolean;
  platform: string;
  arch: string;
  canUseTun: boolean;
  supportsUacRelaunch: boolean;
  helperAvailable?: boolean;
  helperRegistered?: boolean;
  elevationMode?: string;
}

export interface HelperTaskInstallResult {
  success: boolean;
  cancelled: boolean;
  error?: string | null;
}

export type KernelDownloadPhase =
  | "idle"
  | "checking"
  | "downloading"
  | "extracting"
  | "verifying"
  | "cancelling";

export interface KernelDownloadProgress {
  active: boolean;
  phase: KernelDownloadPhase;
  downloadedBytes: number;
  totalBytes: number | null;
  speedBps: number;
  version: string;
  source: string;
  attempt: number;
  totalAttempts: number;
  cancelled: boolean;
}

export interface UwpLoopbackStatus {
  supported: boolean;
  exemptCount: number;
  totalCount: number;
}

export interface UwpLoopbackActionResult {
  success: boolean;
  cancelled: boolean;
  exemptCount: number;
  message: string;
}

export interface DataDirInfo {
  activeDir: string;
  defaultDir: string;
  portableDir: string;
  isPortable: boolean;
  canTogglePortable: boolean;
}

export interface CoreStatePoll {
  running: boolean;
  runningElevated?: boolean;
  pid: number;
  uptimeSecs: number;
  unexpectedExit: string | null;
  uploadSpeed: number;
  downloadSpeed: number;
  uploadTotal: number;
  downloadTotal: number;
  memoryBytes: number;
  goroutines: number;
  connectionsJson: string | null;
  newLogs: Array<{
    id: number;
    timestamp: string;
    level: string;
    message: string;
  }>;
}

export interface ProfileInspectSummary {
  valid: boolean;
  error?: string;
  inboundCount: number;
  outboundCount: number;
  mixedPort: number;
  allowLan: boolean;
  coreLogLevel: LogLevel;
}

export interface PreparedRuntime {
  runtimeContent: string;
  apiHost: string;
  apiPort: number;
  apiSecret: string;
  mixedPort: number;
  inboundCount: number;
  outboundCount: number;
  groupNames?: string[];
}

export interface AppBrandConfig {
  appName: string;
  appId: string;
  appSlug: string;
  version: string;
  kernelName: string;
  configFormat: ConfigFormat;
  defaultAccent: AccentColor;
  defaultMixedPort: number;
  defaultApiPort: number;
  defaultSubscriptionUa: string;
  minKernelLabel?: string;
  kernelTypes: KernelType[];
  githubUrl: string;
  subtitleZh: string;
  subtitleEn: string;
}

export interface CoreCapabilities {
  /** Supports hot-reloading a newly prepared runtime config via PUT /configs?force=true without restarting process. */
  hotReloadConfig: boolean;
  /** Supports live-patching mixedPort / allowLan / coreLogLevel via PATCH /configs while running. */
  hotPatchOverrides: boolean;
  /** Supports live-toggling TUN via PATCH /configs when already elevated. */
  hotToggleTun: boolean;
}

export interface LockedApiEndpoint {
  host: string;
  port: number;
  secret: string;
}

export interface ProxyCoreAdapter {
  capabilities: CoreCapabilities;
  sampleProfileContent(): string;
  formatProfileContent(raw: string): string;
  inspectProfile(raw: string): Promise<ProfileInspectSummary>;
  prepareRuntimeConfig(
    rawContent: string,
    prefs: AppPreferences,
    lockedApi?: LockedApiEndpoint,
  ): Promise<PreparedRuntime>;
  hotReloadConfig?(params: { dataDir: string; prepared: PreparedRuntime }): Promise<void>;
  hotPatchConfig?(patch: {
    mixedPort?: number;
    allowLan?: boolean;
    coreLogLevel?: LogLevel;
    tunEnabled?: boolean;
  }): Promise<void>;

  getPrivilegeStatus(): PrivilegeStatus;
  refreshPrivilegeStatus?(dataDir: string): Promise<PrivilegeStatus>;
  installHelperTask?(dataDir: string): Promise<HelperTaskInstallResult>;
  uninstallHelperTask?(dataDir: string): Promise<boolean>;
  shutdownHelper?(): Promise<boolean>;
  relaunchElevated(): Promise<boolean>;
  openDirectory(path: string): Promise<void>;
  trimWorkingSet(): boolean;
  setCrashLogDir?(dataDir: string): void;
  recordGuiCrash?(source: string, message: string, stack: string): string;

  getSystemProxy(): Promise<{ enabled: boolean; server: string }>;
  setSystemProxy(enabled: boolean, port: number): Promise<void>;
  cleanupStaleSystemProxy(expectedPort: number): Promise<boolean>;
  openProxyTerminal(port: number, title: string, shell: TerminalShell): Promise<void>;
  isPortAvailable?(port: number): boolean;
  findFreePort?(preferred: number, excludedPort?: number): number;

  detectKernel(dataDir: string, kernelType: KernelType): Promise<KernelInfo>;
  checkLatestKernel(dataDir: string, kernelType: KernelType, mirror: string): Promise<KernelLatestCheckResult>;
  clearKernelCache(dataDir: string): Promise<number>;
  checkConfig(binPath: string, dataDir: string, content: string): Promise<{ ok: boolean; message: string }>;
  installLatestKernel(dataDir: string, kernelType: KernelType, mirror: string): Promise<KernelInfo>;
  installCustomKernelPath(dataDir: string, sourcePath: string, kernelType: KernelType): Promise<KernelInfo>;
  writeBinaryChunk(filePath: string, base64Data: string, append: boolean): Promise<void>;
  installCustomKernelStaged(
    dataDir: string,
    stagedPath: string,
    originalName: string,
    kernelType: KernelType,
  ): Promise<KernelInfo>;
  uninstallKernel(dataDir: string, kernelType: KernelType): Promise<KernelInfo>;
  pollKernelDownloadProgress?(): KernelDownloadProgress;
  cancelKernelDownload?(): boolean;
  protectSecret(plain: string): Promise<string> | string;
  unprotectSecret(protectedValue: string): Promise<string> | string;

  startCore(params: {
    binPath: string;
    dataDir: string;
    prepared: PreparedRuntime;
    logLevel: LogLevel;
    tunEnabled: boolean;
  }): Promise<void>;
  attachCore(params: {
    dataDir: string;
    apiHost: string;
    apiPort: number;
    apiSecret: string;
    logLevel: LogLevel;
  }): Promise<void>;
  stopCore(): Promise<boolean>;
  pollCoreState(afterLogId: number): CoreStatePoll;
  setConnectionsActive(active: boolean): void;
  setUiActive?(active: boolean): void;

  fetchGroups(): Promise<OutboundGroup[]>;
  selectOutbound(groupName: string, nodeName: string): Promise<void>;
  unfixOutbound?(groupName: string): Promise<void>;
  testNodeDelay(tag: string, timeoutMs?: number): Promise<number>;
  testGroupDelay?(groupName: string, timeoutMs?: number): Promise<Record<string, number> | null>;
  fetchModeConfig(): Promise<{ mode: string; modeList: string[] } | null>;
  setOutboundMode(mode: string): Promise<void>;
  closeConnection(id: string): Promise<void>;
  closeAllConnections(): Promise<void>;

  buildWebUiUrl(host: string, port: number, secret: string): string;
  configureWebUiBootstrap?(
    host: string,
    port: number,
    secret: string,
    displayName: string,
  ): Promise<WebUiBootstrapEndpoint>;

  probeConnectivity(
    targets: Array<{ id: string; url: string }>,
    proxyPort?: number,
    timeoutMs?: number,
  ): Promise<Array<{ id: string; latencyMs: number | null }>>;
  fetchUrlText(url: string, proxyPort?: number, timeoutMs?: number, userAgent?: string): Promise<string>;

  getUwpLoopbackStatus?(): Promise<UwpLoopbackStatus>;
  exemptAllUwpLoopback?(): Promise<UwpLoopbackActionResult>;
  clearUwpLoopback?(): Promise<UwpLoopbackActionResult>;

  getDataDirInfo?(defaultDataDir: string): Promise<DataDirInfo> | DataDirInfo;
  setPortableMode?(enable: boolean, defaultDataDir: string): Promise<DataDirInfo>;
  ensureDataDir?(dirPath: string): Promise<void>;
  readDataFile?(filePath: string): Promise<string | null>;
  writeDataFile?(filePath: string, content: string): Promise<void>;
  removeDataFile?(filePath: string): Promise<boolean>;
  clearAppLogsFiles?(dataDir: string): Promise<number>;

  wasLaunchedHidden?(): boolean;
  applyLaunchAtLogin?(enabled: boolean, startHidden: boolean): Promise<void>;
}
