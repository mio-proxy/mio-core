import { Scroll, Text, View, computed, platform, signal, type ViewStyle } from "nsh";
import { Input, Menu, MenuItem, MenuSeparator } from "nsh/base";
import {
  AppleButton,
  AppleCard,
  AppleIconButton,
  AppleSegmented,
  AppleSelect,
  AppleSwitch,
  CircularIconButton,
  TABULAR_NUMS_STYLE,
  TrafficChart,
  cardSurfaceClass,
  isDark,
} from "../components/AppleUI";
import { OutboundMapCanvas } from "../components/OutboundMapCanvas";
import {
  ActivityIcon,
  CheckIcon,
  ChevronRightIcon,
  CopyIcon,
  EditIcon,
  FileCodeIcon,
  GlobeIcon,
  PauseIcon,
  PlayIcon,
  RefreshCwIcon,
  RotateCcwIcon,
  StopSquareIcon,
  TerminalIcon,
  TerminalSquareIcon,
  XIcon,
  ZapIcon,
} from "../components/Icons";
import { formatBytes, formatDateTime, formatSpeed, formatUptime } from "../format";
import {
  formatCoordinates,
  formatOutboundAsnIsp,
  formatOutboundLocation,
  formatOutboundPinLabel,
} from "../outboundIp";
import { maskDomainOrIp } from "../privacy";
import {
  activeTab,
  availableModes,
  connections,
  connectivityResults,
  copyOutboundIp,
  copyProxyCommand,
  getAppBrand,
  getCoreCapabilities,
  groups,
  ioSummary,
  kernelInfo,
  lastStartError,
  logs,
  openTerminalWithCurrentProxy,
  openWebUIInBrowser,
  outboundIp,
  preferences,
  privacyMode,
  privilegeStatus,
  profiles,
  refreshOutboundIp,
  requestTunToggle,
  resetRuntimeOverrides,
  selectProfile,
  selectedProfile,
  serviceStatus,
  setOutboundModeAction,
  t,
  testConnectivityAll,
  toggleService,
  trafficStats,
  updatePreferences,
  uptimeSeconds,
} from "../store";
import { useAccentPalette } from "../theme";
import type { LogLevel, OutboundMode, ProxyScope } from "../types";

const DESKTOP_MAIN_COL_STYLE: ViewStyle = { flexGrow: 1.6, flexShrink: 1, flexBasis: 0 };
const DESKTOP_SIDE_COL_STYLE: ViewStyle = { flexGrow: 1, flexShrink: 1, flexBasis: 0 };
const DESKTOP_EVEN_COL_STYLE: ViewStyle = { flexGrow: 1, flexShrink: 1, flexBasis: 0 };

const LOG_LEVEL_ITEMS = [
  { value: "trace", title: "trace" },
  { value: "debug", title: "debug" },
  { value: "info", title: "info" },
  { value: "warn", title: "warn" },
  { value: "error", title: "error" },
  { value: "fatal", title: "fatal" },
  { value: "panic", title: "panic" },
];

