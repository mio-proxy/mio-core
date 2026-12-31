import type {
  AndroidPerAppMode,
  AppBrandConfig,
  AppPreferences,
  CloudSyncProviderCode,
  CopyShellFormat,
  CustomRuleItem,
  CustomRuleMatchType,
  DnsOverrideConfig,
  DnsOverrideMode,
  DownloadMirrorMode,
  GeoipDataSourceCode,
  GeositeDataSourceCode,
  KernelCacheCleanupPolicy,
  KernelType,
  LocalPreferences,
  LogLevel,
  OutboundGroup,
  PersistedPreferencesFile,
  PlatformKey,
  PlatformPreferences,
  SyncedPreferences,
  WindowBackdropMode,
} from "./types";

export function normalizePlatformKey(raw?: string | null): PlatformKey {
  switch ((raw ?? "").trim().toLowerCase()) {
    case "windows":
    case "win":
    case "win32":
      return "windows";
    case "macos":
    case "mac":
    case "darwin":
    case "osx":
      return "macos";
    case "android":
      return "android";
    default:
      return "linux";
  }
}

export const DOWNLOAD_MIRROR_MODE = {
  MirrorFirst: 0,
  GithubDirect: 1,
} as const satisfies Record<string, DownloadMirrorMode>;

export const DOWNLOAD_MIRROR_OPTIONS = [
  { value: DOWNLOAD_MIRROR_MODE.MirrorFirst, labelKey: "downloadSourceMirrorFirst" as const },
  { value: DOWNLOAD_MIRROR_MODE.GithubDirect, labelKey: "downloadSourceGithubDirect" as const },
] as const;

export const GEOIP_DATA_SOURCE = {
  Hackl0usCn: 0,
  LoyalsoldierCn: 1,
  MetaCubeXLite: 2,
  MetaCubeXFull: 3,
} as const satisfies Record<string, GeoipDataSourceCode>;

export const GEOIP_DATA_SOURCE_OPTIONS = [
  { value: GEOIP_DATA_SOURCE.Hackl0usCn, labelKey: "kernelGeoipHackl0us" as const },
  { value: GEOIP_DATA_SOURCE.LoyalsoldierCn, labelKey: "kernelGeoipLoyalsoldier" as const },
  { value: GEOIP_DATA_SOURCE.MetaCubeXLite, labelKey: "kernelGeoipMetaLite" as const },
  { value: GEOIP_DATA_SOURCE.MetaCubeXFull, labelKey: "kernelGeoipMetaFull" as const },
] as const;

export const GEOSITE_DATA_SOURCE = {
  V2flyOfficial: 0,
  MetaCubeXLite: 1,
  MetaCubeXFull: 2,
  Loyalsoldier: 3,
} as const satisfies Record<string, GeositeDataSourceCode>;

export const GEOSITE_DATA_SOURCE_OPTIONS = [
  { value: GEOSITE_DATA_SOURCE.V2flyOfficial, labelKey: "kernelGeositeV2fly" as const },
  { value: GEOSITE_DATA_SOURCE.MetaCubeXLite, labelKey: "kernelGeositeMetaLite" as const },
  { value: GEOSITE_DATA_SOURCE.MetaCubeXFull, labelKey: "kernelGeositeMetaFull" as const },
  { value: GEOSITE_DATA_SOURCE.Loyalsoldier, labelKey: "kernelGeositeLoyalsoldier" as const },
] as const;

export const VALID_LOG_LEVELS = new Set<LogLevel>([
  "trace",
  "debug",
  "info",
  "warn",
  "error",
  "fatal",
  "panic",
]);

export function supportsNativeBackdrop(platform: string): boolean {
  return platform === "windows" || platform === "macos";
}

export function resolveEffectiveBackdrop(
  mode: WindowBackdropMode | undefined,
  platform: string,
): WindowBackdropMode {
  return supportsNativeBackdrop(platform) ? (mode ?? "window") : "none";
}

export function isWindowsAcrylic(
  mode: WindowBackdropMode | undefined,
  platform: string,
): boolean {
  return platform === "windows" && resolveEffectiveBackdrop(mode, platform) === "hud";
}

export function isFrostedHudBackdrop(
  mode: WindowBackdropMode | undefined,
  platform: string,
): boolean {
  return resolveEffectiveBackdrop(mode, platform) === "hud";
}

