import { List, Text, View, computed, effect, platform, safeArea, signal, type ListRef } from "nsh";
import { Input, Menu, MenuItem, MenuSeparator } from "nsh/base";
import { Menu as DesktopMenu, isAvailable as desktopAvailable } from "nsh/desktop";
import {
  AppleIconButton,
  AppleSegmented,
  AppleSelect,
  AppleSwitch,
  TABULAR_NUMS_STYLE,
  cardSurfaceClass,
  inputSurfaceClass,
  isDark,
} from "../components/AppleUI";
import { CheckIcon, CopyIcon, MoreHorizontalIcon, SearchIcon, TerminalSquareIcon, TrashIcon } from "../components/Icons";
import { computeLogSelection } from "../config";
import { maskLogMessage } from "../privacy";
import { clearLogsAction, copyToClipboard, logs, privacyMode, t } from "../store";
import { useAccentPalette } from "../theme";
import type { LogEntry, LogSourceFilter } from "../types";

const getLevelItems = () => [
  { value: "all", title: t("logsSourceAll") },
  { value: "trace", title: "TRACE" },
  { value: "debug", title: "DEBUG" },
  { value: "info", title: "INFO" },
  { value: "warn", title: "WARN" },
  { value: "error", title: "ERROR" },
];

function levelPillClass(level: string): string {
  switch (level) {
    case "error":
    case "fatal":
    case "panic":
      return "bg-[#FF3B30]/14 text-[#FF3B30] dark:bg-[#FF453A]/20 dark:text-[#FF453A]";
    case "warn":
      return "bg-[#FF9500]/14 text-[#C96400] dark:bg-[#FF9F0A]/20 dark:text-[#FF9F0A]";
    case "info":
      return "bg-black/[0.06] text-[#3A3A3C] dark:bg-white/[0.12] dark:text-[#E5E5EA]";
    default:
      return "bg-black/[0.06] text-[#6E6E73] dark:bg-white/[0.1] dark:text-[#AEAEB2]";
  }
}

export function formatLogLine(l: LogEntry, masked = false): string {
  const src = l.source === "app" ? "[APP] " : "";
  return `[${l.timestamp}] ${src}[${l.level.toUpperCase()}] ${maskLogMessage(l.message, masked)}`;
}

