import type {
  ConfigFormat,
  ConvertRuleTemplateSpec,
  CustomRuleItem,
  DownloadMirrorMode,
  RuleSetBehavior,
  RuleTemplateGroupItem,
  RuleTemplateItem,
  RuleTemplateSetItem,
} from "./types";

export const DEFAULT_RULE_TEMPLATE_ID = "acl4ssr-full";

const CLASH_BASE = "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers";
const CLASH_RULESET_BASE = `${CLASH_BASE}/Ruleset`;
const SING_BASE = "https://raw.githubusercontent.com/KaringX/karing-ruleset/sing/ACL4SSR";

function rs(
  tag: string,
  behavior: RuleSetBehavior,
  clashPath: string,
  singFile: string,
  target: string,
  enabled = true,
): RuleTemplateSetItem {
  return {
    id: tag,
    tag,
    enabled,
    behavior,
    clashUrl: clashPath.startsWith("http") ? clashPath : `${clashPath}`,
    singboxUrl: singFile.startsWith("http") ? singFile : `${SING_BASE}/${singFile}`,
    target,
  };
}

const ACL4SSR_MINI_SETS: RuleTemplateSetItem[] = [
  rs("LocalAreaNetwork", "classical", `${CLASH_BASE}/LocalAreaNetwork.yaml`, "LocalAreaNetwork.srs", "DIRECT"),
  rs("UnBan", "classical", `${CLASH_BASE}/UnBan.yaml`, "UnBan.srs", "DIRECT"),
  rs("BanAD", "classical", `${CLASH_BASE}/BanAD.yaml`, "BanAD.srs", "REJECT"),
  rs("BanProgramAD", "classical", `${CLASH_BASE}/BanProgramAD.yaml`, "BanProgramAD.srs", "REJECT"),
  rs("GoogleCN", "classical", `${CLASH_RULESET_BASE}/GoogleCN.yaml`, "GoogleCN.srs", "DIRECT"),
  rs("SteamCN", "classical", `${CLASH_RULESET_BASE}/SteamCN.yaml`, "SteamCN.srs", "DIRECT"),
  rs("ProxyGFWlist", "classical", `${CLASH_BASE}/ProxyGFWlist.yaml`, "ProxyGFWlist.srs", "PROXY"),
  rs("ChinaDomain", "classical", `${CLASH_BASE}/ChinaDomain.yaml`, "ChinaDomain.srs", "DIRECT"),
  rs("ChinaCompanyIp", "classical", `${CLASH_BASE}/ChinaCompanyIp.yaml`, "ChinaCompanyIp.srs", "DIRECT"),
  rs("ChinaIp", "classical", `${CLASH_BASE}/ChinaIp.yaml`, "ChinaIp.srs", "DIRECT"),
  rs("Download", "classical", `${CLASH_BASE}/Download.yaml`, "Download.srs", "DIRECT"),
];

const ACL4SSR_FULL_SETS: RuleTemplateSetItem[] = [
  rs("LocalAreaNetwork", "classical", `${CLASH_BASE}/LocalAreaNetwork.yaml`, "LocalAreaNetwork.srs", "DIRECT"),
  rs("UnBan", "classical", `${CLASH_BASE}/UnBan.yaml`, "UnBan.srs", "DIRECT"),
  rs("BanAD", "classical", `${CLASH_BASE}/BanAD.yaml`, "BanAD.srs", "REJECT"),
  rs("BanProgramAD", "classical", `${CLASH_BASE}/BanProgramAD.yaml`, "BanProgramAD.srs", "REJECT"),
  rs("AI", "classical", `${CLASH_RULESET_BASE}/AI.yaml`, "AI.srs", "🤖 AI"),
  rs("OpenAi", "classical", `${CLASH_RULESET_BASE}/OpenAi.yaml`, "OpenAi.srs", "🤖 AI"),
  rs("GoogleCN", "classical", `${CLASH_RULESET_BASE}/GoogleCN.yaml`, "GoogleCN.srs", "DIRECT"),
  rs("SteamCN", "classical", `${CLASH_RULESET_BASE}/SteamCN.yaml`, "SteamCN.srs", "DIRECT"),
  rs("Telegram", "classical", `${CLASH_RULESET_BASE}/Telegram.yaml`, "Telegram.srs", "💬 电报消息"),
  rs("YouTube", "classical", `${CLASH_RULESET_BASE}/YouTube.yaml`, "YouTube.srs", "🎬 国外媒体"),
  rs("Netflix", "classical", `${CLASH_RULESET_BASE}/Netflix.yaml`, "Netflix.srs", "🎬 国外媒体"),
  rs("DisneyPlus", "classical", `${CLASH_RULESET_BASE}/DisneyPlus.yaml`, "DisneyPlus.srs", "🎬 国外媒体"),
  rs("ProxyMedia", "classical", `${CLASH_BASE}/ProxyMedia.yaml`, "ProxyMedia.srs", "🎬 国外媒体"),
  rs("Apple", "classical", `${CLASH_BASE}/Apple.yaml`, "Apple.srs", "🍎 苹果服务"),
  rs("Microsoft", "classical", `${CLASH_RULESET_BASE}/Microsoft.yaml`, "Microsoft.srs", "Ⓜ️ 微软服务"),
  rs("ProxyGFWlist", "classical", `${CLASH_BASE}/ProxyGFWlist.yaml`, "ProxyGFWlist.srs", "PROXY"),
  rs("ChinaDomain", "classical", `${CLASH_BASE}/ChinaDomain.yaml`, "ChinaDomain.srs", "DIRECT"),
  rs("ChinaCompanyIp", "classical", `${CLASH_BASE}/ChinaCompanyIp.yaml`, "ChinaCompanyIp.srs", "DIRECT"),
  rs("ChinaIp", "classical", `${CLASH_BASE}/ChinaIp.yaml`, "ChinaIp.srs", "DIRECT"),
  rs("Download", "classical", `${CLASH_BASE}/Download.yaml`, "Download.srs", "DIRECT"),
];

