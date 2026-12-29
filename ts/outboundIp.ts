import { localizeCity, localizeCountry } from "./i18n";
import type { LanguageCode, OutboundIpInfo, ProxyCoreAdapter } from "./types";

export const COUNTRY_CENTROIDS: Record<string, readonly [number, number]> = {
  HK: [22.32, 114.17],
  TW: [25.03, 121.57],
  MO: [22.2, 113.54],
  CN: [35.86, 104.2],
  JP: [35.68, 139.69],
  KR: [37.57, 126.98],
  SG: [1.35, 103.82],
  MY: [3.14, 101.69],
  TH: [13.76, 100.5],
  VN: [21.03, 105.85],
  PH: [14.6, 120.98],
  ID: [-6.21, 106.85],
  IN: [20.59, 78.96],
  AU: [-33.87, 151.21],
  NZ: [-36.85, 174.76],
  US: [37.09, -95.71],
  CA: [56.13, -106.35],
  MX: [19.43, -99.13],
  BR: [-23.55, -46.63],
  AR: [-34.6, -58.38],
  GB: [51.51, -0.13],
  DE: [50.11, 8.68],
  FR: [48.86, 2.35],
  NL: [52.37, 4.9],
  CH: [47.38, 8.54],
  SE: [59.33, 18.07],
  NO: [59.91, 10.75],
  FI: [60.17, 24.94],
  DK: [55.68, 12.57],
  IE: [53.35, -6.26],
  ES: [40.42, -3.7],
  IT: [41.9, 12.5],
  PL: [52.23, 21.01],
  CZ: [50.08, 14.44],
  AT: [48.21, 16.37],
  BE: [50.85, 4.35],
  RU: [55.76, 37.62],
  UA: [50.45, 30.52],
  TR: [41.01, 28.98],
  AE: [25.2, 55.27],
  IL: [32.09, 34.78],
  ZA: [-26.2, 28.05],
  LU: [49.61, 6.13],
  IS: [64.15, -21.94],
  PT: [38.72, -9.14],
  RO: [44.43, 26.1],
  BG: [42.7, 23.32],
};

function asStr(v: unknown): string {
  return typeof v === "string" ? v.trim() : "";
}

function asCoord(v: unknown): number | null {
  if (typeof v === "number" && Number.isFinite(v)) return v;
  if (typeof v === "string" && v.trim()) {
    const n = Number(v.trim());
    if (Number.isFinite(n)) return n;
  }
  return null;
}

function asAsn(v: unknown): number | null {
  if (typeof v === "number" && Number.isInteger(v) && v > 0) return v;
  if (typeof v === "string") {
    const m = v.trim().match(/^(?:AS)?(\d+)$/i);
    if (m) {
      const n = Number(m[1]);
      if (Number.isInteger(n) && n > 0) return n;
    }
  }
  return null;
}

function finalizeInfo(
  partial: Omit<OutboundIpInfo, "updatedAt">,
): OutboundIpInfo | null {
  const ip = partial.ip.trim();
  if (!ip) return null;
  const countryCode = partial.countryCode.trim().toUpperCase().slice(0, 2);
  let latitude = partial.latitude;
  let longitude = partial.longitude;
  if (
    latitude === null ||
    longitude === null ||
    !Number.isFinite(latitude) ||
    !Number.isFinite(longitude) ||
    latitude < -90 ||
    latitude > 90 ||
    longitude < -180 ||
    longitude > 180
  ) {
    const fallback = COUNTRY_CENTROIDS[countryCode];
    if (fallback) {
      latitude = fallback[0];
      longitude = fallback[1];
    } else {
      latitude = null;
      longitude = null;
    }
  }
  return {
    ...partial,
    ip,
    countryCode,
    latitude,
    longitude,
    updatedAt: Date.now(),
  };
}

export function parseIpSbResponse(raw: string, viaProxy: boolean): OutboundIpInfo | null {
  try {
    const data = JSON.parse(raw) as Record<string, unknown>;
    return finalizeInfo({
      ip: asStr(data.ip),
      countryCode: asStr(data.country_code),
      country: asStr(data.country),
      region: asStr(data.region),
      city: asStr(data.city),
      isp: asStr(data.isp) || asStr(data.organization) || asStr(data.asn_organization),
      asn: asAsn(data.asn),
      latitude: asCoord(data.latitude),
      longitude: asCoord(data.longitude),
      source: "ip.sb",
      viaProxy,
    });
  } catch {
    return null;
  }
}

export function parseIpWhoisResponse(raw: string, viaProxy: boolean): OutboundIpInfo | null {
  try {
    const data = JSON.parse(raw) as Record<string, unknown>;
    if (data.success === false) return null;
    const conn =
      data.connection && typeof data.connection === "object"
        ? (data.connection as Record<string, unknown>)
        : {};
    return finalizeInfo({
      ip: asStr(data.ip),
      countryCode: asStr(data.country_code),
      country: asStr(data.country),
      region: asStr(data.region),
      city: asStr(data.city),
      isp: asStr(conn.isp) || asStr(conn.org),
      asn: asAsn(conn.asn),
      latitude: asCoord(data.latitude),
      longitude: asCoord(data.longitude),
      source: "ipwho.is",
      viaProxy,
    });
  } catch {
    return null;
  }
}

