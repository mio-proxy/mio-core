import zhCNPack from "./locales/zh-CN.json";
import enPack from "./locales/en.json";
import type { AppBrandConfig, LanguageCode } from "./types";

interface LocalePack {
  _meta: { code: string; name: string };
  strings: Record<string, string>;
  countries: Record<string, string>;
  cities: Record<string, string>;
}

const PACKS: Record<LanguageCode, LocalePack> = {
  "zh-CN": zhCNPack as LocalePack,
  en: enPack as LocalePack,
};

const CITY_LOOKUP: Record<LanguageCode, Map<string, string>> = {
  "zh-CN": buildLowerMap((zhCNPack as LocalePack).cities),
  en: buildLowerMap((enPack as LocalePack).cities),
};

function buildLowerMap(dict: Record<string, string>): Map<string, string> {
  const map = new Map<string, string>();
  for (const [k, v] of Object.entries(dict)) {
    map.set(k.toLowerCase(), v);
  }
  return map;
}

export type TranslationKey = keyof typeof enPack.strings;

export function getLocaleOptions(): Array<{ value: LanguageCode; label: string }> {
  return [
    { value: zhCNPack._meta.code as LanguageCode, label: zhCNPack._meta.name },
    { value: enPack._meta.code as LanguageCode, label: enPack._meta.name },
  ];
}

export function getRawString(lang: LanguageCode, key: TranslationKey): string {
  const pack = PACKS[lang] ?? PACKS["zh-CN"];
  return pack.strings[key] ?? PACKS.en.strings[key] ?? key;
}

export function localizeCountry(
  lang: LanguageCode,
  countryCode: string,
  fallbackName = "",
): string {
  const cc = countryCode.trim().toUpperCase().slice(0, 2);
  if (!cc) return fallbackName.trim();
  const pack = PACKS[lang] ?? PACKS["zh-CN"];
  return pack.countries[cc] ?? fallbackName.trim() ?? cc;
}

export function localizeCity(lang: LanguageCode, rawName: string): string {
  const trimmed = rawName.trim();
  if (!trimmed) return "";
  const map = CITY_LOOKUP[lang] ?? CITY_LOOKUP["zh-CN"];
  const lower = trimmed.toLowerCase();
  const direct = map.get(lower);
  if (direct) return direct;

  // Strip common GeoIP qualifiers (e.g. "Frankfurt am Main", "Ho Chi Minh City", "Tokyo, JP")
  const candidates = [
    trimmed.replace(/\s+am\s+Main$/i, ""),
    trimmed.replace(/\s+City$/i, ""),
    trimmed.replace(/\s+Prefecture$/i, ""),
    trimmed.replace(/\s+Special Administrative Region$/i, ""),
    trimmed.split(",")[0] ?? "",
  ];
  for (const cand of candidates) {
    const clean = cand.trim().toLowerCase();
    if (!clean || clean === lower) continue;
    const hit = map.get(clean);
    if (hit) return hit;
  }

  return trimmed;
}

export function translate(
  lang: LanguageCode,
  key: TranslationKey,
  brand: AppBrandConfig,
  vars?: Record<string, string>,
): string {
  const dict = (PACKS[lang] ?? PACKS["zh-CN"]).strings;
  const fallbackDict = PACKS["zh-CN"].strings;
  let text =
    key === "aboutSubtitle"
      ? (dict[brand.subtitleKey] ?? fallbackDict[brand.subtitleKey] ?? dict[key] ?? key)
      : (dict[key] ?? fallbackDict[key] ?? key);

  const merged: Record<string, string> = {
    appName: brand.appName,
    kernelName: brand.kernelName,
    kernelFamily: brand.kernelName,
    format: brand.configFormat.toUpperCase(),
    subtitleZh: dict[brand.subtitleKey] ?? fallbackDict[brand.subtitleKey] ?? "",
    subtitleEn: PACKS.en.strings[brand.subtitleKey] ?? "",
    ...vars,
  };
  for (const [k, v] of Object.entries(merged)) {
    text = text.replaceAll(`{${k}}`, v);
  }
  return text;
}
