import { Image, List, Scroll, Text, View, computed, createMotion, effect, signal } from "nsh";
import { Input } from "nsh/base";
import {
  AppleButton,
  AppleCard,
  AppleIconButton,
  AppleSegmented,
  TABULAR_NUMS_STYLE,
  cardSurfaceClass,
  inputSurfaceClass,
  isDark,
  isFrostedGlass,
} from "../components/AppleUI";
import { ActivityIcon, AppWindowIcon, CopyIcon, SearchIcon, TrashIcon, XIcon } from "../components/Icons";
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
  t,
} from "../store";
import type { ConnectionFilter, ConnectionItem } from "../types";

export function ConnectionsPage() {
  const query = signal("");
  const filter = signal<ConnectionFilter>("all");
  const selectedId = signal<string | null>(null);
  const dark = () => isDark();
  const drawerMotion = createMotion({ initial: { opacity: 0, translateX: 32 } });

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

  const selectedConn = computed<ConnectionItem | null>(() => {
    const id = selectedId();
    if (!id) return null;
    return connections().find((c) => c.id === id) ?? null;
  });

  const groupNameSet = computed(() => new Set(groups().map((g) => g.name.toLowerCase())));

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

  const detailRow = (label: string, value: string) => (
    <View selectable class="flex-col gap-0.5 py-2 border-b border-black/[0.05] dark:border-white/[0.06]">
      <Text class="text-[11px] font-medium text-[#5C5C62] dark:text-[#8E8E93]">{label}</Text>
      <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">{value || "—"}</Text>
    </View>
  );

  return (
    <View class="flex-1 flex-col min-h-0 p-4 gap-3.5">
      <View class="flex-row items-center justify-between gap-2.5 shrink-0 flex-wrap">
        <AppleIconButton
          size="md"
          variant="destructive"
          accessibilityLabel={t("connCloseAll")}
          icon={<TrashIcon size={15} color="#FF3B30" />}
          onPress={() => void closeAllConnectionsAction()}
        />

        <View class={`flex-1 min-w-[200px] h-[34px] px-3 rounded-[9px] ${inputSurfaceClass()} flex-row items-center gap-2`}>
          <SearchIcon size={14} color={dark() ? "#8E8E93" : "#5C5C62"} />
          <Input
            value={query()}
            onChange={({ value }) => query.set(value)}
            placeholder={t("connSearchPlaceholder")}
            class="flex-1 text-[13px] text-[#1D1D1F] dark:text-[#F5F5F7]"
          />
        </View>

        <View class="flex-row items-center gap-2.5 shrink-0">
          <AppleSegmented<ConnectionFilter>
            size="sm"
            class="w-[216px]"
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
              {filtered().length}
            </Text>
          </View>
        </View>
      </View>

      <View class="relative flex-1 min-h-0 min-w-0">
        <List
          testID="connections-list"
          class="flex-1 min-h-0"
          contentClass="gap-2 pb-2"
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
                        <Text class="text-[10.5px] font-bold uppercase text-[#3A3A3C] dark:text-[#D1D1D6]">
                          {item().metadata.network || "TCP"}
                        </Text>
                      </View>
                      <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] flex-1 truncate">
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
                          class={`text-[10.5px] font-semibold ${
                            item().active ? "text-[#248A3D] dark:text-[#30D158]" : "text-[#5C5C62] dark:text-[#8E8E93]"
                          }`}
                        >
                          {item().active ? t("connFilterActive") : t("connFilterClosed")}
                        </Text>
                      </View>
                    </View>
                  </View>

                  <View class="flex-row items-center justify-between gap-2 mt-1.5">
                    <Text class="text-[11.5px] text-[#515156] dark:text-[#98989D] flex-1 truncate">
                      {procName() ? `${procName()} · ` : ""}
                      {item().metadata.type} · {item().rule || "final"} →{" "}
                      {maskChain(item().chains, privacyMode(), groupNameSet()).join(" / ") || "direct"}
                    </Text>
                    <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#AEAEB2] shrink-0" style={TABULAR_NUMS_STYLE}>
                      ↑ {formatBytes(item().upload)} · ↓ {formatBytes(item().download)}
                    </Text>
                  </View>
                </View>
              </View>
            );
          }}
        </List>

        {selectedConn() && (
          <View class="absolute inset-0 flex-row justify-end">
            <View
              accessible
              accessibilityLabel={t("cancel")}
              onPress={() => selectedId.set(null)}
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
                  onPress={() => selectedId.set(null)}
                  class="p-1.5 rounded-[7px] hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
                >
                  <XIcon size={13} color={dark() ? "#98989D" : "#5C5C62"} />
                </View>
              </View>

              <Scroll class="flex-1 min-h-0" contentClass="px-4 pb-4 flex-col">
                {(() => {
                  const c = selectedConn();
                  if (!c) return null;
                  const masked = privacyMode();
                  const hostOrIp = c.metadata.host.trim() || c.metadata.destinationIP.trim();
                  const hostMatchType = c.metadata.host.trim() ? "domain" : "ip-cidr";
                  const procName = extractProcessName(c.metadata.processPath);
                  return (
                    <View class="flex-col">
                      {detailRow(t("connDetailHost"), maskDomainOrIp(c.metadata.host || c.metadata.destinationIP, masked))}
                      {detailRow(t("connDetailAddress"), maskAddress(c.metadata.destinationIP, c.metadata.destinationPort, masked))}
                      {detailRow(t("connDetailSource"), maskAddress(c.metadata.sourceIP, c.metadata.sourcePort, masked))}
                      {detailRow(t("connDetailInbound"), `${c.metadata.type} (${c.metadata.network})`)}
                      {detailRow(t("connDetailProtocol"), c.metadata.protocol || c.metadata.dnsMode || "—")}
                      {detailRow(t("connDetailRule"), c.rulePayload ? `${c.rule} (${maskDomainOrIp(c.rulePayload, masked)})` : c.rule)}
                      {detailRow(t("connDetailChain"), maskChain(c.chains, masked, groupNameSet()).join(" → "))}
                      <View selectable class="flex-col gap-1 py-2 border-b border-black/[0.05] dark:border-white/[0.06]">
                        <Text class="text-[11px] font-medium text-[#5C5C62] dark:text-[#8E8E93]">{t("connDetailProcess")}</Text>
                        <View class="flex-row items-center gap-2 min-w-0">
                          {renderProcessIcon(c.metadata.processPath || "", "w-6 h-6", "w-4 h-4", 13)}
                          <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] flex-1">
                            {maskProcessPath(c.metadata.processPath, masked) || "—"}
                          </Text>
                        </View>
                      </View>
                      {detailRow(t("connDetailTraffic"), `↑ ${formatBytes(c.upload)} / ↓ ${formatBytes(c.download)}`)}
                      {detailRow(t("connDetailStart"), formatDateTime(c.start))}

                      {(hostOrIp || procName) && (
                        <View class="flex-col gap-2 py-2.5 border-b border-black/[0.05] dark:border-white/[0.06]">
                          <Text class="text-[11px] font-medium text-[#5C5C62] dark:text-[#8E8E93]">
                            {t("connQuickRulesTitle")}
                          </Text>
                          {hostOrIp && (
                            <View class="flex-row items-center gap-1.5 flex-wrap">
                              <AppleButton
                                size="sm"
                                variant="secondary"
                                label={t("connQuickDirectDomain")}
                                onPress={() =>
                                  void addCustomRule({
                                    matchType: hostMatchType,
                                    value: hostOrIp,
                                    target: "DIRECT",
                                    position: "prepend",
                                  })
                                }
                              />
                              <AppleButton
                                size="sm"
                                variant="secondary"
                                label={t("connQuickProxyDomain")}
                                onPress={() =>
                                  void addCustomRule({
                                    matchType: hostMatchType,
                                    value: hostOrIp,
                                    target: "PROXY",
                                    position: "prepend",
                                  })
                                }
                              />
                              <AppleButton
                                size="sm"
                                variant="destructive"
                                label={t("connQuickRejectDomain")}
                                onPress={() =>
                                  void addCustomRule({
                                    matchType: hostMatchType,
                                    value: hostOrIp,
                                    target: "REJECT",
                                    position: "prepend",
                                  })
                                }
                              />
                            </View>
                          )}
                          {procName && (
                            <View class="flex-row items-center gap-1.5 flex-wrap">
                              <AppleButton
                                size="sm"
                                variant="secondary"
                                label={t("connQuickDirectProcess")}
                                onPress={() =>
                                  void addCustomRule({
                                    matchType: "process-name",
                                    value: procName,
                                    target: "DIRECT",
                                    position: "prepend",
                                  })
                                }
                              />
                              <AppleButton
                                size="sm"
                                variant="secondary"
                                label={t("connQuickProxyProcess")}
                                onPress={() =>
                                  void addCustomRule({
                                    matchType: "process-name",
                                    value: procName,
                                    target: "PROXY",
                                    position: "prepend",
                                  })
                                }
                              />
                            </View>
                          )}
                        </View>
                      )}

                      <View class="flex-row items-center gap-2 pt-3">
                        <AppleButton
                          size="sm"
                          variant="secondary"
                          class="flex-1"
                          label={t("connDetailCopy")}
                          icon={<CopyIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                          onPress={() =>
                            void copyToClipboard(
                              maskChain(c.chains, masked, groupNameSet()).join(" -> ") ||
                                maskDomainOrIp(c.metadata.host, masked),
                            )
                          }
                        />
                        {c.active && (
                          <AppleButton
                            size="sm"
                            variant="destructive"
                            label={t("connDetailClose")}
                            onPress={() => void closeConnectionById(c.id)}
                          />
                        )}
                      </View>
                    </View>
                  );
                })()}
              </Scroll>
            </View>
          </View>
        )}
      </View>
    </View>
  );
}
