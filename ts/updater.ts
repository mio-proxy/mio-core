import {
  checkForUpdate,
  downloadUpdate,
  installAndRestart,
  installOnQuit,
  runningPackage,
  shellInfo,
  type AppUpdate,
  type RunningPackage,
  type UpdateProgress,
} from "nsh/updater";
import type { DownloadMirrorMode } from "./types";

export type { AppUpdate, RunningPackage, UpdateProgress };

export type AppUpdateStatus =
  | "development"
  | "idle"
  | "checking"
  | "available"
  | "upToDate"
  | "downloading"
  | "ready"
  | "installing"
  | "error";

export const APP_UPDATE_AUTO_COOLDOWN_MS = 3_600_000;
export const APP_UPDATE_QUIET_RETRY_COOLDOWN_MS = 300_000;

export function shouldThrottleAutoUpdateCheck(
  lastCheckAtMs: number | null,
  nowMs = Date.now(),
  cooldownMs = APP_UPDATE_AUTO_COOLDOWN_MS,
): boolean {
  if (lastCheckAtMs === null || !Number.isFinite(lastCheckAtMs)) return false;
  return nowMs >= lastCheckAtMs && nowMs - lastCheckAtMs < cooldownMs;
}

export interface AppShellMetadata {
  version: string;
  build: number | null;
  nshVersion: string;
  hasPackagedShell: boolean;
}

export interface UpdateManifestCandidate {
  label: string;
  url: string;
}

const BUILTIN_APP_MIRRORS: Array<{ label: string; prefix: string }> = [
  { label: "gh-proxy.com", prefix: "https://gh-proxy.com/" },
  { label: "gh-proxy.org", prefix: "https://gh-proxy.org/" },
];

export function buildAppUpdateManifestCandidates(
  githubUrl: string,
  mode: DownloadMirrorMode,
  directLabel: string,
): UpdateManifestCandidate[] {
  const baseRepo = githubUrl.trim().replace(/\/+$/, "");
  const officialUrl = `${baseRepo}/releases/latest/download/latest.json`;
  const direct: UpdateManifestCandidate = { label: directLabel, url: officialUrl };

  const out: UpdateManifestCandidate[] = [];
  const seen = new Set<string>();
  const pushUnique = (item: UpdateManifestCandidate) => {
    if (!seen.has(item.url)) {
      seen.add(item.url);
      out.push(item);
    }
  };

  if (mode === 1) {
    pushUnique(direct);
    for (const m of BUILTIN_APP_MIRRORS) {
      pushUnique({ label: m.label, url: `${m.prefix}${officialUrl}` });
    }
    return out;
  }

  for (const m of BUILTIN_APP_MIRRORS) {
    pushUnique({ label: m.label, url: `${m.prefix}${officialUrl}` });
  }
  pushUnique(direct);
  return out;
}

export function getAppShellMetadata(fallbackVersion = "1.0.0"): AppShellMetadata {
  try {
    const info = shellInfo();
    return {
      version: info.version || fallbackVersion,
      build: info.build ?? null,
      nshVersion: info.nshVersion || "",
      hasPackagedShell: Boolean(info.version),
    };
  } catch {
    return {
      version: fallbackVersion,
      build: null,
      nshVersion: "",
      hasPackagedShell: false,
    };
  }
}

export function getRunningAppPackage(): RunningPackage | null {
  try {
    return runningPackage();
  } catch {
    return null;
  }
}

export function isAppUpdateAbortError(err: unknown, signal?: AbortSignal | null): boolean {
  return Boolean(
    signal?.aborted ||
      (err instanceof Error && (err.name === "AbortError" || (err as { code?: string }).code === "ABORT_ERR")),
  );
}

function makeAbortError(): Error {
  const err = new Error("aborted");
  err.name = "AbortError";
  (err as { code?: string }).code = "ABORT_ERR";
  return err;
}