export function LogsPage() {
  const isMobile = !platform.desktop;
  const query = signal("");
  const sourceFilter = signal<LogSourceFilter>("all");
  const levelFilter = signal("all");
  const paused = signal(false);
  const pausedSnapshot = signal<LogEntry[] | null>(null);
  const selectedIds = signal<Set<number>>(new Set());
  const anchorId = signal<number | null>(null);
  const dark = () => isDark();
  let listRef: ListRef | null = null;
  let scrollTimer: ReturnType<typeof setTimeout> | null = null;

  const scrollToLatest = (immediate = false) => {
    if (paused() || !listRef) return;
    if (immediate) {
      listRef.scrollToEnd({ animated: false });
    }
    if (scrollTimer !== null) return;
    scrollTimer = setTimeout(() => {
      scrollTimer = null;
      if (!paused() && listRef) {
        listRef.scrollToEnd({ animated: false });
      }
    }, 32);
  };

  const setAutoScroll = (enabled: boolean) => {
    if (!enabled) {
      if (scrollTimer !== null) {
        clearTimeout(scrollTimer);
        scrollTimer = null;
      }
      pausedSnapshot.set([...logs()]);
      paused.set(true);
    } else {
      pausedSnapshot.set(null);
      paused.set(false);
      scrollToLatest(true);
    }
  };

  const filteredLogs = computed(() => {
    const q = query().trim().toLowerCase();
    const src = sourceFilter();
    const lvl = levelFilter();
    const list = paused() ? (pausedSnapshot() ?? []) : logs();
    return list.filter((entry) => {
      if (src !== "all" && entry.source !== src) return false;
      if (lvl !== "all" && entry.level !== lvl) return false;
      if (q && !entry.message.toLowerCase().includes(q)) return false;
      return true;
    });
  });

  effect(() => {
    const isPaused = paused();
    const items = filteredLogs();
    const lastId = items.length > 0 ? items[items.length - 1]!.id : 0;
    if (!isPaused && lastId > 0) {
      scrollToLatest();
    }
  });

  const copySelectedLogs = () => {
    const sel = selectedIds();
    if (sel.size === 0) return;
    const dump = filteredLogs()
      .filter((l) => sel.has(l.id))
      .map((l) => formatLogLine(l, privacyMode()))
      .join("\n");
    if (dump) {
      void copyToClipboard(dump);
    }
  };

  return (
    <View class={isMobile ? "flex-1 flex-col min-h-0 px-4 pt-3 gap-3" : "flex-1 flex-col min-h-0 p-4 gap-3.5"}>
      {isMobile ? (
        <View class="flex-col gap-2.5 shrink-0">
          <View class="flex-row items-center gap-2">
            <View class={`flex-1 min-w-0 h-[44px] px-3.5 rounded-[12px] ${inputSurfaceClass()} flex-row items-center gap-2`}>
              <SearchIcon size={18} color={dark() ? "#AEAEB2" : "#5A5A60"} />
              <Input
                value={query()}
                onChange={({ value }) => query.set(value)}
                placeholder={t("logsSearchPlaceholder")}
                style={{ placeholderColor: dark() ? "#AEAEB2" : "#5A5A60" }}
                class="flex-1 text-[16px] text-[#000000] dark:text-[#FFFFFF]"
              />
            </View>
            <Menu
              placement="bottom"
              align="end"
              popupClass="min-w-[188px] p-1.5 rounded-[14px] bg-white/98 dark:bg-[#2C2C2E]/98 shadow-[0_10px_30px_rgba(0,0,0,0.22)]"
              trigger={
                <View
                  role="button"
                  accessible
                  accessibilityLabel="More"
                  class="w-[44px] h-[44px] rounded-[12px] bg-[#E5E5EA]/75 dark:bg-[#1C1C1E] items-center justify-center active:opacity-75 shrink-0"
                >
                  <MoreHorizontalIcon size={20} color={dark() ? "#F5F5F7" : "#1D1D1F"} />
                </View>
              }
            >
              <MenuItem class="px-3.5 py-3 rounded-[9px]" onSelect={() => setAutoScroll(paused())}>
                <View class="flex-row items-center justify-between gap-3 w-full">
                  <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("logsAutoScroll")}</Text>
                  {!paused() && <CheckIcon size={16} color={useAccentPalette().icon} />}
                </View>
              </MenuItem>
              <MenuItem
                class="px-3.5 py-3 rounded-[9px]"
                onSelect={() => {
                  const dump = filteredLogs()
                    .map((l) => formatLogLine(l, privacyMode()))
                    .join("\n");
                  void copyToClipboard(dump);
                }}
              >
                <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("logsCopyAll")}</Text>
              </MenuItem>
              <MenuSeparator class="my-1 h-[1px] bg-black/[0.08] dark:bg-white/[0.10]" />
              <MenuItem
                class="px-3.5 py-3 rounded-[9px]"
                onSelect={() => {
                  selectedIds.set(new Set());
                  anchorId.set(null);
                  clearLogsAction();
                }}
              >
                <Text class="text-[16px] text-[#D70015] dark:text-[#FF453A]">{t("logsClear")}</Text>
              </MenuItem>
            </Menu>
          </View>

          <View class="flex-row items-center gap-2">
            <AppleSegmented<LogSourceFilter>
              size="sm"
              class="flex-1 min-w-0"
              value={sourceFilter()}
              options={[
                { value: "all", label: t("logsSourceAll") },
                { value: "core", label: t("logsSourceCore") },
                { value: "app", label: t("logsSourceApp") },
              ]}
              onChange={sourceFilter.set}
            />
            <AppleSelect
              class="w-[96px] shrink-0"
              value={levelFilter()}
              items={getLevelItems()}
              accessibilityLabel={t("logsAllLevels")}
              onChange={levelFilter.set}
            />
            <View class="px-3 h-[42px] rounded-full bg-black/[0.06] dark:bg-[#1C1C1E] items-center justify-center shrink-0">
              <Text class="text-[14px] font-semibold text-[#636366] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                {filteredLogs().length}
              </Text>
            </View>
          </View>
        </View>
      ) : (
        <View class="flex-row items-center justify-between gap-2.5 shrink-0 flex-wrap">
          <View class={`flex-1 min-w-[180px] h-[34px] px-3 rounded-[9px] ${inputSurfaceClass()} flex-row items-center gap-2`}>
            <SearchIcon size={14} color={dark() ? "#8E8E93" : "#5C5C62"} />
            <Input
              value={query()}
              onChange={({ value }) => query.set(value)}
              placeholder={t("logsSearchPlaceholder")}
              class="flex-1 text-[13px] text-[#1D1D1F] dark:text-[#F5F5F7]"
            />
          </View>

          <View class="flex-row items-center gap-2 shrink-0 flex-wrap">
            <AppleSegmented<LogSourceFilter>
              size="sm"
              class="w-[156px]"
              value={sourceFilter()}
              options={[
                { value: "all", label: t("logsSourceAll") },
                { value: "core", label: t("logsSourceCore") },
                { value: "app", label: t("logsSourceApp") },
              ]}
              onChange={sourceFilter.set}
            />
            <AppleSelect
              class="w-[96px]"
              value={levelFilter()}
              items={getLevelItems()}
              accessibilityLabel={t("logsAllLevels")}
              onChange={levelFilter.set}
            />
            <View class="flex-row items-center gap-2 px-1 h-[30px]">
              <AppleSwitch
                checked={!paused()}
                accessibilityLabel={t("logsAutoScroll")}
                onChange={setAutoScroll}
              />
              <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("logsAutoScroll")}
              </Text>
            </View>
            <View class="px-2.5 h-[28px] rounded-full bg-black/[0.05] dark:bg-white/[0.08] items-center justify-center">
              <Text class="text-[12px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]" style={TABULAR_NUMS_STYLE}>
                {filteredLogs().length}
              </Text>
            </View>
            <AppleIconButton
              size="sm"
              variant="secondary"
              accessibilityLabel={t("logsCopyAll")}
              icon={<CopyIcon size={13} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
              onPress={() => {
                const dump = filteredLogs()
                  .map((l) => formatLogLine(l, privacyMode()))
                  .join("\n");
                void copyToClipboard(dump);
              }}
            />
            <AppleIconButton
              size="sm"
              variant="destructive"
              accessibilityLabel={t("logsClear")}
              icon={<TrashIcon size={13} color="#FF3B30" />}
              onPress={() => {
                selectedIds.set(new Set());
                anchorId.set(null);
                clearLogsAction();
              }}
            />
          </View>
        </View>
      )}

      <View
        class={`flex-1 min-h-0 ${isMobile ? "" : `rounded-[14px] ${cardSurfaceClass()} overflow-hidden`}`}
        onKeyDown={(e) => {
          if (
            !e.defaultPrevented &&
            (e.modifiers.control || e.modifiers.platform) &&
            e.key.toLowerCase() === "c" &&
            selectedIds().size > 0
          ) {
            copySelectedLogs();
          } else if (e.key === "Escape" && selectedIds().size > 0) {
            selectedIds.set(new Set());
            anchorId.set(null);
          }
        }}
      >
        <List
          testID="logs-list"
          ref={(node) => {
            listRef = node;
            if (!paused() && filteredLogs().length > 0) {
              scrollToLatest(true);
            }
          }}
          class="flex-1 min-h-0"
          contentClass={isMobile ? "" : "p-2.5 gap-1"}
          style={isMobile ? { paddingBottom: Math.max(safeArea().bottom, 22) } : undefined}
          estimatedItemSize={isMobile ? 64 : 30}
          initialScrollAtEnd={!paused()}
          maintainVisibleContentPosition={
            !paused() ? { autoscrollToBottomThreshold: 120, animated: false } : undefined
          }
          each={filteredLogs()}
          keyExtractor={(entry) => String(entry.id)}
          empty={
            <View class={isMobile ? "py-14 px-4 rounded-[16px] bg-white dark:bg-[#1C1C1E] items-center justify-center gap-2" : "py-16 items-center justify-center gap-2"}>
              <View class="w-11 h-11 rounded-full bg-black/[0.05] dark:bg-white/[0.08] items-center justify-center">
                <TerminalSquareIcon size={20} color={dark() ? "#98989D" : "#5C5C62"} />
              </View>
              <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] mt-1">
                {t("logsEmptyTitle")}
              </Text>
              <Text class="text-[12.5px] text-[#5C5C62] dark:text-[#98989D] text-center max-w-[360px]">
                {t("logsEmptyDesc")}
              </Text>
            </View>
          }
        >
          {(getItem, idx) => {
            const entry = () => getItem();
            const isSelected = () => selectedIds().has(entry().id);
            const accent = () => useAccentPalette();
            if (isMobile) {
              const total = () => filteredLogs().length;
              const isFirst = () => idx() === 0;
              const isLast = () => idx() === total() - 1;
              return (
                <View
                  role="button"
                  accessible
                  accessibilityLabel={t("logsCopyLine")}
                  onPress={() => void copyToClipboard(formatLogLine(entry(), privacyMode()))}
                  class={`flex-col gap-1 px-4 py-3 bg-white dark:bg-[#1C1C1E] active:bg-black/[0.04] dark:active:bg-white/[0.05] ${
                    isFirst() ? "rounded-t-[16px]" : ""
                  } ${
                    isLast()
                      ? "rounded-b-[16px]"
                      : "border-b border-black/[0.06] dark:border-white/[0.07]"
                  }`}
                >
                  <View class="flex-row items-center gap-2">
                    <Text
                      class="text-[13px] font-mono text-[#636366] dark:text-[#AEAEB2] shrink-0"
                      style={TABULAR_NUMS_STYLE}
                    >
                      {entry().timestamp}
                    </Text>
                    <View
                      class={`px-2 py-0.5 rounded-[5px] shrink-0 ${
                        entry().source === "core"
                          ? "bg-[#007AFF]/12 dark:bg-[#0A84FF]/20"
                          : "bg-black/[0.06] dark:bg-white/[0.12]"
                      }`}
                    >
                      <Text
                        class={`text-[12px] font-semibold ${
                          entry().source === "core"
                            ? "text-[#0066CC] dark:text-[#64D2FF]"
                            : "text-[#515156] dark:text-[#D1D1D6]"
                        }`}
                      >
                        {entry().source === "app" ? t("logsSourceApp") : t("logsSourceCore")}
                      </Text>
                    </View>
                    <View class={`px-2 py-0.5 rounded-[5px] shrink-0 ${levelPillClass(entry().level)}`}>
                      <Text class="text-[12px] font-bold uppercase">{entry().level}</Text>
                    </View>
                  </View>
                  <Text class="text-[14px] font-mono leading-[21px] text-[#000000] dark:text-[#F5F5F7]">
                    {maskLogMessage(entry().message, privacyMode())}
                  </Text>
                </View>
              );
            }
            return (
              <View
                selectable
                onPress={(e) => {
                  const ids = filteredLogs().map((l) => l.id);
                  const res = computeLogSelection(ids, selectedIds(), anchorId(), entry().id, {
                    shift: Boolean(e.modifiers?.shift),
                    ctrlOrMeta: Boolean(e.modifiers?.control || e.modifiers?.platform),
                  });
                  selectedIds.set(res.selected);
                  anchorId.set(res.anchor);
                }}
                onContextMenu={(e) => {
                  if (!desktopAvailable) return;
                  const item = entry();
                  if (!selectedIds().has(item.id)) {
                    selectedIds.set(new Set([item.id]));
                    anchorId.set(item.id);
                  }
                  const count = selectedIds().size;
                  void DesktopMenu.popup(
                    [
                      count > 1
                        ? {
                            label: t("logsCopySelected", { count: String(count) }),
                            onSelect: copySelectedLogs,
                          }
                        : null,
                      { label: t("logsCopyLine"), onSelect: () => void copyToClipboard(formatLogLine(item, privacyMode())) },
                      { label: t("logsCopyMessage"), onSelect: () => void copyToClipboard(maskLogMessage(item.message, privacyMode())) },
                      { type: "separator" },
                      {
                        label: t("logsCopyAll"),
                        onSelect: () => {
                          const dump = filteredLogs()
                            .map((l) => formatLogLine(l, privacyMode()))
                            .join("\n");
                          void copyToClipboard(dump);
                        },
                      },
                    ],
                    e.pagePosition,
                  );
                }}
                class={`flex-row items-start gap-2 ${isMobile ? "px-3 py-2" : "px-2.5 py-1.5"} rounded-[7px] transition-colors duration-100 ${
                  isSelected() ? "" : "hover:bg-black/[0.03] dark:hover:bg-white/[0.04]"
                }`}
                style={isSelected() ? { backgroundColor: accent().softBg } : undefined}
              >
                <Text
                  class={`${isMobile ? "text-[13px]" : "text-[11.5px]"} font-mono text-[#5C5C62] dark:text-[#8E8E93] shrink-0`}
                  style={TABULAR_NUMS_STYLE}
                >
                  {entry().timestamp}
                </Text>
                <View
                  class={`px-1.5 py-0.5 rounded-[4px] shrink-0 ${
                    entry().source === "core"
                      ? "bg-[#007AFF]/12 dark:bg-[#0A84FF]/20"
                      : "bg-black/[0.06] dark:bg-white/[0.12]"
                  }`}
                >
                  <Text
                    class={`${isMobile ? "text-[11.5px]" : "text-[10px]"} font-semibold ${
                      entry().source === "core"
                        ? "text-[#0066CC] dark:text-[#64D2FF]"
                        : "text-[#515156] dark:text-[#D1D1D6]"
                    }`}
                  >
                    {entry().source === "app" ? t("logsSourceApp") : t("logsSourceCore")}
                  </Text>
                </View>
                <View class={`px-1.5 py-0.5 rounded-[4px] shrink-0 ${levelPillClass(entry().level)}`}>
                  <Text class={`${isMobile ? "text-[11.5px]" : "text-[10px]"} font-bold uppercase`}>{entry().level}</Text>
                </View>
                <Text class={`flex-1 font-mono ${isMobile ? "text-[13.5px]" : "text-[12px]"} text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                  {maskLogMessage(entry().message, privacyMode())}
                </Text>
                <View
                  role="button"
                  accessible
                  accessibilityLabel={t("logsCopyLine")}
                  onPress={() => {
                    const item = entry();
                    if (selectedIds().has(item.id) && selectedIds().size > 1) {
                      copySelectedLogs();
                    } else {
                      selectedIds.set(new Set([item.id]));
                      anchorId.set(item.id);
                      void copyToClipboard(formatLogLine(item, privacyMode()));
                    }
                  }}
                  class={`p-1 rounded-[5px] shrink-0 ${
                    isSelected()
                      ? "bg-black/[0.07] dark:bg-white/[0.12]"
                      : "opacity-55 hover:opacity-100 hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
                  }`}
                >
                  <CopyIcon size={12} color={isSelected() ? accent().icon : dark() ? "#98989D" : "#5C5C62"} />
                </View>
              </View>
            );
          }}
        </List>
      </View>
    </View>
  );
}
