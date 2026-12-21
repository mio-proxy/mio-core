import { List, Text, View, computed, effect, signal, type ListRef } from "nsh";
import { Input } from "nsh/base";
import { Menu } from "nsh/desktop";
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
import { CopyIcon, SearchIcon, TerminalSquareIcon, TrashIcon } from "../components/Icons";
import { computeLogSelection } from "../config";
import { maskLogMessage } from "../privacy";
import { clearLogsAction, copyToClipboard, logs, privacyMode, t } from "../store";
import { useAccentPalette } from "../theme";
import type { LogEntry, LogSourceFilter } from "../types";

const LEVEL_ITEMS = [
  { value: "all", title: "All" },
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
    <View class="flex-1 flex-col min-h-0 p-4 gap-3.5">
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
            items={LEVEL_ITEMS}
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

      <View
        class={`flex-1 min-h-0 rounded-[14px] ${cardSurfaceClass()} overflow-hidden`}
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
          contentClass="p-2.5 gap-1"
          estimatedItemSize={30}
          initialScrollAtEnd={!paused()}
          maintainVisibleContentPosition={
            !paused() ? { autoscrollToBottomThreshold: 120, animated: false } : undefined
          }
          each={filteredLogs()}
          keyExtractor={(entry) => String(entry.id)}
          empty={
            <View class="py-16 items-center justify-center gap-2">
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
          {(getItem) => {
            const entry = () => getItem();
            const isSelected = () => selectedIds().has(entry().id);
            const accent = () => useAccentPalette();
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
                  const item = entry();
                  if (!selectedIds().has(item.id)) {
                    selectedIds.set(new Set([item.id]));
                    anchorId.set(item.id);
                  }
                  const count = selectedIds().size;
                  void Menu.popup(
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
                class={`flex-row items-start gap-2 px-2.5 py-1.5 rounded-[7px] transition-colors duration-100 ${
                  isSelected() ? "" : "hover:bg-black/[0.03] dark:hover:bg-white/[0.04]"
                }`}
                style={isSelected() ? { backgroundColor: accent().softBg } : undefined}
              >
                <Text
                  class="text-[11.5px] font-mono text-[#5C5C62] dark:text-[#8E8E93] shrink-0"
                  style={TABULAR_NUMS_STYLE}
                >
                  {entry().timestamp}
                </Text>
                {entry().source === "app" && (
                  <View class="px-1.5 py-0.5 rounded-[4px] bg-black/[0.06] dark:bg-white/[0.12] shrink-0">
                    <Text class="text-[10px] font-semibold text-[#515156] dark:text-[#D1D1D6]">
                      {t("logsSourceApp")}
                    </Text>
                  </View>
                )}
                <View class={`px-1.5 py-0.5 rounded-[4px] shrink-0 ${levelPillClass(entry().level)}`}>
                  <Text class="text-[10px] font-bold uppercase">{entry().level}</Text>
                </View>
                <Text class="flex-1 font-mono text-[12px] text-[#1D1D1F] dark:text-[#E5E5EA]">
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
