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
export type GeoipDataSourceCode = 0 | 1 | 2 | 3;
export type GeositeDataSourceCode = 0 | 1 | 2 | 3;
export type SettingsCategory = "kernel" | "general" | "appearance" | "data" | "ai" | "about";
export type DownloadMirrorMode = 0 | 1;
export type TerminalShell = "cmd" | "powershell";
export type CopyShellFormat = "cmd" | "powershell" | "bash";
export type OutboundMode = string;
export type ProxyScope = "local" | "lan";
export type ConnectionFilter = "all" | "active" | "closed";
export type ProfileType = "local" | "remote";
export type ConfigFormat = "json" | "yaml";
export type PlatformKey = "windows" | "macos" | "linux" | "android";

export type CloudSyncProviderCode = 0 | 1;

export type OverrideKind = "merge" | "script";
export type OverrideSourceType = "local" | "remote";
export type OverrideScope = "global" | "profile";

export interface OverrideItem {
  id: string;
  name: string;
  kind: OverrideKind;
  sourceType: OverrideSourceType;
  scope: OverrideScope;
  enabled: boolean;
  url?: string;
  updatedAt: string;
  fileName: string;
}

export type CustomRuleMatchType =
  | "domain"
  | "domain-suffix"
  | "domain-keyword"
  | "ip-cidr"
  | "process-name"
  | "raw";
export type CustomRulePosition = "prepend" | "append";

export interface CustomRuleItem {
  id: string;
  enabled: boolean;
  matchType: CustomRuleMatchType;
  value: string;
  target: string;
  position: CustomRulePosition;
}

export type DnsOverrideMode = "follow" | "anti-leak" | "custom";

export interface DnsOverrideConfig {
  mode: DnsOverrideMode;
  fakeIp: boolean;
  ipv6: boolean;
  respectRules: boolean;
  domesticServers: string[];
  overseasServers: string[];
  fakeIpFilter: string[];
}

export interface OverrideLogLine {
  level: string;
  source: string;
  message: string;
}

export interface OverridePipelineRequest {
  format: ConfigFormat;
  rawContent: string;
  profileName: string;
  dnsPreset: DnsOverrideConfig;
  items: Array<{ id: string; name: string; kind: OverrideKind; content: string }>;
  customRules: CustomRuleItem[];
  downloadMirror?: DownloadMirrorMode;
}

export interface OverridePipelineResult {
  content: string;
  logs: OverrideLogLine[];
  appliedOverrides: number;
  appliedRules: number;
}

export type ConvertRuleMode = "overwrite" | "preserve";

export type RuleSetBehavior = "classical" | "domain" | "ipcidr";

export interface RuleTemplateSetItem {
  id: string;
  tag: string;
  enabled: boolean;
  behavior: RuleSetBehavior;
  clashUrl: string;
  singboxUrl: string;
  target: string;
}

export interface RuleTemplateGroupItem {
  name: string;
  preferDirect?: boolean;
}

export interface RuleTemplateItem {
  id: string;
  name: string;
  description: string;
  builtin?: boolean;
  primaryGroupName: string;
  autoGroupName: string;
  extraGroups: RuleTemplateGroupItem[];
  ruleSets: RuleTemplateSetItem[];
  inlineRules?: CustomRuleItem[];
  finalTarget: string;
  updatedAt: string;
}

export interface ConvertRuleTemplateSpec {
  primaryGroupName: string;
  autoGroupName: string;
  extraGroups: Array<{ name: string; preferDirect: boolean }>;
  ruleSets: Array<{ tag: string; behavior: RuleSetBehavior; url: string; target: string }>;
  inlineRules?: CustomRuleItem[];
  finalTarget: string;
  downloadMirror: DownloadMirrorMode;
}

export interface ProfileConvertConfig {
  enabled: boolean;
  ruleMode: ConvertRuleMode;
  templateId?: string;
  autoRegionGroups: boolean;
  filterInfoNodes: boolean;
}

export interface ConvertConfigRequest {
  rawContent: string;
  targetFormat: ConfigFormat;
  ruleMode: ConvertRuleMode;
  autoRegionGroups: boolean;
  filterInfoNodes: boolean;
  template?: ConvertRuleTemplateSpec;
  downloadMirror?: DownloadMirrorMode;
}

export interface ConvertConfigResult {
  detectedFormat: string;
  content: string;
  nodeCount: number;
  groupCount: number;
  ruleCount: number;
  skippedNodes: string[];
  skippedRules: string[];
}

export interface FetchedSubscription {
  content: string;
  upload?: number | null;
  download?: number | null;
  total?: number | null;
  expire?: number | null;
  webPageUrl?: string | null;
  updateIntervalHours?: number | null;
  suggestedName?: string | null;
}

