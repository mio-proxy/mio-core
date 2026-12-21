import { Scroll, Text, View, signal } from "nsh";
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
  isDark,
} from "../components/AppleUI";
import {
  CheckIcon,
  EditIcon,
  FileCodeIcon,
  GlobeIcon,
  RotateCcwIcon,
  TerminalIcon,
  XIcon,
  ZapIcon,
} from "../components/Icons";
import { formatBytes, formatDateTime, formatSpeed } from "../format";
import {
  activeTab,
  availableModes,
  connections,
  connectivityResults,
  copyProxyCommand,
  getAppBrand,
  getCoreCapabilities,
  ioSummary,
  kernelInfo,
  lastStartError,
  openTerminalWithCurrentProxy,
  openWebUIInBrowser,
  preferences,
  privilegeStatus,
  profiles,
  requestTunToggle,
  resetRuntimeOverrides,
  selectProfile,
  selectedProfile,
  serviceStatus,
  setOutboundModeAction,
  t,
  testConnectivityAll,
  trafficStats,
  updatePreferences,
} from "../store";
import { useAccentPalette } from "../theme";
import type { LogLevel, OutboundMode, ProxyScope } from "../types";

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
  const editingPort = signal(false);
  const portDraft = signal(String(preferences().mixedPort));

  const prefs = () => preferences();
  const stats = () => trafficStats();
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

  const modeDescription = () => {
    switch (prefs().outboundMode) {
      case "global":
        return t("modeGlobalDesc");
      case "direct":
        return t("modeDirectDesc");
      default:
        return t("modeRuleDesc");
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

  const renderMetricsCards = () => (
    <View class="flex-col gap-3 min-w-0">
      <View class="flex-row gap-3.5 min-w-0">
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
              data={stats().uploadHistory}
              lineColor={dark() ? "#FF9F0A" : "#D97706"}
              fillTopColor={dark() ? "rgba(255,159,10,0.26)" : "rgba(217,119,6,0.22)"}
              fillBottomColor="rgba(217,119,6,0.0)"
            />
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-1 min-w-0">
                <Text class="text-[11px] text-[#5C5C62] dark:text-[#98989D] shrink-0">{t("peakRate")}</Text>
                <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                  {formatSpeed(Math.max(0, ...stats().uploadHistory))}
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
              data={stats().downloadHistory}
              lineColor={dark() ? "#30D158" : "#34C759"}
              fillTopColor={dark() ? "rgba(48,209,88,0.28)" : "rgba(52,199,89,0.22)"}
              fillBottomColor="rgba(52,199,89,0.0)"
            />
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-1 min-w-0">
                <Text class="text-[11px] text-[#5C5C62] dark:text-[#98989D] shrink-0">{t("peakRate")}</Text>
                <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                  {formatSpeed(Math.max(0, ...stats().downloadHistory))}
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

      <View class="flex-row gap-3.5 items-stretch min-w-0">
        <AppleCard title={t("cardStatus")} class="flex-1 min-w-0">
          <View class="flex-col gap-2.5">
            <View class="flex-row items-center justify-between gap-2">
              <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">{t("statMemory")}</Text>
              <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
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

        <AppleCard title={t("cardConnections")} class="flex-1 min-w-0">
          <View class="flex-col gap-2.5">
            <View class="flex-row items-center justify-between gap-2">
              <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">{t("statInbound")}</Text>
              <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                {summary().inboundCount}
              </Text>
            </View>
            <View class="flex-row items-center justify-between gap-2 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
              <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">
                {t("statOutbound")} / {t("connFilterActive")}
              </Text>
              <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                {summary().outboundCount} / {activeConns() > 0 ? activeConns() : "—"}
              </Text>
            </View>
          </View>
        </AppleCard>

        <AppleCard
          title={t("cardConnectivity")}
          class="flex-1 min-w-0"
          right={
            <AppleIconButton
              size="sm"
              variant="ghost"
              accessibilityLabel={t("testConnectivity")}
              icon={
                <View class={connectivityResults().some((c) => c.testing) ? "animate-pulse motion-reduce:animate-none" : ""}>
                  <ZapIcon size={14} color={dark() ? "#F5F5F7" : "#1D1D1F"} />
                </View>
              }
              onPress={() => void testConnectivityAll()}
            />
          }
        >
          <View class="flex-col gap-1.5">
            {connectivityResults().map((item) => {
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
                <View class="flex-row items-center justify-between gap-2">
                  <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2] truncate">{label}</Text>
                  <Text class={`text-[12px] font-semibold ${badgeColor()}`} style={TABULAR_NUMS_STYLE}>
                    {valText()}
                  </Text>
                </View>
              );
            })}
          </View>
        </AppleCard>
      </View>

      <AppleCard
        title={t("cardMode")}
        right={
          <Text class="text-[12px] text-[#5C5C62] dark:text-[#98989D] truncate">{modeDescription()}</Text>
        }
      >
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
      </AppleCard>
    </View>
  );

  return (
    <Scroll class="flex-1 min-h-0" contentClass="p-3.5 flex-col gap-3">
      <View class="flex-row gap-3 items-stretch min-w-0">
        <AppleCard
          title={t("cardOverride")}
          class="flex-[1.6] min-w-0"
          right={
            <View class="flex-row items-center gap-1.5">
              {showDashboardMetrics() ? (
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
            <View class="flex-row items-center justify-between gap-3">
              <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D] shrink-0">
                {t("mixedPort")}
              </Text>
              <View class="flex-row items-center gap-2 shrink-0">
                {editingPort() && canEditOverrides() ? (
                  <View class="flex-row items-center gap-1.5">
                    <Input
                      value={portDraft()}
                      onChange={({ value }) => portDraft.set(value)}
                      onSubmit={commitPortEdit}
                      class="w-[74px] h-[28px] px-2 rounded-[7px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/40 dark:border-white/50 text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                      style={TABULAR_NUMS_STYLE}
                    />
                    <CircularIconButton
                      accessibilityLabel={t("confirm")}
                      icon={<CheckIcon size={13} color="#34C759" />}
                      onPress={commitPortEdit}
                    />
                    <CircularIconButton
                      accessibilityLabel={t("cancel")}
                      icon={<XIcon size={13} color="#FF3B30" />}
                      onPress={() => editingPort.set(false)}
                    />
                  </View>
                ) : (
                  <View class="flex-row items-center gap-1.5">
                    <View class="h-[28px] px-2.5 rounded-[7px] bg-black/[0.04] dark:bg-white/[0.07] items-center justify-center">
                      <Text
                        class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                        style={TABULAR_NUMS_STYLE}
                      >
                        {prefs().mixedPort}
                      </Text>
                    </View>
                    <CircularIconButton
                      accessibilityLabel={t("profilesEdit")}
                      disabled={!canEditOverrides()}
                      icon={<EditIcon size={13} color={dark() ? "#98989D" : "#515156"} />}
                      onPress={() => {
                        portDraft.set(String(prefs().mixedPort));
                        editingPort.set(true);
                      }}
                    />
                  </View>
                )}

                <AppleSegmented<ProxyScope>
                  size="sm"
                  class="w-[158px]"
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

            <View class="flex-col gap-2 pt-1 border-t border-black/[0.05] dark:border-white/[0.06]">
              <View class="flex-row items-center justify-between gap-3">
                <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">{t("logLevel")}</Text>
                <AppleSelect
                  class="w-[116px]"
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

        <AppleCard title={t("cardSwitches")} class="flex-1 min-w-0">
          <View class="flex-col gap-3">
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

            <View class="flex-row items-center justify-between gap-2 min-h-[30px] pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
              <View class="flex-1 min-w-0 flex-row items-center gap-1.5">
                <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                  {t("switchTun")}
                </Text>
                {!privilegeStatus().canUseTun && (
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
      </View>

      {showStartupSelector() ? renderStartupProfileCard() : renderMetricsCards()}
    </Scroll>
  );
}