export function parseIpInfoResponse(raw: string, viaProxy: boolean): OutboundIpInfo | null {
  try {
    const data = JSON.parse(raw) as Record<string, unknown>;
    const cc = asStr(data.country).toUpperCase();
    const orgRaw = asStr(data.org);
    let asn: number | null = null;
    let isp = orgRaw;
    const orgMatch = orgRaw.match(/^AS(\d+)\s+(.*)$/i);
    if (orgMatch) {
      asn = asAsn(orgMatch[1]);
      isp = orgMatch[2]!.trim();
    }
    let latitude: number | null = null;
    let longitude: number | null = null;
    const loc = asStr(data.loc);
    if (loc.includes(",")) {
      const [latStr, lonStr] = loc.split(",");
      latitude = asCoord(latStr);
      longitude = asCoord(lonStr);
    }
    return finalizeInfo({
      ip: asStr(data.ip),
      countryCode: cc,
      country: cc,
      region: asStr(data.region),
      city: asStr(data.city),
      isp,
      asn,
      latitude,
      longitude,
      source: "ipinfo.io",
      viaProxy,
    });
  } catch {
    return null;
  }
}

export function parseMyIpLaResponse(raw: string, viaProxy: boolean): OutboundIpInfo | null {
  try {
    const data = JSON.parse(raw) as Record<string, unknown>;
    const loc =
      data.location && typeof data.location === "object"
        ? (data.location as Record<string, unknown>)
        : {};
    return finalizeInfo({
      ip: asStr(data.ip),
      countryCode: asStr(loc.country_code),
      country: asStr(loc.country_name),
      region: asStr(loc.province),
      city: asStr(loc.city),
      isp: "",
      asn: null,
      latitude: asCoord(loc.latitude),
      longitude: asCoord(loc.longitude),
      source: "myip.la",
      viaProxy,
    });
  } catch {
    return null;
  }
}

interface OutboundIpProvider {
  name: string;
  url: string;
  parse: (raw: string, viaProxy: boolean) => OutboundIpInfo | null;
}

const PROVIDERS: OutboundIpProvider[] = [
  { name: "ip.sb", url: "https://api.ip.sb/geoip", parse: parseIpSbResponse },
  { name: "ipwho.is", url: "https://ipwho.is/", parse: parseIpWhoisResponse },
  { name: "ipinfo.io", url: "https://ipinfo.io/json", parse: parseIpInfoResponse },
  { name: "myip.la", url: "https://api.myip.la/en?json", parse: parseMyIpLaResponse },
];

export async function fetchOutboundIp(
  adapter: ProxyCoreAdapter,
  proxyPort?: number,
  timeoutMs = 4500,
): Promise<OutboundIpInfo> {
  const viaProxy = Boolean(proxyPort && proxyPort > 0);
  let lastError = "No GeoIP provider succeeded";
  for (const provider of PROVIDERS) {
    try {
      const raw = await adapter.fetchUrlText(provider.url, proxyPort, timeoutMs, "MioProxy/1.0");
      const parsed = provider.parse(raw, viaProxy);
      if (parsed) return parsed;
      lastError = `${provider.name}: invalid response`;
    } catch (err) {
      lastError = `${provider.name}: ${err instanceof Error ? err.message : String(err)}`;
    }
  }
  throw new Error(lastError);
}

export function formatOutboundLocation(
  info: OutboundIpInfo,
  masked: boolean,
  lang: LanguageCode = "zh-CN",
): string {
  if (masked) return "••• · •••";
  const parts: string[] = [];
  const country = localizeCountry(lang, info.countryCode, info.country).trim();
  const detailRaw = info.city.trim() || info.region.trim();
  const detail = localizeCity(lang, detailRaw).trim();
  if (country) parts.push(country);
  if (
    detail &&
    detail.toLowerCase() !== country.toLowerCase() &&
    !country.toLowerCase().endsWith(detail.toLowerCase())
  ) {
    parts.push(detail);
  }
  return parts.join(" · ") || info.countryCode || "—";
}

export function formatOutboundPinLabel(
  info: OutboundIpInfo,
  masked: boolean,
  lang: LanguageCode = "zh-CN",
): string {
  if (masked) return "";
  const rawCity = info.city.trim() || info.region.trim();
  if (rawCity) return localizeCity(lang, rawCity);
  return localizeCountry(lang, info.countryCode, info.country);
}

export function formatOutboundAsnIsp(info: OutboundIpInfo, masked: boolean): string {
  if (masked) return "AS•••• · ••••••";
  const asnPrefix = info.asn ? `AS${info.asn}` : "";
  const isp = info.isp.trim();
  if (asnPrefix && isp) {
    if (isp.toUpperCase().startsWith(asnPrefix.toUpperCase())) return isp;
    return `${asnPrefix} · ${isp}`;
  }
  return asnPrefix || isp || "—";
}

export function formatCoordinates(
  lat: number | null,
  lon: number | null,
  masked: boolean,
): string {
  if (lat === null || lon === null || !Number.isFinite(lat) || !Number.isFinite(lon)) {
    return "";
  }
  if (masked) return "••.••°, •••.••°";
  const ns = lat >= 0 ? "N" : "S";
  const ew = lon >= 0 ? "E" : "W";
  return `${Math.abs(lat).toFixed(2)}°${ns}, ${Math.abs(lon).toFixed(2)}°${ew}`;
}