export async function checkAppUpdateWithMirrors(options: {
  githubUrl: string;
  mirrorMode: DownloadMirrorMode;
  directLabel: string;
  locale: string;
  onSourceAttempt?: (label: string) => void;
}): Promise<{ update: AppUpdate | null; sourceLabel: string }> {
  const candidates = buildAppUpdateManifestCandidates(
    options.githubUrl,
    options.mirrorMode,
    options.directLabel,
  );
  let lastErr: unknown = null;
  for (const cand of candidates) {
    options.onSourceAttempt?.(cand.label);
    try {
      const update = await checkForUpdate({
        url: cand.url,
        locale: options.locale,
      });
      return { update, sourceLabel: cand.label };
    } catch (err) {
      lastErr = `${cand.label}: ${err instanceof Error ? err.message : String(err)}`;
    }
  }
  throw new Error(typeof lastErr === "string" ? lastErr : "Failed checking app updates");
}

export async function downloadAppUpdateWithMirrors(options: {
  githubUrl: string;
  mirrorMode: DownloadMirrorMode;
  directLabel: string;
  locale: string;
  expectedVersion: string;
  boundSourceLabel?: string | null;
  onSourceChange?: (label: string) => void;
  onProgress?: (progress: UpdateProgress) => void;
  signal?: AbortSignal | null;
}): Promise<{ sourceLabel: string }> {
  const candidates = buildAppUpdateManifestCandidates(
    options.githubUrl,
    options.mirrorMode,
    options.directLabel,
  );
  let boundLabel = options.boundSourceLabel ?? null;
  let lastErr: unknown = null;

  for (let i = 0; i < candidates.length; i++) {
    const cand = candidates[i]!;
    if (options.signal?.aborted) {
      throw makeAbortError();
    }
    options.onSourceChange?.(cand.label);
    options.onProgress?.({ received: 0, total: null });

    const useBound = boundLabel !== null && cand.label === boundLabel;
    boundLabel = null;
    if (!useBound) {
      try {
        const rechecked = await checkForUpdate({
          url: cand.url,
          locale: options.locale,
        });
        if (options.signal?.aborted) {
          throw makeAbortError();
        }
        if (!rechecked || !rechecked.canInstall || rechecked.version !== options.expectedVersion) {
          lastErr = `${cand.label}: Release changed`;
          continue;
        }
      } catch (err) {
        if (isAppUpdateAbortError(err, options.signal)) {
          throw err;
        }
        lastErr = `${cand.label}: ${err instanceof Error ? err.message : String(err)}`;
        continue;
      }
    }

    if (options.signal?.aborted) {
      throw makeAbortError();
    }

    let knownTotal: number | null = null;
    try {
      await downloadUpdate(
        (progress) => {
          if (options.signal?.aborted) return;
          if (typeof progress.total === "number" && progress.total > 0) {
            knownTotal = progress.total;
          }
          options.onProgress?.({
            received: progress.received,
            total: knownTotal ?? progress.total ?? null,
          });
        },
        options.signal ? { signal: options.signal } : null,
      );
      if (options.signal?.aborted) {
        throw makeAbortError();
      }
      return { sourceLabel: cand.label };
    } catch (err) {
      if (isAppUpdateAbortError(err, options.signal)) {
        throw err;
      }
      lastErr = `${cand.label}: ${err instanceof Error ? err.message : String(err)}`;
    }
  }

  throw new Error(typeof lastErr === "string" ? lastErr : "Failed downloading update");
}

export async function downloadAppUpdate(
  onProgress?: (progress: UpdateProgress) => void,
  signal?: AbortSignal | null,
): Promise<void> {
  await downloadUpdate(onProgress ?? null, signal ? { signal } : null);
}

export async function installAppUpdateAndRestart(): Promise<void> {
  await installAndRestart();
}

export async function installAppUpdateOnQuit(): Promise<void> {
  await installOnQuit();
}
