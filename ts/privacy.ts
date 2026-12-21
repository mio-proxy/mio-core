const MASK_SHORT = "••••••••";
const MASK_DOTS = "•••";

function isRegionalIndicator(cp: number): boolean {
  return cp >= 0x1f1e6 && cp <= 0x1f1ff;
}

/** Splits a string into user-perceived display clusters (flag pairs, ZWJ, variation selectors). */
function splitDisplayClusters(input: string): string[] {
  const codePoints = Array.from(input);
  const clusters: string[] = [];
  let i = 0;
  while (i < codePoints.length) {
    let cluster = codePoints[i]!;
    const cp = cluster.codePointAt(0) ?? 0;
    i++;
    // Regional indicator pair (e.g. 🇭 + 🇰 = 🇭🇰)
    if (isRegionalIndicator(cp) && i < codePoints.length) {
      const nextCp = codePoints[i]!.codePointAt(0) ?? 0;
      if (isRegionalIndicator(nextCp)) {
        cluster += codePoints[i]!;
        i++;
      }
    }
    // Consume combining variation selectors and ZWJ sequences
    while (i < codePoints.length) {
      const ch = codePoints[i]!;
      const nextCp = ch.codePointAt(0) ?? 0;
      if (nextCp === 0xfe0f || nextCp === 0xfe0e || (nextCp >= 0x1f3fb && nextCp <= 0x1f3ff)) {
        cluster += ch;
        i++;
        continue;
      }
      if (nextCp === 0x200d && i + 1 < codePoints.length) {
        cluster += ch + codePoints[i + 1]!;
        i += 2;
        continue;
      }
      break;
    }
    clusters.push(cluster);
  }
  return clusters;
}

const BUILTIN_POLICY_NAMES = new Set([
  "direct",
  "reject",
  "reject-drop",
  "pass",
  "compatible",
  "global",
  "auto",
  "final",
]);

export function maskNodeName(
  name: string,
  enabled: boolean,
  groupNames?: ReadonlySet<string>,
): string {
  if (!enabled) return name;
  const trimmed = name.trim();
  if (!trimmed || trimmed === "—") return name;
  const lower = trimmed.toLowerCase();
  if (BUILTIN_POLICY_NAMES.has(lower) || groupNames?.has(lower)) {
    return name;
  }
  const clusters = splitDisplayClusters(trimmed);
  if (clusters.length <= 2) {
    return MASK_DOTS;
  }
  if (clusters.length <= 5) {
    const head = clusters[0]!.trim();
    const tail = clusters[clusters.length - 1]!.trim();
    if (!head || !tail) return MASK_DOTS;
    return `${head}${MASK_DOTS}${tail}`;
  }
  const head = clusters.slice(0, 2).join("").trimEnd();
  const tail = clusters.slice(-2).join("").trimStart();
  if (!head || !tail) return MASK_DOTS;
  return `${head}${MASK_DOTS}${tail}`;
}

export function maskChain(
  chains: readonly string[],
  enabled: boolean,
  groupNames?: ReadonlySet<string>,
): string[] {
  if (!enabled) return [...chains];
  return chains.map((c) => maskNodeName(c, true, groupNames));
}

const IGNORED_FILE_EXTS = new Set([
  "exe",
  "dll",
  "sys",
  "dylib",
  "so",
  "app",
  "json",
  "yaml",
  "yml",
  "toml",
  "db",
  "zip",
  "gz",
  "tar",
  "zst",
  "png",
  "jpg",
  "jpeg",
  "svg",
  "ico",
  "icns",
  "log",
  "txt",
  "md",
  "rs",
  "ts",
  "tsx",
  "js",
  "mjs",
  "cjs",
  "css",
  "html",
  "lock",
]);

function maskSingleHost(host: string): string {
  const h = host.trim();
  if (!h || h === "—") return h;

  // IPv4
  const ipv4 = h.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (ipv4) {
    return `${ipv4[1]}.${MASK_DOTS}.${ipv4[4]}`;
  }

  // IPv6
  if (h.includes(":")) {
    const clean = h.replace(/^\[|\]$/g, "");
    const parts = clean.split(":").filter((p) => p.length > 0);
    if (parts.length >= 2) {
      return `${parts[0]}:${MASK_DOTS}:${parts[parts.length - 1]}`;
    }
    return MASK_SHORT;
  }

  // Domain
  const dot = h.lastIndexOf(".");
  if (dot > 0 && dot < h.length - 1) {
    const tld = h.slice(dot + 1);
    const first = h.slice(0, 1);
    return `${first}${MASK_DOTS}.${tld}`;
  }

  return MASK_SHORT;
}