export interface SubscriptionUserinfo {
  upload?: number;
  download?: number;
  total?: number;
  expire?: number;
  webPageUrl?: string;
  updateIntervalHours?: number;
  updatedAt: string;
}

export const CloudSyncProvider = {
  WebDav: 0,
  S3: 1,
} as const satisfies Record<string, CloudSyncProviderCode>;

export type AndroidPerAppMode = "off" | "bypass" | "proxy";

export interface AndroidInstalledApp {
  packageName: string;
  label: string;
  system: boolean;
}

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
  privacyMode: boolean;
  agentApiEnabled: boolean;
  androidPerAppMode: AndroidPerAppMode;
  androidPerAppPackages: string[];
  androidNotificationSpeed: boolean;
  selectedProfileId: string | null;
  lastInstalledKernelType: KernelType | null;
  lastApiHost: string;
  lastApiPort: number;
  lastApiSecretProtected: string;
  cloudSyncProvider: CloudSyncProviderCode;
}

export interface PlatformPreferences {
  kernelType: KernelType;
  mixedPort: number;
  allowLan: boolean;
  systemProxyEnabled: boolean;
  tunEnabled: boolean;
}

export interface SyncedPreferences {
  kernelCacheCleanupPolicy: KernelCacheCleanupPolicy;
  geoipDataSource: GeoipDataSourceCode;
  geositeDataSource: GeositeDataSourceCode;
  downloadMirror: DownloadMirrorMode;
  coreLogLevel: LogLevel;
  outboundMode: OutboundMode;
  autoDisconnectOnSwitch: boolean;
  useProxyForRemoteUpdates: boolean;
  subscriptionUserAgent: string;
  customRules: CustomRuleItem[];
  dnsOverride: DnsOverrideConfig;
  systemProxyBypass: string[];
  urlTestUrl: string;
  urlTestTimeoutMs: number;
}

export interface PersistedPreferencesFile extends Partial<SyncedPreferences> {
  platforms?: Partial<Record<PlatformKey, Partial<PlatformPreferences>>>;
}

export interface AppPreferences extends SyncedPreferences, PlatformPreferences, LocalPreferences {}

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
  overrideIds?: string[];
  customRules?: CustomRuleItem[];
  convertConfig?: ProfileConvertConfig;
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
  urlTestTime?: number;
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
  tsMs?: number;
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

export interface OutboundIpInfo {
  ip: string;
  countryCode: string;
  country: string;
  region: string;
  city: string;
  isp: string;
  asn: number | null;
  latitude: number | null;
  longitude: number | null;
  source: string;
  viaProxy: boolean;
  updatedAt: number;
}

export interface OutboundIpState {
  loading: boolean;
  info: OutboundIpInfo | null;
  error: string | null;
}

