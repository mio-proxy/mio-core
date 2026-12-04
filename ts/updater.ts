import { promptForUpdate, shellInfo } from "nsh/updater";

export interface AppShellMetadata {
  version: string;
  build: number | null;
  nshVersion: string;
}

export function getAppShellMetadata(fallbackVersion = "1.0.0"): AppShellMetadata {
  try {
    const info = shellInfo();
    return {
      version: info.version || fallbackVersion,
      build: info.build ?? null,
      nshVersion: info.nshVersion || "",
    };
  } catch {
    return {
      version: fallbackVersion,
      build: null,
      nshVersion: "",
    };
  }
}

export async function runNativeUpdaterPrompt(options: {
  quiet: boolean;
  locale: string;
}): Promise<void> {
  await promptForUpdate({
    quiet: options.quiet,
    locale: options.locale,
  });
}
