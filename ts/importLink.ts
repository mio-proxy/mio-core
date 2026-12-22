export type ExternalImportInput =
  | { kind: "remoteUrl"; url: string; name?: string }
  | { kind: "inlineContent"; content: string; suggestedName?: string };

function safeDecode(raw: string): string {
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
}

export const SUPPORTED_IMPORT_URL_SCHEMES = [
  "clash://",
  "clash-verge://",
  "mihomo://",
  "sing-box://",
  "miobox://",
  "miocat://",
] as const;

export function isSupportedImportUrlScheme(raw: string): boolean {
  const lower = raw.trim().replace(/^["']|["']$/g, "").trim().toLowerCase();
  return SUPPORTED_IMPORT_URL_SCHEMES.some((prefix) => lower.startsWith(prefix));
}

/**
 * Parses deep links (`clash://`, `clash-verge://`, `mihomo://`, `sing-box://`, `miobox://`, `miocat://`),
 * direct HTTP(S) subscription URLs, or inline YAML/JSON/Base64/URI share-link payloads.
 */
export function parseExternalImportInput(raw: string): ExternalImportInput | null {
  const trimmed = raw.trim().replace(/^["']|["']$/g, "").trim();
  if (!trimmed) return null;

  if (isSupportedImportUrlScheme(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      const urlParam =
        parsed.searchParams.get("url") ||
        parsed.searchParams.get("config") ||
        parsed.searchParams.get("src") ||
        "";
      const cleanUrl = urlParam.trim();
      if (!/^https?:\/\//i.test(cleanUrl)) return null;
      const hashName = parsed.hash ? safeDecode(parsed.hash.slice(1)).trim() : "";
      const nameParam = (parsed.searchParams.get("name") || hashName).trim();
      return {
        kind: "remoteUrl",
        url: cleanUrl,
        ...(nameParam ? { name: nameParam } : {}),
      };
    } catch {
      return null;
    }
  }

  if (/^https?:\/\/\S+$/i.test(trimmed)) {
    return { kind: "remoteUrl", url: trimmed };
  }

  return { kind: "inlineContent", content: trimmed };
}

export function isSupportedSchemeOrConfigPath(raw: string): boolean {
  const trimmed = raw.trim().replace(/^["']|["']$/g, "").trim();
  if (!trimmed) return false;
  if (isSupportedImportUrlScheme(trimmed)) {
    return true;
  }
  return /\.(ya?ml|json)$/i.test(trimmed);
}
