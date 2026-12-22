import process from "process";
import { UrlScheme, colorScheme, effect, keymap, setColorScheme, type ImageAsset } from "nsh";
import { Application, Menu, Tray, isAvailable as desktopAvailable, type MenuItem } from "nsh/desktop";
import { isSupportedImportUrlScheme, isSupportedSchemeOrConfigPath } from "./importLink";
import {
  activeTab,
  availableAppUpdate,
  getAppAssets,
  getAppBrand,
  groups,
  hasAppUpdateBadge,
  importProfileFromFilePath,
  importProfileFromRawInput,
  markMacosTrayIconTemplate,
  onWindowVisibilityChanged,
  openAppUpdateSettings,
  preferences,
  profiles,
  requestTunToggle,
  selectGroupNode,
  selectProfile,
  selectedProfile,
  serviceStatus,
  setOutboundModeAction,
  shutdownCleanup,
  t,
  togglePrivacyMode,
  toggleService,
  updatePreferences,
  windowVisible,
} from "./store";

export function resolvePlatformTrayIcon(
  platform: string,
  trayIcon: ImageAsset | string,
  macosTrayIcon?: ImageAsset | string,
): ImageAsset | string {
  return platform === "macos" && macosTrayIcon ? macosTrayIcon : trayIcon;
}

let desktopWired = false;

