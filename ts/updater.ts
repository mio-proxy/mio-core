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

export type { AppUpdate, RunningPackage, UpdateProgress };

export type AppUpdateStatus =
  | "idle"
  | "checking"
  | "available"
  | "upToDate"
  | "downloading"
  | "ready"
  | "error";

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
  { label: "ghfast.top", prefix: "https://ghfast.top/" },
];

export function buildAppUpdateManifestCandidates(
  githubUrl: string,
  preferredMirror: string,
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

  const rawMirror = preferredMirror.trim();
  const normalizedMirror = rawMirror ? `${rawMirror.replace(/\/+$/, "")}/` : "";

  if (!normalizedMirror) {
    pushUnique(direct);
    for (const m of BUILTIN_APP_MIRRORS) {
      pushUnique({ label: m.label, url: `${m.prefix}${officialUrl}` });
    }
    return out;
  }

  const preset = BUILTIN_APP_MIRRORS.find(
    (m) => m.prefix.toLowerCase() === normalizedMirror.toLowerCase(),
  );
  const label = preset ? preset.label : normalizedMirror.replace(/^https?:\/\//i, "").replace(/\/.*$/, "");
  pushUnique({ label, url: `${normalizedMirror}${officialUrl}` });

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

export async function checkAppUpdateWithMirrors(options: {
  githubUrl: string;
  preferredMirror: string;
  directLabel: string;
  locale: string;
}): Promise<{ update: AppUpdate | null; sourceLabel: string }> {
  const candidates = buildAppUpdateManifestCandidates(
    options.githubUrl,
    options.preferredMirror,
    options.directLabel,
  );
  let lastErr: unknown = null;
  for (const cand of candidates) {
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