export function getKernelDisplayName(brand: AppBrandConfig, kernelType: KernelType): string {
  switch (kernelType) {
    case "concord":
      return "Concord";
    case "mihomo":
      return "mihomo";
    case "clash-rs":
      return "clash-rs";
    case "meow":
      return "meow";
    default:
      return brand.kernelName;
  }
}

export function getKernelBinaryPlaceholder(brand: AppBrandConfig, kernelType: KernelType): string {
  switch (kernelType) {
    case "concord":
      return "concord";
    case "mihomo":
      return "mihomo";
    case "clash-rs":
      return "clash-rs";
    case "meow":
      return "meow";
    default:
      return brand.kernelName;
  }
}

export const URL_TEST_PRESETS = [
  { value: "https://www.gstatic.com/generate_204", label: "Google (gstatic)" },
  { value: "https://cp.cloudflare.com/generate_204", label: "Cloudflare" },
  { value: "http://captive.apple.com/hotspot-detect.html", label: "Apple" },
] as const;

export const DEFAULT_URL_TEST_URL = "https://www.gstatic.com/generate_204";
export const DEFAULT_URL_TEST_TIMEOUT_MS = 5000;

export const DEFAULT_DNS_OVERRIDE: DnsOverrideConfig = {
  mode: "follow",
  fakeIp: true,
  ipv6: false,
  respectRules: true,
  domesticServers: ["https://dns.alidns.com/dns-query", "https://doh.pub/dns-query"],
  overseasServers: ["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"],
  fakeIpFilter: [
    "*.lan",
    "*.local",
    "+.msftconnecttest.com",
    "+.msftncsi.com",
    "time.*.com",
    "ntp.*.com",
    "+.pool.ntp.org",
    "localhost.ptlogin2.qq.com",
  ],
};

function cloneDnsOverride(cfg: DnsOverrideConfig): DnsOverrideConfig {
  return {
    mode: cfg.mode,
    fakeIp: cfg.fakeIp,
    ipv6: cfg.ipv6,
    respectRules: cfg.respectRules,
    domesticServers: [...cfg.domesticServers],
    overseasServers: [...cfg.overseasServers],
    fakeIpFilter: [...cfg.fakeIpFilter],
  };
}

const VALID_RULE_MATCH_TYPES = new Set<CustomRuleMatchType>([
  "domain",
  "domain-suffix",
  "domain-keyword",
  "ip-cidr",
  "process-name",
  "raw",
]);

function sanitizeCustomRules(raw: unknown): CustomRuleItem[] {
  if (!Array.isArray(raw)) return [];
  const out: CustomRuleItem[] = [];
  for (const entry of raw) {
    if (!entry || typeof entry !== "object") continue;
    const item = entry as Partial<CustomRuleItem>;
    const id = typeof item.id === "string" && item.id.trim() ? item.id.trim() : "";
    const value = typeof item.value === "string" ? item.value.trim() : "";
    const target = typeof item.target === "string" && item.target.trim() ? item.target.trim() : "DIRECT";
    const matchType =
      typeof item.matchType === "string" && VALID_RULE_MATCH_TYPES.has(item.matchType as CustomRuleMatchType)
        ? (item.matchType as CustomRuleMatchType)
        : "domain-suffix";
    const position = item.position === "append" ? "append" : "prepend";
    if (!id || !value) continue;
    out.push({
      id,
      enabled: item.enabled !== false,
      matchType,
      value,
      target,
      position,
    });
  }
  return out;
}

function sanitizeStringList(raw: unknown, fallback: string[]): string[] {
  if (!Array.isArray(raw)) return [...fallback];
  const out = raw
    .map((x) => (typeof x === "string" ? x.trim() : ""))
    .filter((x) => x.length > 0);
  return out.length > 0 ? out : [...fallback];
}

