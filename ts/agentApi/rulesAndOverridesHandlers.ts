import type {
  CustomRuleMatchType,
  CustomRulePosition,
  DnsOverrideConfig,
  DnsOverrideMode,
  OverrideKind,
  OverrideScope,
  OverrideSourceType,
  RuleTemplateGroupItem,
  RuleTemplateSetItem,
} from "../types";
import {
  addCustomRule,
  allRuleTemplates,
  deleteCustomRule,
  deleteCustomRuleTemplate,
  deleteOverrideItem,
  duplicateRuleTemplate,
  moveOverrideItem,
  overrides,
  preferences,
  readOverrideContent,
  resetRuntimeOverrides,
  saveCustomRuleTemplate,
  saveOverrideItem,
  setProfileOverrides,
  syncRemoteOverride,
  toggleCustomRule,
  toggleOverrideItem,
  updateDnsOverride,
} from "../store";
import {
  CapabilityError,
  type HandlerResult,
  type JsonObj,
  type PreflightDraft,
  optBool,
  optString,
  optStringArray,
  optTrimmedString,
  reqString,
  resolveOverride,
  resolveProfile,
} from "./helpers";

const VALID_DNS_MODES = new Set<DnsOverrideMode>(["follow", "anti-leak", "custom"]);
const VALID_MATCH_TYPES = new Set<CustomRuleMatchType>([
  "domain",
  "domain-suffix",
  "domain-keyword",
  "ip-cidr",
  "process-name",
  "raw",
]);
const VALID_OVERRIDE_KINDS = new Set<OverrideKind>(["merge", "script"]);
const VALID_OVERRIDE_SCOPES = new Set<OverrideScope>(["global", "profile"]);
const VALID_OVERRIDE_SOURCES = new Set<OverrideSourceType>(["local", "remote"]);

function buildDnsPatch(args: JsonObj): Partial<DnsOverrideConfig> {
  const patch: Partial<DnsOverrideConfig> = {};
  const mode = optTrimmedString(args, "mode");
  if (mode !== undefined) {
    if (!VALID_DNS_MODES.has(mode as DnsOverrideMode)) {
      throw new CapabilityError(400, "validation_error", `Unsupported DNS mode: ${mode} (expected follow | anti-leak | custom)`);
    }
    patch.mode = mode as DnsOverrideMode;
  }
  const fakeIp = optBool(args, "fakeIp");
  if (fakeIp !== undefined) patch.fakeIp = fakeIp;
  const ipv6 = optBool(args, "ipv6");
  if (ipv6 !== undefined) patch.ipv6 = ipv6;
  const respectRules = optBool(args, "respectRules");
  if (respectRules !== undefined) patch.respectRules = respectRules;
  const domestic = optStringArray(args, "domesticServers");
  if (domestic !== undefined) patch.domesticServers = domestic;
  const overseas = optStringArray(args, "overseasServers");
  if (overseas !== undefined) patch.overseasServers = overseas;
  const filter = optStringArray(args, "fakeIpFilter");
  if (filter !== undefined) patch.fakeIpFilter = filter;
  return patch;
}

