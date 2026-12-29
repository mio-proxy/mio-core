import type { ConvertRuleMode, ProfileConvertConfig } from "../types";
import { parseExternalImportInput } from "../importLink";
import {
  copyProfileAsLocal,
  deleteProfile,
  fetchAndPrepareSubscription,
  preferences,
  prepareLocalProfileContent,
  previewRuntimeConfig,
  profiles,
  readProfileContent,
  recordProfileSubscriptionMeta,
  saveProfile,
  selectProfile,
  subscriptionMetaMap,
  syncRemoteProfile,
  validateProfileContent,
} from "../store";
import {
  CapabilityError,
  type HandlerResult,
  type JsonObj,
  type PreflightDraft,
  optBool,
  optNumber,
  optString,
  optTrimmedString,
  reqString,
  resolveProfile,
} from "./helpers";

function parseConvertConfigArg(
  raw: unknown,
  existing?: ProfileConvertConfig,
): ProfileConvertConfig | undefined {
  if (raw === undefined || raw === null) return undefined;
  if (typeof raw !== "object" || Array.isArray(raw)) {
    throw new CapabilityError(400, "validation_error", "convert_config must be an object");
  }
  const obj = raw as JsonObj;
  let ruleMode: ConvertRuleMode = existing?.ruleMode ?? "preserve";
  if (obj.ruleMode !== undefined) {
    if (typeof obj.ruleMode !== "string") {
      throw new CapabilityError(400, "validation_error", "convert_config.ruleMode must be a string");
    }
    const rm = obj.ruleMode.trim();
    if (rm === "overwrite" || rm === "template") {
      ruleMode = "overwrite";
    } else if (rm === "preserve") {
      ruleMode = "preserve";
    } else {
      throw new CapabilityError(
        400,
        "validation_error",
        `Unsupported convert_config.ruleMode: ${rm} (expected preserve | overwrite)`,
      );
    }
  }
  const templateId =
    obj.templateId === undefined
      ? existing?.templateId
      : typeof obj.templateId === "string" && obj.templateId.trim().length > 0
        ? obj.templateId.trim()
        : undefined;
  return {
    enabled: typeof obj.enabled === "boolean" ? obj.enabled : (existing?.enabled ?? true),
    ruleMode,
    ...(templateId ? { templateId } : {}),
    autoRegionGroups:
      typeof obj.autoRegionGroups === "boolean"
        ? obj.autoRegionGroups
        : (existing?.autoRegionGroups ?? true),
    filterInfoNodes:
      typeof obj.filterInfoNodes === "boolean"
        ? obj.filterInfoNodes
        : (existing?.filterInfoNodes ?? true),
  };
}

function validateImportRuleMode(raw: string | undefined): void {
  if (!raw) return;
  if (!["preserve", "overwrite", "template", "none", "noRule"].includes(raw)) {
    throw new CapabilityError(
      400,
      "validation_error",
      `Unsupported rule_mode: ${raw} (expected preserve | overwrite | none)`,
    );
  }
}

export function preflightProfileTool(tool: string, args: JsonObj, ctx: PreflightDraft): boolean {
  switch (tool) {
    case "list_profiles":
    case "get_profile":
    case "validate_profile":
    case "preview_runtime_config":
      return true;
    case "create_profile": {
      const name = reqString(args, "name");
      ctx.mutating = true;
      ctx.wouldChange.push(`create local profile "${name}"`);
      return true;
    }
    case "update_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      if (args.convert_config !== undefined) {
        parseConvertConfigArg(args.convert_config, target.convertConfig);
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`update profile "${target.name}" (${target.id})`);
      return true;
    }
    case "import_profile": {
      reqString(args, "input");
      validateImportRuleMode(optTrimmedString(args, "rule_mode"));
      ctx.mutating = true;
      ctx.wouldChange.push("import profile from subscription URL / link / raw config");
      return true;
    }
    case "select_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: false });
      ctx.mutating = true;
      ctx.wouldChange.push(`select profile "${target.name}" (${target.id})`);
      return true;
    }
    case "sync_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      if (target.type !== "remote") {
        ctx.warnings.push(`Profile "${target.name}" is local and cannot be synced remotely.`);
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`sync remote profile "${target.name}"`);
      return true;
    }
    case "duplicate_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      ctx.mutating = true;
      ctx.wouldChange.push(`duplicate profile "${target.name}" as local copy`);
      return true;
    }
    case "delete_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: false });
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push(`DELETE profile "${target.name}" (${target.id})`);
      return true;
    }
    default:
      return false;
  }
}

