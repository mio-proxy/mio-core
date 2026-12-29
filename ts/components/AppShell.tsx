import {
  ErrorBoundary,
  Image,
  Text,
  View,
  createAnimatedValue,
  createMotion,
  effect,
  platform,
  reduceMotion,
  safeArea,
  signal,
  type Signal,
} from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Select } from "nsh/base";
import { isAvailable as desktopAvailable, titleBar } from "nsh/desktop";
import { BackHandler } from "nsh/mobile";
import { getKernelDisplayName, resolveEffectiveBackdrop } from "../config";
import { formatUptime } from "../format";
import {
  MOTION_SPRING,
  POPUP_MOTION_PROPS,
  POPUP_TRANSITION_CLASS,
  playActionAck,
  playGlyphReplace,
} from "../motion";
import { useAccentPalette } from "../theme";
import {
  activeTab,
  connections,
  getAppAssets,
  getAppBrand,
  hasAppUpdateBadge,
  kernelInfo,
  preferences,
  privacyMode,
  privilegeStatus,
  profiles,
  reportGuiCrash,
  selectProfile,
  selectedProfile,
  serviceStatus,
  t,
  togglePrivacyMode,
  toggleService,
  uiRevision,
  uptimeSeconds,
} from "../store";
import type { NavTab } from "../types";
import { ConnectionsPage } from "../pages/ConnectionsPage";
import { DashboardPage } from "../pages/DashboardPage";
import { GroupsPage } from "../pages/GroupsPage";
import { LogsPage } from "../pages/LogsPage";
import { ProfilesPage } from "../pages/ProfilesPage";
import { SettingsPage } from "../pages/SettingsPage";
import { AppleIconButton, PageTransition, StatusDot, TABULAR_NUMS_STYLE, ToastStack, isDark, isFrostedGlass, isWinAcrylic } from "./AppleUI";
import {
  AnimatedNavIcon,
  CheckIcon,
  ChevronDownIcon,
  ChevronLeftIcon,
  EyeIcon,
  EyeOffIcon,
  FileCodeIcon,
  PauseIcon,
  PlayIcon,
} from "./Icons";

interface NavItemDef {
  id: NavTab;
  labelKey: Parameters<typeof t>[0];
}

const NAV_ITEMS: NavItemDef[] = [
  { id: "dashboard", labelKey: "navDashboard" },
  { id: "groups", labelKey: "navGroups" },
  { id: "profiles", labelKey: "navProfiles" },
  { id: "connections", labelKey: "navConnections" },
  { id: "logs", labelKey: "navLogs" },
  { id: "settings", labelKey: "navSettings" },
];

const MOBILE_NAV_ITEMS: NavItemDef[] = [
  { id: "dashboard", labelKey: "navDashboard" },
  { id: "groups", labelKey: "navGroups" },
  { id: "profiles", labelKey: "navProfiles" },
  { id: "settings", labelKey: "navSettings" },
];

const NAV_ITEM_HEIGHT = 35;
const NAV_ITEM_GAP = 4;
const NAV_STRIDE = NAV_ITEM_HEIGHT + NAV_ITEM_GAP;

function AppShellEven() {
  return <AppShellContent />;
}

function AppShellOdd() {
  return <AppShellContent />;
}

export function AppShell() {
  return (
    <View class="flex-1 flex-col min-h-0 min-w-0">
      {uiRevision() % 2 === 0 ? <AppShellEven /> : <AppShellOdd />}
    </View>
  );
}

