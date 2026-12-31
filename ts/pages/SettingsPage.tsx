import { Image, Scroll, Text, View, openUrl, platform, signal } from "nsh";
import { getLocaleOptions } from "../i18n";
import type { JSX } from "nsh/jsx-runtime";
import { AlertDialog, Input } from "nsh/base";
import { BackHandler } from "nsh/mobile";
import {
  AppleButton,
  AppleCard,
  AppleProgressBar,
  AppleSegmented,
  AppleSelect,
  AppleSwitch,
  TABULAR_NUMS_STYLE,
  isDark,
} from "../components/AppleUI";
import { AgentApiSettingsSection } from "../components/AgentApiSettingsSection";
import { BackupSyncSection } from "../components/BackupSyncSection";
import { refreshAgentApiStatus } from "../agentApiBridge";
import {
  ActivityIcon,
  CheckIcon,
  ChevronRightIcon,
  CopyIcon,
  DownloadIcon,
  ExternalLinkIcon,
  EyeOffIcon,
  FolderIcon,
  GitHubIcon,
  GlobeIcon,
  RefreshCwIcon,
  RotateCcwIcon,
  SearchIcon,
  ShieldIcon,
  SlidersIcon,
  TelegramIcon,
  TerminalSquareIcon,
  TrashIcon,
  ZapIcon,
} from "../components/Icons";
import {
  DEFAULT_URL_TEST_TIMEOUT_MS,
  DEFAULT_URL_TEST_URL,
  DOWNLOAD_MIRROR_OPTIONS,
  GEOIP_DATA_SOURCE_OPTIONS,
  GEOSITE_DATA_SOURCE_OPTIONS,
  URL_TEST_PRESETS,
  getKernelBinaryPlaceholder,
  supportsNativeBackdrop,
} from "../config";
import { formatBytes, formatCheckTime, formatSpeed } from "../format";
import { maskPath } from "../privacy";
import { ACCENT_PRESETS, useAccentPalette } from "../theme";
import { getAppShellMetadata, getRunningAppPackage } from "../updater";
import {
  addToast,
  appUpdateError,
  appUpdateLastCheckedAt,
  appUpdateProgress,
  appUpdateSource,
  appUpdateStatus,
  availableAppUpdate,
  cancelAppUpdateDownloadAction,
  cancelKernelDownloadAction,
  checkAppUpdate,
  checkLatestKernelAction,
  clearKernelCacheAction,
  clearLogsDataAction,
  clearUwpLoopbackAction,
  copyToClipboard,
  dataDirInfo,
  downloadAppUpdateAction,
  exemptAllUwpLoopbackAction,
  geoUpdating,
  getAppAssets,
  getAppBrand,
  getAppDataRootPath,
  getDefaultSystemProxyBypass,
  hasAppUpdateBadge,
  installAppUpdateNowAction,
  installAppUpdateOnQuitAction,
  installCustomKernelPath,
  installCustomKernelPicked,
  installHelperTask,
  kernelBusy,
  kernelBusyMessage,
  kernelChecking,
  kernelDownloadProgress,
  kernelInfo,
  latestKernelCheck,
  launchUwpLoopbackToolAction,
  listAndroidAppsAction,
  onAboutTabOpened,
  openDataDirectory,
  preferences,
  privacyMode,
  flushFakeIpCacheAction,
  openDnsOverridesSettings,
  privilegeStatus,
  relaunchAsAdmin,
  resetAllDataAction,
  serviceStatus,
  setAndroidNotificationSpeedAction,
  setPortableModeAction,
  settingsActiveTab,
  t,
  uninstallHelperTask,
  uninstallKernelAction,
  updateGeoDataAction,
  updateKernelLatest,
  updatePreferences,
  uwpLoopbackBusy,
  uwpLoopbackStatus,
} from "../store";
import type {
  AndroidInstalledApp,
  AndroidPerAppMode,
  DownloadMirrorMode,
  GeoipDataSourceCode,
  GeositeDataSourceCode,
  KernelCacheCleanupPolicy,
  KernelDownloadProgress,
  KernelInfo,
  KernelType,
  LanguageCode,
  LogLevel,
  ProxyScope,
  SettingsCategory,
  ThemeMode,
  WindowBackdropMode,
} from "../types";

function formatKernelPhaseLabel(p: KernelDownloadProgress): string {
  switch (p.phase) {
    case "checking":
      return t("kernelPhaseChecking");
    case "cancelling":
      return t("kernelPhaseCancelling");
    case "extracting":
      return p.version ? `${t("kernelPhaseExtracting")} ${p.version}` : t("kernelPhaseExtracting");
    case "verifying":
      return p.version ? `${t("kernelPhaseVerifying")} ${p.version}` : t("kernelPhaseVerifying");
    case "downloading": {
      const ver = p.version ? ` ${p.version}` : "";
      const src = p.source && p.source !== "local" ? ` · ${p.source}` : "";
      const retry = p.attempt > 1 && p.totalAttempts > 1 ? ` (${p.attempt}/${p.totalAttempts})` : "";
      return `${t("kernelPhaseDownloading")}${ver}${src}${retry}`;
    }
    default:
      return t("kernelInstalling");
  }
}

function formatKernelMetricsText(p: KernelDownloadProgress): string {
  if (p.phase !== "downloading") return "";
  if (p.totalBytes && p.totalBytes > 0) {
    const pct = Math.round(Math.min(100, (p.downloadedBytes / totalBytesOrOne(p.totalBytes)) * 100));
    const speed = p.speedBps > 0 ? ` · ${formatSpeed(p.speedBps)}` : "";
    return `${formatBytes(p.downloadedBytes)} / ${formatBytes(p.totalBytes)} · ${pct}%${speed}`;
  }
  if (p.downloadedBytes > 0) {
    const speed = p.speedBps > 0 ? ` · ${formatSpeed(p.speedBps)}` : "";
    return `${formatBytes(p.downloadedBytes)}${speed}`;
  }
  return "";
}

function totalBytesOrOne(v: number): number {
  return v > 0 ? v : 1;
}

function formatKernelSourceLabel(source: KernelInfo["source"]): string {
  switch (source) {
    case "builtin":
      return t("kernelSourceBuiltin");
    case "managed":
      return t("kernelSourceManaged");
    case "system":
      return t("kernelSourceSystem");
    default:
      return source;
  }
}

function MobileSettingIcon(props: { bg: string; icon: JSX.Element }) {
  return (
    <View
      class="w-[32px] h-[32px] rounded-[8px] items-center justify-center shrink-0"
      style={{ backgroundColor: props.bg }}
    >
      {props.icon}
    </View>
  );
}

