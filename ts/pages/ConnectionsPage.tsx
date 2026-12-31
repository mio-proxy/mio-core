import { Image, List, Scroll, Text, View, computed, createMotion, effect, platform, safeArea, signal } from "nsh";
import { Input } from "nsh/base";
import { BackHandler } from "nsh/mobile";
import {
  AppleButton,
  AppleCard,
  AppleIconButton,
  AppleSegmented,
  AppleSelect,
  TABULAR_NUMS_STYLE,
  cardSurfaceClass,
  inputSurfaceClass,
  isDark,
  isFrostedGlass,
} from "../components/AppleUI";
import { ActivityIcon, AppWindowIcon, CopyIcon, PlusIcon, SearchIcon, TrashIcon, XIcon } from "../components/Icons";
import { formatBytes, formatDateTime } from "../format";
import { extractProcessName, maskAddress, maskChain, maskDomainOrIp, maskProcessPath } from "../privacy";
import {
  addCustomRule,
  closeAllConnectionsAction,
  closeConnectionById,
  connections,
  copyToClipboard,
  groups,
  privacyMode,
  processIcons,
  requestProcessIcons,
  selectedProfile,
  t,
} from "../store";
import { useAccentPalette } from "../theme";
import type { ConnectionFilter, ConnectionItem, CustomRuleMatchType, CustomRulePosition } from "../types";

export interface ConnectionTrafficRankItem {
  key: string;
  label: string;
  processPath: string;
  count: number;
  activeCount: number;
  upload: number;
  download: number;
  total: number;
  primaryChain: string;
}

function formatConnType(raw?: string): string {
  const s = (raw ?? "").trim();
  return s.toLowerCase() === "tun" ? "TUN" : s;
}

export function aggregateConnectionTraffic(
  items: ConnectionItem[],
  groupBy: "process" | "host",
): ConnectionTrafficRankItem[] {
  const buckets = new Map<string, ConnectionTrafficRankItem>();
  for (const c of items) {
    const procPath = (c.metadata.processPath || "").trim();
    const procName = extractProcessName(procPath);
    const hostName = (c.metadata.host || c.metadata.destinationIP || "").trim();
    const rawKey = groupBy === "process" ? procName || procPath || "unknown" : hostName || "unknown";
    const key = rawKey.toLowerCase();
    const existing = buckets.get(key);
    const up = Math.max(0, c.upload || 0);
    const down = Math.max(0, c.download || 0);
    if (existing) {
      existing.count += 1;
      if (c.active) existing.activeCount += 1;
      existing.upload += up;
      existing.download += down;
      existing.total += up + down;
      if (!existing.processPath && procPath) existing.processPath = procPath;
      if (!existing.primaryChain && c.chains.length > 0) existing.primaryChain = c.chains[0]!;
    } else {
      buckets.set(key, {
        key: rawKey,
        label: rawKey,
        processPath: groupBy === "process" ? procPath : "",
        count: 1,
        activeCount: c.active ? 1 : 0,
        upload: up,
        download: down,
        total: up + down,
        primaryChain: c.chains[0] ?? "",
      });
    }
  }
  return Array.from(buckets.values()).sort((a, b) => b.total - a.total || b.count - a.count);
}

function extractSuggestedSuffix(host: string): string {
  const parts = host.trim().toLowerCase().split(".").filter(Boolean);
  if (parts.length <= 2) return host.trim().toLowerCase();
  const last2 = parts.slice(-2).join(".");
  if (["co.uk", "com.cn", "net.cn", "org.cn", "gov.cn", "co.jp"].includes(last2) && parts.length >= 3) {
    return parts.slice(-3).join(".");
  }
  return last2;
}