function sanitizeDnsOverride(raw: unknown): DnsOverrideConfig {
  if (!raw || typeof raw !== "object") return cloneDnsOverride(DEFAULT_DNS_OVERRIDE);
  const obj = raw as Partial<DnsOverrideConfig>;
  const mode: DnsOverrideMode =
    obj.mode === "anti-leak" || obj.mode === "custom" ? obj.mode : "follow";
  return {
    mode,
    fakeIp: obj.fakeIp !== false,
    ipv6: obj.ipv6 === true,
    respectRules: obj.respectRules !== false,
    domesticServers: sanitizeStringList(obj.domesticServers, DEFAULT_DNS_OVERRIDE.domesticServers),
    overseasServers: sanitizeStringList(obj.overseasServers, DEFAULT_DNS_OVERRIDE.overseasServers),
    fakeIpFilter: sanitizeStringList(obj.fakeIpFilter, DEFAULT_DNS_OVERRIDE.fakeIpFilter),
  };
}

export function buildDefaultPreferences(brand: AppBrandConfig): AppPreferences {
  return {
    language: "zh-CN",
    theme: "system",
    windowBackdrop: "window",
    accentColor: brand.defaultAccent,
    launchAtStartup: false,
    silentStart: false,
    minimizeToTray: true,
    autoConnect: false,
    coreLogLevel: "info",
    mixedPort: brand.defaultMixedPort,
    allowLan: false,
    systemProxyEnabled: false,
    tunEnabled: false,
    outboundMode: "rule",
    autoDisconnectOnSwitch: false,
    useProxyForRemoteUpdates: false,
    selectedProfileId: null,
    kernelType: brand.kernelTypes[0] ?? "stable",
    kernelCacheCleanupPolicy: "clearOnChange",
    geoipDataSource: GEOIP_DATA_SOURCE.Hackl0usCn,
    geositeDataSource: GEOSITE_DATA_SOURCE.V2flyOfficial,
    lastInstalledKernelType: null,
    downloadMirror: DOWNLOAD_MIRROR_MODE.MirrorFirst,
    subscriptionUserAgent: brand.defaultSubscriptionUa,
    customRules: [],
    dnsOverride: cloneDnsOverride(DEFAULT_DNS_OVERRIDE),
    systemProxyBypass: [],
    urlTestUrl: DEFAULT_URL_TEST_URL,
    urlTestTimeoutMs: DEFAULT_URL_TEST_TIMEOUT_MS,
    autoCheckAppUpdate: true,
    privacyMode: false,
    agentApiEnabled: false,
    androidPerAppMode: "off",
    androidPerAppPackages: [],
    androidNotificationSpeed: true,
    editorFontSize: 13,
    lastApiHost: "",
    lastApiPort: 0,
    lastApiSecretProtected: "",
    cloudSyncProvider: 0,
  };
}

export const LOCAL_PREFERENCE_KEYS = [
  "language",
  "theme",
  "windowBackdrop",
  "accentColor",
  "editorFontSize",
  "launchAtStartup",
  "silentStart",
  "minimizeToTray",
  "autoConnect",
  "autoCheckAppUpdate",
  "privacyMode",
  "agentApiEnabled",
  "androidPerAppMode",
  "androidPerAppPackages",
  "androidNotificationSpeed",
  "selectedProfileId",
  "lastInstalledKernelType",
  "lastApiHost",
  "lastApiPort",
  "lastApiSecretProtected",
  "cloudSyncProvider",
] as const satisfies readonly (keyof LocalPreferences)[];

export const PLATFORM_PREFERENCE_KEYS = [
  "kernelType",
  "mixedPort",
  "allowLan",
  "systemProxyEnabled",
  "tunEnabled",
] as const satisfies readonly (keyof PlatformPreferences)[];

export const SYNCED_PREFERENCE_KEYS = [
  "kernelCacheCleanupPolicy",
  "geoipDataSource",
  "geositeDataSource",
  "downloadMirror",
  "coreLogLevel",
  "outboundMode",
  "autoDisconnectOnSwitch",
  "useProxyForRemoteUpdates",
  "subscriptionUserAgent",
  "customRules",
  "dnsOverride",
  "systemProxyBypass",
  "urlTestUrl",
  "urlTestTimeoutMs",
] as const satisfies readonly (keyof SyncedPreferences)[];

function pickFields<T extends object, K extends keyof T>(
  source: Partial<T> | null | undefined,
  keys: readonly K[],
): Partial<Pick<T, K>> {
  const out: Partial<Pick<T, K>> = {};
  if (!source || typeof source !== "object") {
    return out;
  }
  for (const key of keys) {
    if (key in source && source[key] !== undefined) {
      out[key] = source[key];
    }
  }
  return out;
}