export interface ToastItem {
  id: number;
  kind: "info" | "success" | "warning" | "error";
  title: string;
  message: string;
  actionLabel?: string;
  onAction?: () => void;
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

export interface BackupSummary {
  bytes: number;
  createdAt: string;
  profileCount: number;
  savedPath: string | null;
}

export interface BackupPreview {
  source: string;
  appSlug: string;
  appVersion: string;
  createdAt: string;
  deviceName: string;
  profileCount: number;
  bytes: number;
}

export interface BackupRestoreReport {
  profileCount: number;
  appVersion: string;
}

export interface WebDavPublicConfig {
  serverUrl: string;
  remoteDir: string;
  username: string;
  hasPassword: boolean;
  lastSyncedAtMs: number;
  lastRemoteBytes: number | null;
}

export interface S3PublicConfig {
  endpoint: string;
  region: string;
  bucket: string;
  prefix: string;
  accessKeyId: string;
  hasSecretKey: boolean;
  pathStyle: boolean;
  lastSyncedAtMs: number;
  lastRemoteBytes: number | null;
}

export interface CloudSyncPublicConfig {
  activeProvider: CloudSyncProviderCode;
  webdav: WebDavPublicConfig;
  s3: S3PublicConfig;
}

export interface SaveCloudSyncInput {
  activeProvider: CloudSyncProviderCode;
  webdavServerUrl: string;
  webdavRemoteDir: string;
  webdavUsername: string;
  webdavPassword: string;
  s3Endpoint: string;
  s3Region: string;
  s3Bucket: string;
  s3Prefix: string;
  s3AccessKeyId: string;
  s3SecretAccessKey: string;
  s3PathStyle: boolean;
}

export interface CloudTestReport {
  ok: boolean;
  provider: CloudSyncProviderCode;
  remoteExists: boolean;
  remoteBytes: number | null;
  targetUrl: string;
  message: string;
}

export interface CloudUploadReport {
  provider: CloudSyncProviderCode;
  remoteUrl: string;
  summary: BackupSummary;
  syncedAtMs: number;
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
  groupsRevision?: number;
  connectionsJson: string | null;
  newLogs: Array<{
    id: number;
    timestamp: string;
    tsMs?: number;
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
  groupNames?: string[];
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
  orgUrl?: string;
  githubUrl: string;
  telegramUrl?: string;
  subtitleKey: import("./i18n").TranslationKey;
}

export interface CoreCapabilities {
  /** Supports hot-reloading a newly prepared runtime config via PUT /configs?force=true without restarting process. */
  hotReloadConfig: boolean;
  /** Supports live-patching mixedPort / allowLan / coreLogLevel via PATCH /configs while running. */
  hotPatchOverrides: boolean;
  /** Supports live-toggling TUN via PATCH /configs when already elevated. */
  hotToggleTun: boolean;
}

export interface SkillTargetStatus {
  id: string;
  label: string;
  recommended: boolean;
  detected: boolean;
  installed: boolean;
  current: boolean;
  managed: boolean;
  state: "current" | "outdated" | "not_installed" | "unmanaged" | string;
  message: string;
  displayPath: string;
  dir: string;
  file: string;
}

export interface AgentApiStatus {
  service: string;
  enabled: boolean;
  running: boolean;
  boundPort: number;
  portRange: string;
  baseUrl: string;
  instanceId: string;
  skillInstalled: boolean;
  skillCurrent: boolean;
  skillManaged: boolean;
  skillState: string;
  skillMessage: string;
  skillDir: string;
  skillPath: string;
  skillTargets: SkillTargetStatus[];
  historyCount: number;
  historySeq: number;
  lastError: string | null;
}

export interface AgentApiRequest {
  id: number;
  tool: string;
  mode: "execute" | "dryRun" | string;
  argsJson: string;
}

export interface AgentApiActionResult {
  ok: boolean;
  message: string;
  status: AgentApiStatus;
}

export interface ApiHistoryEntry {
  requestId: string;
  timestampMs: number;
  method: string;
  route: string;
  capability: string | null;
  target: string | null;
  status: number;
  durationMs: number;
  requestDetail: string;
  responseDetail: string;
}

export interface AgentApiAdapter {
  setDataDir(dataDir: string): void;
  getStatus(): AgentApiStatus;
  setEnabled(enabled: boolean, persist: boolean): AgentApiActionResult;
  startEphemeral(): AgentApiActionResult;
  stopEphemeral(): AgentApiActionResult;
  renderSkill(): string;
  installSkillTarget(targetId: string): AgentApiActionResult;
  uninstallSkillTarget(targetId: string): AgentApiActionResult;
  installSkillCustomDir(baseDir: string): AgentApiActionResult;
  openSkillDir(dirPath: string): AgentApiActionResult;
  getHistory(): ApiHistoryEntry[];
  clearHistory(): AgentApiStatus;
  nextRequest(): Promise<AgentApiRequest | null>;
  respond(id: number, ok: boolean, statusCode: number, errorCode: string, payloadJson: string): void;
  localHttpCall(port: number, method: string, path: string, body: string): Promise<string>;
}

export interface LockedApiEndpoint {
  host: string;
  port: number;
  secret: string;
}

export interface RuntimeRuleItem {
  index: number;
  type: string;
  payload: string;
  proxy: string;
  size?: number;
}

export interface ProxyProviderItem {
  name: string;
  vehicleType: string;
  count: number;
  updatedAt?: string;
  subscriptionInfo?: {
    upload?: number;
    download?: number;
    total?: number;
    expire?: number;
  };
}

export interface RuleProviderItem {
  name: string;
  behavior: string;
  format?: string;
  vehicleType: string;
  ruleCount: number;
  updatedAt?: string;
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
  markTrayIconTemplate?(): boolean;
  setDockVisible?(visible: boolean): boolean;
  resolveProcessIcons?(paths: string[]): Promise<Record<string, string>>;
  setCrashLogDir?(dataDir: string): void;
  recordGuiCrash?(source: string, message: string, stack: string): string;

  getSystemProxy(): Promise<{ enabled: boolean; server: string }>;
  setSystemProxy(enabled: boolean, port: number, bypass?: string[]): Promise<void>;
  defaultSystemProxyBypass?(): string[];
  cleanupStaleSystemProxy(expectedPort: number): Promise<boolean>;
  openProxyTerminal(port: number, title: string, shell: TerminalShell): Promise<void>;
  isPortAvailable?(port: number): boolean;
  findFreePort?(preferred: number, excludedPort?: number): number;

