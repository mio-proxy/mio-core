import type {
  AppBrandConfig,
  AppPreferences,
  CopyShellFormat,
  KernelCacheCleanupPolicy,
  KernelType,
  LogLevel,
  OutboundGroup,
  WindowBackdropMode,
} from "./types";

export const DOWNLOAD_MIRROR_OPTIONS = [
  { value: "", labelKey: "kernelMirrorDirect" as const },
  { value: "https://gh-proxy.com/", label: "gh-proxy.com" },
  { value: "https://gh-proxy.org/", label: "gh-proxy.org" },
  { value: "https://ghfast.top/", label: "ghfast.top" },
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
    lastInstalledKernelType: null,
    downloadMirror: "",
    subscriptionUserAgent: brand.defaultSubscriptionUa,
    autoCheckAppUpdate: true,
    editorFontSize: 13,
    lastApiHost: "",
    lastApiPort: 0,
    lastApiSecretProtected: "",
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

export function shouldRefreshRemoteProfile(
  profile: { type: string; url?: string; autoUpdate?: boolean; autoUpdateIntervalMinutes?: number; updatedAt?: string } | null | undefined,
  nowMs = Date.now(),
): boolean {
  if (!profile || profile.type !== "remote" || !profile.url?.trim() || profile.autoUpdate === false) {
    return false;
  }
  const intervalMin = profile.autoUpdateIntervalMinutes ?? 60;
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