export function pickSyncedPreferences(
  source: Partial<AppPreferences> | null | undefined,
): Partial<SyncedPreferences> {
  return pickFields<AppPreferences, keyof SyncedPreferences>(source, SYNCED_PREFERENCE_KEYS);
}

export function pickPlatformPreferences(
  source: Partial<AppPreferences> | null | undefined,
): Partial<PlatformPreferences> {
  return pickFields<AppPreferences, keyof PlatformPreferences>(source, PLATFORM_PREFERENCE_KEYS);
}

export function pickLocalPreferences(
  source: Partial<AppPreferences> | null | undefined,
): Partial<LocalPreferences> {
  return pickFields<AppPreferences, keyof LocalPreferences>(source, LOCAL_PREFERENCE_KEYS);
}

export function splitAppPreferences(prefs: AppPreferences): {
  synced: SyncedPreferences;
  platform: PlatformPreferences;
  local: LocalPreferences;
} {
  return {
    synced: pickFields(prefs, SYNCED_PREFERENCE_KEYS) as SyncedPreferences,
    platform: pickFields(prefs, PLATFORM_PREFERENCE_KEYS) as PlatformPreferences,
    local: pickFields(prefs, LOCAL_PREFERENCE_KEYS) as LocalPreferences,
  };
}

export function extractOtherPlatformPreferences(
  persisted: PersistedPreferencesFile | null | undefined,
  currentPlatform: PlatformKey,
): Partial<Record<PlatformKey, Partial<PlatformPreferences>>> {
  const out: Partial<Record<PlatformKey, Partial<PlatformPreferences>>> = {};
  const rawMap = persisted?.platforms;
  if (!rawMap || typeof rawMap !== "object") {
    return out;
  }
  for (const [rawKey, bucket] of Object.entries(rawMap)) {
    const key = normalizePlatformKey(rawKey);
    if (key === currentPlatform || !bucket || typeof bucket !== "object") {
      continue;
    }
    const cleaned = pickPlatformPreferences(bucket);
    if (Object.keys(cleaned).length > 0) {
      out[key] = cleaned;
    }
  }
  return out;
}

export function serializePersistedPreferences(
  prefs: AppPreferences,
  platform: PlatformKey,
  otherPlatforms: Partial<Record<PlatformKey, Partial<PlatformPreferences>>> = {},
): PersistedPreferencesFile {
  const { synced, platform: currentBucket } = splitAppPreferences(prefs);
  const platforms: Partial<Record<PlatformKey, Partial<PlatformPreferences>>> = {};
  for (const [rawKey, bucket] of Object.entries(otherPlatforms)) {
    const key = normalizePlatformKey(rawKey);
    if (key !== platform && bucket && typeof bucket === "object") {
      platforms[key] = pickPlatformPreferences(bucket);
    }
  }
  platforms[platform] = currentBucket;
  return {
    ...synced,
    platforms,
  };
}