export async function dispatchProfileTool(tool: string, args: JsonObj): Promise<HandlerResult> {
  switch (tool) {
    case "list_profiles": {
      const selId = preferences().selectedProfileId;
      const metaMap = subscriptionMetaMap();
      return {
        handled: true,
        value: {
          selectedProfileId: selId,
          profiles: profiles().map((p) => ({
            id: p.id,
            name: p.name,
            type: p.type,
            selected: p.id === selId,
            url: p.url ?? null,
            autoUpdate: p.autoUpdate ?? false,
            autoUpdateIntervalMinutes: p.autoUpdateIntervalMinutes ?? null,
            customRulesCount: p.customRules?.length ?? 0,
            overrideIds: p.overrideIds ?? [],
            updatedAt: p.updatedAt,
            userinfo: metaMap[p.id] ?? null,
          })),
        },
      };
    }

    case "get_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      const content = await readProfileContent(target);
      return {
        handled: true,
        value: {
          profile: target,
          selected: preferences().selectedProfileId === target.id,
          userinfo: subscriptionMetaMap()[target.id] ?? null,
          content,
        },
      };
    }

    case "create_profile": {
      const name = reqString(args, "name");
      const content = optString(args, "content");
      const shouldSelect = optBool(args, "select") ?? true;
      const created = await saveProfile({
        name,
        type: "local",
        content,
      });
      if (shouldSelect) {
        await selectProfile(created.id);
      }
      return { handled: true, value: { profile: created, selected: shouldSelect } };
    }

    case "update_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      const nextUrl = optTrimmedString(args, "url");
      const nextType = nextUrl ? "remote" : target.type;
      const nextConvertConfig =
        args.convert_config !== undefined
          ? parseConvertConfigArg(args.convert_config, target.convertConfig)
          : target.convertConfig;
      const updated = await saveProfile({
        id: target.id,
        name: optTrimmedString(args, "name") ?? target.name,
        type: nextType,
        url: nextUrl ?? target.url,
        autoUpdate: optBool(args, "auto_update") ?? target.autoUpdate,
        autoUpdateIntervalMinutes:
          optNumber(args, "auto_update_interval_minutes") ?? target.autoUpdateIntervalMinutes,
        convertConfig: nextConvertConfig,
        content: optString(args, "content"),
      });
      return { handled: true, value: { profile: updated } };
    }

    case "import_profile": {
      const input = reqString(args, "input");
      const parsed = parseExternalImportInput(input);
      if (!parsed) {
        throw new CapabilityError(400, "validation_error", "Unrecognized import content");
      }

      const name = optTrimmedString(args, "name");
      const useProxy = optBool(args, "use_proxy") ?? preferences().useProxyForRemoteUpdates;
      const shouldSelect = optBool(args, "select") ?? true;
      const convertFlag = optBool(args, "convert");
      const rawRuleMode = optTrimmedString(args, "rule_mode");
      validateImportRuleMode(rawRuleMode);
      const templateId = optTrimmedString(args, "template_id");
      const autoRegionGroups = optBool(args, "auto_region_groups") ?? true;
      const filterInfoNodes = optBool(args, "filter_info_nodes") ?? true;
      const autoUpdate = optBool(args, "auto_update") ?? true;
      const autoUpdateIntervalMinutes = optNumber(args, "auto_update_interval_minutes");

      let explicitConvertConfig: ProfileConvertConfig | undefined;
      if (rawRuleMode === "overwrite" || rawRuleMode === "template" || Boolean(templateId)) {
        explicitConvertConfig = {
          enabled: convertFlag ?? true,
          ruleMode: "overwrite",
          ...(templateId ? { templateId } : {}),
          autoRegionGroups,
          filterInfoNodes,
        };
      } else if (rawRuleMode === "preserve" || convertFlag === true) {
        explicitConvertConfig = {
          enabled: true,
          ruleMode: "preserve",
          autoRegionGroups,
          filterInfoNodes,
        };
      } else if (rawRuleMode === "none" || rawRuleMode === "noRule" || convertFlag === false) {
        explicitConvertConfig = {
          enabled: false,
          ruleMode: "preserve",
          autoRegionGroups,
          filterInfoNodes,
        };
      }

      try {
        if (parsed.kind === "remoteUrl") {
          const fetched = await fetchAndPrepareSubscription(parsed.url, {
            useProxy,
            convertConfig: explicitConvertConfig,
          });
          const fallbackHost = (() => {
            try {
              return new URL(parsed.url).hostname;
            } catch {
              return "";
            }
          })();
          const finalName = name || parsed.name || fetched.suggestedName || fallbackHost || "Remote Profile";
          const created = await saveProfile({
            name: finalName,
            type: "remote",
            url: parsed.url,
            autoUpdate,
            autoUpdateIntervalMinutes:
              autoUpdateIntervalMinutes ??
              (fetched.userinfo?.updateIntervalHours
                ? Math.max(15, fetched.userinfo.updateIntervalHours * 60)
                : undefined),
            convertConfig: explicitConvertConfig?.enabled ? explicitConvertConfig : undefined,
            content: fetched.content,
          });
          if (fetched.userinfo) {
            await recordProfileSubscriptionMeta(created.id, fetched.userinfo);
          }
          if (shouldSelect) {
            await selectProfile(created.id);
          }
          return {
            handled: true,
            value: {
              profile: created,
              selected: shouldSelect,
              convertedSummary: fetched.convertedSummary ?? null,
            },
          };
        }

        let prepared: { content: string; convertedSummary?: string };
        try {
          prepared = await prepareLocalProfileContent(parsed.content, explicitConvertConfig);
        } catch (firstErr) {
          if (explicitConvertConfig === undefined) {
            prepared = await prepareLocalProfileContent(parsed.content, {
              enabled: true,
              ruleMode: "preserve",
              autoRegionGroups,
              filterInfoNodes,
            });
          } else {
            throw firstErr;
          }
        }
        const finalName = name || parsed.suggestedName || "Imported Profile";
        const created = await saveProfile({
          name: finalName,
          type: "local",
          content: prepared.content,
        });
        if (shouldSelect) {
          await selectProfile(created.id);
        }
        return {
          handled: true,
          value: {
            profile: created,
            selected: shouldSelect,
            convertedSummary: prepared.convertedSummary ?? null,
          },
        };
      } catch (err) {
        if (err instanceof CapabilityError) throw err;
        throw new CapabilityError(
          400,
          "import_failed",
          err instanceof Error ? err.message : String(err),
        );
      }
    }

    case "select_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: false });
      await selectProfile(target.id);
      return { handled: true, value: { selectedProfileId: preferences().selectedProfileId, profile: target } };
    }

    case "sync_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      if (target.type !== "remote") {
        throw new CapabilityError(400, "invalid_profile_type", `Profile "${target.name}" is not a remote subscription`);
      }
      await syncRemoteProfile(target.id);
      return { handled: true, value: { ok: true, profileId: target.id } };
    }

    case "duplicate_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      const copy = await copyProfileAsLocal(target);
      return { handled: true, value: { profile: copy } };
    }

    case "delete_profile": {
      const target = resolveProfile(args, { allowSelectedFallback: false });
      await deleteProfile(target.id);
      return { handled: true, value: { deletedId: target.id, remainingCount: profiles().length } };
    }

    case "validate_profile": {
      const rawContent = optString(args, "content");
      let content = rawContent;
      if (content === undefined) {
        const target = resolveProfile(args, { allowSelectedFallback: true });
        content = await readProfileContent(target);
      }
      const res = await validateProfileContent(content);
      return { handled: true, value: res };
    }

    case "preview_runtime_config": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      const preview = await previewRuntimeConfig(target);
      return { handled: true, value: preview };
    }

    default:
      return { handled: false };
  }
}
