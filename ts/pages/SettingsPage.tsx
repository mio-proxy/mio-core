import { Image, Scroll, Text, View, openUrl, signal } from "nsh";
import { AlertDialog, Input } from "nsh/base";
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
import {
  CopyIcon,
  DownloadIcon,
  ExternalLinkIcon,
  FolderIcon,
  RefreshCwIcon,
  ShieldIcon,
  TrashIcon,
  UploadIcon,
} from "../components/Icons";
import { DOWNLOAD_MIRROR_OPTIONS, supportsNativeBackdrop } from "../config";
import { formatBytes, formatSpeed } from "../format";
import { ACCENT_PRESETS } from "../theme";
import { getAppShellMetadata } from "../updater";
import {
  cancelKernelDownloadAction,
  checkAppUpdate,
  copyToClipboard,
  exportBackupToClipboardOrFile,
  getAppAssets,
  getAppBrand,
  getAppDataRootPath,
  importBackupFromPicker,
  installCustomKernelPath,
  installCustomKernelPicked,
  installHelperTask,
  kernelBusy,
  kernelBusyMessage,
  kernelDownloadProgress,
  kernelInfo,
  openDataDirectory,
  preferences,
  privilegeStatus,
  relaunchAsAdmin,
  resetAllDataAction,
  t,
  uninstallHelperTask,
  uninstallKernelAction,
  updateKernelLatest,
  updatePreferences,
} from "../store";
import type { KernelDownloadProgress, KernelType, LanguageCode, ThemeMode, WindowBackdropMode } from "../types";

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
    const pct = Math.round(Math.min(100, (p.downloadedBytes / p.totalBytes) * 100));
    const speed = p.speedBps > 0 ? ` · ${formatSpeed(p.speedBps)}` : "";
    return `${formatBytes(p.downloadedBytes)} / ${formatBytes(p.totalBytes)} · ${pct}%${speed}`;
  }
  if (p.downloadedBytes > 0) {
    const speed = p.speedBps > 0 ? ` · ${formatSpeed(p.speedBps)}` : "";
    return `${formatBytes(p.downloadedBytes)}${speed}`;
  }
  return "";
}

const CUSTOM_MIRROR_SENTINEL = "__custom__";