export function mergeAppPreferences(
  defaults: AppPreferences,
  syncedPersisted: PersistedPreferencesFile | null | undefined,
  localRaw: Partial<LocalPreferences> | null | undefined,
  brand: AppBrandConfig,
  currentPlatform: PlatformKey = "windows",
): AppPreferences {
  const platformBucket = syncedPersisted?.platforms?.[currentPlatform];
  const merged: AppPreferences = {
    ...defaults,
    ...pickSyncedPreferences(syncedPersisted),
    ...pickPlatformPreferences(platformBucket),
    ...pickLocalPreferences(localRaw),
  };

  const rawBackdrop = merged.windowBackdrop as string;
  const windowBackdrop: WindowBackdropMode =
    rawBackdrop === "window" || rawBackdrop === "hud" || rawBackdrop === "none"
      ? rawBackdrop
      : defaults.windowBackdrop;
  const kernelType: KernelType = brand.kernelTypes.includes(merged.kernelType)
    ? merged.kernelType
    : defaults.kernelType;
  const rawMirror: unknown = merged.downloadMirror;
  const downloadMirror: DownloadMirrorMode =
    rawMirror === 1 ? 1 : defaults.downloadMirror;
  const rawGeoip: unknown = merged.geoipDataSource;
  const geoipDataSource: GeoipDataSourceCode =
    rawGeoip === 0 || rawGeoip === 1 || rawGeoip === 2 || rawGeoip === 3
      ? rawGeoip
      : defaults.geoipDataSource;
  const rawGeosite: unknown = merged.geositeDataSource;
  const geositeDataSource: GeositeDataSourceCode =
    rawGeosite === 0 || rawGeosite === 1 || rawGeosite === 2 || rawGeosite === 3
      ? rawGeosite
      : defaults.geositeDataSource;
  const editorFontSize =
    typeof merged.editorFontSize === "number" && Number.isFinite(merged.editorFontSize)
      ? Math.max(10, Math.min(24, Math.round(merged.editorFontSize)))
      : defaults.editorFontSize;
  const cloudSyncProvider: CloudSyncProviderCode = merged.cloudSyncProvider === 1 ? 1 : 0;
  const agentApiEnabled =
    typeof merged.agentApiEnabled === "boolean"
      ? merged.agentApiEnabled
      : defaults.agentApiEnabled;
  const rawPerAppMode: unknown = merged.androidPerAppMode;
  const androidPerAppMode: AndroidPerAppMode =
    rawPerAppMode === "bypass" || rawPerAppMode === "proxy" ? rawPerAppMode : "off";
  const androidPerAppPackages = Array.isArray(merged.androidPerAppPackages)
    ? Array.from(
        new Set(
          merged.androidPerAppPackages
            .map((s) => (typeof s === "string" ? s.trim() : ""))
            .filter((s) => s.length > 0),
        ),
      )
    : [];
  const androidNotificationSpeed =
    typeof merged.androidNotificationSpeed === "boolean"
      ? merged.androidNotificationSpeed
      : defaults.androidNotificationSpeed;
  const customRules = sanitizeCustomRules(merged.customRules);
  const dnsOverride = sanitizeDnsOverride(merged.dnsOverride);
  const systemProxyBypass = Array.isArray(merged.systemProxyBypass)
    ? merged.systemProxyBypass
        .map((s) => (typeof s === "string" ? s.trim() : ""))
        .filter((s) => s.length > 0)
    : [];
  const urlTestUrl =
    typeof merged.urlTestUrl === "string" && /^https?:\/\//i.test(merged.urlTestUrl.trim())
      ? merged.urlTestUrl.trim()
      : DEFAULT_URL_TEST_URL;
  const urlTestTimeoutMs =
    typeof merged.urlTestTimeoutMs === "number" && Number.isFinite(merged.urlTestTimeoutMs)
      ? Math.max(1000, Math.min(30000, Math.round(merged.urlTestTimeoutMs)))
      : DEFAULT_URL_TEST_TIMEOUT_MS;

  return {
    ...merged,
    windowBackdrop,
    kernelType,
    geoipDataSource,
    geositeDataSource,
    downloadMirror,
    customRules,
    dnsOverride,
    systemProxyBypass,
    urlTestUrl,
    urlTestTimeoutMs,
    editorFontSize,
    cloudSyncProvider,
    agentApiEnabled,
    androidPerAppMode,
    androidPerAppPackages,
    androidNotificationSpeed,
  };
}

export function shouldClearKernelCache(
  policy: KernelCacheCleanupPolicy | undefined,
  hadInstalledKernel: boolean,
  prevType: KernelType | null | undefined,
  nextType: KernelType | null | undefined,
  isCustomInstall: boolean,
): boolean {
  if (policy === "never" || !hadInstalledKernel) {
    return false;
  }
  if (isCustomInstall) {
    return true;
  }
  if (!prevType) {
    return true;
  }
  return prevType !== nextType;
}

export function buildProxyShellCommand(port: number, format: CopyShellFormat): string {
  const httpUrl = `http://127.0.0.1:${port}`;
  const socksUrl = `socks5://127.0.0.1:${port}`;
  switch (format) {
    case "powershell":
      return `$env:HTTP_PROXY="${httpUrl}"; $env:HTTPS_PROXY="${httpUrl}"; $env:ALL_PROXY="${socksUrl}"`;
    case "bash":
      return `export http_proxy=${httpUrl} https_proxy=${httpUrl} all_proxy=${socksUrl}`;
    default:
      return `set HTTP_PROXY=${httpUrl}&& set HTTPS_PROXY=${httpUrl}&& set ALL_PROXY=${socksUrl}`;
  }
}