export function DashboardPage() {
  const brand = getAppBrand();
  const isMobile = !platform.desktop;
  const editingPort = signal(false);
  const portDraft = signal(String(preferences().mixedPort));

  const prefs = () => preferences();
  const stats = () => trafficStats();
  const uploadHistory = computed(() => trafficStats().uploadHistory);
  const downloadHistory = computed(() => trafficStats().downloadHistory);
  const summary = () => ioSummary();
  const dark = () => isDark();
  const activeConns = () => connections().filter((c) => c.active).length;

  const isRunning = () => serviceStatus() === "running";
  const isBusy = () => {
    const s = serviceStatus();
    return s === "starting" || s === "restarting" || s === "stopping";
  };
  const showDashboardMetrics = () => serviceStatus() === "running" || serviceStatus() === "restarting";
  const showStartupSelector = () => !showDashboardMetrics();
  const canEditOverrides = () =>
    (showStartupSelector() || getCoreCapabilities().hotPatchOverrides) && !isBusy();

  const commitPortEdit = () => {
    const parsed = Number(portDraft().trim());
    if (Number.isInteger(parsed) && parsed > 0 && parsed <= 65535) {
      editingPort.set(false);
      void updatePreferences({ mixedPort: parsed }, { restartCore: true });
    }
  };

  const getModeLabel = (mode: OutboundMode): string => {
    switch (mode.toLowerCase()) {
      case "global":
        return t("modeGlobal");
      case "direct":
        return t("modeDirect");
      case "rule":
        return t("modeRule");
      default:
        return mode;
    }
  };

  const renderStartupProfileCard = () => (
    <AppleCard
      title={t("cardStartupProfile")}
      icon={<FileCodeIcon size={15} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
      right={
        <AppleButton
          size="sm"
          variant="ghost"
          label={t("startupGoCreate")}
          onPress={() => activeTab.set("profiles")}
        />
      }
    >
      <View class="flex-col gap-2">
        {kernelInfo().installed && kernelInfo().supported === false && (
          <View class="mb-1 px-3 py-2 rounded-[9px] bg-[#FF9500]/12 dark:bg-[#FF9F0A]/16 border border-[#FF9500]/30 flex-row items-center justify-between gap-2">
            <Text class="text-[12px] text-[#C96400] dark:text-[#FF9F0A] flex-1">
              {kernelInfo().versionError || t("kernelUnsupported", { min: brand.minKernelLabel ?? "1.14.0" })}
            </Text>
            <AppleButton
              size="sm"
              variant="secondary"
              label={t("navSettings")}
              onPress={() => activeTab.set("settings")}
            />
          </View>
        )}

        {profiles().length === 0 ? (
          <View class="py-8 items-center justify-center gap-2.5">
            <Text class="text-[13px] text-[#5C5C62] dark:text-[#98989D] text-center">
              {t("startupProfileEmptyHint")}
            </Text>
            <AppleButton
              size="sm"
              variant="primary"
              label={t("profilesAdd")}
              onPress={() => activeTab.set("profiles")}
            />
          </View>
        ) : (
          <View class="flex-col gap-1.5">
            {profiles().map((item) => {
              const selected = () => selectedProfile()?.id === item.id;
              const accent = () => useAccentPalette();
              return (
                <View
                  role="button"
                  accessible
                  onPress={() => {
                    if (!isBusy()) void selectProfile(item.id);
                  }}
                  class={`flex-row items-center justify-between gap-3 pl-2.5 pr-3.5 py-2.5 rounded-[11px] border transition-colors duration-150 ${
                    selected()
                      ? "border-black/[0.05] dark:border-white/[0.08]"
                      : "bg-black/[0.02] hover:bg-black/[0.045] border-black/[0.04] dark:bg-white/[0.03] dark:hover:bg-white/[0.07] dark:border-white/[0.05]"
                  }`}
                  style={selected() ? { backgroundColor: accent().softBg } : undefined}
                >
                  <View class="flex-row items-center gap-2.5 flex-1 min-w-0">
                    <View
                      class="w-[3px] h-7 rounded-full shrink-0"
                      style={{ backgroundColor: selected() ? accent().solid : "transparent" }}
                    />
                    <View
                      class="w-8 h-8 rounded-[9px] items-center justify-center shrink-0"
                      style={
                        selected()
                          ? { backgroundColor: dark() ? "rgba(255,255,255,0.12)" : "rgba(255,255,255,0.72)" }
                          : { backgroundColor: dark() ? "rgba(255,255,255,0.06)" : "rgba(0,0,0,0.04)" }
                      }
                    >
                      <FileCodeIcon
                        size={15}
                        color={selected() ? accent().icon : dark() ? "#98989D" : "#515156"}
                      />
                    </View>
                    <View class="flex-1 min-w-0 gap-0.5">
                      <View class="flex-row items-center gap-2 min-w-0">
                        <Text
                          class={`text-[13.5px] truncate ${
                            selected()
                              ? "font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                              : "font-medium text-[#3A3A3C] dark:text-[#E5E5EA]"
                          }`}
                        >
                          {item.name}
                        </Text>
                        <View class="px-1.5 py-0.5 rounded-full bg-black/[0.05] dark:bg-white/[0.08] shrink-0">
                          <Text class="text-[10px] font-medium text-[#515156] dark:text-[#AEAEB2]">
                            {item.type === "remote" ? t("profilesRemote") : t("profilesLocal")}
                          </Text>
                        </View>
                      </View>
                      <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93] truncate" style={TABULAR_NUMS_STYLE}>
                        {t("profilesUpdatedAt")} {formatDateTime(item.updatedAt)}
                      </Text>
                    </View>
                  </View>

                  {selected() ? (
                    <View
                      class="w-5 h-5 rounded-full items-center justify-center shrink-0"
                      style={{ backgroundColor: accent().solid }}
                    >
                      <CheckIcon size={11} color="#FFFFFF" />
                    </View>
                  ) : (
                    <View class="w-[18px] h-[18px] rounded-full border border-black/[0.20] dark:border-white/[0.24] shrink-0" />
                  )}
                </View>
              );
            })}
          </View>
        )}

        {Boolean(lastStartError()) && (
          <View class="mt-1 px-3 py-2 rounded-[9px] bg-[#FF3B30]/10 dark:bg-[#FF453A]/15 border border-[#FF3B30]/25">
            <Text class="text-[12px] text-[#C92A22] dark:text-[#FF6961] line-clamp-3">
              {lastStartError()}
            </Text>
          </View>
        )}
      </View>
    </AppleCard>
  );

  const renderOutboundIpCard = () => {
    const ipState = () => outboundIp();
    const info = () => ipState().info;
    const masked = () => privacyMode();
    const accent = () => useAccentPalette();
    const badgeLabel = () => (info()?.viaProxy ? t("outboundIpViaProxy") : t("outboundIpDirect"));
    const ccText = () => {
      const cur = info();
      if (!cur) return "--";
      return masked() ? "••" : cur.countryCode || "--";
    };
    const coordsText = () => {
      const cur = info();
      if (!cur) return "";
      const c = formatCoordinates(cur.latitude, cur.longitude, masked());
      return c ? (masked() ? c : `${c} · ${cur.source}`) : masked() ? "" : cur.source;
    };

    return (
      <View
        class={`rounded-[14px] ${cardSurfaceClass()} relative overflow-hidden min-w-0 flex-col`}
        style={DESKTOP_MAIN_COL_STYLE}
      >
        <View class="pointer-events-none absolute inset-0">
          <OutboundMapCanvas
            latitude={masked() ? null : (info()?.latitude ?? null)}
            longitude={masked() ? null : (info()?.longitude ?? null)}
            countryCode={masked() ? "" : (info()?.countryCode || "")}
            active={Boolean(info()?.viaProxy)}
            loading={ipState().loading}
            accentColor={accent().solid}
            lang={prefs().language}
            label={(() => {
              const cur = info();
              return cur ? formatOutboundPinLabel(cur, masked(), prefs().language) : "";
            })()}
            focusX={0.75}
            focusY={0.54}
          />
        </View>

        <View class="relative flex-1 flex-col justify-between px-4 pt-3.5 pb-4 min-w-0">
          <View class="flex-row items-center justify-between gap-2">
            <View class="flex-row items-center gap-2 min-w-0">
              <Text class="text-[13px] font-semibold tracking-[-0.01em] text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                {t("cardOutboundIp")}
              </Text>
              {info() && (
                <View
                  class="px-2 py-0.5 rounded-full shrink-0"
                  style={{
                    backgroundColor: info()?.viaProxy
                      ? dark()
                        ? "rgba(48,209,88,0.22)"
                        : "rgba(26,127,55,0.14)"
                      : dark()
                        ? "rgba(255,255,255,0.12)"
                        : "rgba(0,0,0,0.07)",
                  }}
                >
                  <Text
                    class={`text-[10.5px] font-semibold ${
                      info()?.viaProxy
                        ? "text-[#146C2E] dark:text-[#30D158]"
                        : "text-[#515156] dark:text-[#AEAEB2]"
                    }`}
                  >
                    {badgeLabel()}
                  </Text>
                </View>
              )}
            </View>

            <View
              role="button"
              accessible
              accessibilityLabel={t("outboundIpRefresh")}
              onPress={() => {
                if (!ipState().loading) void refreshOutboundIp();
              }}
              class={`w-[28px] h-[28px] rounded-full items-center justify-center shrink-0 border transition-all duration-150 active:scale-[0.94] bg-white/82 hover:bg-white/95 border-black/[0.09] shadow-[0_1px_2px_rgba(0,0,0,0.06)] dark:bg-[#1C1C1E]/80 dark:hover:bg-[#2C2C2E]/95 dark:border-white/[0.14] ${
                ipState().loading ? "opacity-60" : ""
              }`}
            >
              <View class={ipState().loading ? "animate-pulse motion-reduce:animate-none" : ""}>
                <RefreshCwIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />
              </View>
            </View>
          </View>

          <View class="flex-col gap-1 max-w-[64%] min-w-0 pb-0.5">
            {(() => {
              const cur = info();
              if (!cur) {
                return (
                  <View class="flex-col gap-1.5">
                    <Text class="text-[13.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                      {ipState().loading
                        ? t("outboundIpLoading")
                        : ipState().error
                          ? t("outboundIpFailed")
                          : t("outboundIpUnknown")}
                    </Text>
                    {!ipState().loading && Boolean(ipState().error) && (
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        label={t("outboundIpRefresh")}
                        onPress={() => void refreshOutboundIp()}
                        class="self-start"
                      />
                    )}
                  </View>
                );
              }
              return (
                <>
                  <View class="flex-row items-center gap-2 min-w-0">
                    <View
                      class="px-1.5 py-0.5 rounded-[6px] shrink-0"
                      style={{ backgroundColor: accent().softBg }}
                    >
                      <Text
                        class="text-[10.5px] font-bold tracking-[0.04em]"
                        style={{ color: accent().icon }}
                      >
                        {ccText()}
                      </Text>
                    </View>
                    <Text class="text-[12.5px] font-medium text-[#3A3A3C] dark:text-[#E5E5EA] truncate flex-1">
                      {formatOutboundLocation(cur, masked(), prefs().language)}
                    </Text>
                  </View>

                  <View
                    role="button"
                    accessible
                    accessibilityLabel={t("outboundIpCopyHint")}
                    tooltip={
                      <View class="px-2 py-1 rounded-[7px] bg-[#1D1D1F]/92 dark:bg-[#2C2C2E]/96 border border-white/10">
                        <Text class="text-[11px] font-medium text-white">{t("outboundIpCopyHint")}</Text>
                      </View>
                    }
                    onPress={() => void copyOutboundIp()}
                    class="flex-row items-center gap-1.5 self-start max-w-full rounded-[7px] px-1.5 py-0.5 -mx-1.5 hover:bg-black/[0.05] dark:hover:bg-white/[0.08] active:scale-[0.98] transition-all duration-150"
                  >
                    <Text
                      class="text-[18px] font-bold tracking-[-0.02em] text-[#1D1D1F] dark:text-[#F5F5F7] truncate"
                      style={TABULAR_NUMS_STYLE}
                    >
                      {maskDomainOrIp(cur.ip, masked())}
                    </Text>
                    <CopyIcon size={12.5} color={dark() ? "#AEAEB2" : "#515156"} />
                  </View>

                  <Text class="text-[11.5px] text-[#515156] dark:text-[#C7C7CC] truncate">
                    {formatOutboundAsnIsp(cur, masked())}
                  </Text>

                  {Boolean(coordsText()) && (
                    <Text
                      class="text-[10.5px] text-[#636366] dark:text-[#98989D] truncate"
                      style={TABULAR_NUMS_STYLE}
                    >
                      {coordsText()}
                    </Text>
                  )}
                </>
              );
            })()}
          </View>
        </View>
      </View>
    );
  };

  const renderVerticalModeCard = () => {
    const accent = () => useAccentPalette();
    return (
      <AppleCard title={t("cardMode")} class="min-w-0" style={DESKTOP_SIDE_COL_STYLE}>
        <View class="flex-col gap-1.5">
          {availableModes().map((mode) => {
            const selected = () => prefs().outboundMode === mode;
            const label = getModeLabel(mode);
            return (
              <View
                role="button"
                accessible
                accessibilityLabel={label}
                onPress={() => void setOutboundModeAction(mode)}
                class={`h-[34px] px-2.5 rounded-[9px] flex-row items-center justify-between gap-2 border transition-colors duration-150 active:scale-[0.985] motion-reduce:active:scale-100 ${
                  selected()
                    ? "border-black/[0.05] dark:border-white/[0.08]"
                    : "bg-black/[0.02] hover:bg-black/[0.05] border-black/[0.04] dark:bg-white/[0.03] dark:hover:bg-white/[0.07] dark:border-white/[0.05]"
                }`}
                style={selected() ? { backgroundColor: accent().softBg } : undefined}
              >
                <View class="flex-row items-center gap-2 min-w-0 flex-1">
                  <View
                    class="w-[3px] h-4 rounded-full shrink-0"
                    style={{ backgroundColor: selected() ? accent().solid : "transparent" }}
                  />
                  <Text
                    class={`text-[12.5px] truncate ${
                      selected()
                        ? "font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                        : "font-medium text-[#3A3A3C] dark:text-[#E5E5EA]"
                    }`}
                  >
                    {label}
                  </Text>
                </View>
                {selected() ? (
                  <View
                    class="w-[18px] h-[18px] rounded-full items-center justify-center shrink-0"
                    style={{ backgroundColor: accent().solid }}
                  >
                    <CheckIcon size={10} color="#FFFFFF" />
                  </View>
                ) : (
                  <View class="w-[16px] h-[16px] rounded-full border border-black/[0.18] dark:border-white/[0.22] shrink-0" />
                )}
              </View>
            );
          })}
        </View>
      </AppleCard>
    );
  };

  const renderConnectivityPairs = () => {
    const items = connectivityResults();
    const pairs: (typeof items)[] = [];
    for (let i = 0; i < items.length; i += 2) {
      pairs.push(items.slice(i, i + 2));
    }
    const renderItem = (item: (typeof items)[number]) => {
      const label = t(item.labelKey as Parameters<typeof t>[0]);
      const badgeColor = () => {
        if (item.testing) return "text-[#FF9500]";
        if (item.latencyMs === null) return "text-[#5C5C62] dark:text-[#636366]";
        if (item.latencyMs < 180) return "text-[#34C759] dark:text-[#30D158]";
        if (item.latencyMs < 450) return "text-[#FF9500] dark:text-[#FF9F0A]";
        return "text-[#FF3B30] dark:text-[#FF453A]";
      };
      const valText = () => {
        if (item.testing) return "...";
        if (item.latencyMs === null) return "—";
        return `${item.latencyMs} ms`;
      };
      return (
        <View class="flex-1 min-w-0 flex-row items-center justify-between gap-1.5">
          <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2] truncate">{label}</Text>
          <Text class={`text-[12px] font-semibold shrink-0 ${badgeColor()}`} style={TABULAR_NUMS_STYLE}>
            {valText()}
          </Text>
        </View>
      );
    };
    return (
      <View class="flex-col gap-2">
        {pairs.map((pair, idx) => (
          <View
            class={`flex-row items-center gap-3 ${
              idx > 0 ? "pt-2 border-t border-black/[0.05] dark:border-white/[0.06]" : ""
            }`}
          >
            {renderItem(pair[0]!)}
            {pair[1] ? renderItem(pair[1]) : <View class="flex-1 min-w-0" />}
          </View>
        ))}
      </View>
    );
  };

  const renderMetricsCards = () => (
    <View class="flex-col gap-3 min-w-0">
      <View class="flex-row gap-3 min-w-0">
        <AppleCard
          title={t("cardUpload")}
          class="flex-1 min-w-0"
          right={
            <Text
              class="text-[14px] font-semibold text-[#D97706] dark:text-[#FF9F0A] truncate"
              style={TABULAR_NUMS_STYLE}
            >
              {formatSpeed(stats().uploadSpeed)}
            </Text>
          }
        >
          <View class="flex-col gap-1.5">
            <TrafficChart
              height={56}
              data={uploadHistory()}
              lineColor={dark() ? "#FF9F0A" : "#D97706"}
              fillTopColor={dark() ? "rgba(255,159,10,0.26)" : "rgba(217,119,6,0.22)"}
              fillBottomColor="rgba(217,119,6,0.0)"
            />
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-1 min-w-0">
                <Text class="text-[11px] text-[#5C5C62] dark:text-[#98989D] shrink-0">{t("peakRate")}</Text>
                <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                  {formatSpeed(Math.max(0, ...uploadHistory()))}
                </Text>
              </View>
              <View class="flex-row items-center gap-1 shrink-0">
                <Text class="text-[11px] text-[#5C5C62] dark:text-[#98989D]">{t("statTotal")}</Text>
                <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                  {formatBytes(stats().uploadTotal)}
                </Text>
              </View>
            </View>
          </View>
        </AppleCard>

        <AppleCard
          title={t("cardDownload")}
          class="flex-1 min-w-0"
          right={
            <Text
              class="text-[14px] font-semibold text-[#34C759] dark:text-[#30D158] truncate"
              style={TABULAR_NUMS_STYLE}
            >
              {formatSpeed(stats().downloadSpeed)}
            </Text>
          }
        >
          <View class="flex-col gap-1.5">
            <TrafficChart
              height={56}
              data={downloadHistory()}
              lineColor={dark() ? "#30D158" : "#34C759"}
              fillTopColor={dark() ? "rgba(48,209,88,0.28)" : "rgba(52,199,89,0.22)"}
              fillBottomColor="rgba(52,199,89,0.0)"
            />
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-1 min-w-0">
                <Text class="text-[11px] text-[#5C5C62] dark:text-[#98989D] shrink-0">{t("peakRate")}</Text>
                <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                  {formatSpeed(Math.max(0, ...downloadHistory()))}
                </Text>
              </View>
              <View class="flex-row items-center gap-1 shrink-0">
                <Text class="text-[11px] text-[#5C5C62] dark:text-[#98989D]">{t("statTotal")}</Text>
                <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                  {formatBytes(stats().downloadTotal)}
                </Text>
              </View>
            </View>
          </View>
        </AppleCard>
      </View>

      <View class="flex-row gap-3 items-stretch min-w-0">
        {renderOutboundIpCard()}
        {renderVerticalModeCard()}
      </View>

      <View class="flex-row gap-3 items-stretch min-w-0">
        <View class="flex-row gap-3 items-stretch min-w-0" style={DESKTOP_MAIN_COL_STYLE}>
          <AppleCard title={t("cardStatus")} class="min-w-0" style={DESKTOP_EVEN_COL_STYLE}>
            <View class="flex-col gap-2">
              <View class="flex-row items-center justify-between gap-2">
                <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">{t("statMemory")}</Text>
                <Text class="text-[12.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                  {stats().memoryBytes > 0 ? formatBytes(stats().memoryBytes) : "—"}
                </Text>
              </View>
              <View class="flex-row items-center justify-between gap-2 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
                <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">{t("kernelCurrent")}</Text>
                <Text class="text-[12.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                  {kernelInfo().installed ? kernelInfo().version : "—"}
                </Text>
              </View>
            </View>
          </AppleCard>

          <AppleCard title={t("cardConnections")} class="min-w-0" style={DESKTOP_EVEN_COL_STYLE}>
            <View class="flex-col gap-2">
              <View class="flex-row items-center justify-between gap-2">
                <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">{t("statInbound")}</Text>
                <Text class="text-[12.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                  {summary().inboundCount}
                </Text>
              </View>
              <View class="flex-row items-center justify-between gap-2 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
                <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">
                  {t("statOutbound")} / {t("connFilterActive")}
                </Text>
                <Text class="text-[12.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                  {summary().outboundCount} / {activeConns() > 0 ? activeConns() : "—"}
                </Text>
              </View>
            </View>
          </AppleCard>
        </View>

        <AppleCard
          title={t("cardConnectivity")}
          class="min-w-0"
          style={DESKTOP_SIDE_COL_STYLE}
          right={
            <AppleIconButton
              size="xs"
              variant="ghost"
              accessibilityLabel={t("testConnectivity")}
              icon={
                <View class={connectivityResults().some((c) => c.testing) ? "animate-pulse motion-reduce:animate-none" : ""}>
                  <ZapIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />
                </View>
              }
              onPress={() => void testConnectivityAll()}
            />
          }
        >
          {renderConnectivityPairs()}
        </AppleCard>
      </View>
    </View>
  );

  const renderMobileHero = () => {
    const running = isRunning();
    const busy = isBusy();
    const accent = useAccentPalette();
    const statusLabel = running
      ? t("statusRunning")
      : serviceStatus() === "starting"
        ? t("statusStarting")
        : serviceStatus() === "restarting"
          ? t("statusRestarting")
          : serviceStatus() === "stopping"
            ? t("statusStopping")
            : t("statusStopped");

    return (
      <View class="flex-col gap-3 min-w-0">
        <View
          class="rounded-[18px] p-4 border flex-row items-center justify-between gap-3"
          style={{
            backgroundColor: running
              ? dark()
                ? "rgba(48,209,88,0.14)"
                : "rgba(52,199,89,0.12)"
              : dark()
                ? "rgba(43,43,46,0.92)"
                : "rgba(255,255,255,0.94)",
            borderColor: running
              ? dark()
                ? "rgba(48,209,88,0.34)"
                : "rgba(52,199,89,0.30)"
              : dark()
                ? "rgba(255,255,255,0.10)"
                : "rgba(0,0,0,0.07)",
          }}
        >
          <View class="flex-1 min-w-0 gap-1">
            <Text class={`text-[20px] font-bold tracking-[-0.02em] ${running ? "text-[#248A3D] dark:text-[#30D158]" : "text-[#1D1D1F] dark:text-[#F5F5F7]"}`}>
              {statusLabel}
            </Text>
            <Text class="text-[14px] text-[#515156] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
              {running
                ? `${formatUptime(uptimeSeconds())} · ${selectedProfile()?.name ?? t("profileNone")}`
                : selectedProfile()?.name ?? t("profileNone")}
            </Text>
          </View>
          <View
            role="button"
            accessible
            accessibilityLabel={running ? t("actionStop") : t("actionStart")}
            onPress={() => {
              if (!busy) void toggleService();
            }}
            class="h-[46px] px-5 rounded-full flex-row items-center justify-center gap-2 shrink-0 active:scale-[0.96] transition-transform duration-150"
            style={{
              backgroundColor: running ? "#34C759" : busy ? "#FF9500" : accent.solid,
            }}
          >
            {running ? <PauseIcon size={16} color="#FFFFFF" /> : <PlayIcon size={15} color="#FFFFFF" />}
            <Text class="text-[15px] font-semibold text-white">
              {running ? t("actionStop") : busy ? statusLabel : t("actionStart")}
            </Text>
          </View>
        </View>

        <View class="flex-row gap-3 min-w-0">
          <View
            testID="mobile-open-connections"
            role="button"
            accessible
            accessibilityLabel={t("navConnections")}
            onPress={() => activeTab.set("connections")}
            class="flex-1 min-w-0 rounded-[14px] p-3.5 bg-white/92 dark:bg-[#2B2B2E]/88 border border-black/[0.06] dark:border-white/[0.09] flex-row items-center gap-3 active:scale-[0.97] transition-transform duration-150"
          >
            <View class="w-10 h-10 rounded-[11px] bg-[#007AFF]/12 dark:bg-[#0A84FF]/20 items-center justify-center shrink-0">
              <ActivityIcon size={20} color={dark() ? "#64D2FF" : "#007AFF"} />
            </View>
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-[15px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                {t("navConnections")}
              </Text>
              <Text class="text-[13px] text-[#5C5C62] dark:text-[#98989D]" style={TABULAR_NUMS_STYLE}>
                {`${activeConns()} ${t("connFilterActive")}`}
              </Text>
            </View>
          </View>

          <View
            testID="mobile-open-logs"
            role="button"
            accessible
            accessibilityLabel={t("navLogs")}
            onPress={() => activeTab.set("logs")}
            class="flex-1 min-w-0 rounded-[14px] p-3.5 bg-white/92 dark:bg-[#2B2B2E]/88 border border-black/[0.06] dark:border-white/[0.09] flex-row items-center gap-3 active:scale-[0.97] transition-transform duration-150"
          >
            <View class="w-10 h-10 rounded-[11px] bg-[#FF9500]/12 dark:bg-[#FF9F0A]/20 items-center justify-center shrink-0">
              <TerminalSquareIcon size={20} color={dark() ? "#FF9F0A" : "#D97706"} />
            </View>
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-[15px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                {t("navLogs")}
              </Text>
              <Text class="text-[13px] text-[#5C5C62] dark:text-[#98989D]" style={TABULAR_NUMS_STYLE}>
                {`${logs().length} ${t("logsCountUnit")}`}
              </Text>
            </View>
          </View>
        </View>
      </View>
    );
  };

  if (isMobile) {
    const mobileWidth = signal(0);
    const isTabletWide = () => mobileWidth() >= 640;
    const running = () => isRunning();
    const busy = () => isBusy();
    const accent = () => useAccentPalette();
    const statusLabel = () =>
      running()
        ? t("statusRunning")
        : serviceStatus() === "starting"
          ? t("statusStarting")
          : serviceStatus() === "restarting"
            ? t("statusRestarting")
            : serviceStatus() === "stopping"
              ? t("statusStopping")
              : t("statusStopped");
    const primaryGroup = () =>
      groups().find((g) => g.selectable && Boolean(g.now)) ?? groups().find((g) => Boolean(g.now)) ?? null;
    const singleModeLabel = () => {
      if (availableModes().length !== 1) return "";
      const m = availableModes()[0]!.toLowerCase();
      if (m === "rule") return t("modeRule");
      if (m === "global") return t("modeGlobal");
      if (m === "direct") return t("modeDirect");
      return availableModes()[0]!;
    };
    const heroSubtitle = () =>
      `${running() ? `${formatUptime(uptimeSeconds())} · ` : ""}${selectedProfile()?.name ?? t("profileNone")}${
        singleModeLabel() ? ` · ${singleModeLabel()}` : ""
      }`;

    const renderMobileHeroCard = (stretch = false) => (
      <View
        class={`rounded-[20px] bg-white dark:bg-[#1C1C1E] p-4 flex-row items-center justify-between gap-3 ${
          stretch ? "flex-1" : ""
        }`}
      >
        <View class="flex-row items-center gap-3.5 flex-1 min-w-0">
          <View class="relative w-7 h-7 items-center justify-center shrink-0">
            {running() && (
              <View class="absolute w-7 h-7 rounded-full bg-[#34C759]/20 dark:bg-[#30D158]/22" />
            )}
            <View
              class={`w-3 h-3 rounded-full ${
                running()
                  ? "bg-[#1A7F37] dark:bg-[#30D158]"
                  : busy()
                    ? "bg-[#C55300] dark:bg-[#FF9F0A] animate-pulse"
                    : "bg-[#C7C7CC] dark:bg-[#48484A]"
              }`}
            />
          </View>
          <View class="flex-1 min-w-0 gap-0.5">
            <Text class="text-[22px] font-bold tracking-[-0.02em] text-[#000000] dark:text-[#FFFFFF] truncate">
              {statusLabel()}
            </Text>
            <Text class="text-[14.5px] text-[#636366] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
              {heroSubtitle()}
            </Text>
          </View>
        </View>

        <View
          testID="mobile-hero-toggle"
          role="button"
          accessible
          accessibilityLabel={running() ? t("actionStop") : t("actionStart")}
          onPress={() => {
            if (!busy()) void toggleService();
          }}
          class="h-[46px] px-5 rounded-full flex-row items-center justify-center gap-2 shrink-0 active:opacity-80 transition-opacity duration-100"
          style={{
            backgroundColor: running()
              ? "#D70015"
              : busy()
                ? "#C55300"
                : accent().id === "blue"
                  ? "#0066CC"
                  : accent().id === "orange"
                    ? "#C55300"
                    : accent().id === "green"
                      ? "#1A7F37"
                      : accent().solid,
          }}
        >
          {running() ? <StopSquareIcon size={14} color="#FFFFFF" /> : <PlayIcon size={14} color="#FFFFFF" />}
          <Text class="text-[16px] font-semibold text-white">
            {running() ? t("actionStop") : busy() ? statusLabel() : t("actionStart")}
          </Text>
        </View>
      </View>
    );

    const renderMobileModeSwitcher = () => (
      <AppleSegmented<OutboundMode>
        value={prefs().outboundMode}
        options={availableModes().map((mode) => {
          const lower = mode.toLowerCase();
          if (lower === "rule") return { value: mode, label: t("modeRule") };
          if (lower === "global") return { value: mode, label: t("modeGlobal") };
          if (lower === "direct") return { value: mode, label: t("modeDirect") };
          return { value: mode, label: mode };
        })}
        onChange={(mode) => void setOutboundModeAction(mode)}
      />
    );

    const renderMobileTrafficCard = (stretch = false) => (
      <View
        class={`rounded-[20px] bg-white dark:bg-[#1C1C1E] p-4 flex-col gap-3.5 ${
          stretch ? "flex-1" : ""
        }`}
      >
        <View class="flex-row items-start justify-between gap-4">
          <View class="flex-1 min-w-0 gap-1">
            <View class="flex-row items-center gap-1.5">
              <View class="w-2.5 h-2.5 rounded-full bg-[#1A7F37] dark:bg-[#30D158]" />
              <Text class="text-[13.5px] font-medium text-[#636366] dark:text-[#AEAEB2]">
                {t("cardDownload")}
              </Text>
            </View>
            <Text
              class="text-[22px] font-bold tracking-[-0.02em] text-[#000000] dark:text-[#FFFFFF] truncate"
              style={TABULAR_NUMS_STYLE}
            >
              {formatSpeed(stats().downloadSpeed)}
            </Text>
            <Text class="text-[13px] text-[#636366] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
              {`${t("statTotal")} ${formatBytes(stats().downloadTotal)}`}
            </Text>
          </View>

          <View class="flex-1 min-w-0 gap-1">
            <View class="flex-row items-center gap-1.5">
              <View class="w-2.5 h-2.5 rounded-full bg-[#D97706] dark:bg-[#FF9F0A]" />
              <Text class="text-[13.5px] font-medium text-[#636366] dark:text-[#AEAEB2]">
                {t("cardUpload")}
              </Text>
            </View>
            <Text
              class="text-[22px] font-bold tracking-[-0.02em] text-[#000000] dark:text-[#FFFFFF] truncate"
              style={TABULAR_NUMS_STYLE}
            >
              {formatSpeed(stats().uploadSpeed)}
            </Text>
            <Text class="text-[13px] text-[#636366] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
              {`${t("statTotal")} ${formatBytes(stats().uploadTotal)}`}
            </Text>
          </View>
        </View>

        <TrafficChart
          height={76}
          data={downloadHistory()}
          lineColor={dark() ? "#30D158" : "#1A7F37"}
          fillTopColor={dark() ? "rgba(48,209,88,0.22)" : "rgba(26,127,55,0.18)"}
          fillBottomColor="rgba(26,127,55,0.0)"
          secondaryData={uploadHistory()}
          secondaryLineColor={dark() ? "#FF9F0A" : "#D97706"}
          secondaryFillTopColor={dark() ? "rgba(255,159,10,0.18)" : "rgba(217,119,6,0.14)"}
          secondaryFillBottomColor="rgba(217,119,6,0.0)"
        />

        <View class="flex-row items-center justify-between gap-2 pt-3 border-t border-black/[0.06] dark:border-white/[0.08]">
          <View class="flex-1 min-w-0 gap-0.5">
            <Text class="text-[13px] text-[#636366] dark:text-[#AEAEB2]">{t("mobileStatCore")}</Text>
            <Text
              class="text-[15.5px] font-semibold text-[#000000] dark:text-[#FFFFFF] truncate"
              style={TABULAR_NUMS_STYLE}
            >
              {kernelInfo().installed ? `v${kernelInfo().version}` : "—"}
            </Text>
          </View>
          <View class="flex-1 min-w-0 gap-0.5">
            <Text class="text-[13px] text-[#636366] dark:text-[#AEAEB2]">{t("statMemory")}</Text>
            <Text
              class="text-[15.5px] font-semibold text-[#000000] dark:text-[#FFFFFF] truncate"
              style={TABULAR_NUMS_STYLE}
            >
              {stats().memoryBytes > 0 ? formatBytes(stats().memoryBytes) : "—"}
            </Text>
          </View>
          <View
            role="button"
            accessible
            accessibilityLabel={t("navGroups")}
            onPress={() => activeTab.set("groups")}
            class="flex-[1.3] min-w-0 gap-0.5 active:opacity-70"
          >
            <Text class="text-[13px] text-[#636366] dark:text-[#AEAEB2]">{t("mobileStatNode")}</Text>
            <Text
              class="text-[15.5px] font-semibold truncate"
              style={{ color: primaryGroup()?.now ? accent().icon : dark() ? "#FFFFFF" : "#000000" }}
            >
              {primaryGroup()?.now ?? `${summary().inboundCount} ${t("statInbound")}`}
            </Text>
          </View>
        </View>
      </View>
    );

    const renderMobileOutboundIpCard = (stretch = false) => (
      <View
        class={`rounded-[20px] relative overflow-hidden bg-white dark:bg-[#1C1C1E] ${
          isTabletWide() ? "min-h-[158px]" : "min-h-[144px]"
        } ${stretch ? "flex-1" : ""} min-w-0`}
      >
        <View class="pointer-events-none absolute inset-0">
          <OutboundMapCanvas
            latitude={privacyMode() ? null : (outboundIp().info?.latitude ?? null)}
            longitude={privacyMode() ? null : (outboundIp().info?.longitude ?? null)}
            countryCode={privacyMode() ? "" : (outboundIp().info?.countryCode || "")}
            active={Boolean(outboundIp().info?.viaProxy)}
            loading={outboundIp().loading}
            accentColor={accent().solid}
            lang={prefs().language}
            label={(() => {
              const cur = outboundIp().info;
              return cur ? formatOutboundPinLabel(cur, privacyMode(), prefs().language) : "";
            })()}
            focusX={0.78}
            focusY={0.55}
          />
        </View>
        <View class="relative flex-col justify-between p-4 gap-2 min-w-0">
          <View class="flex-row items-center justify-between gap-2">
            <View class="flex-row items-center gap-1.5 min-w-0">
              <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("cardOutboundIp")}
              </Text>
              {outboundIp().info && (
                <View
                  class="px-2 py-0.5 rounded-full shrink-0"
                  style={{
                    backgroundColor: outboundIp().info?.viaProxy
                      ? dark()
                        ? "rgba(48,209,88,0.22)"
                        : "rgba(26,127,55,0.14)"
                      : dark()
                        ? "rgba(255,255,255,0.12)"
                        : "rgba(0,0,0,0.07)",
                  }}
                >
                  <Text
                    class={`text-[11px] font-semibold ${
                      outboundIp().info?.viaProxy
                        ? "text-[#146C2E] dark:text-[#30D158]"
                        : "text-[#515156] dark:text-[#AEAEB2]"
                    }`}
                  >
                    {outboundIp().info?.viaProxy ? t("outboundIpViaProxy") : t("outboundIpDirect")}
                  </Text>
                </View>
              )}
            </View>
            <View
              role="button"
              accessible
              accessibilityLabel={t("outboundIpRefresh")}
              onPress={() => {
                if (!outboundIp().loading) void refreshOutboundIp();
              }}
              class="w-8 h-8 items-center justify-center rounded-full active:opacity-60 shrink-0 bg-white/82 dark:bg-[#1C1C1E]/80 border border-black/[0.08] dark:border-white/[0.14]"
            >
              <RefreshCwIcon
                size={15}
                color={outboundIp().loading ? accent().icon : dark() ? "#F5F5F7" : "#1D1D1F"}
              />
            </View>
          </View>

          <View class="flex-col gap-1 max-w-[68%] min-w-0">
            {(() => {
              const cur = outboundIp().info;
              const masked = privacyMode();
              if (!cur) {
                return (
                  <View
                    role="button"
                    accessible
                    onPress={() => {
                      if (!outboundIp().loading) void refreshOutboundIp();
                    }}
                    class="py-1 active:opacity-70"
                  >
                    <Text class="text-[15.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                      {outboundIp().loading
                        ? t("outboundIpLoading")
                        : outboundIp().error
                          ? t("outboundIpFailed")
                          : t("outboundIpUnknown")}
                    </Text>
                  </View>
                );
              }
              return (
                <>
                  <View
                    role="button"
                    accessible
                    accessibilityLabel={t("outboundIpCopyHint")}
                    onPress={() => void copyOutboundIp()}
                    class="flex-row items-center gap-1.5 active:opacity-65"
                  >
                    <Text
                      class="text-[19px] font-bold tracking-[-0.02em] text-[#000000] dark:text-[#FFFFFF] truncate"
                      style={TABULAR_NUMS_STYLE}
                    >
                      {maskDomainOrIp(cur.ip, masked)}
                    </Text>
                    <CopyIcon size={13} color={dark() ? "#D1D1D6" : "#515156"} />
                  </View>
                  <View class="flex-row items-center gap-1.5 min-w-0">
                    <View
                      class="px-1.5 py-0.5 rounded-[5px] shrink-0"
                      style={{ backgroundColor: accent().softBg }}
                    >
                      <Text
                        class="text-[11px] font-bold"
                        style={{ color: accent().icon }}
                      >
                        {masked ? "••" : cur.countryCode || "--"}
                      </Text>
                    </View>
                    <Text class="text-[13.5px] font-medium text-[#3A3A3C] dark:text-[#E5E5EA] truncate flex-1">
                      {formatOutboundLocation(cur, masked, prefs().language)}
                    </Text>
                  </View>
                  <Text class="text-[12.5px] text-[#515156] dark:text-[#C7C7CC] truncate">
                    {formatOutboundAsnIsp(cur, masked)}
                  </Text>
                </>
              );
            })()}
          </View>
        </View>
      </View>
    );

    const renderMobileQuickNavRow = () => (
      <View class="flex-row gap-3 min-w-0">
        <View
          testID="mobile-open-connections"
          role="button"
          accessible
          accessibilityLabel={t("navConnections")}
          onPress={() => activeTab.set("connections")}
          class="flex-1 min-w-0 rounded-[16px] bg-white dark:bg-[#1C1C1E] px-3.5 py-4 flex-row items-center justify-between gap-2 active:opacity-75"
        >
          <View class="flex-row items-center gap-3 flex-1 min-w-0">
            <View class="w-[38px] h-[38px] rounded-[10px] bg-[#007AFF] dark:bg-[#0A84FF] items-center justify-center shrink-0">
              <ActivityIcon size={19} color="#FFFFFF" />
            </View>
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-[16.5px] font-semibold text-[#000000] dark:text-[#FFFFFF] truncate">
                {t("navConnections")}
              </Text>
              <Text class="text-[13.5px] text-[#636366] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                {`${activeConns()} ${t("connFilterActive")}`}
              </Text>
            </View>
          </View>
          <ChevronRightIcon size={16} color={dark() ? "#8E8E93" : "#AEAEB2"} />
        </View>

        <View
          testID="mobile-open-logs"
          role="button"
          accessible
          accessibilityLabel={t("navLogs")}
          onPress={() => activeTab.set("logs")}
          class="flex-1 min-w-0 rounded-[16px] bg-white dark:bg-[#1C1C1E] px-3.5 py-4 flex-row items-center justify-between gap-2 active:opacity-75"
        >
          <View class="flex-row items-center gap-3 flex-1 min-w-0">
            <View class="w-[38px] h-[38px] rounded-[10px] bg-[#FF9500] dark:bg-[#FF9F0A] items-center justify-center shrink-0">
              <TerminalSquareIcon size={19} color="#FFFFFF" />
            </View>
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-[16.5px] font-semibold text-[#000000] dark:text-[#FFFFFF] truncate">
                {t("navLogs")}
              </Text>
              <Text class="text-[13.5px] text-[#636366] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                {`${logs().length} ${t("logsCountUnit")}`}
              </Text>
            </View>
          </View>
          <ChevronRightIcon size={16} color={dark() ? "#8E8E93" : "#AEAEB2"} />
        </View>
      </View>
    );

    const renderMobileStartupProfiles = () => (
      <View class="flex-col min-w-0">
        <View class="flex-row items-center justify-between px-3 pb-2">
          <Text class="text-[14px] font-medium text-[#636366] dark:text-[#AEAEB2]">
            {t("cardStartupProfile")}
          </Text>
          <View
            role="button"
            accessible
            onPress={() => activeTab.set("profiles")}
            class="active:opacity-65"
          >
            <Text class="text-[14px] font-medium" style={{ color: accent().icon }}>
              {t("startupGoCreate")}
            </Text>
          </View>
        </View>

        <View class="rounded-[16px] bg-white dark:bg-[#1C1C1E] overflow-hidden">
          {profiles().length === 0 ? (
            <View class="py-8 px-4 items-center justify-center gap-3">
              <Text class="text-[15px] text-[#636366] dark:text-[#AEAEB2] text-center">
                {t("startupProfileEmptyHint")}
              </Text>
              <AppleButton
                size="sm"
                variant="primary"
                label={t("profilesAdd")}
                onPress={() => activeTab.set("profiles")}
              />
            </View>
          ) : (
            profiles().map((item, idx) => {
              const selected = () => selectedProfile()?.id === item.id;
              return (
                <View
                  role="button"
                  accessible
                  onPress={() => {
                    if (!busy()) void selectProfile(item.id);
                  }}
                  class={`flex-row items-center justify-between gap-3 px-4 py-3.5 active:bg-black/[0.04] dark:active:bg-white/[0.06] ${
                    idx > 0 ? "border-t border-black/[0.06] dark:border-white/[0.07]" : ""
                  }`}
                >
                  <View class="flex-1 min-w-0 gap-0.5">
                    <Text
                      class={`text-[16.5px] truncate ${
                        selected()
                          ? "font-semibold text-[#000000] dark:text-[#FFFFFF]"
                          : "font-medium text-[#1D1D1F] dark:text-[#E5E5EA]"
                      }`}
                    >
                      {item.name}
                    </Text>
                    <Text class="text-[13.5px] text-[#636366] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                      {`${item.type === "remote" ? t("profilesRemote") : t("profilesLocal")} · ${formatDateTime(item.updatedAt)}`}
                    </Text>
                  </View>
                  {selected() && (
                    <CheckIcon size={19} color={accent().icon} />
                  )}
                </View>
              );
            })
          )}
        </View>

        {Boolean(lastStartError()) && (
          <View class="mt-3 px-4 py-3 rounded-[14px] bg-[#FF3B30]/10 dark:bg-[#FF453A]/15">
            <Text class="text-[14px] text-[#D70015] dark:text-[#FF6961] line-clamp-3">
              {lastStartError()}
            </Text>
          </View>
        )}
      </View>
    );

    const renderMobileConnectivityCard = () => {
      const items = connectivityResults();
      const renderBadgeColor = (item: (typeof items)[number]) => {
        if (item.testing) return "text-[#B54B00] dark:text-[#FF9F0A]";
        if (item.latencyMs === null) return "text-[#636366] dark:text-[#AEAEB2]";
        if (item.latencyMs < 180) return "text-[#1A7F37] dark:text-[#30D158]";
        if (item.latencyMs < 450) return "text-[#B54B00] dark:text-[#FF9F0A]";
        return "text-[#D70015] dark:text-[#FF453A]";
      };
      const renderVal = (item: (typeof items)[number]) => {
        if (item.testing) return "...";
        if (item.latencyMs === null) return "—";
        return `${item.latencyMs} ms`;
      };

      return (
        <View class="flex-col min-w-0">
          <View class="flex-row items-center justify-between px-3 pb-2">
            <Text class="text-[14px] font-medium text-[#636366] dark:text-[#AEAEB2]">
              {t("cardConnectivity")}
            </Text>
            <View
              role="button"
              accessible
              accessibilityLabel={t("testConnectivity")}
              onPress={() => void testConnectivityAll()}
              class="flex-row items-center gap-1 active:opacity-65"
            >
              <ZapIcon size={14} color={accent().icon} />
              <Text class="text-[14px] font-medium" style={{ color: accent().icon }}>
                {t("testConnectivity")}
              </Text>
            </View>
          </View>

          {isTabletWide() ? (
            <View class="rounded-[16px] bg-white dark:bg-[#1C1C1E] px-4 py-3.5 flex-col gap-3">
              {(() => {
                const pairs: (typeof items)[] = [];
                for (let i = 0; i < items.length; i += 2) {
                  pairs.push(items.slice(i, i + 2));
                }
                return pairs.map((pair, idx) => (
                  <View
                    class={`flex-row items-center gap-4 ${
                      idx > 0 ? "pt-3 border-t border-black/[0.06] dark:border-white/[0.07]" : ""
                    }`}
                  >
                    {pair.map((item, colIdx) => (
                      <>
                        {colIdx > 0 && (
                          <View class="w-[1px] self-stretch bg-black/[0.06] dark:bg-white/[0.07]" />
                        )}
                        <View class="flex-1 min-w-0 flex-row items-center justify-between gap-2">
                          <Text class="text-[14.5px] text-[#000000] dark:text-[#FFFFFF] truncate">
                            {t(item.labelKey as Parameters<typeof t>[0])}
                          </Text>
                          <Text
                            class={`text-[14px] font-semibold shrink-0 ${renderBadgeColor(item)}`}
                            style={TABULAR_NUMS_STYLE}
                          >
                            {renderVal(item)}
                          </Text>
                        </View>
                      </>
                    ))}
                  </View>
                ));
              })()}
            </View>
          ) : (
            <View class="rounded-[16px] bg-white dark:bg-[#1C1C1E] overflow-hidden">
              {items.map((item, idx) => (
                <View
                  class={`flex-row items-center justify-between gap-2 px-4 py-3.5 ${
                    idx > 0 ? "border-t border-black/[0.06] dark:border-white/[0.07]" : ""
                  }`}
                >
                  <Text class="text-[16.5px] text-[#000000] dark:text-[#FFFFFF] truncate">
                    {t(item.labelKey as Parameters<typeof t>[0])}
                  </Text>
                  <Text class={`text-[15.5px] font-semibold ${renderBadgeColor(item)}`} style={TABULAR_NUMS_STYLE}>
                    {renderVal(item)}
                  </Text>
                </View>
              ))}
            </View>
          )}
        </View>
      );
    };

    return (
      <View
        class="flex-1 min-h-0 min-w-0"
        onLayout={({ bounds }) => {
          if (bounds.size.width > 0) mobileWidth.set(bounds.size.width);
        }}
      >
        <Scroll
          class="flex-1 min-h-0"
          contentClass={isTabletWide() ? "px-5 pt-1 pb-6 flex-col gap-4" : "px-4 pt-2 pb-6 flex-col gap-5"}
        >
          {isTabletWide() ? (
            <>
              <View class="flex-row gap-4 items-stretch min-w-0">
                <View style={{ flexGrow: 1.1, flexShrink: 1, flexBasis: 0 }} class="min-w-0 flex-col">
                  {renderMobileHeroCard(true)}
                </View>
                {availableModes().length > 1 && (
                  <View
                    style={{ flexGrow: 1, flexShrink: 1, flexBasis: 0 }}
                    class="rounded-[20px] bg-white dark:bg-[#1C1C1E] p-3.5 flex-col justify-center gap-2 min-w-0"
                  >
                    <Text class="px-1 text-[12.5px] font-medium text-[#636366] dark:text-[#AEAEB2]">
                      {t("cardMode")}
                    </Text>
                    {renderMobileModeSwitcher()}
                  </View>
                )}
              </View>

              {showDashboardMetrics() && (
                <>
                  <View class="flex-row gap-4 items-stretch min-w-0">
                    <View
                      style={{ flexGrow: 1.1, flexShrink: 1, flexBasis: 0 }}
                      class="flex-col min-w-0"
                    >
                      {renderMobileTrafficCard(true)}
                    </View>
                    <View
                      style={{ flexGrow: 1, flexShrink: 1, flexBasis: 0 }}
                      class="flex-col min-w-0"
                    >
                      {renderMobileOutboundIpCard(true)}
                    </View>
                  </View>

                  <View class="flex-row gap-4 items-end min-w-0">
                    <View
                      style={{ flexGrow: 1.1, flexShrink: 1, flexBasis: 0 }}
                      class="min-w-0"
                    >
                      {renderMobileQuickNavRow()}
                    </View>
                    <View
                      style={{ flexGrow: 1, flexShrink: 1, flexBasis: 0 }}
                      class="min-w-0"
                    >
                      {renderMobileConnectivityCard()}
                    </View>
                  </View>
                </>
              )}

              {showStartupSelector() && (
                <View class="flex-row gap-4 items-start min-w-0">
                  <View
                    style={{ flexGrow: 1.1, flexShrink: 1, flexBasis: 0 }}
                    class="flex-col min-w-0 pt-[28px]"
                  >
                    {renderMobileQuickNavRow()}
                  </View>
                  <View
                    style={{ flexGrow: 1, flexShrink: 1, flexBasis: 0 }}
                    class="min-w-0"
                  >
                    {renderMobileStartupProfiles()}
                  </View>
                </View>
              )}
            </>
          ) : (
            <>
              {renderMobileHeroCard()}
              {availableModes().length > 1 && renderMobileModeSwitcher()}
              {showDashboardMetrics() && renderMobileTrafficCard()}
              {showDashboardMetrics() && renderMobileOutboundIpCard()}
              {renderMobileQuickNavRow()}
              {showStartupSelector() && renderMobileStartupProfiles()}
              {showDashboardMetrics() && renderMobileConnectivityCard()}
            </>
          )}
        </Scroll>
      </View>
    );
  }

  return (
    <Scroll class="flex-1 min-h-0" contentClass="p-3.5 flex-col gap-3">
      <View class="flex-row gap-3 items-stretch min-w-0">
        <AppleCard
          title={t("cardOverride")}
          class="min-w-0"
          style={isMobile ? undefined : DESKTOP_MAIN_COL_STYLE}
          right={
            <View class="flex-row items-center gap-1.5">
              {!isMobile && (
                showDashboardMetrics() ? (
                  <Menu
                    placement="bottom"
                    align="end"
                    popupClass="min-w-[204px] p-1 rounded-[10px] bg-white/96 dark:bg-[#2C2C2E]/96 border border-black/[0.08] dark:border-white/[0.12] shadow-[0_8px_24px_rgba(0,0,0,0.14)] dark:shadow-[0_10px_28px_rgba(0,0,0,0.5)]"
                    trigger={
                      <View
                        role="button"
                        accessible
                        accessibilityLabel={t("openTerminal")}
                        class="w-[30px] h-[30px] rounded-full items-center justify-center transition-all duration-150 active:scale-[0.93] bg-white hover:bg-[#FAFAFC] border border-black/[0.11] shadow-[0_1px_1.5px_rgba(0,0,0,0.05)] dark:bg-white/[0.10] dark:hover:bg-white/[0.15] dark:border-white/[0.12] shrink-0"
                      >
                        <TerminalIcon size={14} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                      </View>
                    }
                  >
                    <MenuItem
                      class="px-2.5 py-1.5 rounded-[6px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
                      onSelect={() => void openTerminalWithCurrentProxy("cmd")}
                    >
                      <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                        {t("openCmdTerminal")}
                      </Text>
                    </MenuItem>
                    <MenuItem
                      class="px-2.5 py-1.5 rounded-[6px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
                      onSelect={() => void openTerminalWithCurrentProxy("powershell")}
                    >
                      <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                        {t("openPowerShellTerminal")}
                      </Text>
                    </MenuItem>
                    <MenuSeparator class="my-1 h-[1px] bg-black/[0.06] dark:bg-white/[0.08]" />
                    <MenuItem
                      class="px-2.5 py-1.5 rounded-[6px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
                      onSelect={() => void copyProxyCommand("cmd")}
                    >
                      <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2]">
                        {t("copyCmdProxy")}
                      </Text>
                    </MenuItem>
                    <MenuItem
                      class="px-2.5 py-1.5 rounded-[6px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
                      onSelect={() => void copyProxyCommand("powershell")}
                    >
                      <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2]">
                        {t("copyPowerShellProxy")}
                      </Text>
                    </MenuItem>
                    <MenuItem
                      class="px-2.5 py-1.5 rounded-[6px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
                      onSelect={() => void copyProxyCommand("bash")}
                    >
                      <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2]">
                        {t("copyBashProxy")}
                      </Text>
                    </MenuItem>
                  </Menu>
                ) : (
                  <CircularIconButton
                    accessibilityLabel={t("openTerminal")}
                    disabled
                    icon={<TerminalIcon size={14} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                    onPress={() => undefined}
                  />
                )
              )}
              <CircularIconButton
                accessibilityLabel={t("openWebUI")}
                disabled={!showDashboardMetrics()}
                icon={<GlobeIcon size={14} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => void openWebUIInBrowser()}
              />
              <CircularIconButton
                accessibilityLabel={t("resetOverrides")}
                disabled={!canEditOverrides()}
                icon={<RotateCcwIcon size={14} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => void resetRuntimeOverrides()}
              />
            </View>
          }
        >
          <View class="flex-col gap-3">
            <View class={isMobile ? "flex-row items-center justify-between gap-2 flex-wrap" : "flex-row items-center justify-between gap-3"}>
              <Text class={`${isMobile ? "text-[15px]" : "text-[12.5px]"} text-[#515156] dark:text-[#98989D] shrink-0`}>
                {t("mixedPort")}
              </Text>
              <View class="flex-row items-center gap-2 shrink-0">
                {editingPort() && canEditOverrides() ? (
                  <View class="flex-row items-center gap-1.5">
                    <Input
                      value={portDraft()}
                      onChange={({ value }) => portDraft.set(value)}
                      onSubmit={commitPortEdit}
                      class={`${isMobile ? "w-[86px] h-[38px] text-[15px]" : "w-[74px] h-[28px] text-[12.5px]"} px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/40 dark:border-white/50 text-[#1D1D1F] dark:text-[#F5F5F7]`}
                      style={TABULAR_NUMS_STYLE}
                    />
                    <CircularIconButton
                      accessibilityLabel={t("confirm")}
                      icon={<CheckIcon size={isMobile ? 16 : 13} color="#34C759" />}
                      onPress={commitPortEdit}
                    />
                    <CircularIconButton
                      accessibilityLabel={t("cancel")}
                      icon={<XIcon size={isMobile ? 16 : 13} color="#FF3B30" />}
                      onPress={() => editingPort.set(false)}
                    />
                  </View>
                ) : (
                  <View class="flex-row items-center gap-1.5">
                    <View class={`${isMobile ? "h-[38px] px-3" : "h-[28px] px-2.5"} rounded-[8px] bg-black/[0.04] dark:bg-white/[0.07] items-center justify-center`}>
                      <Text
                        class={`${isMobile ? "text-[15.5px]" : "text-[13px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]`}
                        style={TABULAR_NUMS_STYLE}
                      >
                        {prefs().mixedPort}
                      </Text>
                    </View>
                    <CircularIconButton
                      accessibilityLabel={t("profilesEdit")}
                      disabled={!canEditOverrides()}
                      icon={<EditIcon size={isMobile ? 16 : 13} color={dark() ? "#98989D" : "#515156"} />}
                      onPress={() => {
                        portDraft.set(String(prefs().mixedPort));
                        editingPort.set(true);
                      }}
                    />
                  </View>
                )}

                <AppleSegmented<ProxyScope>
                  size="sm"
                  class={isMobile ? "w-[176px]" : "w-[158px]"}
                  disabled={!canEditOverrides()}
                  value={prefs().allowLan ? "lan" : "local"}
                  options={[
                    { value: "local", label: t("scopeLocal") },
                    { value: "lan", label: t("scopeLan") },
                  ]}
                  onChange={(scope) => void updatePreferences({ allowLan: scope === "lan" }, { restartCore: true })}
                />
              </View>
            </View>

            <View class="flex-col gap-2 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
              <View class="flex-row items-center justify-between gap-3">
                <Text class={`${isMobile ? "text-[15px]" : "text-[12.5px]"} text-[#515156] dark:text-[#98989D]`}>{t("logLevel")}</Text>
                <AppleSelect
                  class={isMobile ? "w-[136px]" : "w-[116px]"}
                  disabled={!canEditOverrides()}
                  value={prefs().coreLogLevel}
                  items={LOG_LEVEL_ITEMS}
                  accessibilityLabel={t("logLevel")}
                  onChange={(val) => void updatePreferences({ coreLogLevel: val as LogLevel }, { restartCore: true })}
                />
              </View>
              {(prefs().coreLogLevel === "debug" || prefs().coreLogLevel === "trace") && (
                <View class="px-2.5 py-1.5 rounded-[7px] bg-[#FF9500]/12 dark:bg-[#FF9F0A]/14 border border-[#FF9500]/26 dark:border-[#FF9F0A]/28">
                  <Text class="text-[11px] font-medium text-[#B25000] dark:text-[#FF9F0A]">
                    {t("highVolumeLogHint")}
                  </Text>
                </View>
              )}
            </View>
          </View>
        </AppleCard>

        {!isMobile && (
          <AppleCard title={t("cardSwitches")} class="min-w-0" style={DESKTOP_SIDE_COL_STYLE}>
            <View class="flex-col gap-3">
              {!isMobile && (
                <View class="flex-row items-center justify-between gap-2 min-h-[30px]">
                  <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                    {t("switchSystemProxy")}
                  </Text>
                  <AppleSwitch
                    checked={prefs().systemProxyEnabled}
                    disabled={isBusy()}
                    accessibilityLabel={t("switchSystemProxy")}
                    onChange={(checked) => void updatePreferences({ systemProxyEnabled: checked })}
                  />
                </View>
              )}

              <View class={isMobile ? "flex-row items-center justify-between gap-2 min-h-[38px]" : "flex-row items-center justify-between gap-2 min-h-[30px] pt-2 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                <View class="flex-1 min-w-0 flex-row items-center gap-1.5">
                  <Text class={`${isMobile ? "text-[15.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate`}>
                    {t("switchTun")}
                  </Text>
                  {!isMobile && !privilegeStatus().canUseTun && (
                    <View class="px-1.5 py-0.5 rounded-[5px] bg-[#FF9500]/14 border border-[#FF9500]/28 shrink-0">
                      <Text class="text-[10px] font-medium text-[#C96400] dark:text-[#FF9F0A]">
                        {t("privilegeTunBadge")}
                      </Text>
                    </View>
                  )}
                </View>
                <AppleSwitch
                  checked={prefs().tunEnabled}
                  disabled={isBusy()}
                  accessibilityLabel={t("switchTun")}
                  onChange={(checked) => void requestTunToggle(checked)}
                />
              </View>
            </View>
          </AppleCard>
        )}
      </View>

      {showStartupSelector() ? renderStartupProfileCard() : renderMetricsCards()}
    </Scroll>
  );
}
