import { Clipboard, signal } from "nsh";
import type {
  AgentApiActionResult,
  AgentApiAdapter,
  AgentApiStatus,
  ApiHistoryEntry,
} from "./types";
import {
  activeTab,
  addToast,
  allRuleTemplates,
  connections,
  getAgentApiAdapter,
  getAppBrand,
  groups,
  kernelInfo,
  logs,
  overrides,
  preferences,
  profiles,
  selectedProfile,
  serviceStatus,
  settingsActiveTab,
  t,
  updatePreferences,
  uptimeSeconds,
  windowVisible,
} from "./store";
import {
  CapabilityError,
  type JsonObj,
  type PreflightDraft,
  sanitizePreferencesForAi,
} from "./agentApi/helpers";
import { dispatchSystemTool, preflightSystemTool } from "./agentApi/systemHandlers";
import { dispatchProfileTool, preflightProfileTool } from "./agentApi/profileHandlers";
import {
  dispatchRulesAndOverridesTool,
  preflightRulesAndOverridesTool,
} from "./agentApi/rulesAndOverridesHandlers";
import { dispatchProxyGroupTool, preflightProxyGroupTool } from "./agentApi/proxyGroupHandlers";

function emptyStatus(): AgentApiStatus {
  return {
    service: "",
    enabled: false,
    running: false,
    boundPort: 0,
    portRange: "",
    baseUrl: "",
    instanceId: "",
    skillInstalled: false,
    skillCurrent: false,
    skillManaged: false,
    skillState: "not_installed",
    skillMessage: "",
    skillDir: "",
    skillPath: "",
    skillTargets: [],
    historyCount: 0,
    historySeq: 0,
    lastError: null,
  };
}

export const agentApiStatus = signal<AgentApiStatus>(emptyStatus());
export const agentApiHistory = signal<ApiHistoryEntry[]>([]);

let lastHistorySeq = 0;
let bridgeRunning = false;
let bridgeLoopToken = 0;

function requireAgentApi(): AgentApiAdapter | null {
  return getAgentApiAdapter();
}

function syncStatus(st: AgentApiStatus): void {
  agentApiStatus.set(st);
  if (st.historySeq !== lastHistorySeq) {
    lastHistorySeq = st.historySeq;
    const api = requireAgentApi();
    if (api) {
      agentApiHistory.set(api.getHistory());
    }
  }
}

export function refreshAgentApiStatus(): AgentApiStatus {
  const api = requireAgentApi();
  if (!api) return agentApiStatus();
  const st = api.getStatus();
  syncStatus(st);
  return st;
}

export function refreshAgentApiHistory(): ApiHistoryEntry[] {
  const api = requireAgentApi();
  if (!api) return [];
  const st = api.getStatus();
  lastHistorySeq = st.historySeq;
  agentApiStatus.set(st);
  const items = api.getHistory();
  agentApiHistory.set(items);
  return items;
}

function ensureDispatchLoop(): void {
  if (bridgeRunning) return;
  bridgeRunning = true;
  const myToken = ++bridgeLoopToken;

  void (async () => {
    while (bridgeRunning && bridgeLoopToken === myToken) {
      const currentApi = requireAgentApi();
      if (!currentApi) break;
      try {
        const req = await currentApi.nextRequest();
        if (!bridgeRunning || bridgeLoopToken !== myToken) break;
        if (!req) continue;

        let parsedArgs: JsonObj = {};
        try {
          const parsed = JSON.parse(req.argsJson || "{}") as unknown;
          if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
            parsedArgs = parsed as JsonObj;
          }
        } catch (err) {
          currentApi.respond(
            req.id,
            false,
            400,
            "invalid_json",
            `Invalid arguments JSON: ${String(err)}`,
          );
          setTimeout(refreshAgentApiHistory, 25);
          continue;
        }

        try {
          const result =
            req.tool === "__scope"
              ? buildScopeSnapshot()
              : req.mode === "dryRun"
                ? preflightCapability(req.tool, parsedArgs)
                : await dispatchTool(req.tool, parsedArgs);
          currentApi.respond(req.id, true, 200, "", JSON.stringify(result));
        } catch (err) {
          if (err instanceof CapabilityError) {
            currentApi.respond(req.id, false, err.statusCode, err.code, err.message);
          } else {
            const msg = err instanceof Error ? err.message : String(err);
            const isNotFound = msg.toLowerCase().includes("not found");
            currentApi.respond(
              req.id,
              false,
              isNotFound ? 404 : 400,
              isNotFound ? "resource_not_found" : "operation_failed",
              msg,
            );
          }
        }
        setTimeout(refreshAgentApiHistory, 25);
      } catch {
        // Keep bridge resilient across transient errors
      }
    }
  })();
}