export function preflightRulesAndOverridesTool(
  tool: string,
  args: JsonObj,
  ctx: PreflightDraft,
): boolean {
  switch (tool) {
    case "get_dns_override":
    case "list_custom_rules":
    case "list_overrides":
    case "get_override":
    case "list_rule_templates":
      return true;
    case "update_dns_override": {
      const patch = buildDnsPatch(args);
      ctx.mutating = true;
      ctx.wouldChange.push(`update dnsOverride: ${Object.keys(patch).join(", ") || "(no-op)"}`);
      return true;
    }
    case "add_custom_rule": {
      const mt = reqString(args, "matchType") as CustomRuleMatchType;
      if (!VALID_MATCH_TYPES.has(mt)) {
        throw new CapabilityError(400, "validation_error", `Unsupported matchType: ${mt}`);
      }
      const val = reqString(args, "value");
      const target = reqString(args, "target");
      ctx.mutating = true;
      ctx.wouldChange.push(`add custom rule: ${mt},${val} -> ${target}`);
      return true;
    }
    case "toggle_custom_rule": {
      reqString(args, "rule_id");
      if (optBool(args, "enabled") === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`toggle rule ${args.rule_id} -> ${args.enabled}`);
      return true;
    }
    case "delete_custom_rule": {
      reqString(args, "rule_id");
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push(`DELETE custom rule ${args.rule_id}`);
      return true;
    }
    case "reset_runtime_overrides": {
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push("RESET runtime overrides and DNS override to defaults");
      return true;
    }
    case "save_override": {
      const name = reqString(args, "name");
      const kind = reqString(args, "kind") as OverrideKind;
      if (!VALID_OVERRIDE_KINDS.has(kind)) {
        throw new CapabilityError(400, "validation_error", `Unsupported override kind: ${kind} (expected merge | script)`);
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`save ${kind} override "${name}"`);
      return true;
    }
    case "toggle_override": {
      const ov = resolveOverride(args);
      if (optBool(args, "enabled") === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`toggle override "${ov.name}" -> ${args.enabled}`);
      return true;
    }
    case "move_override": {
      const ov = resolveOverride(args);
      const dir = reqString(args, "direction");
      if (dir !== "up" && dir !== "down") {
        throw new CapabilityError(400, "validation_error", "direction must be up or down");
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`move override "${ov.name}" ${dir}`);
      return true;
    }
    case "delete_override": {
      const ov = resolveOverride(args);
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push(`DELETE override "${ov.name}" (${ov.id})`);
      return true;
    }
    case "sync_override": {
      const ov = resolveOverride(args);
      ctx.mutating = true;
      ctx.wouldChange.push(`sync remote override "${ov.name}"`);
      return true;
    }
    case "set_profile_overrides": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      const ids = optStringArray(args, "override_ids");
      if (!ids) {
        throw new CapabilityError(400, "validation_error", "Expected array parameter override_ids");
      }
      ctx.mutating = true;
      ctx.wouldChange.push(`bind ${ids.length} override(s) to profile "${target.name}"`);
      return true;
    }
    case "save_rule_template": {
      const name = reqString(args, "name");
      ctx.mutating = true;
      ctx.wouldChange.push(`save rule template "${name}"`);
      return true;
    }
    case "duplicate_rule_template": {
      reqString(args, "template_id");
      ctx.mutating = true;
      ctx.wouldChange.push(`duplicate rule template "${args.template_id}"`);
      return true;
    }
    case "delete_rule_template": {
      reqString(args, "template_id");
      ctx.mutating = true;
      ctx.dangerous = true;
      ctx.wouldChange.push(`DELETE rule template "${args.template_id}"`);
      return true;
    }
    default:
      return false;
  }
}