export function setupDesktopIntegration(): () => void {
  if (!desktopAvailable || desktopWired) {
    return () => {};
  }
  desktopWired = true;

  const handleExternalArgs = (args: string[] | undefined) => {
    if (!args || args.length === 0) return;
    for (const arg of args) {
      if (isSupportedSchemeOrConfigPath(arg)) {
        if (isSupportedImportUrlScheme(arg)) {
          void importProfileFromRawInput(arg);
          break;
        }
        void importProfileFromFilePath(arg);
        break;
      }
    }
  };

  const stopReopen = Application.on("reopen", () => {
    windowVisible.set(true);
  });
  const stopSecond = Application.on("secondInstance", (launch) => {
    windowVisible.set(true);
    handleExternalArgs(launch?.args);
  });
  const stopOpenFiles = Application.on("openFiles", (ev) => {
    windowVisible.set(true);
    const firstPath = ev?.paths?.[0];
    if (firstPath) {
      void importProfileFromFilePath(firstPath);
    }
  });
  const stopUrlScheme = UrlScheme.on("open", (ev) => {
    if (ev?.url && isSupportedSchemeOrConfigPath(ev.url)) {
      windowVisible.set(true);
      void importProfileFromRawInput(ev.url);
    }
  });
  try {
    handleExternalArgs(Application.launch?.()?.args);
  } catch {
    // Headless or unsupported launch info
  }
  const stopQuit = Application.on("quit", () => {
    return shutdownCleanup();
  });

  const stopKeys = keymap.bind({
    "mod+1": () => activeTab.set("dashboard"),
    "mod+2": () => activeTab.set("groups"),
    "mod+3": () => activeTab.set("profiles"),
    "mod+4": () => activeTab.set("connections"),
    "mod+5": () => activeTab.set("logs"),
    "mod+6": () => activeTab.set("settings"),
    "mod+r": () => {
      void toggleService();
    },
    "mod+t": () => {
      const current = preferences().theme;
      const next = current === "dark" || (current === "system" && colorScheme() === "dark") ? "light" : "dark";
      setColorScheme(next);
      void updatePreferences({ theme: next });
    },
    "mod+shift+p": () => {
      void togglePrivacyMode();
    },
  });

  effect(() => {
    const minTray = preferences().minimizeToTray;
    Application.setQuitMode(minTray ? "explicit" : "platform");
  });

  let prevVisible: boolean | null = null;

  effect(() => {
    const visible = windowVisible();
    if (prevVisible === null) {
      prevVisible = visible;
      if (!visible) onWindowVisibilityChanged(false);
      return;
    }
    if (visible !== prevVisible) {
      prevVisible = visible;
      onWindowVisibilityChanged(visible);
    }
  });

  let menuBarHidden = false;
  let lastTraySignature = "";
  let trayTimer: ReturnType<typeof setTimeout> | null = null;
  let macosTemplateDone = false;
  let macosTemplateTimer: ReturnType<typeof setTimeout> | null = null;

  const ensureMacosTemplate = (attempt = 0) => {
    if (process.platform !== "macos" || macosTemplateDone) return;
    if (markMacosTrayIconTemplate()) {
      macosTemplateDone = true;
      return;
    }
    if (attempt >= 15) return;
    macosTemplateTimer = setTimeout(() => {
      macosTemplateTimer = null;
      ensureMacosTemplate(attempt + 1);
    }, 80);
  };

  effect(() => {
    const brand = getAppBrand();
    const { trayIcon, macosTrayIcon } = getAppAssets();
    const activeTrayIcon = resolvePlatformTrayIcon(process.platform, trayIcon, macosTrayIcon);
    const status = serviceStatus();
    const prof = selectedProfile();
    const allProfiles = profiles();
    const prefs = preferences();
    const groupList = groups();
    const lang = prefs.language;
    const isRunning = status === "running";
    const hasUpdate = hasAppUpdateBadge();
    const updateVer = availableAppUpdate()?.version ?? "";

    const menuItems: (MenuItem | false | null | undefined)[] = [
      {
        label: lang === "en" ? "File" : "文件",
        submenu: [
          {
            label: isRunning ? t("actionStop") : t("actionStart"),
            shortcut: "mod+r",
            onSelect: () => {
              void toggleService();
            },
          },
          { type: "separator" },
          { role: "quit" },
        ],
      },
      {
        label: lang === "en" ? "View" : "视图",
        submenu: [
          { label: t("navDashboard"), shortcut: "mod+1", onSelect: () => activeTab.set("dashboard") },
          { label: t("navGroups"), shortcut: "mod+2", onSelect: () => activeTab.set("groups") },
          { label: t("navProfiles"), shortcut: "mod+3", onSelect: () => activeTab.set("profiles") },
          { label: t("navConnections"), shortcut: "mod+4", onSelect: () => activeTab.set("connections") },
          { label: t("navLogs"), shortcut: "mod+5", onSelect: () => activeTab.set("logs") },
          { label: t("navSettings"), shortcut: "mod+6", onSelect: () => activeTab.set("settings") },
        ],
      },
      {
        label: lang === "en" ? "Proxy" : "代理",
        submenu: [
          {
            label: t("modeRule"),
            checked: prefs.outboundMode === "rule",
            onSelect: () => void setOutboundModeAction("rule"),
          },
          {
            label: t("modeGlobal"),
            checked: prefs.outboundMode === "global",
            onSelect: () => void setOutboundModeAction("global"),
          },
          {
            label: t("modeDirect"),
            checked: prefs.outboundMode === "direct",
            onSelect: () => void setOutboundModeAction("direct"),
          },
          { type: "separator" },
          {
            label: t("switchSystemProxy"),
            checked: prefs.systemProxyEnabled,
            onSelect: () => void updatePreferences({ systemProxyEnabled: !prefs.systemProxyEnabled }),
          },
        ],
      },
    ];
    if (process.platform === "macos") {
      Menu.setApplicationMenu(menuItems);
    } else if (!menuBarHidden) {
      menuBarHidden = true;
      Menu.setApplicationMenu(null);
      Menu.setMenuBar("autoHide");
    }

    const selectableGroups = groupList.filter((g) => g.selectable && g.nodes.length > 0);
    const groupNodesSig = selectableGroups
      .map(
        (g) =>
          `${g.name}|${g.now}|${g.nodes
            .slice(0, 40)
            .map((n) => `${n.name}:${n.delay}`)
            .join(",")}`,
      )
      .join(";");
    const profilesSig = allProfiles.map((p) => `${p.id}:${p.name}`).join("|");
    const traySig = `${brand.appName}|${isRunning}|${lang}|${prefs.systemProxyEnabled}|${prefs.tunEnabled}|${prefs.outboundMode}|${prof?.id ?? ""}|${profilesSig}|${groupNodesSig}|${hasUpdate}:${updateVer}`;
    if (traySig === lastTraySignature) {
      return;
    }

    const applyTrayUpdate = () => {
      lastTraySignature = traySig;
      const trayMenu: (MenuItem | false | null | undefined)[] = [
        {
          label: `${brand.appName} — ${isRunning ? t("statusRunning") : t("statusStopped")}`,
          disabled: true,
        },
        {
          label: isRunning ? t("actionStop") : t("actionStart"),
          onSelect: () => void toggleService(),
        },
        {
          label: t("switchSystemProxy"),
          checked: prefs.systemProxyEnabled,
          onSelect: () => void updatePreferences({ systemProxyEnabled: !prefs.systemProxyEnabled }),
        },
        {
          label: t("switchTun"),
          checked: prefs.tunEnabled,
          onSelect: () => void requestTunToggle(!prefs.tunEnabled),
        },
        { type: "separator" },
        {
          label: t("cardMode"),
          submenu: [
            { label: t("modeRule"), checked: prefs.outboundMode === "rule", onSelect: () => void setOutboundModeAction("rule") },
            { label: t("modeGlobal"), checked: prefs.outboundMode === "global", onSelect: () => void setOutboundModeAction("global") },
            { label: t("modeDirect"), checked: prefs.outboundMode === "direct", onSelect: () => void setOutboundModeAction("direct") },
          ],
        },
        allProfiles.length > 0 && {
          label: t("navProfiles"),
          submenu: allProfiles.map((p) => ({
            label: p.name,
            checked: prof?.id === p.id,
            onSelect: () => void selectProfile(p.id),
          })),
        },
        selectableGroups.length === 1 && {
          label: `${selectableGroups[0]!.name}: ${selectableGroups[0]!.now}`,
          submenu: selectableGroups[0]!.nodes.slice(0, 40).map((n) => ({
            label: n.delay > 0 ? `${n.name} (${n.delay}ms)` : n.name,
            checked: selectableGroups[0]!.now === n.name,
            onSelect: () => void selectGroupNode(selectableGroups[0]!.name, n.name),
          })),
        },
        selectableGroups.length > 1 && {
          label: t("navGroups"),
          submenu: selectableGroups.map((g) => ({
            label: g.now ? `${g.name}: ${g.now}` : g.name,
            submenu: g.nodes.slice(0, 40).map((n) => ({
              label: n.delay > 0 ? `${n.name} (${n.delay}ms)` : n.name,
              checked: g.now === n.name,
              onSelect: () => void selectGroupNode(g.name, n.name),
            })),
          })),
        },
        { type: "separator" },
        hasUpdate && {
          label: updateVer ? t("updateFoundVersion", { version: updateVer }) : t("updateViewAction"),
          onSelect: () => openAppUpdateSettings(),
        },
        {
          label: t("trayShowWindow"),
          onSelect: () => {
            windowVisible.set(true);
          },
        },
        {
          label: t("trayQuit"),
          onSelect: () => {
            Application.quit();
          },
        },
      ];

      if (activeTrayIcon) {
        Tray.set({
          icon: activeTrayIcon,
          tooltip: `${brand.appName} (${isRunning ? t("statusRunning") : t("statusStopped")})`,
          menu: trayMenu,
          onClick: () => {
            windowVisible.set(true);
          },
        });
        if (process.platform === "macos" && !macosTemplateDone) {
          if (macosTemplateTimer !== null) {
            clearTimeout(macosTemplateTimer);
            macosTemplateTimer = null;
          }
          ensureMacosTemplate(0);
        }
      }
    };

    if (trayTimer !== null) {
      clearTimeout(trayTimer);
      trayTimer = null;
    }
    if (!lastTraySignature) {
      applyTrayUpdate();
    } else {
      trayTimer = setTimeout(() => {
        trayTimer = null;
        applyTrayUpdate();
      }, 120);
    }
  });

  return () => {
    if (trayTimer !== null) {
      clearTimeout(trayTimer);
      trayTimer = null;
    }
    if (macosTemplateTimer !== null) {
      clearTimeout(macosTemplateTimer);
      macosTemplateTimer = null;
    }
    stopReopen();
    stopSecond();
    stopOpenFiles();
    stopUrlScheme();
    stopQuit();
    stopKeys();
  };
}