function haltDispatchLoop(): void {
  bridgeRunning = false;
  bridgeLoopToken++;
}

export function setAgentApiEnabled(enabled: boolean): AgentApiActionResult | null {
  const api = requireAgentApi();
  if (!api) return null;
  const res = api.setEnabled(enabled, false);
  syncStatus(res.status);
  if (res.status.running) {
    ensureDispatchLoop();
  } else {
    haltDispatchLoop();
  }
  void updatePreferences({ agentApiEnabled: res.status.enabled });
  addToast(
    res.ok ? (enabled ? "success" : "info") : "error",
    res.ok ? (enabled ? t("aiApiEnabledToast") : t("aiApiDisabledToast")) : t("aiApiToggleFailToast"),
    res.message,
  );
  return res;
}

export function clearAgentApiHistory(): void {
  const api = requireAgentApi();
  if (!api) return;
  const st = api.clearHistory();
  lastHistorySeq = st.historySeq;
  agentApiStatus.set(st);
  agentApiHistory.set([]);
  addToast("info", t("aiHistoryClearedToast"));
}

export function installAgentSkillTarget(
  targetId: string,
  label?: string,
): AgentApiActionResult | null {
  const api = requireAgentApi();
  if (!api) return null;
  const res = api.installSkillTarget(targetId);
  syncStatus(res.status);
  addToast(
    res.ok ? "success" : "error",
    res.ok
      ? t("aiSkillInstallOkToast", { label: label ?? targetId })
      : t("aiSkillInstallFailToast", { label: label ?? targetId }),
    res.message,
  );
  return res;
}

export function uninstallAgentSkillTarget(
  targetId: string,
  label?: string,
): AgentApiActionResult | null {
  const api = requireAgentApi();
  if (!api) return null;
  const res = api.uninstallSkillTarget(targetId);
  syncStatus(res.status);
  addToast(
    res.ok ? "info" : "error",
    res.ok
      ? t("aiSkillUninstallOkToast", { label: label ?? targetId })
      : t("aiSkillUninstallFailToast", { label: label ?? targetId }),
    res.message,
  );
  return res;
}

export function installAgentSkillToCustomDir(baseDir: string): AgentApiActionResult | null {
  const api = requireAgentApi();
  if (!api) return null;
  const res = api.installSkillCustomDir(baseDir);
  syncStatus(res.status);
  addToast(
    res.ok ? "success" : "error",
    res.ok ? t("aiSkillCustomOkToast") : t("aiSkillCustomFailToast"),
    res.message,
  );
  return res;
}

export function openAgentSkillDir(dirPath: string): void {
  const api = requireAgentApi();
  if (!api) return;
  const res = api.openSkillDir(dirPath);
  if (!res.ok) {
    addToast("warning", t("aiSkillOpenFailToast"), res.message);
  }
}

export async function copyAgentSkillMarkdown(): Promise<void> {
  const api = requireAgentApi();
  if (!api) return;
  await Clipboard.writeText(api.renderSkill());
  addToast("success", t("aiSkillCopiedToast"));
}

export async function copyAgentBaseUrl(): Promise<void> {
  const st = agentApiStatus();
  if (!st.baseUrl) return;
  await Clipboard.writeText(st.baseUrl);
  addToast(
    "success",
    st.running ? `${t("aiUrlCopiedToast")} ${st.baseUrl}` : t("aiUrlCopiedStoppedToast"),
  );
}

