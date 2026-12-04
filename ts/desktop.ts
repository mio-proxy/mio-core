import process from "process";
import { colorScheme, effect, keymap, setColorScheme } from "nsh";
import { Application, Menu, Tray, isAvailable as desktopAvailable, type MenuItem } from "nsh/desktop";
import {
  activeTab,
  getAppAssets,
  getAppBrand,
  groups,
  onWindowVisibilityChanged,
  preferences,
  profiles,
  selectGroupNode,
  selectProfile,
  selectedProfile,
  serviceStatus,
  setOutboundModeAction,
  shutdownCleanup,
  t,
  toggleService,
  updatePreferences,
  windowVisible,
} from "./store";

let desktopWired = false;

export function setupDesktopIntegration(): () => void {
  if (!desktopAvailable || desktopWired) {
    return () => {};
  }
  desktopWired = true;

  const stopReopen = Application.on("reopen", () => {
    windowVisible.set(true);
  });
  const stopSecond = Application.on("secondInstance", () => {
    windowVisible.set(true);
  });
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

  effect(() => {
    const brand = getAppBrand();
    const { trayIcon } = getAppAssets();
    const status = serviceStatus();
    const prof = selectedProfile();
    const allProfiles = profiles();
    const prefs = preferences();
    const groupList = groups();
    const lang = prefs.language;
    const isRunning = status === "running";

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

    const firstGroup = groupList[0];
    const groupNodesSig = firstGroup
      ? `${firstGroup.name}|${firstGroup.now}|${firstGroup.nodes
          .slice(0, 20)
          .map((n) => `${n.name}:${n.delay}`)
          .join(",")}`
      : "";
    const profilesSig = allProfiles.map((p) => `${p.id}:${p.name}`).join("|");
    const traySig = `${brand.appName}|${isRunning}|${lang}|${prefs.systemProxyEnabled}|${prefs.outboundMode}|${prof?.id ?? ""}|${profilesSig}|${groupNodesSig}`;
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
        firstGroup && {
          label: `${firstGroup.name}: ${firstGroup.now}`,
          submenu: firstGroup.nodes.slice(0, 20).map((n) => ({
            label: n.delay > 0 ? `${n.name} (${n.delay}ms)` : n.name,
            checked: firstGroup.now === n.name,
            onSelect: () => void selectGroupNode(firstGroup.name, n.name),
          })),
        },
        { type: "separator" },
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

      if (trayIcon) {
        Tray.set({
          icon: trayIcon,
          tooltip: `${brand.appName} (${isRunning ? t("statusRunning") : t("statusStopped")})`,
          menu: trayMenu,
          onClick: () => {
            windowVisible.set(true);
          },
        });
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
    stopReopen();
    stopSecond();
    stopQuit();
    stopKeys();
  };
}