export async function dispatchRulesAndOverridesTool(
  tool: string,
  args: JsonObj,
): Promise<HandlerResult> {
  switch (tool) {
    case "get_dns_override":
      return { handled: true, value: preferences().dnsOverride };

    case "update_dns_override": {
      const patch = buildDnsPatch(args);
      await updateDnsOverride(patch);
      return { handled: true, value: preferences().dnsOverride };
    }

    case "list_custom_rules": {
      const profileId = optTrimmedString(args, "profile_id");
      const profileName = optTrimmedString(args, "profile_name");
      if (profileId || profileName) {
        const target = resolveProfile(args, { allowSelectedFallback: false });
        return {
          handled: true,
          value: { scope: "profile", profileId: target.id, profileName: target.name, rules: target.customRules ?? [] },
        };
      }
      return {
        handled: true,
        value: { scope: "global", rules: preferences().customRules ?? [] },
      };
    }

    case "add_custom_rule": {
      const matchType = reqString(args, "matchType") as CustomRuleMatchType;
      if (!VALID_MATCH_TYPES.has(matchType)) {
        throw new CapabilityError(400, "validation_error", `Unsupported matchType: ${matchType}`);
      }
      const value = reqString(args, "value");
      const target = reqString(args, "target");
      const position: CustomRulePosition =
        optTrimmedString(args, "position") === "append" ? "append" : "prepend";
      const profileId = optTrimmedString(args, "profile_id");
      const rule = await addCustomRule(
        { matchType, value, target, position },
        { profileId, notify: false },
      );
      if (!rule) {
        throw new CapabilityError(400, "operation_failed", "Failed to add custom rule");
      }
      return { handled: true, value: { rule, profileId: profileId ?? null } };
    }

    case "toggle_custom_rule": {
      const ruleId = reqString(args, "rule_id");
      const enabled = optBool(args, "enabled");
      if (enabled === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      const profileId = optTrimmedString(args, "profile_id");
      await toggleCustomRule(ruleId, enabled, profileId);
      return { handled: true, value: { ruleId, enabled, profileId: profileId ?? null } };
    }

    case "delete_custom_rule": {
      const ruleId = reqString(args, "rule_id");
      const profileId = optTrimmedString(args, "profile_id");
      await deleteCustomRule(ruleId, profileId);
      return { handled: true, value: { deletedId: ruleId, profileId: profileId ?? null } };
    }

    case "reset_runtime_overrides": {
      await resetRuntimeOverrides();
      return { handled: true, value: { ok: true, dnsOverride: preferences().dnsOverride } };
    }

    case "list_overrides":
      return { handled: true, value: { overrides: overrides() } };

    case "get_override": {
      const ov = resolveOverride(args);
      const content = await readOverrideContent(ov);
      return { handled: true, value: { override: ov, content } };
    }

    case "save_override": {
      const name = reqString(args, "name");
      const kind = reqString(args, "kind") as OverrideKind;
      if (!VALID_OVERRIDE_KINDS.has(kind)) {
        throw new CapabilityError(400, "validation_error", `Unsupported override kind: ${kind} (expected merge | script)`);
      }
      const rawScope = optTrimmedString(args, "scope") ?? "global";
      if (!VALID_OVERRIDE_SCOPES.has(rawScope as OverrideScope)) {
        throw new CapabilityError(400, "validation_error", `Unsupported scope: ${rawScope}`);
      }
      const rawSource = optTrimmedString(args, "sourceType") ?? "local";
      if (!VALID_OVERRIDE_SOURCES.has(rawSource as OverrideSourceType)) {
        throw new CapabilityError(400, "validation_error", `Unsupported sourceType: ${rawSource}`);
      }
      const item = await saveOverrideItem({
        id: optTrimmedString(args, "id"),
        name,
        kind,
        scope: rawScope as OverrideScope,
        sourceType: rawSource as OverrideSourceType,
        url: optTrimmedString(args, "url"),
        content: optString(args, "content"),
        enabled: optBool(args, "enabled"),
      });
      return { handled: true, value: { override: item } };
    }

    case "toggle_override": {
      const ov = resolveOverride(args);
      const enabled = optBool(args, "enabled");
      if (enabled === undefined) {
        throw new CapabilityError(400, "validation_error", "Expected boolean parameter enabled");
      }
      await toggleOverrideItem(ov.id, enabled);
      return { handled: true, value: { id: ov.id, enabled } };
    }

    case "move_override": {
      const ov = resolveOverride(args);
      const dir = reqString(args, "direction");
      if (dir !== "up" && dir !== "down") {
        throw new CapabilityError(400, "validation_error", "direction must be up or down");
      }
      await moveOverrideItem(ov.id, dir);
      return { handled: true, value: { order: overrides().map((o) => ({ id: o.id, name: o.name })) } };
    }

    case "delete_override": {
      const ov = resolveOverride(args);
      await deleteOverrideItem(ov.id);
      return { handled: true, value: { deletedId: ov.id } };
    }

    case "sync_override": {
      const ov = resolveOverride(args);
      await syncRemoteOverride(ov.id);
      return { handled: true, value: { ok: true, id: ov.id } };
    }

    case "set_profile_overrides": {
      const target = resolveProfile(args, { allowSelectedFallback: true });
      const ids = optStringArray(args, "override_ids");
      if (!ids) {
        throw new CapabilityError(400, "validation_error", "Expected array parameter override_ids");
      }
      await setProfileOverrides(target.id, ids);
      return { handled: true, value: { profileId: target.id, overrideIds: ids } };
    }

    case "list_rule_templates":
      return { handled: true, value: { templates: allRuleTemplates() } };

    case "save_rule_template": {
      const name = reqString(args, "name");
      const finalTarget = optTrimmedString(args, "finalTarget") ?? "PROXY";
      const extraGroups = Array.isArray(args.extraGroups ?? args.groups)
        ? ((args.extraGroups ?? args.groups) as RuleTemplateGroupItem[])
        : [];
      const ruleSets = Array.isArray(args.ruleSets) ? (args.ruleSets as RuleTemplateSetItem[]) : [];
      const saved = await saveCustomRuleTemplate({
        id: optTrimmedString(args, "id"),
        name,
        description: optString(args, "description") ?? "",
        primaryGroupName: optTrimmedString(args, "primaryGroupName") ?? "",
        autoGroupName: optTrimmedString(args, "autoGroupName") ?? "",
        extraGroups,
        ruleSets,
        finalTarget,
      });
      return { handled: true, value: { template: saved } };
    }

    case "duplicate_rule_template": {
      const templateId = reqString(args, "template_id");
      const copy = await duplicateRuleTemplate(templateId);
      if (!copy) {
        throw new CapabilityError(404, "resource_not_found", `Rule template not found: "${templateId}"`);
      }
      return { handled: true, value: { template: copy } };
    }

    case "delete_rule_template": {
      const templateId = reqString(args, "template_id");
      await deleteCustomRuleTemplate(templateId);
      return { handled: true, value: { deletedId: templateId } };
    }

    default:
      return { handled: false };
  }
}
