import type { ConnectivityResult, ProxyCoreAdapter } from "./types";

export const DEFAULT_CONNECTIVITY_TARGETS: ConnectivityResult[] = [
  { id: "apple", labelKey: "connApple", url: "https://captive.apple.com/hotspot-detect.html", latencyMs: null, testing: false },
  { id: "google", labelKey: "connGoogle", url: "https://www.gstatic.com/generate_204", latencyMs: null, testing: false },
  { id: "cloudflare", labelKey: "connCloudflare", url: "https://cp.cloudflare.com/generate_204", latencyMs: null, testing: false },
  { id: "github", labelKey: "connGitHub", url: "https://github.com/favicon.ico", latencyMs: null, testing: false },
];

export async function probeAllTargets(
  adapter: ProxyCoreAdapter,
  targets: ConnectivityResult[],
  proxyPort?: number,
  timeoutMs = 4500,
): Promise<Map<string, number | null>> {
  const payload = targets.map((t) => ({ id: t.id, url: t.url }));
  const results = await adapter.probeConnectivity(payload, proxyPort, timeoutMs);
  const map = new Map<string, number | null>();
  for (const item of results) {
    map.set(item.id, item.latencyMs);
  }
  return map;
}
