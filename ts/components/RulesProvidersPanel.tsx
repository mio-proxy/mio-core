import { List, Scroll, Text, View, computed, effect, platform, signal } from "nsh";
import { Input } from "nsh/base";
import { formatBytes } from "../format";
import { maskDomainOrIp } from "../privacy";
import {
  privacyMode,
  proxyProviders,
  refreshRulesAndProviders,
  ruleProviders,
  rulesProvidersLoading,
  runtimeRules,
  selectedProfile,
  serviceStatus,
  supportsProxyProviderUpdate,
  supportsRuleProviderUpdate,
  t,
  updateProxyProviderAction,
  updateRuleProviderAction,
  updatingProviderName,
} from "../store";
import { useAccentPalette } from "../theme";
import type { ProxyProviderItem, RuleProviderItem, RuntimeRuleItem } from "../types";
import {
  AppleButton,
  AppleCard,
  TABULAR_NUMS_STYLE,
  inputSurfaceClass,
  isDark,
} from "./AppleUI";
import { RefreshCwIcon, SearchIcon, ShieldIcon, XIcon } from "./Icons";

function formatShortTimestamp(raw?: string): string {
  if (!raw) return "";
  const d = new Date(raw);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function RulesProvidersPanel() {
  const isMobile = !platform.desktop;
  const dark = () => isDark();
  const accent = () => useAccentPalette();
  const query = signal("");

  effect(() => {
    void serviceStatus();
    void selectedProfile()?.id;
    queueMicrotask(() => void refreshRulesAndProviders());
  });

  const filteredRules = computed<RuntimeRuleItem[]>(() => {
    const q = query().trim().toLowerCase();
    const list = runtimeRules();
    if (!q) return list;
    return list.filter(
      (r) =>
        r.type.toLowerCase().includes(q) ||
        r.payload.toLowerCase().includes(q) ||
        r.proxy.toLowerCase().includes(q),
    );
  });

  const compactRuleList = () => filteredRules().length > 0 && filteredRules().length <= 6;

  const renderRuleRow = (row: RuntimeRuleItem) => (
    <View class="px-3.5 py-2 border-b border-black/[0.045] dark:border-white/[0.05] last:border-b-0 flex-row items-center gap-2.5">
      <Text
        class="w-[34px] text-[11px] font-medium text-[#6E6E73] dark:text-[#AEAEB2] shrink-0"
        style={TABULAR_NUMS_STYLE}
      >
        {`#${row.index}`}
      </Text>
      <View class="px-2 py-0.5 rounded-[6px] bg-black/[0.055] dark:bg-white/[0.09] shrink-0">
        <Text class="text-[10.5px] font-semibold text-[#3A3A3C] dark:text-[#E5E5EA]">
          {row.type}
        </Text>
      </View>
      <Text class="flex-1 min-w-0 text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
        {row.payload
          ? maskDomainOrIp(row.payload, privacyMode())
          : "—"}
      </Text>
      <View
        class="px-2 py-0.5 rounded-[6px] shrink-0"
        style={{ backgroundColor: accent().softBg }}
      >
        <Text
          class="text-[11px] font-semibold truncate max-w-[140px]"
          style={{ color: accent().icon }}
        >
          {row.proxy}
        </Text>
      </View>
    </View>
  );

  const renderProxyProviderRow = (item: ProxyProviderItem) => {
    const updating = () => updatingProviderName() === item.name;
    const sub = item.subscriptionInfo;
    const used = sub ? (sub.upload ?? 0) + (sub.download ?? 0) : 0;
    const total = sub?.total ?? 0;
    const updatedText = formatShortTimestamp(item.updatedAt);

    return (
      <View class="flex-row items-center justify-between gap-2.5 py-2.5 border-b border-black/[0.05] dark:border-white/[0.06] last:border-b-0">
        <View class="flex-1 min-w-0 gap-0.5">
          <View class="flex-row items-center gap-1.5 min-w-0 flex-wrap">
            <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
              {item.name}
            </Text>
            <View class="px-1.5 py-0.5 rounded-[5px] bg-black/[0.05] dark:bg-white/[0.08]">
              <Text class="text-[10px] font-semibold text-[#5C5C62] dark:text-[#AEAEB2]">
                {item.vehicleType}
              </Text>
            </View>
            <View
              class="px-1.5 py-0.5 rounded-[5px]"
              style={{ backgroundColor: accent().softBg }}
            >
              <Text class="text-[10px] font-semibold" style={{ color: accent().icon }}>
                {t("providerNodesCount", { count: String(item.count) })}
              </Text>
            </View>
          </View>
          <View class="flex-row items-center gap-2 flex-wrap">
            {total > 0 && (
              <Text
                class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93]"
                style={TABULAR_NUMS_STYLE}
              >
                {`${formatBytes(used)} / ${formatBytes(total)}`}
              </Text>
            )}
            {updatedText !== "" && (
              <Text
                class="text-[11px] text-[#6E6E73] dark:text-[#AEAEB2]"
                style={TABULAR_NUMS_STYLE}
              >
                {updatedText}
              </Text>
            )}
          </View>
        </View>
        {supportsProxyProviderUpdate() && (
          <AppleButton
            size="sm"
            variant="secondary"
            disabled={updating()}
            label={t("providerUpdate")}
            onPress={() => void updateProxyProviderAction(item.name)}
          />
        )}
      </View>
    );
  };

  const renderRuleProviderRow = (item: RuleProviderItem) => {
    const updating = () => updatingProviderName() === item.name;
    const updatedText = formatShortTimestamp(item.updatedAt);

    return (
      <View class="flex-row items-center justify-between gap-2.5 py-2.5 border-b border-black/[0.05] dark:border-white/[0.06] last:border-b-0">
        <View class="flex-1 min-w-0 gap-0.5">
          <View class="flex-row items-center gap-1.5 min-w-0 flex-wrap">
            <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
              {item.name}
            </Text>
            <View class="px-1.5 py-0.5 rounded-[5px] bg-black/[0.05] dark:bg-white/[0.08]">
              <Text class="text-[10px] font-semibold text-[#5C5C62] dark:text-[#AEAEB2]">
                {item.format ? `${item.behavior} · ${item.format}` : item.behavior}
              </Text>
            </View>
            {item.ruleCount > 0 && (
              <View
                class="px-1.5 py-0.5 rounded-[5px]"
                style={{ backgroundColor: accent().softBg }}
              >
                <Text class="text-[10px] font-semibold" style={{ color: accent().icon }}>
                  {t("providerRulesCount", { count: String(item.ruleCount) })}
                </Text>
              </View>
            )}
          </View>
          <View class="flex-row items-center gap-2 flex-wrap">
            <Text class="text-[11px] text-[#5C5C62] dark:text-[#AEAEB2]">
              {item.vehicleType}
            </Text>
            {updatedText !== "" && (
              <Text
                class="text-[11px] text-[#6E6E73] dark:text-[#AEAEB2]"
                style={TABULAR_NUMS_STYLE}
              >
                {updatedText}
              </Text>
            )}
          </View>
        </View>
        {supportsRuleProviderUpdate() && (
          <AppleButton
            size="sm"
            variant="secondary"
            disabled={updating()}
            label={t("providerUpdate")}
            onPress={() => void updateRuleProviderAction(item.name)}
          />
        )}
      </View>
    );
  };

  return (
    <View class="flex-1 flex-col min-h-0 gap-3">
      {/* Toolbar */}
      <View class="flex-row items-center gap-2 shrink-0">
        <View
          class={`flex-1 min-w-0 ${isMobile ? "h-[42px] px-3 rounded-[11px]" : "h-[34px] px-3 rounded-[9px]"} ${inputSurfaceClass()} flex-row items-center gap-2`}
        >
          <SearchIcon size={isMobile ? 16 : 14} color={dark() ? "#AEAEB2" : "#5A5A60"} />
          <Input
            value={query()}
            onChange={({ value }) => query.set(value)}
            placeholder={t("rulesSearchPlaceholder")}
            style={isMobile ? { placeholderColor: dark() ? "#AEAEB2" : "#5A5A60" } : undefined}
            class={`flex-1 ${isMobile ? "text-[15px]" : "text-[13px]"} text-[#1D1D1F] dark:text-[#F5F5F7]`}
          />
          {query().length > 0 && (
            <View
              role="button"
              accessible
              accessibilityLabel={t("cancel")}
              onPress={() => query.set("")}
              class="p-1 rounded-[5px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
            >
              <XIcon size={12} color={dark() ? "#98989D" : "#515156"} />
            </View>
          )}
        </View>

        <View class="px-2.5 h-[30px] rounded-full bg-black/[0.05] dark:bg-white/[0.08] items-center justify-center shrink-0">
          <Text
            class="text-[11.5px] font-semibold text-[#515156] dark:text-[#AEAEB2]"
            style={TABULAR_NUMS_STYLE}
          >
            {`${filteredRules().length} / ${runtimeRules().length}`}
          </Text>
        </View>

        <View
          role="button"
          accessible
          accessibilityLabel={t("rulesRefresh")}
          onPress={() => {
            if (!rulesProvidersLoading()) void refreshRulesAndProviders();
          }}
          class={`${isMobile ? "h-[42px] px-3" : "h-[34px] px-3"} rounded-[9px] bg-black/[0.05] hover:bg-black/[0.09] dark:bg-white/[0.08] dark:hover:bg-white/[0.13] flex-row items-center gap-1.5 shrink-0`}
        >
          <View class={rulesProvidersLoading() ? "animate-spin motion-reduce:animate-none" : ""}>
            <RefreshCwIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />
          </View>
          {!isMobile && (
            <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
              {t("rulesRefresh")}
            </Text>
          )}
        </View>
      </View>

      <View class="flex-1 min-h-0 flex-col gap-3">
        {/* Providers Section */}
        {(proxyProviders().length > 0 || ruleProviders().length > 0) && (
          <Scroll class="shrink-0 max-h-[240px]">
            <View class={isMobile ? "flex-col gap-2.5" : "flex-row gap-3 flex-wrap"}>
              {proxyProviders().length > 0 && (
                <AppleCard class={isMobile ? "w-full" : "flex-1 min-w-[280px]"} title={t("proxyProvidersTitle")}>
                  <View class="flex-col">
                    {proxyProviders().map(renderProxyProviderRow)}
                  </View>
                </AppleCard>
              )}
              {ruleProviders().length > 0 && (
                <AppleCard class={isMobile ? "w-full" : "flex-1 min-w-[280px]"} title={t("ruleProvidersTitle")}>
                  <View class="flex-col">
                    {ruleProviders().map(renderRuleProviderRow)}
                  </View>
                </AppleCard>
              )}
            </View>
          </Scroll>
        )}

        {/* Live Rules List (compact natural height for <= 6 rows, virtualized List otherwise) */}
        <View
          class={
            compactRuleList()
              ? "shrink-0 rounded-[14px] bg-white/84 dark:bg-[#2B2B2E]/78 border border-black/[0.06] dark:border-white/[0.09] overflow-hidden flex-col"
              : "flex-1 min-h-0 rounded-[14px] bg-white/84 dark:bg-[#2B2B2E]/78 border border-black/[0.06] dark:border-white/[0.09] overflow-hidden flex-col"
          }
        >
          <View class="px-3.5 py-2.5 border-b border-black/[0.06] dark:border-white/[0.08] flex-row items-center justify-between shrink-0">
            <View class="flex-row items-center gap-1.5">
              <ShieldIcon size={14} color={accent().icon} />
              <Text class="text-[12.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("rulesSectionTitle")}
              </Text>
            </View>
            {proxyProviders().length === 0 && ruleProviders().length === 0 && (
              <Text class="text-[11px] text-[#6E6E73] dark:text-[#AEAEB2]">{t("providersEmpty")}</Text>
            )}
          </View>

          {compactRuleList() ? (
            <View class="flex-col pb-1">
              {filteredRules().map(renderRuleRow)}
            </View>
          ) : (
            <List
              class="flex-1 min-h-0"
              estimatedItemSize={38}
              each={filteredRules()}
              keyExtractor={(item) => `${item.index}:${item.type}:${item.payload}:${item.proxy}`}
              empty={
                <View class="flex-1 items-center justify-center p-6">
                  <Text class="text-[13px] text-[#5C5C62] dark:text-[#AEAEB2]">
                    {t("rulesEmpty")}
                  </Text>
                </View>
              }
            >
              {(item) => renderRuleRow(item())}
            </List>
          )}
        </View>
      </View>
    </View>
  );
}