export function SettingsPage() {
  const brand = getAppBrand();
  const { appIcon } = getAppAssets();
  const shellMeta = getAppShellMetadata(brand.version);

  const prefs = () => preferences();
  const kernel = () => kernelInfo();
  const busy = () => kernelBusy();
  const progress = () => kernelDownloadProgress();
  const dark = () => isDark();
  const dataRoot = getAppDataRootPath();

  const showPathInput = signal(false);
  const customPathDraft = signal("");
  const customMirrorDraft = signal(prefs().downloadMirror || "");
  const uaDraft = signal(prefs().subscriptionUserAgent || brand.defaultSubscriptionUa);

  const kernelTypeItems = () => {
    const labelFor = (kind: KernelType): string => {
      switch (kind) {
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

  const mirrorPresetItems = () => [
    { value: "", title: t("kernelMirrorDirect") },
    { value: "https://gh-proxy.com/", title: "gh-proxy.com" },
    { value: "https://gh-proxy.org/", title: "gh-proxy.org" },
    { value: "https://ghfast.top/", title: "ghfast.top" },
    { value: CUSTOM_MIRROR_SENTINEL, title: "Custom / 自定义" },
  ];

  const selectedMirrorValue = () => {
    const current = prefs().downloadMirror.trim();
    if (!current) return "";
    const isPreset = DOWNLOAD_MIRROR_OPTIONS.some((m) => m.value === current);
    return isPreset ? current : CUSTOM_MIRROR_SENTINEL;
  };

  const submitPathInstall = async () => {
    const val = customPathDraft().trim();
    if (!val) return;
    showPathInput.set(false);
    await installCustomKernelPath(val);
    customPathDraft.set("");
  };

  const commitCustomMirror = () => {
    void updatePreferences({ downloadMirror: customMirrorDraft().trim() });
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

  return (
    <Scroll class="flex-1 min-h-0" contentClass="p-3.5 flex-col gap-3 pb-8">
      {/* Section 1: Kernel Management */}
      <AppleCard
        title={t("settingsSectionKernel")}
        icon={<ShieldIcon size={15} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
      >
        <View class="flex-col gap-3">
          <View class="flex-row items-center justify-between gap-3">
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-[12.5px] font-medium text-[#515156] dark:text-[#98989D]">
                {t("kernelCurrent")}
              </Text>
              <Text
                class={`text-[15px] font-semibold ${
                  kernel().installed && kernel().supported === false
                    ? "text-[#C92A22] dark:text-[#FF6961]"
                    : "text-[#1D1D1F] dark:text-[#F5F5F7]"
                }`}
                style={TABULAR_NUMS_STYLE}
              >
                {kernel().installed ? `v${kernel().version} (${kernel().source})` : t("kernelMissing")}
              </Text>
              {Boolean(kernel().versionError) && (
                <Text class="text-[11.5px] text-[#C92A22] dark:text-[#FF6961]">
                  {kernel().versionError}
                </Text>
              )}
              {Boolean(kernel().path) && (
                <Text class="text-[11.5px] font-mono text-[#5C5C62] dark:text-[#8E8E93] truncate">
                  {kernel().path}
                </Text>
              )}
            </View>

            {progress()?.active && progress()?.source !== "local" ? (
              <AppleButton
                size="md"
                variant="secondary"
                disabled={Boolean(progress()?.cancelled)}
                label={progress()?.cancelled ? t("kernelPhaseCancelling") : t("kernelDownloadCancel")}
                onPress={cancelKernelDownloadAction}
              />
            ) : (
              <AppleButton
                size="md"
                variant="primary"
                disabled={busy()}
                label={busy() ? kernelBusyMessage() || t("kernelInstalling") : t("kernelCheckUpdate")}
                icon={<RefreshCwIcon size={13} color="#FFFFFF" />}
                onPress={() => void updateKernelLatest()}
              />
            )}
          </View>

          {(() => {
            const p = progress();
            if (!p || !p.active) return null;
            const total = p.totalBytes ?? 0;
            const hasTotal = p.phase === "downloading" && total > 0;
            const pct = hasTotal ? Math.min(100, Math.round((p.downloadedBytes / total) * 100)) : 0;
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
                  indeterminate={!hasTotal}
                  accessibilityLabel={phaseText}
                />
              </View>
            );
          })()}

          {/* P1-4: Kernel Type + Download Mirror */}
          <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
              {t("kernelType")}
            </Text>
            <AppleSelect
              class="w-[180px]"
              disabled={busy()}
              value={prefs().kernelType}
              items={kernelTypeItems()}
              accessibilityLabel={t("kernelType")}
              onChange={(val) => void updatePreferences({ kernelType: val as KernelType })}
            />
          </View>

          <View class="flex-col gap-2 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <View class="flex-row items-center justify-between gap-3">
              <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("kernelMirror")}
              </Text>
              <AppleSelect
                class="w-[180px]"
                disabled={busy()}
                value={selectedMirrorValue()}
                items={mirrorPresetItems()}
                accessibilityLabel={t("kernelMirror")}
                onChange={(val) => {
                  if (val === CUSTOM_MIRROR_SENTINEL) {
                    const next = customMirrorDraft().trim() || "https://gh-proxy.com/";
                    customMirrorDraft.set(next);
                    void updatePreferences({ downloadMirror: next });
                  } else {
                    customMirrorDraft.set(val);
                    void updatePreferences({ downloadMirror: val });
                  }
                }}
              />
            </View>
            {selectedMirrorValue() === CUSTOM_MIRROR_SENTINEL && (
              <View class="flex-row items-center gap-2">
                <Input
                  value={customMirrorDraft()}
                  onChange={({ value }) => customMirrorDraft.set(value)}
                  onSubmit={commitCustomMirror}
                  placeholder={t("kernelMirrorCustomPlaceholder")}
                  class="flex-1 h-[30px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                />
                <AppleButton size="sm" variant="secondary" label={t("confirm")} onPress={commitCustomMirror} />
              </View>
            )}
          </View>

          <View class="flex-row items-center gap-2 flex-wrap pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <AppleButton
              size="sm"
              variant="secondary"
              disabled={busy()}
              label={t("kernelInstallCustom")}
              icon={<FolderIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
              onPress={() => void installCustomKernelPicked()}
            />
            <AppleButton
              size="sm"
              variant="secondary"
              disabled={busy()}
              label={t("kernelInstallByPath")}
              onPress={() => showPathInput.update((v) => !v)}
            />
            {kernel().source === "managed" && (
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

          {showPathInput() && (
            <View class="flex-row items-center gap-2 pt-2">
              <Input
                value={customPathDraft()}
                onChange={({ value }) => customPathDraft.set(value)}
                onSubmit={() => void submitPathInstall()}
                placeholder={`C:\\path\\to\\${brand.kernelName}.exe (.zip/.tar.gz/.gz)`}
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
                    ? t("privilegeHelperTaskReady")
                    : privilegeStatus().helperAvailable
                      ? t("privilegeHelperTaskAvailable")
                      : t("privilegeStandard")}
              </Text>
            </View>
            {!privilegeStatus().isElevated && (
              <View class="flex-row items-center gap-2 shrink-0">
                {privilegeStatus().helperAvailable && !privilegeStatus().helperRegistered && (
                  <AppleButton
                    size="sm"
                    variant="secondary"
                    label={t("privilegeInstallHelper")}
                    icon={<ShieldIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                    onPress={() => void installHelperTask()}
                  />
                )}
                {privilegeStatus().helperAvailable && privilegeStatus().helperRegistered && (
                  <AppleButton
                    size="sm"
                    variant="ghost"
                    label={t("privilegeUninstallHelper")}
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
        </View>
      </AppleCard>

      {/* Section 2: Appearance & Language */}
      <AppleCard title={t("settingsSectionAppearance")}>
        <View class="flex-col gap-3">
          <View class="flex-row items-center justify-between gap-4">
            <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
              {t("appearanceTheme")}
            </Text>
            <AppleSegmented<ThemeMode>
              size="sm"
              class="w-[250px]"
              value={prefs().theme}
              options={[
                { value: "system", label: t("themeSystem") },
                { value: "light", label: t("themeLight") },
                { value: "dark", label: t("themeDark") },
              ]}
              onChange={(theme) => void updatePreferences({ theme })}
            />
          </View>

          {supportsNativeBackdrop(privilegeStatus().platform) && (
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

          <View class="flex-row items-center justify-between gap-4 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
              {t("appearanceAccent")}
            </Text>
            <View class="flex-row items-center gap-2.5">
              {ACCENT_PRESETS.map((preset) => {
                const selected = () => (prefs().accentColor ?? "blue") === preset.id;
                const hex = () => (dark() ? preset.swatchDark : preset.swatchLight);
                return (
                  <View
                    role="button"
                    accessible
                    accessibilityLabel={t(preset.labelKey)}
                    onPress={() => void updatePreferences({ accentColor: preset.id })}
                    class={`w-[24px] h-[24px] rounded-full items-center justify-center transition-transform duration-150 active:scale-[0.9] ${
                      selected() ? "border-[1.5px] border-black/[0.28] dark:border-white/[0.55] p-[2px]" : ""
                    }`}
                  >
                    <View
                      class="w-[18px] h-[18px] rounded-full items-center justify-center shadow-[0_1px_2px_rgba(0,0,0,0.2)]"
                      style={{ backgroundColor: hex() }}
                    >
                      {selected() && <View class="w-[6px] h-[6px] rounded-full bg-white" />}
                    </View>
                  </View>
                );
              })}
            </View>
          </View>

          <View class="flex-row items-center justify-between gap-4 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
              {t("appearanceLanguage")}
            </Text>
            <AppleSegmented<LanguageCode>
              size="sm"
              class="w-[210px]"
              value={prefs().language}
              options={[
                { value: "zh-CN", label: "简体中文" },
                { value: "en", label: "English" },
              ]}
              onChange={(language) => void updatePreferences({ language })}
            />
          </View>
        </View>
      </AppleCard>

      {/* Section 3: General Behavior */}
      <AppleCard title={t("settingsSectionGeneral")}>
        <View class="flex-col gap-3">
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

          <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <View class="flex-1 min-w-0">
              <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("generalAutoConnect")}
              </Text>
              <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                {t("generalAutoConnectDesc")}
              </Text>
            </View>
            <AppleSwitch
              checked={prefs().autoConnect}
              accessibilityLabel={t("generalAutoConnect")}
              onChange={(autoConnect) => void updatePreferences({ autoConnect })}
            />
          </View>

          <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <View class="flex-1 min-w-0">
              <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("generalProxyRemoteUpdate")}
              </Text>
              <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                {t("generalProxyRemoteUpdateDesc")}
              </Text>
            </View>
            <AppleSwitch
              checked={prefs().useProxyForRemoteUpdates}
              accessibilityLabel={t("generalProxyRemoteUpdate")}
              onChange={(useProxyForRemoteUpdates) => void updatePreferences({ useProxyForRemoteUpdates })}
            />
          </View>

          {/* P1-4: Custom Subscription User-Agent */}
          <View class="flex-col gap-1.5 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
              {t("generalSubscriptionUa")}
            </Text>
            <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
              {t("generalSubscriptionUaDesc")}
            </Text>
            <View class="flex-row items-center gap-2 pt-0.5">
              <Input
                value={uaDraft()}
                onChange={({ value }) => uaDraft.set(value)}
                onSubmit={commitSubscriptionUa}
                placeholder={brand.defaultSubscriptionUa}
                class="flex-1 h-[32px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
              />
              <AppleButton size="sm" variant="secondary" label={t("confirm")} onPress={commitSubscriptionUa} />
            </View>
          </View>
        </View>
      </AppleCard>

      {/* Section 4: P2 Native App Updates (nsh/updater) */}
      <AppleCard title={t("settingsSectionUpdate")}>
        <View class="flex-col gap-3">
          <View class="flex-row items-center justify-between gap-3">
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-[12.5px] font-medium text-[#515156] dark:text-[#98989D]">
                {t("updateCurrentShell")}
              </Text>
              <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                v{shellMeta.version}
                {shellMeta.build ? ` (build ${shellMeta.build})` : ""}
                {shellMeta.nshVersion ? ` · NSH ${shellMeta.nshVersion}` : ""}
              </Text>
            </View>

            <AppleButton
              size="sm"
              variant="secondary"
              label={t("updateCheckNow")}
              icon={<RefreshCwIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
              onPress={() => void checkAppUpdate(false)}
            />
          </View>

          <View class="flex-row items-center justify-between gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <View class="flex-1 min-w-0">
              <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("updateAutoCheck")}
              </Text>
              <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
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

      {/* Section 5: Data & Backup */}
      <AppleCard title={t("settingsSectionData")}>
        <View class="flex-col gap-3">
          <View class="flex-row items-center justify-between gap-2">
            <View class="flex-1 min-w-0">
              <Text class="text-[12px] text-[#515156] dark:text-[#98989D]">{t("dataDirLabel")}</Text>
              <Text class="text-[12px] font-mono text-[#1D1D1F] dark:text-[#E5E5EA] truncate">
                {dataRoot}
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
                onPress={() => void copyToClipboard(dataRoot)}
              />
            </View>
          </View>

          <View class="flex-row items-center gap-2 flex-wrap pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <AppleButton
              size="sm"
              variant="secondary"
              label={t("dataExport")}
              icon={<UploadIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
              onPress={() => void exportBackupToClipboardOrFile()}
            />
            <AppleButton
              size="sm"
              variant="secondary"
              label={t("dataImport")}
              icon={<DownloadIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
              onPress={() => void importBackupFromPicker()}
            />
            <AppleButton
              size="sm"
              variant="destructive"
              label={t("dataReset")}
              icon={<TrashIcon size={12} color="#FF3B30" />}
              onPress={() => void confirmResetAll()}
            />
          </View>
        </View>
      </AppleCard>

      {/* Section 6: About */}
      <AppleCard title={t("settingsSectionAbout")}>
        <View class="flex-row items-center justify-between gap-3">
          <View class="flex-row items-center gap-3 flex-1 min-w-0">
            {Boolean(appIcon) && (
              <View class="w-11 h-11 rounded-[12px] overflow-hidden shrink-0">
                <Image src={appIcon} class="w-11 h-11 object-cover" />
              </View>
            )}
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("aboutTitle")} · v{brand.version}
              </Text>
              <Text class="text-[12px] text-[#515156] dark:text-[#98989D] line-clamp-2">
                {t("aboutSubtitle")}
              </Text>
            </View>
          </View>

          <AppleButton
            size="sm"
            variant="secondary"
            label={t("aboutOpenGitHub")}
            icon={<ExternalLinkIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
            onPress={() => void openUrl(brand.githubUrl)}
          />
        </View>
      </AppleCard>
    </Scroll>
  );
}