export function ConnectionsPage() {
  const isMobile = !platform.desktop;
  const query = signal("");
  const filter = signal<ConnectionFilter>("all");
  const viewMode = signal<"list" | "byProcess" | "byHost">("list");
  const selectedId = signal<string | null>(null);
  const ruleModalOpen = signal(false);
  const modalScope = signal<"profile" | "global">("profile");
  const modalKind = signal<"host" | "process">("host");
  const modalMatchType = signal<CustomRuleMatchType>("domain");
  const modalValue = signal("");
  const modalTarget = signal("PROXY");
  const modalPosition = signal<CustomRulePosition>("prepend");
  const modalHostRaw = signal("");
  const modalIpRaw = signal("");
  const modalProcRaw = signal("");
  const dark = () => isDark();
  const drawerMotion = createMotion({ initial: { opacity: 0, translateX: 32 } });

  if (isMobile) {
    BackHandler.on("press", () => {
      if (ruleModalOpen()) {
        ruleModalOpen.set(false);
        return true;
      }
      if (selectedId() !== null) {
        selectedId.set(null);
        return true;
      }
      return false;
    });
  }

  const openDetail = (id: string) => {
    const wasOpen = selectedId() !== null;
    selectedId.set(id);
    if (!wasOpen) {
      drawerMotion.opacity.set(0.15);
      drawerMotion.translateX.set(32);
      setTimeout(() => {
        void drawerMotion.opacity.timing(1, { duration: 180 });
        void drawerMotion.translateX.spring(0, { stiffness: 420, damping: 32, mass: 0.85 });
      }, 0);
    }
  };

  const openRuleModal = () => {
    const c = selectedConn();
    if (!c) return;
    const host = c.metadata.host.trim();
    const ip = c.metadata.destinationIP.trim();
    const proc = extractProcessName(c.metadata.processPath);
    modalHostRaw.set(host);
    modalIpRaw.set(ip);
    modalProcRaw.set(proc);
    modalScope.set(selectedProfile() ? "profile" : "global");
    if (host) {
      modalKind.set("host");
      modalMatchType.set("domain");
      modalValue.set(host);
    } else if (ip) {
      modalKind.set("host");
      modalMatchType.set("ip-cidr");
      modalValue.set(ip);
    } else {
      modalKind.set("process");
      modalMatchType.set("process-name");
      modalValue.set(proc);
    }
    modalTarget.set("PROXY");
    modalPosition.set("prepend");
    ruleModalOpen.set(true);
  };

  const handleConfirmRuleModal = async () => {
    const val = modalValue().trim();
    if (!val) return;
    const activeProf = selectedProfile();
    const useProfile = modalScope() === "profile" && Boolean(activeProf);
    await addCustomRule(
      {
        matchType: modalKind() === "process" ? "process-name" : modalMatchType(),
        value: val,
        target: modalTarget(),
        position: modalPosition(),
      },
      useProfile ? { profileId: activeProf!.id } : undefined,
    );
    ruleModalOpen.set(false);
  };

  const filtered = computed(() => {
    const q = query().trim().toLowerCase();
    const mode = filter();
    return connections().filter((c) => {
      if (mode === "active" && !c.active) return false;
      if (mode === "closed" && c.active) return false;
      if (!q) return true;
      const host = (c.metadata.host || c.metadata.destinationIP || "").toLowerCase();
      const rule = (c.rule || "").toLowerCase();
      const chain = c.chains.join(" ").toLowerCase();
      const proc = (c.metadata.processPath || "").toLowerCase();
      const proto = (c.metadata.protocol || c.metadata.dnsMode || "").toLowerCase();
      return host.includes(q) || rule.includes(q) || chain.includes(q) || proc.includes(q) || proto.includes(q);
    });
  });

  const rankedTraffic = computed<ConnectionTrafficRankItem[]>(() => {
    const vm = viewMode();
    if (vm === "list") return [];
    return aggregateConnectionTraffic(filtered(), vm === "byProcess" ? "process" : "host");
  });
  const maxRankTotal = computed(() => Math.max(1, rankedTraffic()[0]?.total ?? 1));

  const selectedConn = computed<ConnectionItem | null>(() => {
    const id = selectedId();
    if (!id) return null;
    return connections().find((c) => c.id === id) ?? null;
  });
  const drawerOpen = computed(() => selectedId() !== null && selectedConn() !== null);

  const groupNameSet = computed(() => new Set(groups().map((g) => g.name.toLowerCase())));
  const liveGroupOptions = computed(() =>
    groups()
      .map((g) => g.name.trim())
      .filter((name, idx, arr) => name && name.toUpperCase() !== "GLOBAL" && arr.indexOf(name) === idx),
  );

  effect(() => {
    const paths: string[] = [];
    const sel = selectedConn()?.metadata.processPath;
    if (sel) paths.push(sel);
    for (const c of filtered().slice(0, 40)) {
      if (c.metadata.processPath) paths.push(c.metadata.processPath);
    }
    if (paths.length > 0) {
      requestProcessIcons(paths);
    }
  });

  const renderProcessIcon = (rawPath: string, boxSize: string, imgSize: string, fallbackSize: number) => {
    const iconUri = () => (rawPath ? processIcons()[rawPath.trim()] ?? null : null);
    return (
      <View class={`${boxSize} rounded-[8px] bg-black/[0.045] dark:bg-white/[0.08] items-center justify-center shrink-0 overflow-hidden`}>
        {iconUri() ? (
          <Image src={iconUri()!} class={`${imgSize} object-contain`} />
        ) : (
          <AppWindowIcon size={fallbackSize} color={dark() ? "#98989D" : "#5C5C62"} />
        )}
      </View>
    );
  };

  const detailRowReactive = (label: string, getValue: () => string) => (
    <View selectable class="flex-col gap-0.5 py-2 border-b border-black/[0.05] dark:border-white/[0.06]">
      <Text class={`${isMobile ? "text-[13px]" : "text-[11px]"} font-medium text-[#5C5C62] dark:text-[#8E8E93]`}>{label}</Text>
      <Text class={`${isMobile ? "text-[14.5px]" : "text-[12.5px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>{getValue() || "—"}</Text>
    </View>
  );

  return (
    <View class={isMobile ? "flex-1 flex-col min-h-0 p-3 gap-2.5" : "flex-1 flex-col min-h-0 p-4 gap-3.5"}>
      <View class="flex-row items-center justify-between gap-2.5 shrink-0 flex-wrap">
        <AppleIconButton
          size="md"
          variant="destructive"
          accessibilityLabel={t("connCloseAll")}
          icon={<TrashIcon size={15} color="#FF3B30" />}
          onPress={() => void closeAllConnectionsAction()}
        />

        <View class={`flex-1 min-w-[200px] ${isMobile ? "h-[44px] px-3.5 rounded-[11px]" : "h-[34px] px-3 rounded-[9px]"} ${inputSurfaceClass()} flex-row items-center gap-2`}>
          <SearchIcon size={isMobile ? 17 : 14} color={dark() ? "#8E8E93" : "#5C5C62"} />
          <Input
            value={query()}
            onChange={({ value }) => query.set(value)}
            placeholder={t("connSearchPlaceholder")}
            style={isMobile ? { placeholderColor: dark() ? "#AEAEB2" : "#5A5A60" } : undefined}
            class={`flex-1 ${isMobile ? "text-[16px]" : "text-[13px]"} text-[#1D1D1F] dark:text-[#F5F5F7]`}
          />
        </View>

        {isMobile ? (
          <View class="flex-col gap-2 w-full">
            <View class="flex-row items-center gap-2 w-full">
              <AppleSegmented<"list" | "byProcess" | "byHost">
                size="sm"
                class="flex-1 min-w-0"
                value={viewMode()}
                options={[
                  { value: "list", label: t("connViewList") },
                  { value: "byProcess", label: t("connViewByProcess") },
                  { value: "byHost", label: t("connViewByHost") },
                ]}
                onChange={(next) => {
                  viewMode.set(next);
                  if (next !== "list") selectedId.set(null);
                }}
              />
              <View class="px-3 h-[34px] rounded-full bg-black/[0.05] dark:bg-white/[0.08] items-center justify-center shrink-0">
                <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                  {viewMode() === "list" ? filtered().length : rankedTraffic().length}
                </Text>
              </View>
            </View>
            <AppleSegmented<ConnectionFilter>
              size="sm"
              class="w-full"
              value={filter()}
              options={[
                { value: "all", label: t("connFilterAll") },
                { value: "active", label: t("connFilterActive") },
                { value: "closed", label: t("connFilterClosed") },
              ]}
              onChange={filter.set}
            />
          </View>
        ) : (
          <View class="flex-row items-center gap-2 shrink-0">
            <AppleSegmented<"list" | "byProcess" | "byHost">
              size="sm"
              class="w-[210px]"
              value={viewMode()}
              options={[
                { value: "list", label: t("connViewList") },
                { value: "byProcess", label: t("connViewByProcess") },
                { value: "byHost", label: t("connViewByHost") },
              ]}
              onChange={(next) => {
                viewMode.set(next);
                if (next !== "list") selectedId.set(null);
              }}
            />
            <AppleSegmented<ConnectionFilter>
              size="sm"
              class="w-[200px]"
              value={filter()}
              options={[
                { value: "all", label: t("connFilterAll") },
                { value: "active", label: t("connFilterActive") },
                { value: "closed", label: t("connFilterClosed") },
              ]}
              onChange={filter.set}
            />
            <View class="px-2.5 h-[30px] rounded-full bg-black/[0.05] dark:bg-white/[0.08] items-center justify-center">
              <Text class="text-[12px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                {viewMode() === "list" ? filtered().length : rankedTraffic().length}
              </Text>
            </View>
          </View>
        )}
      </View>

      <View class="relative flex-1 min-h-0 min-w-0">
        {viewMode() !== "list" ? (
          <List
            class="flex-1 min-h-0"
            contentClass="gap-2 pb-2"
            style={isMobile ? { paddingBottom: Math.max(safeArea().bottom, 22) } : undefined}
            estimatedItemSize={64}
            each={rankedTraffic()}
            keyExtractor={(item) => `${viewMode()}:${item.key}`}
            empty={
              <AppleCard class="mt-4">
                <View class="py-12 items-center justify-center gap-2">
                  <Text class="text-[13px] text-[#5C5C62] dark:text-[#98989D]">
                    {t("connRankEmpty")}
                  </Text>
                </View>
              </AppleCard>
            }
          >
            {(getRank) => {
              const r = () => getRank();
              const ratio = () => Math.max(0.03, Math.min(1, r().total / maxRankTotal()));
              const displayLabel = () =>
                viewMode() === "byHost"
                  ? maskDomainOrIp(r().label, privacyMode())
                  : maskProcessPath(r().label, privacyMode());
              return (
                <View
                  role="button"
                  onPress={() => {
                    query.set(r().label === "unknown" ? "" : r().label);
                    viewMode.set("list");
                  }}
                  class={`rounded-[12px] px-3.5 py-2.5 ${cardSurfaceClass()} flex-row items-center gap-3 hover:bg-white/92 dark:hover:bg-[#323236]/84`}
                >
                  {viewMode() === "byProcess" && renderProcessIcon(r().processPath, "w-8 h-8", "w-5 h-5", 16)}
                  <View class="flex-1 min-w-0 gap-1.5">
                    <View class="flex-row items-center justify-between gap-2">
                      <Text class={`${isMobile ? "text-[15.5px]" : "text-[13px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] flex-1 truncate`}>
                        {displayLabel()}
                      </Text>
                      <Text
                        class={`${isMobile ? "text-[14px]" : "text-[12.5px]"} font-semibold shrink-0`}
                        style={{ ...TABULAR_NUMS_STYLE, color: useAccentPalette().icon }}
                      >
                        {formatBytes(r().total)}
                      </Text>
                    </View>
                    <View class="h-[4px] w-full rounded-full bg-black/[0.06] dark:bg-white/[0.09] overflow-hidden">
                      <View
                        class="h-full rounded-full"
                        style={{
                          width: `${Math.round(ratio() * 100)}%`,
                          backgroundColor: useAccentPalette().solid,
                        }}
                      />
                    </View>
                    <View class="flex-row items-center justify-between gap-2">
                      <Text class={`${isMobile ? "text-[12.5px]" : "text-[11px]"} text-[#636366] dark:text-[#AEAEB2] truncate`}>
                        {t("connRankConns", { count: String(r().count) })}
                        {r().primaryChain ? ` · ${maskChain([r().primaryChain], privacyMode(), groupNameSet()).join(" / ")}` : ""}
                      </Text>
                      <Text class={`${isMobile ? "text-[12.5px]" : "text-[11px]"} text-[#515156] dark:text-[#AEAEB2] shrink-0`} style={TABULAR_NUMS_STYLE}>
                        ↑ {formatBytes(r().upload)} · ↓ {formatBytes(r().download)}
                      </Text>
                    </View>
                  </View>
                </View>
              );
            }}
          </List>
        ) : (
        <List
          testID="connections-list"
          class="flex-1 min-h-0"
          contentClass="gap-2 pb-2"
          style={isMobile ? { paddingBottom: Math.max(safeArea().bottom, 22) } : undefined}
          estimatedItemSize={66}
          each={filtered()}
          keyExtractor={(item) => item.id}
          empty={
            <AppleCard class="mt-4">
              <View class="py-12 items-center justify-center gap-2">
                <View class="w-11 h-11 rounded-full bg-black/[0.05] dark:bg-white/[0.08] items-center justify-center">
                  <ActivityIcon size={20} color={dark() ? "#98989D" : "#5C5C62"} />
                </View>
                <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] mt-1">
                  {t("connEmptyTitle")}
                </Text>
                <Text class="text-[12.5px] text-[#5C5C62] dark:text-[#98989D] text-center max-w-[360px]">
                  {t("connEmptyDesc")}
                </Text>
              </View>
            </AppleCard>
          }
        >
          {(getItem) => {
            const item = () => getItem();
            const isSelected = () => selectedId() === item().id;
            const procPath = () => item().metadata.processPath || "";
            const procName = () => extractProcessName(procPath());
            const hostTitle = () => {
              const raw = item().metadata.host || `${item().metadata.destinationIP}:${item().metadata.destinationPort}`;
              return maskDomainOrIp(raw, privacyMode());
            };

            return (
              <View
                role="button"
                onPress={() => openDetail(item().id)}
                class={`rounded-[12px] px-3.5 py-2.5 ${cardSurfaceClass()} transition-colors duration-150 flex-row items-center gap-3 ${
                  isSelected()
                    ? isFrostedGlass()
                      ? "border-black/[0.24] dark:border-white/[0.32] bg-white/68 dark:bg-white/[0.15]"
                      : "border-black/[0.22] dark:border-white/[0.26] bg-white/95 dark:bg-[#343438]/90"
                    : isFrostedGlass()
                      ? "hover:bg-white/60 dark:hover:bg-white/[0.12]"
                      : "hover:bg-white/92 dark:hover:bg-[#323236]/84"
                }`}
              >
                {renderProcessIcon(procPath(), "w-8 h-8", "w-5 h-5", 16)}

                <View class="flex-1 min-w-0">
                  <View class="flex-row items-center justify-between gap-2">
                    <View class="flex-row items-center gap-2 flex-1 min-w-0">
                      <View class="px-1.5 py-0.5 rounded-[5px] bg-black/[0.06] dark:bg-white/[0.10] shrink-0">
                        <Text class={`${isMobile ? "text-[12px]" : "text-[10.5px]"} font-bold uppercase text-[#3A3A3C] dark:text-[#D1D1D6]`}>
                          {item().metadata.network || "TCP"}
                        </Text>
                      </View>
                      <Text class={`${isMobile ? "text-[16px]" : "text-[13px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] flex-1 truncate`}>
                        {hostTitle()}
                      </Text>
                    </View>

                    <View class="flex-row items-center gap-2 shrink-0">
                      <View
                        class={`px-2 py-0.5 rounded-full ${
                          item().active
                            ? "bg-[#34C759]/14 dark:bg-[#30D158]/20"
                            : "bg-black/[0.05] dark:bg-white/[0.08]"
                        }`}
                      >
                        <Text
                          class={`${isMobile ? "text-[12px]" : "text-[10.5px]"} font-semibold ${
                            item().active ? "text-[#146C2E] dark:text-[#30D158]" : "text-[#636366] dark:text-[#AEAEB2]"
                          }`}
                        >
                          {item().active ? t("connFilterActive") : t("connFilterClosed")}
                        </Text>
                      </View>
                    </View>
                  </View>

                  <View class="flex-row items-center justify-between gap-2 mt-1.5">
                    <Text class={`${isMobile ? "text-[13.5px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2] flex-1 truncate`}>
                      {procName() ? `${procName()} · ` : ""}
                      {formatConnType(item().metadata.type)} · {item().rule || "final"} →{" "}
                      {maskChain(item().chains, privacyMode(), groupNameSet()).join(" / ") || "direct"}
                    </Text>
                    <Text class={`${isMobile ? "text-[13.5px]" : "text-[11.5px]"} font-medium text-[#515156] dark:text-[#AEAEB2] shrink-0`} style={TABULAR_NUMS_STYLE}>
                      ↑ {formatBytes(item().upload)} · ↓ {formatBytes(item().download)}
                    </Text>
                  </View>
                </View>
              </View>
            );
          }}
        </List>
        )}

        {drawerOpen() && (
          <View class="absolute inset-0 flex-row justify-end">
            <View
              accessible
              accessibilityLabel={t("cancel")}
              onPress={() => {
                ruleModalOpen.set(false);
                selectedId.set(null);
              }}
              class="absolute inset-0 bg-black/[0.12] dark:bg-black/[0.30]"
            />
            <View
              class="relative w-[360px] max-w-[92%] h-full flex-col rounded-[14px] bg-white/96 dark:bg-[#262629]/96 border border-black/[0.08] dark:border-white/[0.12] shadow-[0_12px_36px_rgba(0,0,0,0.18)] dark:shadow-[0_14px_40px_rgba(0,0,0,0.48)]"
              style={drawerMotion.style}
            >
              <View class="flex-row items-center justify-between gap-2 px-4 pt-3.5 pb-2.5 border-b border-black/[0.06] dark:border-white/[0.08] shrink-0">
                <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                  {t("connDetailTitle")}
                </Text>
                <View
                  role="button"
                  onPress={() => {
                    ruleModalOpen.set(false);
                    selectedId.set(null);
                  }}
                  class="p-1.5 rounded-[7px] hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
                >
                  <XIcon size={13} color={dark() ? "#98989D" : "#5C5C62"} />
                </View>
              </View>

              <Scroll class="flex-1 min-h-0" contentClass="px-4 pb-4 flex-col">
                {detailRowReactive(t("connDetailHost"), () => {
                  const c = selectedConn();
                  return c ? maskDomainOrIp(c.metadata.host || c.metadata.destinationIP, privacyMode()) : "";
                })}
                {detailRowReactive(t("connDetailAddress"), () => {
                  const c = selectedConn();
                  return c ? maskAddress(c.metadata.destinationIP, c.metadata.destinationPort, privacyMode()) : "";
                })}
                {detailRowReactive(t("connDetailSource"), () => {
                  const c = selectedConn();
                  return c ? maskAddress(c.metadata.sourceIP, c.metadata.sourcePort, privacyMode()) : "";
                })}
                {detailRowReactive(t("connDetailInbound"), () => {
                  const c = selectedConn();
                  return c ? `${formatConnType(c.metadata.type)} (${c.metadata.network})` : "";
                })}
                {detailRowReactive(t("connDetailProtocol"), () => {
                  const c = selectedConn();
                  return c ? c.metadata.protocol || c.metadata.dnsMode || "—" : "";
                })}
                {detailRowReactive(t("connDetailRule"), () => {
                  const c = selectedConn();
                  if (!c) return "";
                  return c.rulePayload ? `${c.rule} (${maskDomainOrIp(c.rulePayload, privacyMode())})` : c.rule;
                })}
                {detailRowReactive(t("connDetailChain"), () => {
                  const c = selectedConn();
                  return c ? maskChain(c.chains, privacyMode(), groupNameSet()).join(" → ") : "";
                })}
                <View selectable class="flex-col gap-1 py-2 border-b border-black/[0.05] dark:border-white/[0.06]">
                  <Text class="text-[11px] font-medium text-[#5C5C62] dark:text-[#8E8E93]">{t("connDetailProcess")}</Text>
                  <View class="flex-row items-center gap-2 min-w-0">
                    <View class="w-6 h-6 rounded-[6px] bg-black/[0.045] dark:bg-white/[0.08] items-center justify-center shrink-0 overflow-hidden">
                      {(() => {
                        const rawPath = () => selectedConn()?.metadata.processPath || "";
                        const uri = () => (rawPath() ? processIcons()[rawPath().trim()] ?? null : null);
                        return uri() ? (
                          <Image src={uri()!} class="w-4 h-4 object-contain" />
                        ) : (
                          <AppWindowIcon size={13} color={dark() ? "#98989D" : "#5C5C62"} />
                        );
                      })()}
                    </View>
                    <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] flex-1">
                      {maskProcessPath(selectedConn()?.metadata.processPath || "", privacyMode()) || "—"}
                    </Text>
                  </View>
                </View>
                {detailRowReactive(t("connDetailTraffic"), () => {
                  const c = selectedConn();
                  return c ? `↑ ${formatBytes(c.upload)} / ↓ ${formatBytes(c.download)}` : "";
                })}
                {detailRowReactive(t("connDetailStart"), () => {
                  const c = selectedConn();
                  return c ? formatDateTime(c.start) : "";
                })}
              </Scroll>

              <View class="flex-row items-center gap-2 px-4 py-3 border-t border-black/[0.06] dark:border-white/[0.08] shrink-0">
                <AppleButton
                  size="sm"
                  variant="primary"
                  label={t("connDetailAddRuleBtn")}
                  icon={<PlusIcon size={12} color="#FFFFFF" />}
                  onPress={openRuleModal}
                />
                <AppleButton
                  size="sm"
                  variant="secondary"
                  class="flex-1"
                  label={t("connDetailCopy")}
                  icon={<CopyIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                  onPress={() => {
                    const c = selectedConn();
                    if (!c) return;
                    void copyToClipboard(
                      maskChain(c.chains, privacyMode(), groupNameSet()).join(" -> ") ||
                        maskDomainOrIp(c.metadata.host, privacyMode()),
                    );
                  }}
                />
                {selectedConn()?.active && (
                  <AppleButton
                    size="sm"
                    variant="destructive"
                    label={t("connDetailClose")}
                    onPress={() => {
                      const c = selectedConn();
                      if (c) void closeConnectionById(c.id);
                    }}
                  />
                )}
              </View>
            </View>
          </View>
        )}

        {ruleModalOpen() && (
          <View class="absolute inset-0 items-center justify-center p-4">
            <View
              accessible
              accessibilityLabel={t("cancel")}
              onPress={() => ruleModalOpen.set(false)}
              class="absolute inset-0 bg-black/[0.24] dark:bg-black/[0.46]"
            />
            <View class="relative w-[420px] max-w-[95%] flex-col rounded-[14px] bg-white/98 dark:bg-[#262629]/98 border border-black/[0.08] dark:border-white/[0.12] shadow-[0_16px_48px_rgba(0,0,0,0.22)] dark:shadow-[0_18px_52px_rgba(0,0,0,0.55)]">
              <View class="flex-row items-center justify-between gap-2 px-4 pt-3.5 pb-2.5 border-b border-black/[0.06] dark:border-white/[0.08]">
                <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                  {t("connRuleModalTitle")}
                </Text>
                <View
                  role="button"
                  onPress={() => ruleModalOpen.set(false)}
                  class="p-1.5 rounded-[7px] hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
                >
                  <XIcon size={13} color={dark() ? "#98989D" : "#5C5C62"} />
                </View>
              </View>

              <View class="p-4 flex-col gap-3">
                <View class="flex-row items-center justify-between gap-2">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("overridesScope")}
                  </Text>
                  <AppleSegmented<"profile" | "global">
                    size="sm"
                    class="w-[186px]"
                    value={modalScope() === "profile" && selectedProfile() ? "profile" : "global"}
                    options={[
                      { value: "profile", label: t("connQuickScopeProfile") },
                      { value: "global", label: t("connQuickScopeGlobal") },
                    ]}
                    onChange={(next) => {
                      if (next === "profile" && !selectedProfile()) return;
                      modalScope.set(next);
                      if (next === "global" && !["DIRECT", "PROXY", "REJECT"].includes(modalTarget())) {
                        modalTarget.set("PROXY");
                      }
                    }}
                  />
                </View>

                {modalScope() === "profile" && selectedProfile() && (
                  <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93]">
                    {selectedProfile()!.name}
                  </Text>
                )}

                {Boolean(modalProcRaw()) && (modalHostRaw() || modalIpRaw()) && (
                  <View class="flex-row items-center justify-between gap-2">
                    <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                      {t("connRuleModalMatchObject")}
                    </Text>
                    <AppleSegmented<"host" | "process">
                      size="sm"
                      class="w-[186px]"
                      value={modalKind()}
                      options={[
                        { value: "host", label: t("connRuleModalDomain") },
                        { value: "process", label: t("connRuleModalProcess") },
                      ]}
                      onChange={(next) => {
                        modalKind.set(next);
                        if (next === "process") {
                          modalMatchType.set("process-name");
                          modalValue.set(modalProcRaw());
                        } else if (modalHostRaw()) {
                          modalMatchType.set("domain");
                          modalValue.set(modalHostRaw());
                        } else {
                          modalMatchType.set("ip-cidr");
                          modalValue.set(modalIpRaw());
                        }
                      }}
                    />
                  </View>
                )}

                {modalKind() === "host" && (
                  <View class="flex-col gap-1">
                    <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                      {t("connRuleModalMatchMode")}
                    </Text>
                    <AppleSelect
                      value={modalMatchType()}
                      items={[
                        { value: "domain", title: t("customRuleTypeDomain") },
                        { value: "domain-suffix", title: t("customRuleTypeSuffix") },
                        { value: "domain-keyword", title: t("customRuleTypeKeyword") },
                        { value: "ip-cidr", title: t("customRuleTypeIpCidr") },
                      ]}
                      onChange={(next) => {
                        const mt = next as CustomRuleMatchType;
                        modalMatchType.set(mt);
                        if (mt === "domain-suffix" && modalHostRaw()) {
                          modalValue.set(extractSuggestedSuffix(modalHostRaw()));
                        } else if (mt === "domain" && modalHostRaw()) {
                          modalValue.set(modalHostRaw());
                        } else if (mt === "ip-cidr" && modalIpRaw()) {
                          modalValue.set(modalIpRaw());
                        }
                      }}
                    />
                  </View>
                )}

                <View class="flex-col gap-1">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("connRuleModalValue")}
                  </Text>
                  <Input
                    value={modalValue()}
                    onChange={({ value }) => modalValue.set(value)}
                    class="h-[34px] px-3 rounded-[9px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.06] dark:border-white/[0.09] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                  />
                </View>

                <View class="flex-col gap-1">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("connRuleModalTarget")}
                  </Text>
                  <AppleSelect
                    value={modalTarget()}
                    items={
                      modalScope() === "profile" && selectedProfile()
                        ? [
                            { value: "DIRECT", title: t("customRuleTargetDirect") },
                            { value: "PROXY", title: t("customRuleTargetProxy") },
                            { value: "REJECT", title: t("customRuleTargetReject") },
                            ...liveGroupOptions().map((name) => ({ value: name, title: name })),
                          ]
                        : [
                            { value: "DIRECT", title: t("customRuleTargetDirect") },
                            { value: "PROXY", title: t("customRuleTargetProxy") },
                            { value: "REJECT", title: t("customRuleTargetReject") },
                          ]
                    }
                    accessibilityLabel={t("connRuleModalTarget")}
                    onChange={modalTarget.set}
                  />
                </View>

                <View class="flex-row items-center justify-between gap-2">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("customRulePosPrepend")} / {t("customRulePosAppend")}
                  </Text>
                  <AppleSegmented<CustomRulePosition>
                    size="sm"
                    class="w-[150px]"
                    value={modalPosition()}
                    options={[
                      { value: "prepend", label: t("customRulePosPrepend") },
                      { value: "append", label: t("customRulePosAppend") },
                    ]}
                    onChange={modalPosition.set}
                  />
                </View>
              </View>

              <View class="flex-row items-center gap-2 px-4 py-3 border-t border-black/[0.06] dark:border-white/[0.08]">
                <AppleButton
                  size="sm"
                  variant="secondary"
                  class="flex-1"
                  label={t("cancel")}
                  onPress={() => ruleModalOpen.set(false)}
                />
                <AppleButton
                  size="sm"
                  variant="primary"
                  class="flex-1"
                  disabled={!modalValue().trim()}
                  label={t("connRuleModalConfirm")}
                  onPress={() => void handleConfirmRuleModal()}
                />
              </View>
            </View>
          </View>
        )}
      </View>
    </View>
  );
}
