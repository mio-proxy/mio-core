import type { OverrideItem, ProfileItem } from "../types";
import { overrides, profiles, selectedProfile } from "../store";

export type JsonObj = Record<string, unknown>;

export interface PreflightDraft {
  mutating: boolean;
  dangerous: boolean;
  wouldChange: string[];
  warnings: string[];
}

export interface HandlerResult {
  handled: boolean;
  value?: unknown;
}

export class CapabilityError extends Error {
  statusCode: number;
  code: string;

  constructor(statusCode: number, code: string, message: string) {
    super(message);
    this.statusCode = statusCode;
    this.code = code;
  }
}

export function reqString(args: JsonObj, key: string, label?: string): string {
  const val = args[key];
  if (typeof val !== "string" || val.trim().length === 0) {
    throw new CapabilityError(
      400,
      "validation_error",
      `Expected non-empty string parameter "${label ?? key}"`,
    );
  }
  return val.trim();
}

export function optString(args: JsonObj, key: string): string | undefined {
  const val = args[key];
  return typeof val === "string" ? val : undefined;
}

export function optTrimmedString(args: JsonObj, key: string): string | undefined {
  const val = args[key];
  if (typeof val !== "string") return undefined;
  const trimmed = val.trim();
  return trimmed.length > 0 ? trimmed : undefined;
}

export function optBool(args: JsonObj, key: string): boolean | undefined {
  const val = args[key];
  return typeof val === "boolean" ? val : undefined;
}

export function optNumber(args: JsonObj, key: string): number | undefined {
  const val = args[key];
  if (typeof val === "number" && Number.isFinite(val)) return val;
  return undefined;
}

export function optStringArray(args: JsonObj, key: string): string[] | undefined {
  const val = args[key];
  if (!Array.isArray(val)) return undefined;
  return val
    .filter((item): item is string => typeof item === "string")
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
}

export function resolveProfile(
  args: JsonObj,
  options?: { allowSelectedFallback?: boolean },
): ProfileItem {
  const id = optTrimmedString(args, "profile_id");
  const name = optTrimmedString(args, "profile_name");
  const list = profiles();
  if (id) {
    const found = list.find((p) => p.id === id);
    if (!found) {
      throw new CapabilityError(404, "resource_not_found", `Profile not found: profile_id="${id}"`);
    }
    return found;
  }
  if (name) {
    const lower = name.toLowerCase();
    const found =
      list.find((p) => p.name === name) ??
      list.find((p) => p.name.toLowerCase() === lower);
    if (!found) {
      throw new CapabilityError(404, "resource_not_found", `Profile not found: profile_name="${name}"`);
    }
    return found;
  }
  if (options?.allowSelectedFallback !== false) {
    const sel = selectedProfile();
    if (sel) return sel;
  }
  throw new CapabilityError(404, "resource_not_found", "Profile not found, and no active profile is selected");
}

export function resolveOverride(args: JsonObj): OverrideItem {
  const id = optTrimmedString(args, "override_id") ?? optTrimmedString(args, "id");
  const name = optTrimmedString(args, "override_name") ?? optTrimmedString(args, "name");
  const list = overrides();
  if (id) {
    const found = list.find((o) => o.id === id);
    if (!found) {
      throw new CapabilityError(404, "resource_not_found", `Override not found: override_id="${id}"`);
    }
    return found;
  }
  if (name) {
    const lower = name.toLowerCase();
    const found =
      list.find((o) => o.name === name) ??
      list.find((o) => o.name.toLowerCase() === lower);
    if (!found) {
      throw new CapabilityError(404, "resource_not_found", `Override not found: override_name="${name}"`);
    }
    return found;
  }
  throw new CapabilityError(400, "validation_error", "override_id or override_name is required");
}

export function sanitizePreferencesForAi(prefs: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(prefs)) {
    if (k === "lastApiSecretProtected") continue;
    out[k] = v;
  }
  return out;
}