function buildScopeSnapshot(): Record<string, unknown> {
  const api = requireAgentApi();
  const st = api ? api.getStatus() : agentApiStatus();
  const prefs = preferences();
  const sel = selectedProfile();
  const k = kernelInfo();
  const profList = profiles();
  const ovList = overrides();
  const grpList = groups();

  return {
    service: st.service,
    appName: getAppBrand().appName,
    configFormat: getAppBrand().configFormat,
    instance_id: st.instanceId,
    base_url: st.baseUrl,
    port_range: st.portRange,
    active_tab: activeTab(),
    settings_tab: settingsActiveTab(),
    window_visible: windowVisible(),
    service_status: serviceStatus(),
    uptime_seconds: uptimeSeconds(),
    outbound_mode: prefs.outboundMode,
    system_proxy_enabled: prefs.systemProxyEnabled,
    tun_enabled: prefs.tunEnabled,
    kernel: {
      type: prefs.kernelType,
      installed: k.installed,
      version: k.version,
      supported: k.supported,
    },
    selected_profile: sel ? { id: sel.id, name: sel.name, type: sel.type } : null,
    counts: {
      profiles: profList.length,
      overrides: ovList.length,
      global_custom_rules: prefs.customRules.length,
      rule_templates: allRuleTemplates().length,
      groups: grpList.length,
      connections: connections().length,
      logs: logs().length,
    },
    profiles: profList.map((p) => ({
      id: p.id,
      name: p.name,
      type: p.type,
      selected: p.id === prefs.selectedProfileId,
      customRulesCount: p.customRules?.length ?? 0,
      overrideIds: p.overrideIds ?? [],
    })),
    overrides: ovList.map((o) => ({
      id: o.id,
      name: o.name,
      kind: o.kind,
      scope: o.scope,
      sourceType: o.sourceType,
      enabled: o.enabled,
    })),
    groups: grpList.map((g) => ({
      name: g.name,
      type: g.type,
      now: g.now,
      selectable: g.selectable,
      nodeCount: g.nodes.length,
    })),
    dns_override: prefs.dnsOverride,
    preferences: sanitizePreferencesForAi(prefs as unknown as Record<string, unknown>),
  };
}

function preflightCapability(tool: string, args: JsonObj) {
  const ctx: PreflightDraft = {
    mutating: false,
    dangerous: false,
    wouldChange: [],
    warnings: [],
  };
  const handled =
    preflightSystemTool(tool, args, ctx) ||
    preflightProfileTool(tool, args, ctx) ||
    preflightRulesAndOverridesTool(tool, args, ctx) ||
    preflightProxyGroupTool(tool, args, ctx);
  if (!handled) {
    throw new CapabilityError(404, "capability_not_found", `Unknown capability "${tool}"`);
  }
  return {
    valid: true,
    capability: tool,
    validation_level: "local_preconditions",
    execution_guaranteed: false,
    mutating: ctx.mutating,
    dangerous: ctx.dangerous,
    would_change: ctx.wouldChange,
    warnings: ctx.warnings,
  };
}

async function dispatchTool(tool: string, args: JsonObj): Promise<unknown> {
  const sys = await dispatchSystemTool(tool, args);
  if (sys.handled) return sys.value;
  const prof = await dispatchProfileTool(tool, args);
  if (prof.handled) return prof.value;
  const ro = await dispatchRulesAndOverridesTool(tool, args);
  if (ro.handled) return ro.value;
  const pg = await dispatchProxyGroupTool(tool, args);
  if (pg.handled) return pg.value;
  throw new CapabilityError(
    404,
    "capability_not_found",
    `Unknown capability "${tool}"; call GET /api/ai/capabilities first`,
  );
}

export function startAgentApiBridge(dataDir?: string, options?: { autoStartPersisted?: boolean }): void {
  const api = requireAgentApi();
  if (!api) return;

  if (dataDir) {
    api.setDataDir(dataDir);
  }

  const initial = api.getStatus();
  const shouldAutoStart =
    options?.autoStartPersisted !== false && Boolean(preferences().agentApiEnabled);
  if (shouldAutoStart && !initial.running) {
    const res = api.setEnabled(true, false);
    syncStatus(res.status);
  } else {
    syncStatus(initial);
  }

  for (const target of agentApiStatus().skillTargets) {
    if (target.managed && target.installed && target.state === "outdated") {
      try {
        const upg = api.installSkillTarget(target.id);
        if (upg.ok) syncStatus(upg.status);
      } catch {
        // Ignore silent startup skill upgrade failures
      }
    }
  }

  if (!agentApiStatus().running) return;
  ensureDispatchLoop();
}

export function stopAgentApiBridge(): void {
  haltDispatchLoop();
  const api = requireAgentApi();
  if (api) {
    try {
      const res = api.setEnabled(false, false);
      syncStatus(res.status);
    } catch {
      // Ignore shutdown errors
    }
  }
}