function AppShellContent() {
  const brand = getAppBrand();
  const { appIcon } = getAppAssets();
  const isMobile = !platform.desktop;
  const tab = () => activeTab();
  const status = () => serviceStatus();
  const kernel = () => kernelInfo();
  const prof = () => selectedProfile();
  const activeConnCount = () => connections().filter((c) => c.active).length;
  const backdropMode = () => resolveEffectiveBackdrop(preferences().windowBackdrop, privilegeStatus().platform);
  const hasNativeBackdrop = () => !isMobile && backdropMode() !== "none";

  if (isMobile) {
    BackHandler.on("press", () => {
      if (activeTab() !== "dashboard") {
        activeTab.set("dashboard");
        return true;
      }
      return false;
    });
  }

  const initialIdx = Math.max(
    0,
    NAV_ITEMS.findIndex((n) => n.id === activeTab()),
  );
  const navPillY = createAnimatedValue(initialIdx * NAV_STRIDE);
  const navIconTriggers = new Map<NavTab, Signal<number>>(NAV_ITEMS.map((item) => [item.id, signal(0)]));
  const toggleGlyphMotion = createMotion();
  const togglePillMotion = createMotion();

  let prevTab: NavTab | null = null;
  effect(() => {
    const current = activeTab();
    const idx = Math.max(
      0,
      NAV_ITEMS.findIndex((n) => n.id === current),
    );
    const targetY = idx * NAV_STRIDE;
    if (prevTab === null || reduceMotion()) {
      navPillY.set(targetY);
    } else if (current !== prevTab) {
      void navPillY.spring(targetY, MOTION_SPRING.selection);
    }
    prevTab = current;
  });

  let prevRunning: boolean | null = null;
  effect(() => {
    const running = serviceStatus() === "running";
    if (prevRunning !== null && running !== prevRunning) {
      playGlyphReplace(toggleGlyphMotion);
      if (running) playActionAck(togglePillMotion);
    }
    prevRunning = running;
  });

  const pageTitle = () => {
    const def = NAV_ITEMS.find((n) => n.id === tab());
    return def ? t(def.labelKey) : brand.appName;
  };

  const statusText = () => {
    switch (status()) {
      case "running":
        return t("statusRunning");
      case "starting":
        return t("statusStarting");
      case "restarting":
        return t("statusRestarting");
      case "stopping":
        return t("statusStopping");
      default:
        return t("statusStopped");
    }
  };

  const renderPage = () => {
    switch (tab()) {
      case "groups":
        return <GroupsPage />;
      case "profiles":
        return <ProfilesPage />;
      case "connections":
        return <ConnectionsPage />;
      case "logs":
        return <LogsPage />;
      case "settings":
        return <SettingsPage />;
      default:
        return <DashboardPage />;
    }
  };

  const isRunning = () => status() === "running";
  const isBusy = () => status() === "starting" || status() === "restarting" || status() === "stopping";
  const kernelSupported = () => kernel().installed && kernel().supported !== false;
  const sidebarKernelName = () => getKernelDisplayName(brand, preferences().kernelType);

  if (isMobile) {
    const viewportWidth = signal(0);
    const viewportHeight = signal(0);
    const isTabletLandscape = () => viewportWidth() >= 720 && viewportWidth() > viewportHeight();
    const isMobileSubPage = () => tab() === "connections" || tab() === "logs";

    return (
      <View
        class="flex-1 min-h-0 min-w-0 bg-[#F2F2F7] dark:bg-[#000000]"
        onLayout={({ bounds }) => {
          if (bounds.size.width > 0 && bounds.size.height > 0) {
            viewportWidth.set(bounds.size.width);
            viewportHeight.set(bounds.size.height);
          }
        }}
      >
        {isTabletLandscape() ? (
          <View class="flex-1 flex-row min-h-0 min-w-0">
            <View
              testID="mobile-side-rail"
              class="w-[210px] shrink-0 flex-col justify-between bg-[#F7F7FA] dark:bg-[#141416] border-r border-black/[0.07] dark:border-white/[0.08] pr-3"
              style={{
                paddingTop: Math.max(safeArea().top, 14),
                paddingBottom: Math.max(safeArea().bottom, 16),
                paddingLeft: Math.max(safeArea().left, 12),
              }}
            >
              <View class="flex-col gap-3 min-h-0">
                <View class="flex-row items-center gap-2.5 px-2.5 py-1.5">
                  {Boolean(appIcon) && (
                    <View class="w-[28px] h-[28px] rounded-[8px] overflow-hidden shrink-0">
                      <Image src={appIcon} class="w-[28px] h-[28px] object-cover" />
                    </View>
                  )}
                  <Text class="text-[16px] font-bold tracking-[-0.02em] text-[#000000] dark:text-[#FFFFFF] truncate">
                    {brand.appName}
                  </Text>
                </View>

                <View class="flex-col gap-1">
                  {NAV_ITEMS.map((item) => {
                    const selected = () => tab() === item.id;
                    const dark = () => isDark();
                    const iconColor = () => (selected() ? useAccentPalette().icon : dark() ? "#AEAEB2" : "#636366");
                    return (
                      <View
                        testID={`mobile-tab-${item.id}`}
                        role="tab"
                        accessible
                        accessibilityLabel={t(item.labelKey)}
                        onPress={() => {
                          if (!reduceMotion()) {
                            navIconTriggers.get(item.id)?.update((n) => n + 1);
                          }
                          if (tab() !== item.id) {
                            activeTab.set(item.id);
                          }
                        }}
                        class={`h-[42px] px-3 rounded-[12px] flex-row items-center justify-between gap-2 transition-colors duration-100 active:opacity-75 ${
                          selected() ? "" : "hover:bg-black/[0.04] dark:hover:bg-white/[0.06]"
                        }`}
                        style={selected() ? { backgroundColor: useAccentPalette().softBg } : undefined}
                      >
                        <View class="flex-row items-center gap-2.5 min-w-0 flex-1">
                          <View class="relative items-center justify-center w-[22px] h-[22px] shrink-0">
                            <AnimatedNavIcon
                              tab={item.id}
                              size={19}
                              strokeWidth={selected() ? 2.2 : 1.75}
                              color={iconColor()}
                              trigger={() => navIconTriggers.get(item.id)?.() ?? 0}
                            />
                            {item.id === "settings" && hasAppUpdateBadge() && (
                              <View
                                testID="sidebar-update-dot"
                                accessible
                                accessibilityLabel={t("updateBadgeLabel")}
                                class="absolute -top-0.5 -right-0.5 w-2 h-2 rounded-full bg-[#FF3B30]"
                              />
                            )}
                          </View>
                          <Text
                            class={`text-[14.5px] truncate ${
                              selected() ? "font-semibold" : "font-medium text-[#3A3A3C] dark:text-[#D1D1D6]"
                            }`}
                            style={selected() ? { color: useAccentPalette().icon } : undefined}
                          >
                            {t(item.labelKey)}
                          </Text>
                        </View>
                        {item.id === "connections" && activeConnCount() > 0 && (
                          <View class="px-1.5 py-0.5 rounded-full bg-black/[0.07] dark:bg-white/[0.12] shrink-0">
                            <Text
                              class="text-[11px] font-semibold text-[#515156] dark:text-[#E5E5EA]"
                              style={TABULAR_NUMS_STYLE}
                            >
                              {activeConnCount()}
                            </Text>
                          </View>
                        )}
                      </View>
                    );
                  })}
                </View>
              </View>

              <View
                class={`mx-1 px-3 py-2 rounded-[12px] flex-row items-center gap-2 ${
                  isRunning()
                    ? "bg-[#1A7F37]/12 dark:bg-[#30D158]/16"
                    : "bg-black/[0.04] dark:bg-white/[0.06]"
                }`}
              >
                <StatusDot status={status()} />
                <Text
                  class={`text-[12.5px] font-medium truncate flex-1 ${
                    isRunning()
                      ? "text-[#146C2E] dark:text-[#30D158]"
                      : "text-[#515156] dark:text-[#AEAEB2]"
                  }`}
                  style={TABULAR_NUMS_STYLE}
                >
                  {isRunning() ? `${statusText()} · ${formatUptime(uptimeSeconds())}` : statusText()}
                </Text>
              </View>
            </View>

            <View class="flex-1 flex-col min-w-0 min-h-0">
              <View
                class="shrink-0 px-5 pb-2 flex-row items-center justify-between gap-3"
                style={{ paddingTop: Math.max(safeArea().top, 12) }}
              >
                <Text class="text-[24px] font-bold tracking-[-0.025em] text-[#000000] dark:text-[#FFFFFF] truncate">
                  {pageTitle()}
                </Text>
              </View>
              <View class="relative flex-1 min-w-0 min-h-0">
                <PageTransition keyId={tab}>{renderPage()}</PageTransition>
                <ToastStack />
              </View>
            </View>
          </View>
        ) : (
          <View class="flex-1 flex-col min-h-0 min-w-0">
            {isMobileSubPage() ? (
              <View
                class="shrink-0 bg-[#F2F2F7]/96 dark:bg-[#000000]/96 border-b border-black/[0.06] dark:border-white/[0.08]"
                style={{ paddingTop: Math.max(safeArea().top, 8) }}
              >
                <View class="h-[48px] px-2 flex-row items-center justify-between gap-2">
                  <View
                    testID="mobile-back-btn"
                    role="button"
                    accessible
                    accessibilityLabel={t("navDashboard")}
                    onPress={() => activeTab.set("dashboard")}
                    class="flex-row items-center gap-0.5 px-2 py-1.5 rounded-[10px] active:opacity-65 shrink-0 min-w-[78px]"
                  >
                    <ChevronLeftIcon size={24} color={useAccentPalette().icon} />
                    <Text
                      class="text-[17px] font-medium"
                      style={{ color: useAccentPalette().icon }}
                    >
                      {t("navDashboard")}
                    </Text>
                  </View>
                  <Text class="text-[18px] font-semibold text-[#000000] dark:text-[#FFFFFF] truncate">
                    {pageTitle()}
                  </Text>
                  <View class="w-[78px] shrink-0" />
                </View>
              </View>
            ) : (
              <View
                class="shrink-0 bg-[#F2F2F7] dark:bg-[#000000]"
                style={{ paddingTop: Math.max(safeArea().top, 10) }}
              >
                <View class="px-4 pt-5 pb-1.5 flex-row items-end justify-between gap-3">
                  <Text class="text-[28px] font-bold tracking-[-0.025em] text-[#000000] dark:text-[#FFFFFF] truncate">
                    {pageTitle()}
                  </Text>
                  {tab() !== "dashboard" && isRunning() && (
                    <View
                      role="button"
                      accessible
                      accessibilityLabel={t("statusRunning")}
                      onPress={() => activeTab.set("dashboard")}
                      class="mb-0.5 px-3 h-[30px] rounded-full bg-[#1A7F37]/12 dark:bg-[#30D158]/18 flex-row items-center gap-1.5 active:opacity-75 shrink-0"
                    >
                      <View class="w-2 h-2 rounded-full bg-[#1A7F37] dark:bg-[#30D158]" />
                      <Text
                        class="text-[13.5px] font-semibold text-[#146C2E] dark:text-[#30D158]"
                        style={TABULAR_NUMS_STYLE}
                      >
                        {formatUptime(uptimeSeconds())}
                      </Text>
                    </View>
                  )}
                </View>
              </View>
            )}

            <View class="relative flex-1 min-w-0 min-h-0">
              <PageTransition keyId={tab}>{renderPage()}</PageTransition>
              <ToastStack />
            </View>

            {!isMobileSubPage() && (
              <View
                testID="mobile-bottom-nav"
                class="shrink-0 bg-[#F9F9FB]/96 dark:bg-[#161618]/96 border-t border-black/[0.08] dark:border-white/[0.10]"
                style={{ paddingBottom: Math.max(safeArea().bottom, 24) }}
              >
                <View class="flex-row items-center px-2 pt-2.5 pb-1">
                  {MOBILE_NAV_ITEMS.map((item) => {
                    const selected = () => tab() === item.id;
                    const dark = () => isDark();
                    const iconColor = () => (selected() ? useAccentPalette().icon : dark() ? "#AEAEB2" : "#636366");

                    return (
                      <View
                        testID={`mobile-tab-${item.id}`}
                        role="tab"
                        accessible
                        accessibilityLabel={t(item.labelKey)}
                        onPress={() => {
                          if (!reduceMotion()) {
                            navIconTriggers.get(item.id)?.update((n) => n + 1);
                          }
                          if (tab() !== item.id) {
                            activeTab.set(item.id);
                          }
                        }}
                        class="flex-1 min-w-0 flex-col items-center justify-center gap-1 py-1 active:opacity-70 transition-opacity duration-100 motion-reduce:transition-none"
                      >
                        <View class="relative items-center justify-center w-[30px] h-[28px]">
                          <AnimatedNavIcon
                            tab={item.id}
                            size={24}
                            strokeWidth={selected() ? 2.25 : 1.75}
                            color={iconColor()}
                            trigger={() => navIconTriggers.get(item.id)?.() ?? 0}
                          />
                          {item.id === "settings" && hasAppUpdateBadge() && (
                            <View
                              testID="sidebar-update-dot"
                              accessible
                              accessibilityLabel={t("updateBadgeLabel")}
                              class="absolute -top-0.5 -right-1 w-2 h-2 rounded-full bg-[#FF3B30]"
                            />
                          )}
                        </View>
                        <Text
                          class={`text-[12.5px] truncate ${
                            selected() ? "font-semibold" : "font-medium text-[#636366] dark:text-[#AEAEB2]"
                          }`}
                          style={selected() ? { color: useAccentPalette().icon } : undefined}
                        >
                          {t(item.labelKey)}
                        </Text>
                      </View>
                    );
                  })}
                </View>
              </View>
            )}
          </View>
        )}
      </View>
    );
  }

  return (
    <View
      class={`flex-1 flex-row min-h-0 min-w-0 ${
        !hasNativeBackdrop()
          ? "bg-[#F3F3F7] dark:bg-[#1C1C1E]"
          : isWinAcrylic()
            ? "bg-[#F4F5F7]/[0.48] dark:bg-[#1A1A1E]/[0.48]"
            : "bg-transparent"
      }`}
    >
      <View class="w-[214px] shrink-0 flex-col bg-transparent">
        <View
          desktop={{ windowDrag: true }}
          style={{
            height: desktopAvailable ? Math.max(titleBar().height || 0, 30) : 14,
            paddingLeft: desktopAvailable ? titleBar().left : 0,
          }}
        />

        <View class="flex-1 flex-col px-3 pb-4 min-h-0">
          <View class="flex-col items-center gap-2.5 px-1">
            {Boolean(appIcon) && (
              <View class="w-[56px] h-[56px] rounded-[15px] overflow-hidden shadow-[0_4px_12px_rgba(0,0,0,0.16)]">
                <Image src={appIcon} class="w-[56px] h-[56px] object-cover" />
              </View>
            )}

            <View class="flex-row items-center justify-center gap-1.5 mt-0.5">
              <StatusDot status={status()} />
              <Text class="text-[12px] font-medium text-[#515156] dark:text-[#D1D1D6] truncate">
                {statusText()}
              </Text>
            </View>

            <View style={togglePillMotion.style}>
              <View
                role="button"
                accessible
                accessibilityLabel={isRunning() ? t("actionStop") : t("actionStart")}
                onPress={() => {
                  if (!isBusy()) void toggleService();
                }}
                class={`h-[34px] min-w-[144px] px-4 rounded-full flex-row items-center justify-center gap-2 transition-all duration-200 active:scale-[0.97] motion-reduce:active:scale-100 motion-reduce:transition-none ${
                  isRunning()
                    ? "bg-[#34C759]/15 hover:bg-[#34C759]/22 border border-[#34C759]/35 dark:bg-[#30D158]/20 dark:border-[#30D158]/35"
                    : isBusy()
                      ? "bg-[#FF9500]/16 border border-[#FF9500]/30 animate-pulse motion-reduce:animate-none"
                      : isFrostedGlass()
                        ? "bg-white/62 hover:bg-white/80 active:bg-white/50 border border-black/[0.10] shadow-[0_1px_3px_rgba(0,0,0,0.06)] dark:bg-white/[0.11] dark:hover:bg-white/[0.16] dark:border-white/[0.14]"
                        : "bg-white/90 hover:bg-white active:bg-[#F2F2F5] border border-black/[0.12] shadow-[0_1px_3px_rgba(0,0,0,0.08)] dark:bg-white/[0.12] dark:hover:bg-white/[0.16] dark:border-white/[0.14]"
                }`}
              >
                {isRunning() ? (
                  <>
                    <View style={toggleGlyphMotion.style}>
                      <PauseIcon size={13} color={isDark() ? "#30D158" : "#248A3D"} />
                    </View>
                    <View class="w-[1px] h-3.5 bg-[#34C759]/35 dark:bg-[#30D158]/40" />
                    <Text
                      class="text-[12.5px] font-semibold text-[#248A3D] dark:text-[#30D158] truncate"
                      style={TABULAR_NUMS_STYLE}
                    >
                      {formatUptime(uptimeSeconds())}
                    </Text>
                  </>
                ) : (
                  <>
                    <View style={toggleGlyphMotion.style}>
                      <PlayIcon size={12} color={isBusy() ? "#C96400" : useAccentPalette().icon} />
                    </View>
                    <Text
                      class={`text-[12.5px] font-semibold truncate ${
                        isBusy() ? "text-[#C96400] dark:text-[#FF9F0A]" : "text-[#1D1D1F] dark:text-[#F5F5F7]"
                      }`}
                    >
                      {isBusy() ? statusText() : t("actionStart")}
                    </Text>
                  </>
                )}
              </View>
            </View>
          </View>

          <View class="my-4 mx-1 h-[1px] bg-black/[0.08] dark:bg-white/[0.09]" />

          <View class="relative flex-1 flex-col gap-1 min-h-0">
            <View
              class="pointer-events-none absolute left-0 right-0 h-[35px] rounded-[9px] flex-row items-center bg-black/[0.08] dark:bg-white/[0.13] border border-black/[0.03] dark:border-white/[0.05]"
              style={{ transform: [{ translateY: navPillY }] }}
            >
              <View
                class="w-[3px] h-[16px] rounded-full ml-1"
                style={{ backgroundColor: useAccentPalette().solid }}
              />
            </View>
            {NAV_ITEMS.map((item) => {
              const selected = () => tab() === item.id;
              const dark = () => isDark();
              const iconColor = () => (selected() ? useAccentPalette().icon : dark() ? "#AEAEB2" : "#515156");

              return (
                <View
                  role="tab"
                  accessible
                  onPress={() => {
                    if (!reduceMotion()) {
                      navIconTriggers.get(item.id)?.update((n) => n + 1);
                    }
                    if (tab() !== item.id) {
                      activeTab.set(item.id);
                    }
                  }}
                  class={`relative h-[35px] px-3 rounded-[9px] flex-row items-center justify-between transition-all duration-150 active:scale-[0.985] motion-reduce:active:scale-100 motion-reduce:transition-none ${
                    selected() ? "" : "hover:bg-black/[0.045] dark:hover:bg-white/[0.065]"
                  }`}
                >
                  <View class="flex-row items-center gap-2.5 min-w-0">
                    <AnimatedNavIcon
                      tab={item.id}
                      size={17}
                      color={iconColor()}
                      trigger={() => navIconTriggers.get(item.id)?.() ?? 0}
                    />
                    <Text
                      class={`text-[13px] truncate ${
                        selected()
                          ? "font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                          : "font-medium text-[#3A3A3C] dark:text-[#E5E5EA]"
                      }`}
                    >
                      {t(item.labelKey)}
                    </Text>
                  </View>

                  {item.id === "connections" && activeConnCount() > 0 && (
                    <View class="px-1.5 py-0.5 rounded-full bg-black/[0.08] dark:bg-white/[0.14]">
                      <Text
                        class="text-[10.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                        style={TABULAR_NUMS_STYLE}
                      >
                        {activeConnCount()}
                      </Text>
                    </View>
                  )}
                  {item.id === "settings" && hasAppUpdateBadge() && (
                    <View
                      testID="sidebar-update-dot"
                      accessible
                      accessibilityLabel={t("updateBadgeLabel")}
                      class="w-2 h-2 rounded-full bg-[#FF3B30] shrink-0"
                    />
                  )}
                </View>
              );
            })}
          </View>
        </View>
      </View>

      <View class="flex-1 flex-col min-w-0 min-h-0 bg-transparent">
        <View
          desktop={{ windowDrag: true }}
          class="shrink-0 flex-row items-center bg-transparent"
          style={{
            height: desktopAvailable ? Math.max(titleBar().height || 0, 44) : 44,
            paddingLeft: 16,
            paddingRight: desktopAvailable ? Math.max((titleBar().right || 0) + 14, 152) : 16,
          }}
        >
          <View class="flex-1 min-w-0 flex-row items-center">
            <View desktop={{ windowDrag: false }} class="min-w-0">
              {profiles().length > 0 ? (
                <Select
                  items={profiles().map((p) => ({ value: p.id, title: p.name }))}
                  value={prof()?.id ?? ""}
                  disabled={isBusy()}
                  accessibilityLabel={t("cardStartupProfile")}
                  onChange={({ value }) => {
                    if (value && value !== prof()?.id) {
                      void selectProfile(value);
                    }
                  }}
                  popupClass={`rounded-[11px] bg-white/95 dark:bg-[#2C2C2E]/95 border border-black/[0.09] dark:border-white/[0.12] shadow-[0_10px_28px_rgba(0,0,0,0.16)] p-1 min-w-[200px] max-w-[280px] ${POPUP_TRANSITION_CLASS}`}
                  {...POPUP_MOTION_PROPS}
                  itemClass="rounded-[7px] px-2.5 py-1.5 text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7] focus:bg-black/[0.08] dark:focus:bg-white/[0.14] selected:font-semibold flex-row items-center justify-between"
                  trigger={
                    <View
                      class={`flex-row items-center gap-1.5 px-2.5 py-1 rounded-full max-w-[230px] min-w-0 transition-colors duration-150 ${
                        isFrostedGlass()
                          ? "bg-white/48 hover:bg-white/68 border border-white/40 dark:bg-white/[0.08] dark:hover:bg-white/[0.14] dark:border-white/[0.12]"
                          : "bg-white/75 hover:bg-white/95 border border-black/[0.08] dark:bg-white/[0.09] dark:hover:bg-white/[0.14] dark:border-white/[0.10]"
                      }`}
                    >
                      <FileCodeIcon size={13} color={useAccentPalette().icon} />
                      <Text class="text-[12px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                        {prof()?.name ?? t("profileNone")}
                      </Text>
                      <ChevronDownIcon size={11} color={isDark() ? "#98989D" : "#515156"} />
                    </View>
                  }
                  renderItem={(item) => {
                    const p = () => profiles().find((x) => x.id === item.value);
                    const isSel = () => prof()?.id === item.value;
                    return (
                      <View class="flex-row items-center justify-between gap-2.5 w-full min-w-0">
                        <View class="flex-row items-center gap-1.5 flex-1 min-w-0">
                          <Text class="text-[12.5px] truncate">{item.title}</Text>
                          {p() && (
                            <Text class="text-[10px] text-[#5C5C62] dark:text-[#8E8E93] shrink-0">
                              {p()!.type === "remote" ? t("profilesRemote") : t("profilesLocal")}
                            </Text>
                          )}
                        </View>
                        {isSel() && <CheckIcon size={13} color={useAccentPalette().icon} />}
                      </View>
                    );
                  }}
                />
              ) : (
                <View
                  role="button"
                  onPress={() => activeTab.set("profiles")}
                  class={`flex-row items-center gap-1.5 px-2.5 py-1 rounded-full max-w-[220px] min-w-0 ${
                    isFrostedGlass()
                      ? "bg-white/48 hover:bg-white/68 border border-white/40 dark:bg-white/[0.08] dark:hover:bg-white/[0.14] dark:border-white/[0.12]"
                      : "bg-white/75 hover:bg-white/95 border border-black/[0.08] dark:bg-white/[0.09] dark:hover:bg-white/[0.14] dark:border-white/[0.10]"
                  }`}
                >
                  <FileCodeIcon size={13} color={isDark() ? "#98989D" : "#515156"} />
                  <Text class="text-[12px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                    {t("profileNone")}
                  </Text>
                </View>
              )}
            </View>
          </View>

          <View class="shrink-0 px-3 items-center justify-center">
            <Text class="text-[14px] font-semibold tracking-[-0.015em] text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
              {pageTitle()}
            </Text>
          </View>

          <View class="flex-1 min-w-0 flex-row items-center justify-end gap-2">
            <View desktop={{ windowDrag: false }}>
              <AppleIconButton
                size="sm"
                variant="ghost"
                active={privacyMode()}
                accessibilityLabel={privacyMode() ? t("privacyModeOn") : t("privacyModeTooltip")}
                icon={
                  privacyMode() ? (
                    <EyeOffIcon size={14} color="#FFFFFF" />
                  ) : (
                    <EyeIcon size={14} color={isDark() ? "#AEAEB2" : "#515156"} />
                  )
                }
                onPress={() => void togglePrivacyMode()}
              />
            </View>
            <View
              role="button"
              onPress={() => activeTab.set("settings")}
              class={`flex-row items-center gap-1.5 px-2.5 py-1 rounded-full ${
                kernelSupported()
                  ? isFrostedGlass()
                    ? "bg-white/48 hover:bg-white/68 border border-white/40 dark:bg-white/[0.08] dark:hover:bg-white/[0.14] dark:border-white/[0.12]"
                    : "bg-white/75 hover:bg-white/95 border border-black/[0.08] dark:bg-white/[0.09] dark:hover:bg-white/[0.14] dark:border-white/[0.10]"
                  : kernel().installed
                    ? "bg-[#FF3B30]/12 hover:bg-[#FF3B30]/20 border border-[#FF3B30]/30"
                    : "bg-[#FF9500]/14 hover:bg-[#FF9500]/22 border border-[#FF9500]/30"
              }`}
            >
              <View
                class={`w-1.5 h-1.5 rounded-full ${
                  kernelSupported()
                    ? "bg-[#34C759] dark:bg-[#30D158]"
                    : kernel().installed
                      ? "bg-[#FF3B30]"
                      : "bg-[#FF9500]"
                }`}
              />
              <Text
                class={`text-[12px] font-medium truncate ${
                  kernelSupported()
                    ? "text-[#515156] dark:text-[#98989D]"
                    : kernel().installed
                      ? "text-[#C92A22] dark:text-[#FF6961]"
                      : "text-[#C96400] dark:text-[#FF9F0A]"
                }`}
                style={TABULAR_NUMS_STYLE}
              >
                {kernel().installed
                  ? kernel().supported === false
                    ? `${sidebarKernelName()} ${kernel().version} (!)`
                    : `${sidebarKernelName()} ${kernel().version}`
                  : t("kernelMissing")}
              </Text>
            </View>
          </View>
        </View>

        <View class="relative flex-1 min-w-0 min-h-0">
          <PageTransition keyId={tab}>{renderPage()}</PageTransition>
          <ToastStack />
        </View>
      </View>
    </View>
  );
}