export function applyTunInboundDefaults(tun: Record<string, unknown>): Record<string, unknown> {
  const next: Record<string, unknown> = { ...tun };
  if (
    next.address === undefined &&
    next.inet4_address === undefined &&
    next.inet6_address === undefined
  ) {
    next.address = ["172.18.0.1/30", "fdfe:dcba:9876::1/126"];
  }
  if (next.auto_route === undefined) {
    next.auto_route = true;
  }
  if (next.strict_route === undefined) {
    next.strict_route = true;
  }
  return next;
}

export const DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES = 1440;

export function shouldRefreshRemoteProfile(
  profile: { type: string; url?: string; autoUpdate?: boolean; autoUpdateIntervalMinutes?: number; updatedAt?: string } | null | undefined,
  nowMs = Date.now(),
): boolean {
  if (!profile || profile.type !== "remote" || !profile.url?.trim() || profile.autoUpdate === false) {
    return false;
  }
  const intervalMin = profile.autoUpdateIntervalMinutes ?? DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES;
  if (intervalMin <= 0) {
    return true;
  }
  if (!profile.updatedAt) {
    return true;
  }
  const parsed = Date.parse(profile.updatedAt);
  if (Number.isNaN(parsed)) {
    return true;
  }
  return nowMs - parsed >= intervalMin * 60_000;
}

export function computeLogSelection(
  orderedIds: number[],
  current: Set<number>,
  anchor: number | null,
  clickedId: number,
  mods: { shift?: boolean; ctrlOrMeta?: boolean },
): { selected: Set<number>; anchor: number } {
  if (mods.shift && anchor !== null) {
    const a = orderedIds.indexOf(anchor);
    const b = orderedIds.indexOf(clickedId);
    if (a >= 0 && b >= 0) {
      const start = Math.min(a, b);
      const end = Math.max(a, b);
      const next = mods.ctrlOrMeta ? new Set(current) : new Set<number>();
      for (let i = start; i <= end; i++) {
        next.add(orderedIds[i]!);
      }
      return { selected: next, anchor };
    }
  }
  if (mods.ctrlOrMeta) {
    const next = new Set(current);
    if (next.has(clickedId)) {
      next.delete(clickedId);
    } else {
      next.add(clickedId);
    }
    return { selected: next, anchor: clickedId };
  }
  return { selected: new Set([clickedId]), anchor: clickedId };
}

const NON_TESTABLE_NODE_TYPES = new Set(["direct", "block", "dns", "reject", "compatible", "pass"]);

export function shouldDisplayGroup(
  groupName: string,
  currentMode: string,
  modeList: readonly string[],
): boolean {
  if (groupName.toLowerCase() !== "global") {
    return true;
  }
  const modeCount = modeList.filter((m) => m.trim().length > 0).length;
  if (modeCount <= 1) {
    return false;
  }
  return currentMode.toLowerCase() === "global";
}

export function collectUniqueLeafTargets(
  groupsList: readonly OutboundGroup[],
  rootGroupNames?: readonly string[],
): string[] {
  const groupByName = new Map<string, OutboundGroup>();
  for (const g of groupsList) {
    groupByName.set(g.name.toLowerCase(), g);
  }

  const visitedGroups = new Set<string>();
  const seenLeaves = new Set<string>();
  const leaves: string[] = [];

  const visitGroup = (group: OutboundGroup) => {
    const gKey = group.name.toLowerCase();
    if (visitedGroups.has(gKey)) return;
    visitedGroups.add(gKey);

    for (const node of group.nodes) {
      const nKey = node.name.toLowerCase();
      const nested = groupByName.get(nKey);
      if (nested) {
        visitGroup(nested);
        continue;
      }
      if (NON_TESTABLE_NODE_TYPES.has(node.type.toLowerCase())) {
        continue;
      }
      if (!seenLeaves.has(nKey)) {
        seenLeaves.add(nKey);
        leaves.push(node.name);
      }
    }
  };

  if (rootGroupNames && rootGroupNames.length > 0) {
    for (const name of rootGroupNames) {
      const root = groupByName.get(name.toLowerCase());
      if (root) visitGroup(root);
    }
  } else {
    for (const g of groupsList) {
      visitGroup(g);
    }
  }

  return leaves;
}