  detectKernel(dataDir: string, kernelType: KernelType): Promise<KernelInfo>;
  checkLatestKernel(
    dataDir: string,
    kernelType: KernelType,
    mirrorMode: DownloadMirrorMode,
  ): Promise<KernelLatestCheckResult>;
  clearKernelCache(dataDir: string): Promise<number>;
  checkConfig(binPath: string, dataDir: string, content: string): Promise<{ ok: boolean; message: string }>;
  installLatestKernel(
    dataDir: string,
    kernelType: KernelType,
    mirrorMode: DownloadMirrorMode,
  ): Promise<KernelInfo>;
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
  triggerGroupUrlTest?(groupName: string): Promise<void>;
  testNodeDelay(tag: string, timeoutMs?: number, testUrl?: string): Promise<number>;
  fetchModeConfig(): Promise<{ mode: string; modeList: string[] } | null>;
  setOutboundMode(mode: string): Promise<void>;
  closeConnection(id: string): Promise<void>;
  closeAllConnections(): Promise<void>;

  buildWebUiUrl(host: string, port: number, secret: string): string;
  listAndroidApps?(): Promise<AndroidInstalledApp[]>;
  setAndroidPerAppConfig?(mode: AndroidPerAppMode, packages: string[]): Promise<void>;
  setAndroidNotificationSpeed?(enabled: boolean): Promise<void>;
  scanAndroidQrCode?(): Promise<string | null>;
  fetchRules?(profileContent?: string): Promise<RuntimeRuleItem[]>;
  fetchProxyProviders?(): Promise<ProxyProviderItem[]>;
  updateProxyProvider?(name: string): Promise<void>;
  fetchRuleProviders?(profileContent?: string): Promise<RuleProviderItem[]>;
  updateRuleProvider?(name: string): Promise<void>;
  flushFakeIpCache?(dataDir?: string): Promise<void>;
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
  fetchSubscription?(
    url: string,
    proxyPort?: number,
    timeoutMs?: number,
    userAgent?: string,
  ): Promise<FetchedSubscription>;
  convertSubscriptionConfig?(request: ConvertConfigRequest): Promise<ConvertConfigResult>;
  updateGeoData?(): Promise<void>;

  getUwpLoopbackStatus?(): Promise<UwpLoopbackStatus>;
  exemptAllUwpLoopback?(): Promise<UwpLoopbackActionResult>;
  clearUwpLoopback?(): Promise<UwpLoopbackActionResult>;
  launchUwpLoopbackTool?(): Promise<UwpLoopbackActionResult>;

  getDataDirInfo?(defaultDataDir: string): Promise<DataDirInfo> | DataDirInfo;
  setPortableMode?(enable: boolean, defaultDataDir: string): Promise<DataDirInfo>;
  ensureDataDir?(dirPath: string): Promise<void>;
  readDataFile?(filePath: string): Promise<string | null>;
  writeDataFile?(filePath: string, content: string): Promise<void>;
  removeDataFile?(filePath: string): Promise<boolean>;
  clearAppLogsFiles?(dataDir: string): Promise<number>;

  wasLaunchedHidden?(): boolean;
  applyLaunchAtLogin?(enabled: boolean, startHidden: boolean): Promise<void>;

  pickSaveBackupPath?(): Promise<string | null>;
  loadCloudSyncConfig?(dataDir: string): Promise<CloudSyncPublicConfig>;
  saveCloudSyncConfig?(dataDir: string, input: SaveCloudSyncInput): Promise<CloudSyncPublicConfig>;
  exportLocalBackup?(dataDir: string, appVersion: string, destPath: string): Promise<BackupSummary>;
  inspectLocalBackup?(zipPath: string): Promise<BackupPreview>;
  restoreLocalBackup?(dataDir: string, zipPath: string): Promise<BackupRestoreReport>;
  testCloudSync?(dataDir: string, input?: SaveCloudSyncInput | null): Promise<CloudTestReport>;
  uploadCloudSync?(
    dataDir: string,
    appVersion: string,
    input?: SaveCloudSyncInput | null,
  ): Promise<CloudUploadReport>;
  inspectCloudSync?(dataDir: string, input?: SaveCloudSyncInput | null): Promise<BackupPreview>;
  restoreCloudSync?(dataDir: string, input?: SaveCloudSyncInput | null): Promise<BackupRestoreReport>;
  clearCloudSync?(dataDir: string, input?: SaveCloudSyncInput | null): Promise<void>;
  applyProfileOverrides?(request: OverridePipelineRequest): Promise<OverridePipelineResult>;
  agentApi?: AgentApiAdapter;
}