export function SettingsPage() {
  const brand = getAppBrand();
  const isMobile = !platform.desktop;
  const isAndroidBuiltinKernel = () => platform.os === "android" && kernel().source === "builtin";
  const { appIcon } = getAppAssets();
  const shellMeta = getAppShellMetadata(brand.version);

  const activeCategory = (): SettingsCategory =>
    isMobile && (settingsActiveTab() === "kernel" || settingsActiveTab() === "ai")
      ? "general"
      : settingsActiveTab();

  if (isMobile && (settingsActiveTab() === "ai" || settingsActiveTab() === "kernel")) {
    settingsActiveTab.set("general");
  }

  const prefs = () => preferences();
  const kernel = () => kernelInfo();
  const busy = () => kernelBusy();
  const checking = () => kernelChecking();
  const latestCheck = () => latestKernelCheck();
  const progress = () => kernelDownloadProgress();
  const dark = () => isDark();
  const dataRoot = getAppDataRootPath();

  const showPathInput = signal(false);
  const customPathDraft = signal("");
  const mobileEditSheet = signal<null | "ua" | "port" | "urltest" | "perapp">(null);
  const uaDraft = signal(prefs().subscriptionUserAgent || brand.defaultSubscriptionUa);
  const mobilePortDraft = signal(String(prefs().mixedPort));
  const urlTestUrlDraft = signal(prefs().urlTestUrl || DEFAULT_URL_TEST_URL);
  const urlTestTimeoutDraft = signal(String(prefs().urlTestTimeoutMs || DEFAULT_URL_TEST_TIMEOUT_MS));
  const perAppModeDraft = signal<AndroidPerAppMode>(prefs().androidPerAppMode ?? "off");
  const perAppSelectedDraft = signal<string[]>([...(prefs().androidPerAppPackages ?? [])]);
  const perAppSearchDraft = signal("");
  const perAppShowSystem = signal(false);
  const perAppApps = signal<AndroidInstalledApp[]>([]);
  const perAppLoading = signal(false);

  const openPerAppSheet = () => {
    perAppModeDraft.set(prefs().androidPerAppMode ?? "off");
    perAppSelectedDraft.set([...(prefs().androidPerAppPackages ?? [])]);
    perAppSearchDraft.set("");
    mobileEditSheet.set("perapp");
    if (perAppApps().length === 0 && !perAppLoading()) {
      perAppLoading.set(true);
      void listAndroidAppsAction()
        .then((list) => {
          perAppApps.set(list);
        })
        .finally(() => {
          perAppLoading.set(false);
        });
    }
  };

  const togglePerAppPackage = (pkg: string) => {
    perAppSelectedDraft.update((prev) =>
      prev.includes(pkg) ? prev.filter((item) => item !== pkg) : [...prev, pkg],
    );
  };

  const commitPerAppSettings = () => {
    const mode = perAppModeDraft();
    const packages = Array.from(new Set(perAppSelectedDraft().filter(Boolean)));
    void updatePreferences(
      { androidPerAppMode: mode, androidPerAppPackages: packages },
      { restartCore: serviceStatus() === "running" },
    );
    addToast("success", t("androidPerAppSaved"));
    mobileEditSheet.set(null);
  };

  const perAppSummaryLabel = () => {
    const mode = prefs().androidPerAppMode ?? "off";
    const count = (prefs().androidPerAppPackages ?? []).length;
    if (mode === "bypass") return t("androidPerAppSummaryBypass", { count: String(count) });
    if (mode === "proxy") return t("androidPerAppSummaryProxy", { count: String(count) });
    return t("androidPerAppOff");
  };

  const filteredPerAppApps = (): AndroidInstalledApp[] => {
    const q = perAppSearchDraft().trim().toLowerCase();
    const showSys = perAppShowSystem();
    const selectedSet = new Set(perAppSelectedDraft());
    return perAppApps()
      .filter((app) => {
        if (!showSys && app.system && !selectedSet.has(app.packageName)) return false;
        if (!q) return true;
        return (
          app.label.toLowerCase().includes(q) ||
          app.packageName.toLowerCase().includes(q)
        );
      })
      .sort((a, b) => {
        const aSel = selectedSet.has(a.packageName) ? 0 : 1;
        const bSel = selectedSet.has(b.packageName) ? 0 : 1;
        if (aSel !== bSel) return aSel - bSel;
        if (a.system !== b.system) return a.system ? 1 : -1;
        return a.label.localeCompare(b.label);
      });
  };

  if (isMobile) {
    BackHandler.on("press", () => {
      if (mobileEditSheet() !== null) {
        mobileEditSheet.set(null);
        return true;
      }
      return false;
    });
  }
  const bypassDraft = signal(
    (prefs().systemProxyBypass ?? []).length > 0
      ? prefs().systemProxyBypass.join("\n")
      : getDefaultSystemProxyBypass().join("\n"),
  );

  const commitMobilePort = () => {
    const parsed = Number(mobilePortDraft().trim());
    if (Number.isInteger(parsed) && parsed > 0 && parsed <= 65535) {
      void updatePreferences({ mixedPort: parsed }, { restartCore: true });
      addToast("success", t("mixedPort"), `${parsed}`);
    }
  };

  const commitUrlTestSettings = () => {
    const url = /^https?:\/\//i.test(urlTestUrlDraft().trim())
      ? urlTestUrlDraft().trim()
      : DEFAULT_URL_TEST_URL;
    const rawTimeout = Number(urlTestTimeoutDraft().trim());
    const timeoutMs =
      Number.isFinite(rawTimeout) && rawTimeout >= 1000
        ? Math.min(30000, Math.round(rawTimeout))
        : DEFAULT_URL_TEST_TIMEOUT_MS;
    urlTestUrlDraft.set(url);
    urlTestTimeoutDraft.set(String(timeoutMs));
    void updatePreferences({ urlTestUrl: url, urlTestTimeoutMs: timeoutMs });
    addToast("success", t("generalUrlTestTitle"), t("generalUrlTestSaved"));
  };

  const commitBypassSettings = () => {
    const list = bypassDraft()
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter((s) => s.length > 0);
    void updatePreferences({ systemProxyBypass: list });
    addToast("success", t("generalBypassTitle"), t("generalBypassSaved"));
  };

  const resetBypassDefaults = () => {
    const defaults = getDefaultSystemProxyBypass();
    bypassDraft.set(defaults.join("\n"));
    void updatePreferences({ systemProxyBypass: [] });
    addToast("success", t("generalBypassTitle"), t("generalBypassSaved"));
  };

  const kernelTypeItems = () => {
    const labelFor = (kind: KernelType): string => {
      switch (kind) {
        case "concord":
          return "Concord";
        case "mihomo":
          return "mihomo";
        case "clash-rs":
          return "clash-rs";
        case "meow":
          return "meow";
        case "prerelease":
          return t("kernelTypePrerelease");
        case "ref1nd-stable":
          return t("kernelTypeRef1ndStable");
        case "ref1nd-prerelease":
          return t("kernelTypeRef1ndPrerelease");
        default:
          return t("kernelTypeStable");
      }
    };
    return brand.kernelTypes.map((kind) => ({ value: kind, title: labelFor(kind) }));
  };

  const mirrorPresetItems = () =>
    DOWNLOAD_MIRROR_OPTIONS.map((opt) => ({
      value: String(opt.value),
      title: t(opt.labelKey),
    }));

  const cacheCleanupItems = () => [
    { value: "clearOnChange", title: t("kernelCacheClearOnChange") },
    { value: "never", title: t("kernelCacheNever") },
  ];

  const geoipSourceItems = () =>
    GEOIP_DATA_SOURCE_OPTIONS.map((item) => ({ value: String(item.value), title: t(item.labelKey) }));

  const geositeSourceItems = () =>
    GEOSITE_DATA_SOURCE_OPTIONS.map((item) => ({ value: String(item.value), title: t(item.labelKey) }));

  const platformDisplayName = () => {
    switch (privilegeStatus().platform) {
      case "windows":
        return "Windows";
      case "macos":
        return "macOS";
      case "android":
        return "Android";
      default:
        return "Linux";
    }
  };

  const submitPathInstall = async () => {
    const val = customPathDraft().trim();
    if (!val) return;
    showPathInput.set(false);
    await installCustomKernelPath(val);
    customPathDraft.set("");
  };

  const commitSubscriptionUa = () => {
    const next = uaDraft().trim() || brand.defaultSubscriptionUa;
    uaDraft.set(next);
    void updatePreferences({ subscriptionUserAgent: next });
  };

  const confirmUninstallKernel = async () => {
    const res = await AlertDialog.show({
      title: t("kernelUninstallConfirmTitle"),
      description: t("kernelUninstallConfirmDesc"),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "uninstall", label: t("delete"), role: "destructive" },
      ],
    });
    if (res.action === "uninstall") {
      await uninstallKernelAction();
    }
  };

  const confirmResetAll = async () => {
    const res = await AlertDialog.show({
      title: t("dataResetConfirmTitle"),
      description: t("dataResetConfirmDesc"),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "reset", label: t("confirm"), role: "destructive" },
      ],
    });
    if (res.action === "reset") {
      await resetAllDataAction();
    }
  };

  const confirmPortableMode = async (enable: boolean) => {
    const res = await AlertDialog.show({
      title: t("dataPortableConfirmTitle"),
      description: enable ? t("dataPortableConfirmEnable") : t("dataPortableConfirmDisable"),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "confirm", label: t("confirm"), role: "default" },
      ],
    });
    if (res.action === "confirm") {
      await setPortableModeAction(enable);
    }
  };

  const mobileCategories: Array<{
    value: SettingsCategory;
    label: string;
    badgeDot?: boolean;
    badgeLabel?: string;
    badgeTestId?: string;
  }> = [
    { value: "general", label: t("settingsTabGeneral") },
    { value: "appearance", label: t("settingsTabAppearance") },
    { value: "data", label: t("settingsTabData") },
    {
      value: "about",
      label: t("settingsTabAbout"),
      badgeDot: hasAppUpdateBadge(),
      badgeLabel: t("updateBadgeLabel"),
      badgeTestId: "about-tab-update-dot",
    },
  ];

  return (
    <View class="relative flex-1 flex-col min-h-0">
      {/* Apple-HIG Sticky Segmented Category Bar */}
      {isMobile ? (
        <View class="px-4 pt-1.5 pb-2 shrink-0">
          <AppleSegmented<SettingsCategory>
            size="sm"
            class="w-full"
            value={activeCategory()}
            options={mobileCategories}
            onChange={(tab) => {
              settingsActiveTab.set(tab);
              if (tab === "about") {
                onAboutTabOpened();
              }
            }}
          />
        </View>
      ) : (
        <View class="px-3.5 pt-2.5 pb-2 border-b border-black/[0.06] dark:border-white/[0.08] flex-row items-center gap-3 shrink-0">
          <AppleSegmented<SettingsCategory>
            size="sm"
            class="w-[600px] max-w-full"
            value={settingsActiveTab()}
            options={[
              { value: "kernel", label: t("settingsTabKernel") },
              { value: "general", label: t("settingsTabGeneral") },
              { value: "appearance", label: t("settingsTabAppearance") },
              { value: "data", label: t("settingsTabData") },
              { value: "ai", label: t("settingsTabAi") },
              {
                value: "about",
                label: t("settingsTabAbout"),
                badgeDot: hasAppUpdateBadge(),
                badgeLabel: t("updateBadgeLabel"),
                badgeTestId: "about-tab-update-dot",
              },
            ]}
            onChange={(tab) => {
              settingsActiveTab.set(tab);
              if (tab === "ai") {
                refreshAgentApiStatus();
              } else if (tab === "about") {
                onAboutTabOpened();
              }
            }}
          />
        </View>
      )}

      <Scroll class="flex-1 min-h-0" contentClass={isMobile ? "px-4 pt-2 flex-col gap-5 pb-6" : "p-3.5 flex-col gap-3 pb-8"}>
        {!isMobile && activeCategory() === "kernel" && (
          <AppleCard
            title={t("settingsSectionKernel")}
            icon={<ShieldIcon size={15} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
          >
            <View class="flex-col gap-3">
              <View class={isMobile ? "flex-row items-center justify-between gap-3 flex-wrap" : "flex-row items-center justify-between gap-3"}>
                <View class="flex-1 min-w-0 gap-0.5">
                  <Text class="text-[12.5px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("kernelCurrent")}
                  </Text>
                  <View class="flex-row items-center gap-2 flex-wrap">
                    <Text
                      class={`${isMobile ? "text-[17px]" : "text-[15px]"} font-semibold ${
                        kernel().installed && kernel().supported === false
                          ? "text-[#C92A22] dark:text-[#FF6961]"
                          : "text-[#1D1D1F] dark:text-[#F5F5F7]"
                      }`}
                      style={TABULAR_NUMS_STYLE}
                    >
                      {kernel().installed
                        ? `v${kernel().version} (${formatKernelSourceLabel(kernel().source)})`
                        : t("kernelMissing")}
                    </Text>
                    {latestCheck() && (
                      <View
                        class={`px-2 py-0.5 rounded-full ${
                          latestCheck()?.hasUpdate
                            ? "bg-[#007AFF]/12 dark:bg-[#0A84FF]/20"
                            : "bg-[#34C759]/12 dark:bg-[#30D158]/18"
                        }`}
                      >
                        <Text
                          class={`text-[11px] font-medium ${
                            latestCheck()?.hasUpdate
                              ? "text-[#0066CC] dark:text-[#64D2FF]"
                              : "text-[#248A3D] dark:text-[#30D158]"
                          }`}
                        >
                          {latestCheck()?.hasUpdate
                            ? t("kernelUpdateAvailable", { version: latestCheck()!.latestVersion })
                            : t("kernelUpToDate", {
                                version: latestCheck()!.latestVersion || latestCheck()!.currentVersion,
                              })}
                        </Text>
                      </View>
                    )}
                  </View>
                  {Boolean(kernel().versionError) && (
                    <Text class="text-[11.5px] text-[#C92A22] dark:text-[#FF6961]">
                      {kernel().versionError}
                    </Text>
                  )}
                  {Boolean(kernel().path) && (
                    <Text class="text-[11.5px] font-mono text-[#5C5C62] dark:text-[#8E8E93] truncate">
                      {maskPath(kernel().path, privacyMode())}
                    </Text>
                  )}
                </View>

                <View class="flex-row items-center gap-2 shrink-0 flex-wrap">
                  {!(platform.os === "android" && kernel().source === "builtin") && (
                    progress()?.active && progress()?.source !== "local" ? (
                      <AppleButton
                        size="md"
                        variant="secondary"
                        disabled={Boolean(progress()?.cancelled)}
                        label={progress()?.cancelled ? t("kernelPhaseCancelling") : t("kernelDownloadCancel")}
                        onPress={cancelKernelDownloadAction}
                      />
                    ) : (
                      <>
                        <AppleButton
                          size="md"
                          variant="secondary"
                          disabled={busy() || checking()}
                          label={checking() ? t("kernelChecking") : t("kernelCheckUpdate")}
                          onPress={() => void checkLatestKernelAction()}
                        />
                        <AppleButton
                          size="md"
                          variant="primary"
                          disabled={busy() || checking()}
                          label={busy() ? kernelBusyMessage() || t("kernelInstalling") : t("kernelDownloadAndInstall")}
                          icon={<RefreshCwIcon size={13} color="#FFFFFF" />}
                          onPress={() => void updateKernelLatest()}
                        />
                      </>
                    )
                  )}
                </View>
              </View>

              {(() => {
                const p = progress();
                if (!p || !p.active) return null;
                const total = p.totalBytes ?? 0;
                const hasTotal = p.phase === "downloading" && total > 0;
                const pct =
                  p.phase === "extracting" || p.phase === "verifying"
                    ? 100
                    : hasTotal
                      ? Math.min(100, Math.max(0, (p.downloadedBytes / total) * 100))
                      : 0;
                const phaseText = formatKernelPhaseLabel(p);
                const metricsText = formatKernelMetricsText(p);

                return (
                  <View class="rounded-[10px] px-3 py-2.5 bg-black/[0.03] dark:bg-white/[0.04] border border-black/[0.05] dark:border-white/[0.06] flex-col gap-2">
                    <View class="flex-row items-center justify-between gap-2">
                      <Text class="text-[12px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate flex-1 min-w-0">
                        {phaseText}
                      </Text>
                      {Boolean(metricsText) && (
                        <Text
                          class="text-[11.5px] font-medium text-[#515156] dark:text-[#98989D] shrink-0"
                          style={TABULAR_NUMS_STYLE}
                        >
                          {metricsText}
                        </Text>
                      )}
                    </View>
                    <AppleProgressBar
                      value={pct}
                      accessibilityLabel={phaseText}
                    />
                  </View>
                );
              })()}

              {/* Kernel Type + Cache Cleanup Policy */}
              {!isAndroidBuiltinKernel() && (
                <View class={isMobile ? "flex-col items-stretch gap-2 pt-3 border-t border-black/[0.05] dark:border-white/[0.06]" : "flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                  <Text class={`${isMobile ? "text-[15px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                    {t("kernelType")}
                  </Text>
                  <AppleSelect
                    class={isMobile ? "w-full" : "w-[190px]"}
                    disabled={busy()}
                    value={prefs().kernelType}
                    items={kernelTypeItems()}
                    accessibilityLabel={t("kernelType")}
                    onChange={(val) => void updatePreferences({ kernelType: val as KernelType })}
                  />
                </View>
              )}

              {!isAndroidBuiltinKernel() && (
                <View class={isMobile ? "flex-col items-stretch gap-2 pt-3 border-t border-black/[0.05] dark:border-white/[0.06]" : "flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                  <Text class={`${isMobile ? "text-[15px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                    {t("kernelCacheCleanup")}
                  </Text>
                  <AppleSelect
                    class={isMobile ? "w-full" : "w-[190px]"}
                    disabled={busy()}
                    value={prefs().kernelCacheCleanupPolicy}
                    items={cacheCleanupItems()}
                    accessibilityLabel={t("kernelCacheCleanup")}
                    onChange={(val) =>
                      void updatePreferences({ kernelCacheCleanupPolicy: val as KernelCacheCleanupPolicy })
                    }
                  />
                </View>
              )}

              {!isAndroidBuiltinKernel() && (
                <View class="flex-row items-center gap-2 flex-wrap pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                  <AppleButton
                    size="sm"
                    variant="secondary"
                    disabled={busy()}
                    label={t("kernelInstallCustom")}
                    icon={<FolderIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                    onPress={() => void installCustomKernelPicked()}
                  />
                  {!isMobile && (
                    <AppleButton
                      size="sm"
                      variant="secondary"
                      disabled={busy()}
                      label={t("kernelInstallByPath")}
                      onPress={() => showPathInput.update((v) => !v)}
                    />
                  )}
                  {(kernel().source === "managed" || kernel().source === "builtin") && (
                    <AppleButton
                      size="sm"
                      variant="destructive"
                      disabled={busy()}
                      label={t("kernelUninstall")}
                      icon={<TrashIcon size={12} color="#FF3B30" />}
                      onPress={() => void confirmUninstallKernel()}
                    />
                  )}
                </View>
              )}

              {showPathInput() && (
                <View class="flex-row items-center gap-2 pt-2">
                  <Input
                    value={customPathDraft()}
                    onChange={({ value }) => customPathDraft.set(value)}
                    onSubmit={() => void submitPathInstall()}
                    placeholder={`C:\\path\\to\\${getKernelBinaryPlaceholder(brand, prefs().kernelType)}.exe (.zip/.tar.gz/.gz)`}
                    class="flex-1 h-[32px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                  />
                  <AppleButton
                    size="sm"
                    variant="primary"
                    disabled={busy() || !customPathDraft().trim()}
                    label={t("confirm")}
                    onPress={() => void submitPathInstall()}
                  />
                  <AppleButton
                    size="sm"
                    variant="ghost"
                    label={t("cancel")}
                    onPress={() => showPathInput.set(false)}
                  />
                </View>
              )}

              {!isMobile && (
                <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                  <View class="flex-1 min-w-0 gap-0.5">
                    <Text class="text-[12.5px] font-medium text-[#515156] dark:text-[#98989D]">
                      {t("privilegeLabel")}
                    </Text>
                    <Text
                      class={`text-[12.5px] font-medium ${
                        privilegeStatus().isElevated || privilegeStatus().helperRegistered
                          ? "text-[#248A3D] dark:text-[#30D158]"
                          : "text-[#515156] dark:text-[#AEAEB2]"
                      }`}
                    >
                      {privilegeStatus().isElevated
                        ? t("privilegeAdmin")
                        : privilegeStatus().helperRegistered
                          ? privilegeStatus().platform === "windows"
                            ? t("privilegeHelperTaskReady")
                            : t("privilegeHelperUnixReady")
                          : privilegeStatus().helperAvailable
                            ? privilegeStatus().platform === "windows"
                              ? t("privilegeHelperTaskAvailable")
                              : t("privilegeHelperUnixAvailable")
                            : t("privilegeStandard")}
                    </Text>
                  </View>
                  {!privilegeStatus().isElevated && (
                    <View class="flex-row items-center gap-2 shrink-0">
                      {privilegeStatus().helperAvailable && !privilegeStatus().helperRegistered && (
                        <AppleButton
                          size="sm"
                          variant="secondary"
                          label={
                            privilegeStatus().platform === "windows"
                              ? t("privilegeInstallHelper")
                              : t("privilegeInstallHelperUnix")
                          }
                          icon={<ShieldIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                          onPress={() => void installHelperTask()}
                        />
                      )}
                      {privilegeStatus().helperAvailable && privilegeStatus().helperRegistered && (
                        <AppleButton
                          size="sm"
                          variant="ghost"
                          label={
                            privilegeStatus().platform === "windows"
                              ? t("privilegeUninstallHelper")
                              : t("privilegeUninstallHelperUnix")
                          }
                          onPress={() => void uninstallHelperTask()}
                        />
                      )}
                      {privilegeStatus().supportsUacRelaunch && !privilegeStatus().helperRegistered && (
                        <AppleButton
                          size="sm"
                          variant="secondary"
                          label={t("privilegeRelaunchAdmin")}
                          icon={<ShieldIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                          onPress={() => void relaunchAsAdmin()}
                        />
                      )}
                    </View>
                  )}
                </View>
              )}
            </View>
          </AppleCard>
        )}

        {activeCategory() === "general" && (
          isMobile ? (
            <>
              <AppleCard title={t("settingsSectionGeneral")}>
                <View class="flex-col -mx-4 -my-4">
                  <View class="px-4 py-3.5 min-h-[58px] flex-row items-center justify-between gap-3">
                    <View class="flex-row items-center gap-3 flex-1 min-w-0">
                      <MobileSettingIcon bg="#34C759" icon={<ZapIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF] truncate">
                        {t("generalAutoConnect")}
                      </Text>
                    </View>
                    <AppleSwitch
                      checked={prefs().autoConnect}
                      accessibilityLabel={t("generalAutoConnect")}
                      onChange={(autoConnect) => void updatePreferences({ autoConnect })}
                    />
                  </View>

                  <View class="px-4 py-3.5 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3">
                    <View class="flex-row items-center gap-3 flex-1 min-w-0">
                      <MobileSettingIcon bg="#007AFF" icon={<RefreshCwIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF] truncate">
                        {t("generalProxyRemoteUpdate")}
                      </Text>
                    </View>
                    <AppleSwitch
                      checked={prefs().useProxyForRemoteUpdates}
                      accessibilityLabel={t("generalProxyRemoteUpdate")}
                      onChange={(useProxyForRemoteUpdates) => void updatePreferences({ useProxyForRemoteUpdates })}
                    />
                  </View>

                  <View class="px-4 py-3.5 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3">
                    <View class="flex-row items-center gap-3 flex-1 min-w-0">
                      <MobileSettingIcon bg="#5856D6" icon={<EyeOffIcon size={17} color="#FFFFFF" />} />
                      <View class="flex-1 min-w-0">
                        <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF] truncate">
                          {t("privacyMode")}
                        </Text>
                        <Text class="text-[12px] leading-[16px] text-[#636366] dark:text-[#AEAEB2] mt-0.5">
                          {t("privacyModeDescMobile")}
                        </Text>
                      </View>
                    </View>
                    <AppleSwitch
                      checked={privacyMode()}
                      accessibilityLabel={t("privacyMode")}
                      onChange={(next) => void updatePreferences({ privacyMode: next })}
                    />
                  </View>

                  <View class="px-4 py-3 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3">
                    <View class="flex-row items-center gap-3 flex-1 min-w-0">
                      <MobileSettingIcon bg="#FF9500" icon={<DownloadIcon size={17} color="#FFFFFF" />} />
                      <View class="flex-1 min-w-0">
                        <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                          {t("kernelMirror")}
                        </Text>
                        <Text class="text-[12px] leading-[16px] text-[#636366] dark:text-[#AEAEB2] mt-0.5">
                          {t("kernelMirrorDescMobile")}
                        </Text>
                      </View>
                    </View>
                    <AppleSelect
                      class="w-[164px] shrink-0"
                      disabled={busy()}
                      value={String(prefs().downloadMirror)}
                      items={mirrorPresetItems()}
                      accessibilityLabel={t("kernelMirror")}
                      onChange={(val) =>
                        void updatePreferences({ downloadMirror: Number(val) as DownloadMirrorMode })
                      }
                    />
                  </View>

                  <View
                    role="button"
                    accessible
                    accessibilityLabel={t("generalSubscriptionUa")}
                    onPress={() => {
                      uaDraft.set(prefs().subscriptionUserAgent || brand.defaultSubscriptionUa);
                      mobileEditSheet.set("ua");
                    }}
                    class="px-4 py-3.5 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3 active:bg-black/[0.04] dark:active:bg-white/[0.06]"
                  >
                    <View class="flex-row items-center gap-3 shrink-0">
                      <MobileSettingIcon bg="#32ADE6" icon={<GlobeIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                        {t("settingsSubUaShort")}
                      </Text>
                    </View>
                    <View class="flex-row items-center gap-1.5 flex-1 min-w-0 justify-end">
                      <Text class="text-[14.5px] text-[#636366] dark:text-[#AEAEB2] truncate">
                        {prefs().subscriptionUserAgent || brand.defaultSubscriptionUa}
                      </Text>
                      <ChevronRightIcon size={16} color={dark() ? "#8E8E93" : "#AEAEB2"} />
                    </View>
                  </View>
                </View>
              </AppleCard>

              <AppleCard title={t("cardOverride")}>
                <View class="flex-col -mx-4 -my-4">
                  <View
                    role="button"
                    accessible
                    accessibilityLabel={t("mixedPort")}
                    onPress={() => {
                      mobilePortDraft.set(String(prefs().mixedPort));
                      mobileEditSheet.set("port");
                    }}
                    class="px-4 py-3.5 min-h-[58px] flex-row items-center justify-between gap-3 active:bg-black/[0.04] dark:active:bg-white/[0.06]"
                  >
                    <View class="flex-row items-center gap-3 flex-1 min-w-0">
                      <MobileSettingIcon bg="#007AFF" icon={<SlidersIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF] truncate">
                        {t("mixedPort")}
                      </Text>
                    </View>
                    <View class="flex-row items-center gap-1.5 shrink-0">
                      <Text class="text-[15.5px] text-[#636366] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                        {String(prefs().mixedPort)}
                      </Text>
                      <ChevronRightIcon size={16} color={dark() ? "#8E8E93" : "#AEAEB2"} />
                    </View>
                  </View>

                  <View class="px-4 py-3 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3">
                    <View class="flex-row items-center gap-3 shrink-0">
                      <MobileSettingIcon bg="#34C759" icon={<GlobeIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                        {t("settingsAccessScope")}
                      </Text>
                    </View>
                    <AppleSegmented<ProxyScope>
                      size="sm"
                      class="w-[176px] shrink-0"
                      value={prefs().allowLan ? "lan" : "local"}
                      options={[
                        { value: "local", label: t("scopeLocal") },
                        { value: "lan", label: t("scopeLan") },
                      ]}
                      onChange={(scope) => void updatePreferences({ allowLan: scope === "lan" }, { restartCore: true })}
                    />
                  </View>

                  <View class="px-4 py-3 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3">
                    <View class="flex-row items-center gap-3 shrink-0">
                      <MobileSettingIcon bg="#8E8E93" icon={<TerminalSquareIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                        {t("logLevel")}
                      </Text>
                    </View>
                    <AppleSelect
                      class="w-[116px] shrink-0"
                      value={prefs().coreLogLevel}
                      items={[
                        { value: "trace", title: "TRACE" },
                        { value: "debug", title: "DEBUG" },
                        { value: "info", title: "INFO" },
                        { value: "warn", title: "WARN" },
                        { value: "error", title: "ERROR" },
                        { value: "fatal", title: "FATAL" },
                        { value: "panic", title: "PANIC" },
                      ]}
                      accessibilityLabel={t("logLevel")}
                      onChange={(val) => void updatePreferences({ coreLogLevel: val as LogLevel }, { restartCore: true })}
                    />
                  </View>

                  <View
                    role="button"
                    accessible
                    accessibilityLabel={t("androidPerAppTitle")}
                    onPress={openPerAppSheet}
                    class="px-4 py-3.5 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3 active:bg-black/[0.04] dark:active:bg-white/[0.06]"
                  >
                    <View class="flex-row items-center gap-3 shrink-0">
                      <MobileSettingIcon bg="#5856D6" icon={<ShieldIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                        {t("androidPerAppTitle")}
                      </Text>
                    </View>
                    <View class="flex-row items-center gap-1.5 flex-1 min-w-0 justify-end">
                      <Text class="text-[14.5px] text-[#636366] dark:text-[#AEAEB2] truncate">
                        {perAppSummaryLabel()}
                      </Text>
                      <ChevronRightIcon size={16} color={dark() ? "#8E8E93" : "#AEAEB2"} />
                    </View>
                  </View>

                  <View class="px-4 py-3 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3">
                    <View class="flex-row items-center gap-3 flex-1 min-w-0 pr-2">
                      <MobileSettingIcon bg="#0A84FF" icon={<ActivityIcon size={17} color="#FFFFFF" />} />
                      <View class="flex-1 min-w-0">
                        <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                          {t("androidNotifSpeedTitle")}
                        </Text>
                        <Text class="text-[12px] leading-[16px] text-[#636366] dark:text-[#AEAEB2] mt-0.5">
                          {t("androidNotifSpeedDesc")}
                        </Text>
                      </View>
                    </View>
                    <AppleSwitch
                      checked={Boolean(prefs().androidNotificationSpeed)}
                      accessibilityLabel={t("androidNotifSpeedTitle")}
                      onChange={(enabled) => void setAndroidNotificationSpeedAction(enabled)}
                    />
                  </View>

                  <View
                    role="button"
                    accessible
                    accessibilityLabel={t("dnsFlushFakeIp")}
                    onPress={() => void flushFakeIpCacheAction()}
                    class="px-4 py-3.5 min-h-[58px] border-t border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3 active:bg-black/[0.04] dark:active:bg-white/[0.06]"
                  >
                    <View class="flex-row items-center gap-3 shrink-0">
                      <MobileSettingIcon bg="#32ADE6" icon={<RefreshCwIcon size={17} color="#FFFFFF" />} />
                      <Text class="text-[16px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                        {t("dnsFlushFakeIp")}
                      </Text>
                    </View>
                    <ChevronRightIcon size={16} color={dark() ? "#8E8E93" : "#AEAEB2"} />
                  </View>
                </View>
              </AppleCard>

              <AppleCard title={t("generalUrlTestTitle")}>
                <View
                  role="button"
                  accessible
                  accessibilityLabel={t("generalUrlTestTitle")}
                  onPress={() => {
                    urlTestUrlDraft.set(prefs().urlTestUrl || DEFAULT_URL_TEST_URL);
                    urlTestTimeoutDraft.set(String(prefs().urlTestTimeoutMs || DEFAULT_URL_TEST_TIMEOUT_MS));
                    mobileEditSheet.set("urltest");
                  }}
                  class="-mx-4 -my-4 px-4 py-3.5 min-h-[58px] flex-row items-center justify-between gap-3 active:bg-black/[0.04] dark:active:bg-white/[0.06]"
                >
                  <View class="flex-row items-center gap-3 shrink-0">
                    <MobileSettingIcon bg="#FF9500" icon={<ZapIcon size={17} color="#FFFFFF" />} />
                    <Text class="text-[16.5px] font-medium text-[#000000] dark:text-[#FFFFFF]">
                      {t("generalUrlTestTitle")}
                    </Text>
                  </View>
                  <View class="flex-row items-center gap-1.5 flex-1 min-w-0 justify-end">
                    <Text class="text-[14.5px] text-[#636366] dark:text-[#AEAEB2] truncate" style={TABULAR_NUMS_STYLE}>
                      {`${
                        (URL_TEST_PRESETS.find((p) => p.value === (prefs().urlTestUrl || DEFAULT_URL_TEST_URL))?.label ?? "Custom").split(" ")[0]
                      } · ${prefs().urlTestTimeoutMs || DEFAULT_URL_TEST_TIMEOUT_MS}ms`}
                    </Text>
                    <ChevronRightIcon size={16} color={dark() ? "#8E8E93" : "#AEAEB2"} />
                  </View>
                </View>
              </AppleCard>
            </>
          ) : (
          <>
          <AppleCard title={t("settingsSectionGeneral")}>
            <View class="flex-col gap-3">
              {!isMobile && (
                <>
                  <View class="flex-row items-center justify-between gap-3">
                    <View class="flex-1 min-w-0">
                      <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                        {t("generalLaunchAtStartup")}
                      </Text>
                      <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                        {t("generalLaunchAtStartupDesc")}
                      </Text>
                    </View>
                    <AppleSwitch
                      checked={prefs().launchAtStartup}
                      accessibilityLabel={t("generalLaunchAtStartup")}
                      onChange={(launchAtStartup) => void updatePreferences({ launchAtStartup })}
                    />
                  </View>

                  <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                    <View class="flex-1 min-w-0">
                      <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                        {t("generalSilentStart")}
                      </Text>
                      <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                        {t("generalSilentStartDesc")}
                      </Text>
                    </View>
                    <AppleSwitch
                      checked={prefs().silentStart}
                      disabled={!prefs().launchAtStartup}
                      accessibilityLabel={t("generalSilentStart")}
                      onChange={(silentStart) => void updatePreferences({ silentStart })}
                    />
                  </View>

                  <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                    <View class="flex-1 min-w-0">
                      <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                        {t("generalMinimizeToTray")}
                      </Text>
                      <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                        {t("generalMinimizeToTrayDesc")}
                      </Text>
                    </View>
                    <AppleSwitch
                      checked={prefs().minimizeToTray}
                      accessibilityLabel={t("generalMinimizeToTray")}
                      onChange={(minimizeToTray) => void updatePreferences({ minimizeToTray })}
                    />
                  </View>
                </>
              )}

              <View class={isMobile ? "flex-row items-center justify-between gap-3 py-0.5" : "flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                <View class="flex-1 min-w-0 gap-1">
                  <Text class={`${isMobile ? "text-[15.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                    {t("generalAutoConnect")}
                  </Text>
                  <Text class={`${isMobile ? "text-[12.5px] leading-[17px]" : "text-[11.5px]"} text-[#6E6E73] dark:text-[#8E8E93]`}>
                    {t("generalAutoConnectDesc")}
                  </Text>
                </View>
                <AppleSwitch
                  checked={prefs().autoConnect}
                  accessibilityLabel={t("generalAutoConnect")}
                  onChange={(autoConnect) => void updatePreferences({ autoConnect })}
                />
              </View>

              <View class={`flex-row items-center justify-between gap-3 ${isMobile ? "pt-3.5 pb-0.5" : "pt-2.5"} border-t border-black/[0.06] dark:border-white/[0.07]`}>
                <View class="flex-1 min-w-0 gap-1">
                  <Text class={`${isMobile ? "text-[15.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                    {t("generalProxyRemoteUpdate")}
                  </Text>
                  <Text class={`${isMobile ? "text-[12.5px] leading-[17px]" : "text-[11.5px]"} text-[#6E6E73] dark:text-[#8E8E93]`}>
                    {t("generalProxyRemoteUpdateDesc")}
                  </Text>
                </View>
                <AppleSwitch
                  checked={prefs().useProxyForRemoteUpdates}
                  accessibilityLabel={t("generalProxyRemoteUpdate")}
                  onChange={(useProxyForRemoteUpdates) => void updatePreferences({ useProxyForRemoteUpdates })}
                />
              </View>

              <View class={`flex-row items-center justify-between gap-3 ${isMobile ? "pt-3.5 pb-0.5" : "pt-2.5"} border-t border-black/[0.06] dark:border-white/[0.07]`}>
                <View class="flex-1 min-w-0 gap-1">
                  <Text class={`${isMobile ? "text-[15.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                    {t("privacyMode")}
                  </Text>
                  <Text class={`${isMobile ? "text-[12.5px] leading-[17px]" : "text-[11.5px]"} text-[#6E6E73] dark:text-[#8E8E93]`}>
                    {t(isMobile ? "privacyModeDescMobile" : "privacyModeDesc")}
                  </Text>
                </View>
                <AppleSwitch
                  checked={privacyMode()}
                  accessibilityLabel={t("privacyMode")}
                  onChange={(next) => void updatePreferences({ privacyMode: next })}
                />
              </View>

              <View class={isMobile ? "flex-col items-stretch gap-2 pt-3.5 border-t border-black/[0.06] dark:border-white/[0.07]" : "flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                <View class="flex-1 flex-col gap-1 pr-2">
                  <Text class={`${isMobile ? "text-[15.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                    {t("kernelMirror")}
                  </Text>
                  <Text class={`${isMobile ? "text-[12.5px] leading-[17px]" : "text-[11.5px]"} text-[#6E6E73] dark:text-[#8E8E93]`}>
                    {t(isMobile ? "kernelMirrorDescMobile" : "kernelMirrorDesc")}
                  </Text>
                </View>
                <AppleSelect
                  class={isMobile ? "w-full" : "w-[190px] shrink-0"}
                  disabled={busy()}
                  value={String(prefs().downloadMirror)}
                  items={mirrorPresetItems()}
                  accessibilityLabel={t("kernelMirror")}
                  onChange={(val) =>
                    void updatePreferences({ downloadMirror: Number(val) as DownloadMirrorMode })
                  }
                />
              </View>

              <View class="flex-col gap-1.5 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                <Text class={`${isMobile ? "text-[15px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                  {t("generalSubscriptionUa")}
                </Text>
                <Text class={`${isMobile ? "text-[13px]" : "text-[11.5px]"} text-[#5C5C62] dark:text-[#8E8E93]`}>
                  {t("generalSubscriptionUaDesc")}
                </Text>
                <View class="flex-row items-center gap-2 pt-0.5">
                  <Input
                    testID="settings-ua-input"
                    value={uaDraft()}
                    onChange={({ value }) => uaDraft.set(value)}
                    onSubmit={commitSubscriptionUa}
                    placeholder={brand.defaultSubscriptionUa}
                    class={`flex-1 ${isMobile ? "h-[42px] text-[15px]" : "h-[32px] text-[12.5px]"} px-3 rounded-[9px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[#1D1D1F] dark:text-[#F5F5F7]`}
                  />
                  <AppleButton size="sm" variant="secondary" label={t("confirm")} onPress={commitSubscriptionUa} />
                </View>
              </View>
            </View>
          </AppleCard>

          {isMobile && (
            <AppleCard title={t("cardOverride")}>
              <View class="flex-col gap-3.5">
                <View class="flex-row items-center justify-between gap-3">
                  <Text class="text-[15.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                    {t("mixedPort")}
                  </Text>
                  <View class="flex-row items-center gap-2">
                    <Input
                      value={mobilePortDraft()}
                      onChange={({ value }) => mobilePortDraft.set(value)}
                      onSubmit={commitMobilePort}
                      class="w-[88px] h-[38px] px-3 rounded-[10px] bg-[#F2F2F7] dark:bg-[#2C2C2E] text-[15px] text-center text-[#000000] dark:text-[#FFFFFF]"
                      style={TABULAR_NUMS_STYLE}
                    />
                    <AppleButton size="sm" variant="secondary" label={t("confirm")} onPress={commitMobilePort} />
                  </View>
                </View>

                <View class="flex-row items-center justify-between gap-3 pt-3 border-t border-black/[0.06] dark:border-white/[0.07]">
                  <Text class="text-[15.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                    {t("settingsAccessScope")}
                  </Text>
                  <AppleSegmented<ProxyScope>
                    size="sm"
                    class="w-[172px]"
                    value={prefs().allowLan ? "lan" : "local"}
                    options={[
                      { value: "local", label: t("scopeLocal") },
                      { value: "lan", label: t("scopeLan") },
                    ]}
                    onChange={(scope) => void updatePreferences({ allowLan: scope === "lan" }, { restartCore: true })}
                  />
                </View>

                <View class="flex-row items-center justify-between gap-3 pt-3 border-t border-black/[0.06] dark:border-white/[0.07]">
                  <Text class="text-[15.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                    {t("logLevel")}
                  </Text>
                  <AppleSelect
                    class="w-[126px]"
                    value={prefs().coreLogLevel}
                    items={[
                      { value: "trace", title: "trace" },
                      { value: "debug", title: "debug" },
                      { value: "info", title: "info" },
                      { value: "warn", title: "warn" },
                      { value: "error", title: "error" },
                      { value: "fatal", title: "fatal" },
                      { value: "panic", title: "panic" },
                    ]}
                    accessibilityLabel={t("logLevel")}
                    onChange={(val) => void updatePreferences({ coreLogLevel: val as LogLevel }, { restartCore: true })}
                  />
                </View>
              </View>
            </AppleCard>
          )}

          <AppleCard title={t("dnsSettingsRowTitle")}>
            <View class="flex-row items-center justify-between gap-3 flex-wrap">
              <View class="flex-1 min-w-[200px]">
                <View class="flex-row items-center gap-2">
                  <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                    {t("dnsFlushFakeIp")}
                  </Text>
                  <View class="px-2 py-0.5 rounded-full bg-black/[0.05] dark:bg-white/[0.08]">
                    <Text class="text-[10.5px] font-semibold text-[#515156] dark:text-[#AEAEB2]">
                      {prefs().dnsOverride.mode === "custom"
                        ? t("dnsModeCustomShort")
                        : prefs().dnsOverride.mode === "anti-leak"
                          ? t("dnsModeAntiLeakShort")
                          : t("dnsModeFollowShort")}
                    </Text>
                  </View>
                </View>
                <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] mt-0.5">
                  {t("dnsFlushFakeIpDesc")}
                </Text>
              </View>
              <View class="flex-row items-center gap-2 shrink-0">
                <AppleButton
                  size="sm"
                  variant="secondary"
                  label={t("dnsFlushFakeIp")}
                  onPress={() => void flushFakeIpCacheAction()}
                />
                <AppleButton
                  size="sm"
                  variant="secondary"
                  label={t("dnsSettingsOpen")}
                  onPress={openDnsOverridesSettings}
                />
              </View>
            </View>
          </AppleCard>

          <AppleCard title={t("generalUrlTestTitle")}>
            <View class="flex-col gap-2.5">
              {isMobile ? (
                <View class="flex-col gap-3">
                  <View class="flex-col gap-1.5">
                    <Text class="text-[14px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                      {t("generalUrlTestUrl")}
                    </Text>
                    <AppleSelect
                      class="w-full"
                      value={
                        URL_TEST_PRESETS.some((p) => p.value === urlTestUrlDraft().trim())
                          ? urlTestUrlDraft().trim()
                          : URL_TEST_PRESETS[0].value
                      }
                      items={URL_TEST_PRESETS.map((p) => ({ value: p.value, title: p.label }))}
                      accessibilityLabel={t("generalUrlTestUrl")}
                      onChange={(val) => {
                        urlTestUrlDraft.set(val);
                        void updatePreferences({ urlTestUrl: val });
                      }}
                    />
                    <Input
                      value={urlTestUrlDraft()}
                      onChange={({ value }) => urlTestUrlDraft.set(value)}
                      onSubmit={commitUrlTestSettings}
                      placeholder={DEFAULT_URL_TEST_URL}
                      class="w-full h-[40px] px-3 rounded-[10px] bg-[#F2F2F7] dark:bg-[#2C2C2E] text-[14.5px] text-[#000000] dark:text-[#FFFFFF]"
                    />
                  </View>
                  <View class="flex-row items-center justify-between gap-2 pt-3 border-t border-black/[0.06] dark:border-white/[0.07]">
                    <Text class="text-[14.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] shrink-0">
                      {t("generalUrlTestTimeout")}
                    </Text>
                    <View class="flex-row items-center gap-2 shrink-0">
                      <Input
                        value={urlTestTimeoutDraft()}
                        onChange={({ value }) => urlTestTimeoutDraft.set(value)}
                        onSubmit={commitUrlTestSettings}
                        placeholder="5000"
                        class="w-[88px] h-[38px] px-3 rounded-[10px] bg-[#F2F2F7] dark:bg-[#2C2C2E] text-[15px] text-center text-[#000000] dark:text-[#FFFFFF]"
                        style={TABULAR_NUMS_STYLE}
                      />
                      <AppleButton size="sm" variant="secondary" label={t("confirm")} onPress={commitUrlTestSettings} />
                    </View>
                  </View>
                </View>
              ) : (
                <View class="flex-row items-center gap-2 flex-wrap">
                  <AppleSelect
                    class="w-[165px]"
                    value={
                      URL_TEST_PRESETS.some((p) => p.value === urlTestUrlDraft().trim())
                        ? urlTestUrlDraft().trim()
                        : URL_TEST_PRESETS[0].value
                    }
                    items={URL_TEST_PRESETS.map((p) => ({ value: p.value, title: p.label }))}
                    accessibilityLabel={t("generalUrlTestUrl")}
                    onChange={(val) => {
                      urlTestUrlDraft.set(val);
                      void updatePreferences({ urlTestUrl: val });
                    }}
                  />
                  <Input
                    value={urlTestUrlDraft()}
                    onChange={({ value }) => urlTestUrlDraft.set(value)}
                    onSubmit={commitUrlTestSettings}
                    placeholder={DEFAULT_URL_TEST_URL}
                    class="flex-1 min-w-[180px] h-[32px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                  />
                  <Input
                    value={urlTestTimeoutDraft()}
                    onChange={({ value }) => urlTestTimeoutDraft.set(value)}
                    onSubmit={commitUrlTestSettings}
                    placeholder="5000"
                    class="w-[84px] h-[32px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                    style={TABULAR_NUMS_STYLE}
                  />
                  <AppleButton size="sm" variant="secondary" label={t("confirm")} onPress={commitUrlTestSettings} />
                </View>
              )}
            </View>
          </AppleCard>

          {!isMobile && (
            <AppleCard title={t("generalBypassTitle")}>
              <View class="flex-col gap-2.5">
                <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                  {t("generalBypassDesc")}
                </Text>
                <Input
                  multiline
                  value={bypassDraft()}
                  onChange={({ value }) => bypassDraft.set(value)}
                  class="w-full min-h-[84px] p-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12px] font-mono text-[#1D1D1F] dark:text-[#F5F5F7]"
                />
                <View class="flex-row items-center justify-end gap-2">
                  <AppleButton size="sm" variant="ghost" label={t("generalBypassReset")} onPress={resetBypassDefaults} />
                  <AppleButton size="sm" variant="secondary" label={t("confirm")} onPress={commitBypassSettings} />
                </View>
              </View>
            </AppleCard>
          )}

          {!isMobile && uwpLoopbackStatus().supported && (
            <AppleCard title={t("uwpLoopbackTitle")}>
              <View class="flex-col gap-3">
                <View class="flex-row items-center justify-between gap-3">
                  <View class="flex-1 min-w-0 gap-0.5">
                    <Text class="text-[12.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                      {t("uwpLoopbackDesc")}
                    </Text>
                    <Text
                      class="text-[12px] font-medium text-[#1D1D1F] dark:text-[#E5E5EA]"
                      style={TABULAR_NUMS_STYLE}
                    >
                      {t("uwpLoopbackCount", {
                        exempt: String(uwpLoopbackStatus().exemptCount),
                        total: String(uwpLoopbackStatus().totalCount),
                      })}
                    </Text>
                  </View>
                  <View class="flex-row items-center gap-2 shrink-0">
                    <AppleButton
                      size="sm"
                      variant="secondary"
                      disabled={uwpLoopbackBusy()}
                      label={t("uwpLoopbackOpenTool")}
                      icon={<ExternalLinkIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                      onPress={() => void launchUwpLoopbackToolAction()}
                    />
                    <AppleButton
                      size="sm"
                      variant="secondary"
                      disabled={uwpLoopbackBusy()}
                      label={t("uwpLoopbackExemptAll")}
                      onPress={() => void exemptAllUwpLoopbackAction()}
                    />
                    <AppleButton
                      size="sm"
                      variant="ghost"
                      disabled={uwpLoopbackBusy()}
                      label={t("uwpLoopbackClear")}
                      onPress={() => void clearUwpLoopbackAction()}
                    />
                  </View>
                </View>
              </View>
            </AppleCard>
          )}
          </>
          )
        )}

        {activeCategory() === "appearance" && (
          <AppleCard title={t("settingsSectionAppearance")}>
            <View class="flex-col gap-3">
              <View class={isMobile ? "flex-col items-start gap-2.5" : "flex-row items-center justify-between gap-4"}>
                <Text class={`${isMobile ? "text-[16.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                  {t("appearanceTheme")}
                </Text>
                <AppleSegmented<ThemeMode>
                  size="sm"
                  class={isMobile ? "w-full" : "w-[250px]"}
                  value={prefs().theme}
                  options={[
                    { value: "system", label: t("themeSystem") },
                    { value: "light", label: t("themeLight") },
                    { value: "dark", label: t("themeDark") },
                  ]}
                  onChange={(theme) => void updatePreferences({ theme })}
                />
              </View>

              {!isMobile && supportsNativeBackdrop(privilegeStatus().platform) && (
                <View class="flex-row items-center justify-between gap-4 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                  <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                    {t("appearanceBackdrop")}
                  </Text>
                  <AppleSegmented<WindowBackdropMode>
                    size="sm"
                    class="w-[240px]"
                    value={prefs().windowBackdrop ?? "window"}
                    options={
                      privilegeStatus().platform === "macos"
                        ? [
                            { value: "window", label: t("backdropMacWindow") },
                            { value: "hud", label: t("backdropMacHud") },
                            { value: "none", label: t("backdropNone") },
                          ]
                        : [
                            { value: "window", label: t("backdropWindow") },
                            { value: "hud", label: t("backdropHud") },
                            { value: "none", label: t("backdropNone") },
                          ]
                    }
                    onChange={(windowBackdrop) => void updatePreferences({ windowBackdrop })}
                  />
                </View>
              )}

              <View class={isMobile ? "flex-col items-start gap-2.5 pt-3 border-t border-black/[0.06] dark:border-white/[0.07]" : "flex-row items-center justify-between gap-4 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                <Text class={`${isMobile ? "text-[16.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                  {t("appearanceAccent")}
                </Text>
                <View class={`flex-row items-center ${isMobile ? "gap-3.5" : "gap-2.5"}`}>
                  {ACCENT_PRESETS.map((preset) => {
                    const selected = () => (prefs().accentColor ?? "blue") === preset.id;
                    const hex = () => (dark() ? preset.swatchDark : preset.swatchLight);
                    return (
                      <View
                        role="button"
                        accessible
                        accessibilityLabel={t(preset.labelKey)}
                        onPress={() => void updatePreferences({ accentColor: preset.id })}
                        class={`${isMobile ? "w-[32px] h-[32px]" : "w-[24px] h-[24px]"} rounded-full items-center justify-center transition-transform duration-150 active:scale-[0.9] ${
                          selected() ? "border-[1.5px] border-black/[0.28] dark:border-white/[0.55] p-[2px]" : ""
                        }`}
                      >
                        <View
                          class={`${isMobile ? "w-[24px] h-[24px]" : "w-[18px] h-[18px]"} rounded-full items-center justify-center shadow-[0_1px_2px_rgba(0,0,0,0.2)]`}
                          style={{ backgroundColor: hex() }}
                        >
                          {selected() && <View class={`${isMobile ? "w-[8px] h-[8px]" : "w-[6px] h-[6px]"} rounded-full bg-white`} />}
                        </View>
                      </View>
                    );
                  })}
                </View>
              </View>

              <View class={isMobile ? "flex-col items-start gap-2.5 pt-3 border-t border-black/[0.06] dark:border-white/[0.07]" : "flex-row items-center justify-between gap-4 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                <Text class={`${isMobile ? "text-[16.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                  {t("appearanceLanguage")}
                </Text>
                <AppleSegmented<LanguageCode>
                  size="sm"
                  class={isMobile ? "w-full" : "w-[210px]"}
                  value={prefs().language}
                  options={getLocaleOptions()}
                  onChange={(language) => void updatePreferences({ language })}
                />
              </View>
            </View>
          </AppleCard>
        )}

        {activeCategory() === "data" && (() => {
          const dirInfo = dataDirInfo();
          const effectiveRoot = dirInfo.activeDir || dataRoot;

          return (
            <>
              <AppleCard title={t("settingsSectionData")}>
                <View class="flex-col gap-3">
                  {!isMobile && (
                    <View class="flex-row items-center justify-between gap-2">
                      <View class="flex-1 min-w-0">
                        <Text class="text-[12px] text-[#515156] dark:text-[#98989D]">{t("dataDirLabel")}</Text>
                        <Text class="text-[12px] font-mono text-[#1D1D1F] dark:text-[#E5E5EA] truncate">
                          {maskPath(effectiveRoot, privacyMode())}
                        </Text>
                      </View>
                      <View class="flex-row items-center gap-1.5 shrink-0">
                        <AppleButton
                          size="sm"
                          variant="ghost"
                          label={t("dataOpenDir")}
                          icon={<FolderIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                          onPress={() => void openDataDirectory()}
                        />
                        <AppleButton
                          size="sm"
                          variant="ghost"
                          icon={<CopyIcon size={13} color={dark() ? "#98989D" : "#515156"} />}
                          accessibilityLabel={t("copied")}
                          onPress={() => void copyToClipboard(effectiveRoot)}
                        />
                      </View>
                    </View>
                  )}

                  {(dirInfo.canTogglePortable || dirInfo.isPortable) && (
                    <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                      <View class="flex-1 min-w-0">
                        <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                          {t("dataPortableMode")}
                        </Text>
                        <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                          {t("dataPortableModeDesc")}
                        </Text>
                      </View>
                      <AppleSwitch
                        checked={dirInfo.isPortable}
                        accessibilityLabel={t("dataPortableMode")}
                        onChange={(next) => void confirmPortableMode(next)}
                      />
                    </View>
                  )}

                  {isMobile ? (
                    <View class="flex-col -mx-4 -my-4">
                      <View
                        role="button"
                        accessible
                        onPress={() => void clearLogsDataAction()}
                        class="px-4 py-3.5 min-h-[54px] justify-center active:bg-black/[0.04] dark:active:bg-white/[0.06]"
                      >
                        <Text class="text-[16.5px] font-medium" style={{ color: useAccentPalette().icon }}>
                          {t("dataClearLogs")}
                        </Text>
                      </View>
                      <View
                        role="button"
                        accessible
                        onPress={() => void clearKernelCacheAction()}
                        class="px-4 py-3.5 min-h-[54px] justify-center border-t border-black/[0.06] dark:border-white/[0.07] active:bg-black/[0.04] dark:active:bg-white/[0.06]"
                      >
                        <Text class="text-[16.5px] font-medium" style={{ color: useAccentPalette().icon }}>
                          {t("dataClearCache")}
                        </Text>
                      </View>
                      <View
                        role="button"
                        accessible
                        onPress={() => void confirmResetAll()}
                        class="px-4 py-3.5 min-h-[54px] justify-center border-t border-black/[0.06] dark:border-white/[0.07] active:bg-[#FF3B30]/10"
                      >
                        <Text class="text-[16.5px] font-medium text-[#D70015] dark:text-[#FF453A]">
                          {t("dataReset")}
                        </Text>
                      </View>
                    </View>
                  ) : (
                    <View class="flex-row items-center gap-2 flex-wrap pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        label={t("dataClearLogs")}
                        onPress={() => void clearLogsDataAction()}
                      />
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        label={t("dataClearCache")}
                        onPress={() => void clearKernelCacheAction()}
                      />
                      <AppleButton
                        size="sm"
                        variant="destructive"
                        label={t("dataReset")}
                        icon={<TrashIcon size={12} color="#FF3B30" />}
                        onPress={() => void confirmResetAll()}
                      />
                    </View>
                  )}
                </View>
              </AppleCard>

              {brand.configFormat === "yaml" && (
                <AppleCard title={t("settingsSectionGeo")}>
                  <View class="flex-col gap-3">
                    <View class={isMobile ? "flex-col items-stretch gap-2" : "flex-row items-center justify-between gap-3"}>
                      <View class="flex-1 flex-col gap-0.5 pr-2">
                        <Text class={`${isMobile ? "text-[16.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                          {t("kernelGeoipSource")}
                        </Text>
                        <Text class={`${isMobile ? "text-[14px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2]`}>
                          {t("kernelGeoipSourceDesc")}
                        </Text>
                      </View>
                      <AppleSelect
                        class={isMobile ? "w-full" : "w-[270px] shrink-0"}
                        disabled={busy()}
                        value={String(prefs().geoipDataSource)}
                        items={geoipSourceItems()}
                        accessibilityLabel={t("kernelGeoipSource")}
                        onChange={(val) =>
                          void updatePreferences(
                            { geoipDataSource: Number(val) as GeoipDataSourceCode },
                            { restartCore: true },
                          )
                        }
                      />
                    </View>
                    <View class={isMobile ? "flex-col items-stretch gap-2 pt-3 border-t border-black/[0.05] dark:border-white/[0.06]" : "flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]"}>
                      <View class="flex-1 flex-col gap-0.5 pr-2">
                        <Text class={`${isMobile ? "text-[16.5px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                          {t("kernelGeositeSource")}
                        </Text>
                        <Text class={`${isMobile ? "text-[14px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2]`}>
                          {t("kernelGeositeSourceDesc")}
                        </Text>
                      </View>
                      <AppleSelect
                        class={isMobile ? "w-full" : "w-[270px] shrink-0"}
                        disabled={busy()}
                        value={String(prefs().geositeDataSource)}
                        items={geositeSourceItems()}
                        accessibilityLabel={t("kernelGeositeSource")}
                        onChange={(val) =>
                          void updatePreferences(
                            { geositeDataSource: Number(val) as GeositeDataSourceCode },
                            { restartCore: true },
                          )
                        }
                      />
                    </View>
                    <View class="flex-row items-center gap-2 flex-wrap pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        disabled={busy() || geoUpdating() || serviceStatus() !== "running"}
                        label={geoUpdating() ? t("kernelUpdatingGeo") : t("kernelUpdateGeoBtn")}
                        icon={<RefreshCwIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                        onPress={() => void updateGeoDataAction()}
                      />
                    </View>
                  </View>
                </AppleCard>
              )}

              <BackupSyncSection />
            </>
          );
        })()}

        {!isMobile && activeCategory() === "ai" && <AgentApiSettingsSection />}

        {activeCategory() === "about" && (() => {
          const runningPkg = getRunningAppPackage();
          const updSt = appUpdateStatus();
          const availUpd = availableAppUpdate();
          const updProg = appUpdateProgress();
          const updSrc = appUpdateSource();
          const updErr = appUpdateError();
          const lastCheckedAt = appUpdateLastCheckedAt();
          const accent = useAccentPalette();
          const updPct =
            updProg && updProg.total && updProg.total > 0
              ? Math.min(100, Math.max(0, (updProg.received / updProg.total) * 100))
              : 0;
          const updProgressText = updProg
            ? updProg.total && updProg.total > 0
              ? `${formatBytes(updProg.received)} / ${formatBytes(updProg.total)} · ${Math.round((updProg.received / updProg.total) * 100)}%`
              : updProg.received > 0
                ? formatBytes(updProg.received)
                : ""
            : "";
          const statusTitle =
            updSt === "development"
              ? t("updateStatusDevelopment")
              : updSt === "checking"
                ? t("updateStatusChecking")
                : updSt === "upToDate"
                  ? t("updateUpToDate")
                  : updSt === "available"
                    ? t("updateStatusAvailable")
                    : updSt === "downloading"
                      ? t("updateStatusDownloading")
                      : updSt === "ready"
                        ? t("updateStatusReady")
                        : updSt === "installing"
                          ? t("updateStatusInstalling")
                          : updSt === "error"
                            ? t("updateStatusFailed")
                            : t("updateStatusIdle");
          const checkedTimeLabel = lastCheckedAt ? `${t("updateLastChecked")} ${formatCheckTime(lastCheckedAt)}` : "";
          const sourceStamp = [updSt !== "idle" ? updSrc : "", checkedTimeLabel].filter(Boolean).join(" · ");
          const showCheckBtn =
            updSt === "idle" ||
            updSt === "upToDate" ||
            updSt === "available" ||
            updSt === "error" ||
            updSt === "checking";
          const canDownloadUpdate = Boolean(availUpd) && (updSt === "available" || updSt === "error");
          const showAvailableDetails =
            Boolean(availUpd) &&
            (updSt === "available" ||
              updSt === "downloading" ||
              updSt === "ready" ||
              updSt === "installing" ||
              updSt === "error");
          const isHighlightAvailable = Boolean(availUpd) && (updSt === "available" || updSt === "error");
          const isHighlightReady = updSt === "ready";
          const showStatusCardBg = isHighlightAvailable || isHighlightReady;
          const statusDotClass =
            availUpd !== null || updSt === "error"
              ? updSt === "ready"
                ? "bg-[#34C759] dark:bg-[#30D158]"
                : updSt === "downloading" || updSt === "installing" || updSt === "checking"
                  ? "animate-pulse motion-reduce:animate-none"
                  : "bg-[#FF3B30]"
              : updSt === "upToDate" || updSt === "ready"
                ? "bg-[#34C759] dark:bg-[#30D158]"
                : updSt === "checking" || updSt === "downloading" || updSt === "installing"
                  ? "animate-pulse motion-reduce:animate-none"
                  : "bg-[#8E8E93]";
          const statusDotStyle =
            updSt === "checking" || updSt === "downloading" || updSt === "installing"
              ? { backgroundColor: accent.solid }
              : undefined;
          const orgUrl = brand.orgUrl || "https://github.com/mio-proxy";
          const telegramUrl = brand.telegramUrl || "https://t.me/+fwutL7igOTk3ZmFl";
          const btnIconColor = dark() ? "#E5E5EA" : "#1D1D1F";

          return (
            <>
              <AppleCard>
                {isMobile ? (
                  <View class="flex-col items-center py-4 gap-2.5">
                    {Boolean(appIcon) && (
                      <View class="w-[68px] h-[68px] rounded-[16px] overflow-hidden shadow-[0_4px_14px_rgba(0,0,0,0.16)]">
                        <Image src={appIcon} class="w-[68px] h-[68px] object-cover" />
                      </View>
                    )}
                    <Text class="text-[24px] font-bold tracking-[-0.02em] text-[#000000] dark:text-[#FFFFFF] mt-1">
                      {brand.appName}
                    </Text>
                    <Text class="text-[14.5px] text-[#636366] dark:text-[#AEAEB2] text-center" style={TABULAR_NUMS_STYLE}>
                      v{shellMeta.version} · {platformDisplayName()}
                      {shellMeta.build ? ` (${shellMeta.build})` : ""}
                    </Text>
                    {kernel().installed && (
                      <View class="px-3.5 py-1 rounded-full bg-black/[0.06] dark:bg-[#2C2C2E]">
                        <Text class="text-[13.5px] font-medium text-[#3A3A3C] dark:text-[#E5E5EA]" style={TABULAR_NUMS_STYLE}>
                          {`${kernel().path.includes("concord") ? "Concord" : brand.kernelName} v${kernel().version} (${formatKernelSourceLabel(kernel().source)})`}
                        </Text>
                      </View>
                    )}
                    <Text class="text-[14px] leading-[20px] text-[#636366] dark:text-[#AEAEB2] text-center px-3 mt-0.5">
                      {t("aboutSubtitle")}
                    </Text>
                    <View class="flex-row items-center justify-center gap-2 flex-wrap mt-2 px-1">
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        label={t("aboutOrgHomepage")}
                        icon={<GlobeIcon size={15} color={btnIconColor} />}
                        onPress={() => void openUrl(orgUrl)}
                      />
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        label={t("aboutAppHomepage")}
                        icon={<GitHubIcon size={15} color={btnIconColor} />}
                        onPress={() => void openUrl(brand.githubUrl)}
                      />
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        label={t("aboutTelegramGroup")}
                        icon={<TelegramIcon size={16} />}
                        onPress={() => void openUrl(telegramUrl)}
                      />
                    </View>
                  </View>
                ) : (
                  <View class="flex-row items-start gap-3.5 py-1">
                    {Boolean(appIcon) && (
                      <View class="w-[52px] h-[52px] rounded-[14px] overflow-hidden shrink-0 mt-0.5 shadow-[0_2px_8px_rgba(0,0,0,0.12)]">
                        <Image src={appIcon} class="w-[52px] h-[52px] object-cover" />
                      </View>
                    )}
                    <View class="flex-1 min-w-0 gap-1">
                      <Text class="text-[20px] font-semibold tracking-[-0.02em] text-[#1D1D1F] dark:text-[#F5F5F7]">
                        {brand.appName}
                      </Text>
                      <View class="flex-row items-center gap-2 flex-wrap">
                        <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]" style={TABULAR_NUMS_STYLE}>
                          v{shellMeta.version} · {platformDisplayName()}
                          {shellMeta.build ? ` (build ${shellMeta.build})` : ""}
                          {shellMeta.nshVersion ? ` · NSH ${shellMeta.nshVersion}` : ""}
                        </Text>
                        {runningPkg && (
                          <View class="px-2 py-0.5 rounded-full bg-[#34C759]/14 dark:bg-[#30D158]/20">
                            <Text class="text-[10.5px] font-semibold text-[#248A3D] dark:text-[#30D158]" style={TABULAR_NUMS_STYLE}>
                              pkg {runningPkg.version} ({runningPkg.build})
                            </Text>
                          </View>
                        )}
                        {kernel().installed && (
                          <View class="px-2 py-0.5 rounded-full bg-black/[0.06] dark:bg-white/[0.10]">
                            <Text class="text-[11px] font-medium text-[#515156] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                              {`${kernel().path.includes("concord") ? "Concord" : brand.kernelName} v${kernel().version} (${formatKernelSourceLabel(kernel().source)})`}
                            </Text>
                          </View>
                        )}
                      </View>
                      <Text class="text-[12px] text-[#5C5C62] dark:text-[#8E8E93] line-clamp-2">
                        {t("aboutSubtitle")}
                      </Text>
                      <View class="flex-row items-center gap-2 flex-wrap pt-2">
                        <AppleButton
                          size="sm"
                          variant="secondary"
                          label={t("aboutOrgHomepage")}
                          icon={<GlobeIcon size={14} color={btnIconColor} />}
                          onPress={() => void openUrl(orgUrl)}
                        />
                        <AppleButton
                          size="sm"
                          variant="secondary"
                          label={t("aboutAppHomepage")}
                          icon={<GitHubIcon size={14} color={btnIconColor} />}
                          onPress={() => void openUrl(brand.githubUrl)}
                        />
                        <AppleButton
                          size="sm"
                          variant="secondary"
                          label={t("aboutTelegramGroup")}
                          icon={<TelegramIcon size={15} />}
                          onPress={() => void openUrl(telegramUrl)}
                        />
                      </View>
                    </View>
                  </View>
                )}
              </AppleCard>

              <AppleCard
                title={t("settingsSectionUpdate")}
                icon={isMobile ? undefined : <RotateCcwIcon size={15} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
              >
                <View class="flex-col gap-3">
                  <View class="flex-row items-center justify-between gap-3">
                    <Text class={`${isMobile ? "text-[16px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                      {t("updateSourceLabel")}
                    </Text>
                    <AppleSelect
                      class="w-[185px]"
                      disabled={updSt === "checking" || updSt === "downloading" || updSt === "installing"}
                      value={String(prefs().downloadMirror)}
                      items={mirrorPresetItems()}
                      accessibilityLabel={t("updateSourceLabel")}
                      onChange={(val) =>
                        void updatePreferences({ downloadMirror: Number(val) as DownloadMirrorMode })
                      }
                    />
                  </View>

                  <View class="h-[1px] bg-black/[0.06] dark:bg-white/[0.08]" />

                  <View
                    class={
                      showStatusCardBg
                        ? `flex-col gap-3 rounded-[11px] p-3.5 border ${
                            isHighlightReady
                              ? "bg-[#34C759]/10 border-[#34C759]/30 dark:bg-[#30D158]/14 dark:border-[#30D158]/30"
                              : "border-black/[0.08] dark:border-white/[0.12]"
                          }`
                        : "flex-col gap-3"
                    }
                    style={isHighlightAvailable ? { backgroundColor: accent.softBg } : undefined}
                  >
                    <View class="flex-row items-center justify-between gap-3 flex-wrap">
                      <View class="flex-1 min-w-[200px] flex-col gap-1">
                        <View class="flex-row items-center gap-2 flex-wrap">
                          <View class={`w-2.5 h-2.5 rounded-full shrink-0 ${statusDotClass}`} style={statusDotStyle} />
                          <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                            {statusTitle}
                          </Text>
                          {availUpd && showAvailableDetails && (
                            <View
                              class="px-2 py-0.5 rounded-full"
                              style={{
                                backgroundColor:
                                  updSt === "ready" || updSt === "installing" ? "#34C759" : accent.solid,
                              }}
                            >
                              <Text class="text-[11.5px] font-semibold text-white" style={TABULAR_NUMS_STYLE}>
                                v{shellMeta.version} → v{availUpd.version}
                              </Text>
                            </View>
                          )}
                        </View>

                        {Boolean(sourceStamp) && (
                          <Text class="text-[12px] text-[#5C5C62] dark:text-[#8E8E93]" style={TABULAR_NUMS_STYLE}>
                            {sourceStamp}
                          </Text>
                        )}
                      </View>

                      <View class="flex-row items-center gap-2 shrink-0 flex-wrap">
                        {showCheckBtn && (
                          <AppleButton
                            size="sm"
                            variant="secondary"
                            disabled={updSt === "checking"}
                            label={updSt === "checking" ? t("updateChecking") : t("updateCheckAction")}
                            icon={<RefreshCwIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                            onPress={() => void checkAppUpdate(false)}
                          />
                        )}
                        {canDownloadUpdate && availUpd && (
                          <AppleButton
                            size="sm"
                            variant="primary"
                            label={availUpd.canInstall ? t("updateDownloadBtn") : t("updateOpenReleaseBtn")}
                            icon={
                              availUpd.canInstall
                                ? <DownloadIcon size={12} color="#FFFFFF" />
                                : <ExternalLinkIcon size={12} color="#FFFFFF" />
                            }
                            onPress={() => void downloadAppUpdateAction()}
                          />
                        )}
                        {updSt === "downloading" && (
                          <AppleButton
                            size="sm"
                            variant="secondary"
                            label={t("updateCancelDownloadBtn")}
                            onPress={cancelAppUpdateDownloadAction}
                          />
                        )}
                        {updSt === "ready" && (
                          <>
                            <AppleButton
                              size="sm"
                              variant="secondary"
                              label={t("updateInstallOnQuitBtn")}
                              onPress={() => void installAppUpdateOnQuitAction()}
                            />
                            <AppleButton
                              size="sm"
                              variant="primary"
                              label={t("updateInstallRestartBtn")}
                              onPress={() => void installAppUpdateNowAction()}
                            />
                          </>
                        )}
                        {updSt === "installing" && (
                          <AppleButton
                            size="sm"
                            variant="primary"
                            disabled
                            label={t("updateStatusInstalling")}
                            onPress={() => undefined}
                          />
                        )}
                      </View>
                    </View>

                    {availUpd && !availUpd.canInstall && (updSt === "available" || updSt === "error") && (
                      <Text class="text-[12.5px] text-[#FF3B30]">
                        {t("updateCannotInstallHint")}
                      </Text>
                    )}

                    {updSt === "downloading" && (
                      <View class="flex-col gap-1.5">
                        <AppleProgressBar value={updPct} accessibilityLabel={t("updateStatusDownloading")} />
                        <Text class="text-[12px] text-[#5C5C62] dark:text-[#8E8E93]" style={TABULAR_NUMS_STYLE}>
                          {updProgressText || t("updateConnecting")}
                        </Text>
                      </View>
                    )}

                    {Boolean(updErr) && (
                      <Text class="text-[12px] text-[#FF3B30]">
                        {updErr}
                      </Text>
                    )}

                    {availUpd && showAvailableDetails && (
                      <View class="rounded-[10px] border border-black/[0.07] dark:border-white/[0.09] bg-black/[0.025] dark:bg-white/[0.04] p-3 flex-col gap-1.5">
                        <Text class="text-[11.5px] font-medium text-[#515156] dark:text-[#98989D]">
                          {t("updateReleaseNotesTitle")}
                        </Text>
                        <Text class="text-[12.5px] leading-[19px] text-[#1D1D1F] dark:text-[#F5F5F7]">
                          {availUpd.notes?.trim() || t("updateNoNotes")}
                        </Text>
                        <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                          {t("updatePreserveDataHint")}
                        </Text>
                      </View>
                    )}
                  </View>

                  <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                    <View class="flex-1 min-w-0">
                      <Text class={`${isMobile ? "text-[16px]" : "text-[13px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                        {t("updateAutoCheck")}
                      </Text>
                      <Text class={`${isMobile ? "text-[13.5px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2]`}>
                        {t("updateAutoCheckDesc")}
                      </Text>
                    </View>
                    <AppleSwitch
                      checked={prefs().autoCheckAppUpdate}
                      accessibilityLabel={t("updateAutoCheck")}
                      onChange={(autoCheckAppUpdate) => void updatePreferences({ autoCheckAppUpdate })}
                    />
                  </View>
                </View>
              </AppleCard>
            </>
          );
        })()}
      </Scroll>

      {isMobile && mobileEditSheet() !== null && (
        <View class="absolute inset-0 items-center justify-center p-5">
          <View
            accessible
            accessibilityLabel={t("cancel")}
            onPress={() => mobileEditSheet.set(null)}
            class="absolute inset-0 bg-black/[0.45]"
          />
          <View class="relative w-full max-w-[420px] rounded-[20px] bg-white dark:bg-[#1C1C1E] p-5 flex-col gap-4 shadow-[0_14px_40px_rgba(0,0,0,0.42)]">
            {mobileEditSheet() === "ua" && (
              <>
                <View class="flex-col gap-1">
                  <Text class="text-[18px] font-semibold text-[#000000] dark:text-[#FFFFFF]">
                    {t("generalSubscriptionUa")}
                  </Text>
                  <Text class="text-[13.5px] text-[#636366] dark:text-[#AEAEB2]">
                    {t("generalSubscriptionUaDesc")}
                  </Text>
                </View>
                <Input
                  value={uaDraft()}
                  onChange={({ value }) => uaDraft.set(value)}
                  onSubmit={() => {
                    commitSubscriptionUa();
                    mobileEditSheet.set(null);
                  }}
                  placeholder={brand.defaultSubscriptionUa}
                  class="w-full h-[46px] px-3.5 rounded-[11px] bg-[#F2F2F7] dark:bg-[#2C2C2E] text-[16px] text-[#000000] dark:text-[#FFFFFF]"
                />
                <View class="flex-row items-center gap-2.5 pt-1">
                  <AppleButton
                    size="md"
                    variant="secondary"
                    class="flex-1"
                    label={t("cancel")}
                    onPress={() => mobileEditSheet.set(null)}
                  />
                  <AppleButton
                    size="md"
                    variant="primary"
                    class="flex-1"
                    label={t("confirm")}
                    onPress={() => {
                      commitSubscriptionUa();
                      mobileEditSheet.set(null);
                    }}
                  />
                </View>
              </>
            )}

            {mobileEditSheet() === "port" && (
              <>
                <Text class="text-[18px] font-semibold text-[#000000] dark:text-[#FFFFFF]">
                  {t("mixedPort")}
                </Text>
                <Input
                  value={mobilePortDraft()}
                  onChange={({ value }) => mobilePortDraft.set(value)}
                  onSubmit={() => {
                    commitMobilePort();
                    mobileEditSheet.set(null);
                  }}
                  placeholder="7890"
                  class="w-full h-[46px] px-3.5 rounded-[11px] bg-[#F2F2F7] dark:bg-[#2C2C2E] text-[17px] text-[#000000] dark:text-[#FFFFFF]"
                  style={TABULAR_NUMS_STYLE}
                />
                <View class="flex-row items-center gap-2.5 pt-1">
                  <AppleButton
                    size="md"
                    variant="secondary"
                    class="flex-1"
                    label={t("cancel")}
                    onPress={() => mobileEditSheet.set(null)}
                  />
                  <AppleButton
                    size="md"
                    variant="primary"
                    class="flex-1"
                    label={t("confirm")}
                    onPress={() => {
                      commitMobilePort();
                      mobileEditSheet.set(null);
                    }}
                  />
                </View>
              </>
            )}

            {mobileEditSheet() === "urltest" && (
              <>
                <Text class="text-[18px] font-semibold text-[#000000] dark:text-[#FFFFFF]">
                  {t("generalUrlTestTitle")}
                </Text>
                <View class="flex-col gap-2">
                  <Text class="text-[14px] font-medium text-[#636366] dark:text-[#AEAEB2]">
                    {t("generalUrlTestUrl")}
                  </Text>
                  <AppleSelect
                    class="w-full"
                    value={
                      URL_TEST_PRESETS.some((p) => p.value === urlTestUrlDraft().trim())
                        ? urlTestUrlDraft().trim()
                        : URL_TEST_PRESETS[0].value
                    }
                    items={URL_TEST_PRESETS.map((p) => ({ value: p.value, title: p.label }))}
                    accessibilityLabel={t("generalUrlTestUrl")}
                    onChange={(val) => {
                      urlTestUrlDraft.set(val);
                    }}
                  />
                  <Input
                    value={urlTestUrlDraft()}
                    onChange={({ value }) => urlTestUrlDraft.set(value)}
                    placeholder={DEFAULT_URL_TEST_URL}
                    class="w-full h-[46px] px-3.5 rounded-[11px] bg-[#F2F2F7] dark:bg-[#2C2C2E] text-[15.5px] text-[#000000] dark:text-[#FFFFFF]"
                  />
                </View>
                <View class="flex-col gap-2">
                  <Text class="text-[14px] font-medium text-[#636366] dark:text-[#AEAEB2]">
                    {t("generalUrlTestTimeout")}
                  </Text>
                  <Input
                    value={urlTestTimeoutDraft()}
                    onChange={({ value }) => urlTestTimeoutDraft.set(value)}
                    placeholder="5000"
                    class="w-full h-[46px] px-3.5 rounded-[11px] bg-[#F2F2F7] dark:bg-[#2C2C2E] text-[16px] text-[#000000] dark:text-[#FFFFFF]"
                    style={TABULAR_NUMS_STYLE}
                  />
                </View>
                <View class="flex-row items-center gap-2.5 pt-1">
                  <AppleButton
                    size="md"
                    variant="secondary"
                    class="flex-1"
                    label={t("cancel")}
                    onPress={() => mobileEditSheet.set(null)}
                  />
                  <AppleButton
                    size="md"
                    variant="primary"
                    class="flex-1"
                    label={t("confirm")}
                    onPress={() => {
                      commitUrlTestSettings();
                      mobileEditSheet.set(null);
                    }}
                  />
                </View>
              </>
            )}

            {mobileEditSheet() === "perapp" && (
              <>
                <View class="flex-col gap-1">
                  <Text class="text-[18px] font-semibold text-[#000000] dark:text-[#FFFFFF]">
                    {t("androidPerAppTitle")}
                  </Text>
                  <Text class="text-[13px] text-[#636366] dark:text-[#AEAEB2]">
                    {perAppModeDraft() === "bypass"
                      ? t("androidPerAppDescBypass")
                      : perAppModeDraft() === "proxy"
                        ? t("androidPerAppDescProxy")
                        : t("androidPerAppDescOff")}
                  </Text>
                </View>

                <AppleSegmented<AndroidPerAppMode>
                  size="sm"
                  class="w-full"
                  value={perAppModeDraft()}
                  options={[
                    { value: "off", label: t("androidPerAppOff") },
                    { value: "bypass", label: t("androidPerAppBypass") },
                    { value: "proxy", label: t("androidPerAppProxy") },
                  ]}
                  onChange={(m) => perAppModeDraft.set(m)}
                />

                {perAppModeDraft() !== "off" && (
                  <View class="flex-col gap-2.5">
                    <View class="flex-row items-center gap-2 px-3 h-[40px] rounded-[11px] bg-[#F2F2F7] dark:bg-[#2C2C2E]">
                      <SearchIcon size={15} color={dark() ? "#AEAEB2" : "#636366"} />
                      <Input
                        value={perAppSearchDraft()}
                        onChange={({ value }) => perAppSearchDraft.set(value)}
                        placeholder={t("androidPerAppSearchPlaceholder")}
                        class="flex-1 text-[14.5px] text-[#000000] dark:text-[#FFFFFF]"
                      />
                    </View>

                    <View class="flex-row items-center justify-between gap-2">
                      <View class="flex-row items-center gap-2">
                        <Text class="text-[13.5px] text-[#636366] dark:text-[#AEAEB2]">
                          {t("androidPerAppShowSystem")}
                        </Text>
                        <AppleSwitch
                          checked={perAppShowSystem()}
                          accessibilityLabel={t("androidPerAppShowSystem")}
                          onChange={(next) => perAppShowSystem.set(next)}
                        />
                      </View>
                      {perAppSelectedDraft().length > 0 && (
                        <AppleButton
                          size="sm"
                          variant="ghost"
                          label={`${t("androidPerAppClear")} (${perAppSelectedDraft().length})`}
                          onPress={() => perAppSelectedDraft.set([])}
                        />
                      )}
                    </View>

                    <Scroll class="max-h-[260px] rounded-[12px] bg-[#F2F2F7]/70 dark:bg-[#2C2C2E]/60">
                      {perAppLoading() ? (
                        <View class="py-8 items-center justify-center">
                          <Text class="text-[14px] text-[#636366] dark:text-[#AEAEB2]">
                            {t("androidPerAppLoading")}
                          </Text>
                        </View>
                      ) : filteredPerAppApps().length === 0 ? (
                        <View class="py-8 items-center justify-center">
                          <Text class="text-[14px] text-[#636366] dark:text-[#AEAEB2]">
                            {t("androidPerAppEmpty")}
                          </Text>
                        </View>
                      ) : (
                        <View class="flex-col">
                          {filteredPerAppApps().map((app, idx) => {
                            const selected = perAppSelectedDraft().includes(app.packageName);
                            return (
                              <View
                                role="button"
                                accessible
                                accessibilityLabel={app.label}
                                onPress={() => togglePerAppPackage(app.packageName)}
                                class={`px-3.5 py-2.5 flex-row items-center justify-between gap-2.5 active:bg-black/[0.06] dark:active:bg-white/[0.08] ${
                                  idx > 0 ? "border-t border-black/[0.06] dark:border-white/[0.08]" : ""
                                }`}
                              >
                                <View class="flex-1 min-w-0">
                                  <Text class="text-[14.5px] font-medium text-[#000000] dark:text-[#FFFFFF] truncate">
                                    {app.label}
                                  </Text>
                                  <Text class="text-[11.5px] text-[#636366] dark:text-[#AEAEB2] truncate">
                                    {app.packageName}
                                  </Text>
                                </View>
                                <View
                                  class={`w-[22px] h-[22px] rounded-full items-center justify-center shrink-0 border ${
                                    selected
                                      ? "bg-[#007AFF] border-[#007AFF]"
                                      : "border-black/[0.22] dark:border-white/[0.26]"
                                  }`}
                                >
                                  {selected && <CheckIcon size={13} color="#FFFFFF" />}
                                </View>
                              </View>
                            );
                          })}
                        </View>
                      )}
                    </Scroll>
                  </View>
                )}

                <View class="flex-row items-center gap-2.5 pt-1">
                  <AppleButton
                    size="md"
                    variant="secondary"
                    class="flex-1"
                    label={t("cancel")}
                    onPress={() => mobileEditSheet.set(null)}
                  />
                  <AppleButton
                    size="md"
                    variant="primary"
                    class="flex-1"
                    label={t("confirm")}
                    onPress={commitPerAppSettings}
                  />
                </View>
              </>
            )}
          </View>
        </View>
      )}
    </View>
  );
}