export function recalculateEffectiveDelays(
  groupsList: readonly OutboundGroup[],
  rawUpdates?: ReadonlyMap<string, number>,
): OutboundGroup[] {
  if (groupsList.length === 0) return [];

  const groupByName = new Map<string, OutboundGroup>();
  const selectedByGroup = new Map<string, string>();
  const rawDelayByTag = new Map<string, number>();

  for (const g of groupsList) {
    const key = g.name.toLowerCase();
    groupByName.set(key, g);
    if (g.now) {
      selectedByGroup.set(key, g.now);
    }
  }

  for (const g of groupsList) {
    for (const n of g.nodes) {
      const nKey = n.name.toLowerCase();
      if (groupByName.has(nKey)) continue;
      if (n.delay >= 0) {
        const existing = rawDelayByTag.get(nKey);
        if (existing === undefined || (existing === 0 && n.delay > 0)) {
          rawDelayByTag.set(nKey, n.delay);
        }
      }
    }
  }

  if (rawUpdates) {
    for (const [tag, delay] of rawUpdates.entries()) {
      rawDelayByTag.set(tag.trim().toLowerCase(), delay);
    }
  }

  const resolvedCache = new Map<string, number>();
  const resolveTag = (tag: string, fallbackDelay: number): number => {
    const startKey = tag.toLowerCase();
    const cached = resolvedCache.get(startKey);
    if (cached !== undefined) return cached;

    const visited = new Set<string>();
    const chain: string[] = [];
    let currentKey = startKey;

    while (currentKey) {
      const hit = resolvedCache.get(currentKey);
      if (hit !== undefined) {
        for (const k of chain) resolvedCache.set(k, hit);
        return hit;
      }
      if (visited.has(currentKey)) break;
      visited.add(currentKey);
      chain.push(currentKey);

      const nextTag = selectedByGroup.get(currentKey);
      if (nextTag && nextTag.toLowerCase() !== currentKey) {
        currentKey = nextTag.toLowerCase();
        continue;
      }
      break;
    }

    const leafDelay = rawDelayByTag.get(currentKey);
    if (leafDelay === undefined) {
      return fallbackDelay;
    }
    for (const k of chain) {
      resolvedCache.set(k, leafDelay);
    }
    return leafDelay;
  };

  return groupsList.map((g) => {
    let groupChanged = false;
    const nextNodes = g.nodes.map((n) => {
      const resolved = resolveTag(n.name, n.delay);
      if (resolved === n.delay) return n;
      groupChanged = true;
      return { ...n, delay: resolved };
    });
    return groupChanged ? { ...g, nodes: nextNodes } : g;
  });
}

const GLOBAL_NON_PROXY_TAGS = new Set(["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"]);

export function pickDefaultGlobalExit(
  nodes: ReadonlyArray<{ name: string; type?: string }>,
): string | null {
  for (const node of nodes) {
    const trimmed = node.name.trim();
    if (!trimmed) continue;
    if (!GLOBAL_NON_PROXY_TAGS.has(trimmed.toUpperCase())) {
      return node.name;
    }
  }
  return null;
}

export function sortGroupsByDeclaredOrder<T extends { name: string }>(
  groupsList: readonly T[],
  declaredOrder: readonly string[],
): T[] {
  if (declaredOrder.length === 0) {
    return [...groupsList];
  }
  const exactIndex = new Map<string, number>();
  const lowerIndex = new Map<string, number>();
  declaredOrder.forEach((name, idx) => {
    if (!exactIndex.has(name)) exactIndex.set(name, idx);
    const low = name.toLowerCase();
    if (!lowerIndex.has(low)) lowerIndex.set(low, idx);
  });

  const orderRank = (name: string): [number, number] => {
    const exact = exactIndex.get(name);
    if (exact !== undefined) return [0, exact];
    const low = lowerIndex.get(name.toLowerCase());
    if (low !== undefined) return [0, low];
    if (name === "GLOBAL") return [2, 0];
    return [1, 0];
  };

  return groupsList
    .map((g, origIdx) => ({ g, origIdx, rank: orderRank(g.name) }))
    .sort((a, b) => {
      if (a.rank[0] !== b.rank[0]) return a.rank[0] - b.rank[0];
      if (a.rank[1] !== b.rank[1]) return a.rank[1] - b.rank[1];
      return a.origIdx - b.origIdx;
    })
    .map((entry) => entry.g);
}