export function GuiErrorBoundary(props: { children?: JSX.Element }) {
  return (
    <ErrorBoundary
      fallback={(error, reset) => {
        const crashPath = reportGuiCrash("UI.ErrorBoundary", error);
        const msg =
          error instanceof Error
            ? `${error.name}: ${error.message}`
            : String(error ?? "Unexpected UI error");
        return (
          <View class="flex-1 items-center justify-center p-8 bg-[#F5F5F7] dark:bg-[#1C1C1E]">
            <View class="w-full max-w-[460px] p-6 rounded-[14px] bg-white dark:bg-[#2C2C2E] border border-black/[0.08] dark:border-white/[0.10] gap-3">
              <Text class="text-[16px] font-semibold text-[#C92A22] dark:text-[#FF6961]">
                UI Error Encountered
              </Text>
              <Text class="text-[12px] text-[#3A3A3C] dark:text-[#D1D1D6]">
                {msg}
              </Text>
              {crashPath ? (
                <Text class="text-[11px] text-[#6E6E73] dark:text-[#98989D]">
                  {crashPath}
                </Text>
              ) : null}
              <View class="flex-row justify-end pt-2">
                <View
                  role="button"
                  onPress={reset}
                  class="px-3.5 py-1.5 rounded-[8px] bg-[#007AFF] hover:bg-[#0066D6]"
                >
                  <Text class="text-[12px] font-medium text-white">Reload UI</Text>
                </View>
              </View>
            </View>
          </View>
        );
      }}
    >
      {props.children}
    </ErrorBoundary>
  );
}