export function maskDomainOrIp(raw: string, enabled: boolean): string {
  if (!enabled) return raw;
  const trimmed = raw.trim();
  if (!trimmed || trimmed === "—") return raw;

  // Bracketed IPv6 with port: [2001:db8::1]:443
  const bracketed = trimmed.match(/^\[([^\]]+)\](?::(\d+))?$/);
  if (bracketed) {
    const masked = `[${maskSingleHost(bracketed[1]!)}]`;
    return bracketed[2] ? `${masked}:${bracketed[2]}` : masked;
  }

  // host:port (single colon)
  const colonIdx = trimmed.indexOf(":");
  if (colonIdx > 0 && trimmed.indexOf(":", colonIdx + 1) === -1) {
    const host = trimmed.slice(0, colonIdx);
    const port = trimmed.slice(colonIdx + 1);
    if (/^\d+$/.test(port)) {
      return `${maskSingleHost(host)}:${port}`;
    }
  }

  return maskSingleHost(trimmed);
}

export function maskAddress(ip: string, port: string | undefined, enabled: boolean): string {
  const cleanIp = ip.trim();
  const cleanPort = (port ?? "").trim();
  if (!enabled) {
    if (!cleanIp) return cleanPort ? `:${cleanPort}` : "";
    return cleanPort ? `${cleanIp}:${cleanPort}` : cleanIp;
  }
  if (!cleanIp) return cleanPort ? `:${cleanPort}` : "";
  const masked = maskSingleHost(cleanIp);
  return cleanPort ? `${masked}:${cleanPort}` : masked;
}

export function maskUrl(raw: string, enabled: boolean): string {
  if (!enabled) return raw;
  const trimmed = raw.trim();
  if (!trimmed) return raw;
  const schemeMatch = trimmed.match(/^(https?:\/\/)/i);
  if (schemeMatch) {
    return `${schemeMatch[1]}${MASK_SHORT}`;
  }
  return MASK_SHORT;
}

export function maskPath(raw: string, enabled: boolean): string {
  if (!enabled) return raw;
  const trimmed = raw.trim();
  if (!trimmed || trimmed === "—") return raw;
  const sep = trimmed.includes("\\") ? "\\" : "/";
  const parts = trimmed.split(/[\\/]/).filter((p) => p.length > 0);
  if (parts.length <= 1) return trimmed;
  return `${MASK_DOTS}${sep}${parts[parts.length - 1]}`;
}

export function maskProcessPath(raw: string, enabled: boolean): string {
  return maskPath(raw, enabled);
}

export function extractProcessName(raw: string): string {
  const trimmed = raw.trim().replace(/^"|"$/g, "");
  if (!trimmed) return "";
  const idx = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  return idx >= 0 ? trimmed.slice(idx + 1).trim() : trimmed;
}

export function maskIdentifier(raw: string, enabled: boolean): string {
  if (!enabled) return raw;
  const trimmed = raw.trim();
  if (!trimmed) return raw;
  if (trimmed.length <= 2) return MASK_SHORT;
  return `${trimmed[0]}${MASK_DOTS}`;
}

export function maskLogMessage(message: string, enabled: boolean): string {
  if (!enabled || !message) return message;
  return message
    // URLs
    .replace(/https?:\/\/[^\s"'<>)\]]+/gi, (m) => maskUrl(m, true))
    // Bracketed IPv6
    .replace(/\[[0-9a-fA-F:]{3,}\](?::\d+)?/g, (m) => maskDomainOrIp(m, true))
    // IPv4 (with optional :port)
    .replace(/\b(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})(?::(\d+))?\b/g, (_all, ip: string, port?: string) =>
      maskAddress(ip, port, true),
    )
    // Domain names (excluding filenames and version strings)
    .replace(/\b([a-zA-Z0-9-]+\.)+([a-zA-Z]{2,24})\b/g, (match, _prefix, tld: string) => {
      if (IGNORED_FILE_EXTS.has(tld.toLowerCase())) return match;
      return maskSingleHost(match);
    });
}