const ACL4SSR_FULL_GROUPS: RuleTemplateGroupItem[] = [
  { name: "🤖 AI", preferDirect: false },
  { name: "💬 电报消息", preferDirect: false },
  { name: "🎬 国外媒体", preferDirect: false },
  { name: "🍎 苹果服务", preferDirect: true },
  { name: "Ⓜ️ 微软服务", preferDirect: true },
  { name: "🐟 漏网之鱼", preferDirect: false },
];

export const BUILTIN_RULE_TEMPLATES: RuleTemplateItem[] = [
  {
    id: "acl4ssr-full",
    name: "ACL4SSR Online Full（完整分流）",
    description:
      "经典 ACL4SSR 完整分流规则：含广告拦截、AI / OpenAI、电报、流媒体、苹果/微软与国内外分流；MioCat 使用官方 Clash YAML，MioBox 使用 KaringX 编译的 .srs。",
    builtin: true,
    primaryGroupName: "🚀 节点选择",
    autoGroupName: "♻️ 自动选择",
    extraGroups: ACL4SSR_FULL_GROUPS,
    ruleSets: ACL4SSR_FULL_SETS,
    finalTarget: "🐟 漏网之鱼",
    updatedAt: "2026-12-22T00:00:00Z",
  },
  {
    id: "acl4ssr-mini",
    name: "ACL4SSR Online Mini（精简国内外分流）",
    description:
      "精简分组与规则集：仅保留主选择、自动测速与地区分组，执行局域网直连、广告拦截、国内域名/IP 直连与 GFWList 代理。",
    builtin: true,
    primaryGroupName: "🚀 节点选择",
    autoGroupName: "♻️ 自动选择",
    extraGroups: [],
    ruleSets: ACL4SSR_MINI_SETS,
    finalTarget: "PROXY",
    updatedAt: "2026-12-22T00:00:00Z",
  },
];

export function resolveRuleTemplate(
  id: string | undefined,
  customList: RuleTemplateItem[],
): RuleTemplateItem {
  const all = [...BUILTIN_RULE_TEMPLATES, ...customList];
  if (id) {
    const found = all.find((t) => t.id === id);
    if (found) return found;
  }
  return BUILTIN_RULE_TEMPLATES[0]!;
}

export function buildConvertTemplateSpec(
  template: RuleTemplateItem,
  format: ConfigFormat,
  downloadMirror: DownloadMirrorMode,
): ConvertRuleTemplateSpec {
  const isYaml = format === "yaml";
  const ruleSets = template.ruleSets
    .filter((item) => item.enabled)
    .map((item) => ({
      tag: item.tag.trim(),
      behavior: item.behavior,
      url: (isYaml ? item.clashUrl : item.singboxUrl).trim(),
      target: item.target.trim() || "PROXY",
    }))
    .filter((item) => item.tag.length > 0 && item.url.length > 0);

  return {
    primaryGroupName: template.primaryGroupName.trim() || (isYaml ? "Proxy" : "proxy"),
    autoGroupName: template.autoGroupName.trim() || (isYaml ? "Auto" : "auto"),
    extraGroups: template.extraGroups
      .filter((g) => g.name.trim().length > 0)
      .map((g) => ({ name: g.name.trim(), preferDirect: Boolean(g.preferDirect) })),
    ruleSets,
    inlineRules: (template.inlineRules ?? []).filter(
      (item) => item.enabled && item.value.trim().length > 0,
    ),
    finalTarget: template.finalTarget.trim() || "PROXY",
    downloadMirror,
  };
}

export function findUnusedTemplateGroups(input: {
  extraGroups: RuleTemplateGroupItem[];
  ruleSets: RuleTemplateSetItem[];
  inlineRules?: CustomRuleItem[];
  finalTarget: string;
}): string[] {
  const used = new Set<string>();
  const finalTarget = input.finalTarget.trim();
  if (finalTarget) used.add(finalTarget);

  for (const rs of input.ruleSets) {
    if (
      rs.enabled &&
      rs.tag.trim().length > 0 &&
      (rs.clashUrl.trim().length > 0 || rs.singboxUrl.trim().length > 0)
    ) {
      const target = rs.target.trim();
      if (target) used.add(target);
    }
  }

  for (const ir of input.inlineRules ?? []) {
    if (ir.enabled && ir.value.trim().length > 0) {
      const target = ir.target.trim();
      if (target) used.add(target);
    }
  }

  const seen = new Set<string>();
  const unused: string[] = [];
  for (const g of input.extraGroups) {
    const name = g.name.trim();
    if (!name || used.has(name) || seen.has(name)) continue;
    seen.add(name);
    unused.push(name);
  }
  return unused;
}
