import { Clipboard, Scroll, Text, View, linkedSignal, signal } from "nsh";
import { AlertDialog } from "nsh/base";
import type { ApiHistoryEntry } from "../types";
import {
  agentApiHistory,
  clearAgentApiHistory,
  refreshAgentApiHistory,
} from "../agentApiBridge";
import { addToast, t } from "../store";
import { useAccentPalette } from "../theme";
import {
  AppleButton,
  AppleSegmented,
  TABULAR_NUMS_STYLE,
  isDark,
} from "./AppleUI";
import { CopyIcon, RefreshCwIcon, TrashIcon, XIcon } from "./Icons";

type DetailTab = "response" | "request";

function formatShortTime(tsMs: number): string {
  const d = new Date(tsMs);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function formatFullTime(tsMs: number): string {
  const d = new Date(tsMs);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function statusBadgeStyle(status: number): string {
  if (status >= 200 && status < 300) {
    return "bg-[#34C759]/12 text-[#248A3D] dark:bg-[#30D158]/20 dark:text-[#30D158]";
  }
  if (status >= 400 && status < 500) {
    return "bg-[#FF9500]/14 text-[#B25E00] dark:bg-[#FF9F0A]/20 dark:text-[#FFB340]";
  }
  return "bg-[#FF3B30]/12 text-[#C92A22] dark:bg-[#FF453A]/20 dark:text-[#FF6961]";
}

function buildClipboardSummary(item: ApiHistoryEntry): string {
  return [
    `${t("aiHistoryLabelTime")}：${formatFullTime(item.timestampMs)}`,
    `${t("aiHistoryLabelStatusLatency")}：HTTP ${item.status}（${item.durationMs} ms）`,
    `${t("aiHistoryLabelEndpoint")}：${item.method} ${item.route}`,
    `${t("aiHistoryLabelCapability")}：${item.capability ?? "—"}`,
    `${t("aiHistoryLabelTarget")}：${item.target ?? "—"}`,
    `RequestId：${item.requestId}`,
    "",
    `=== ${t("aiHistoryRequest")} ===`,
    item.requestDetail.trim() ? item.requestDetail : t("aiHistoryNoRequestBody"),
    "",
    `=== ${t("aiHistoryResponse")} ===`,
    item.responseDetail.trim() ? item.responseDetail : t("aiHistoryNoResponseBody"),
  ].join("\n");
}

export function AgentApiHistoryModal(props: { open: boolean; onClose: () => void }) {
  const detailTab = signal<DetailTab>("response");
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  const dark = () => isDark();
  const accent = () => useAccentPalette();

  const items = (): ApiHistoryEntry[] => agentApiHistory();
  const selectedId = signal<string | null>(null);
  const selectedItem = (): ApiHistoryEntry | null => {
    const list = items();
    if (list.length === 0) return null;
    const id = selectedId();
    return (id ? list.find((e) => e.requestId === id) : undefined) ?? list[0] ?? null;
  };
  const copyFeedback = linkedSignal<string>(() => {
    void selectedItem()?.requestId;
    return "";
  });

  const confirmClear = async () => {
    const res = await AlertDialog.show({
      title: t("aiHistoryClearConfirmTitle"),
      description: t("aiHistoryClearConfirmDesc", { count: String(items().length) }),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "confirm", label: t("aiHistoryClear"), role: "destructive" },
      ],
    });
    if (res.action === "confirm") {
      clearAgentApiHistory();
    }
  };

  return (
    <View class="fixed inset-0 z-50 flex-col items-center justify-center bg-black/38 dark:bg-black/58 p-5">
      <View
        class={`w-full max-w-[880px] flex-col rounded-[16px] overflow-hidden border border-black/[0.12] dark:border-white/[0.14] shadow-[0_24px_60px_rgba(0,0,0,0.28)] ${
          dark() ? "bg-[#1E1E21]" : "bg-[#F9F9FB]"
        }`}
      >
        {/* Header & Toolbar */}
        <View class="px-4 py-3 border-b border-black/[0.07] dark:border-white/[0.09] flex-row items-center justify-between gap-3 shrink-0">
          <View class="flex-col gap-0.5 min-w-0">
            <Text class="text-[14.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
              {t("aiHistoryTitleCount", { count: String(items().length) })}
            </Text>
            <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">
              {t("aiHistoryDesc")}
            </Text>
          </View>
          <View class="flex-row items-center gap-1.5 shrink-0">
            {Boolean(copyFeedback()) && (
              <Text class="text-[11.5px] font-medium text-[#248A3D] dark:text-[#30D158] shrink-0 mr-1">
                {copyFeedback()}
              </Text>
            )}
            <AppleButton
              size="sm"
              variant="secondary"
              icon={<RefreshCwIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
              label={t("refresh")}
              onPress={() => {
                refreshAgentApiHistory();
              }}
            />
            <AppleButton
              size="sm"
              variant="secondary"
              icon={<CopyIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
              label={t("aiHistoryCopyDetail")}
              disabled={!selectedItem()}
              onPress={() => {
                const cur = selectedItem();
                if (!cur) return;
                void Clipboard.writeText(buildClipboardSummary(cur));
                copyFeedback.set(t("aiHistoryCopiedInline"));
                if (copyTimer !== null) clearTimeout(copyTimer);
                copyTimer = setTimeout(() => {
                  copyFeedback.set("");
                  copyTimer = null;
                }, 2500);
                addToast(
                  "success",
                  t("aiHistoryCopiedInline"),
                  `${cur.method} ${cur.capability ?? cur.route} (${cur.requestId})`,
                );
              }}
            />
            <AppleButton
              size="sm"
              variant="destructive"
              icon={<TrashIcon size={13} color={dark() ? "#FF453A" : "#FF3B30"} />}
              label={t("aiHistoryClear")}
              disabled={items().length === 0}
              onPress={() => {
                void confirmClear();
              }}
            />
            <AppleButton
              size="sm"
              variant="ghost"
              icon={<XIcon size={14} color={dark() ? "#AEAEB2" : "#5C5C62"} />}
              accessibilityLabel={t("close")}
              onPress={props.onClose}
            />
          </View>
        </View>

        {/* Master-Detail Container */}
        <View class="p-3.5 h-[472px] flex-row gap-3">
          {/* Left List */}
          <View class="w-[290px] shrink-0 h-full rounded-[11px] border border-black/[0.06] dark:border-white/[0.08] bg-black/[0.02] dark:bg-white/[0.03] overflow-hidden">
            {items().length === 0 ? (
              <View class="h-full items-center justify-center px-6 gap-1.5">
                <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                  {t("aiHistoryEmpty")}
                </Text>
                <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] text-center">
                  {t("aiHistoryEmptyDesc")}
                </Text>
              </View>
            ) : (
              <Scroll class="h-full" contentClass="flex-col gap-1.5 p-1.5">
                {items().map((entry) => {
                  const isSelected = () => selectedItem()?.requestId === entry.requestId;
                  const title = entry.capability ?? entry.route;
                  const subtitle = entry.target
                    ? `${formatShortTime(entry.timestampMs)} · ${entry.durationMs} ms · ${entry.target}`
                    : `${formatShortTime(entry.timestampMs)} · ${entry.durationMs} ms`;
                  return (
                    <View
                      role="button"
                      accessible
                      accessibilityLabel={`${entry.method} ${title} HTTP ${entry.status}`}
                      onPress={() => selectedId.set(entry.requestId)}
                      style={
                        isSelected()
                          ? {
                              borderColor: accent().solid,
                              backgroundColor: accent().softBg,
                            }
                          : undefined
                      }
                      class={`rounded-[9px] border px-2.5 py-2 flex-col gap-1 shrink-0 transition-colors cursor-pointer ${
                        isSelected()
                          ? ""
                          : "bg-white/90 dark:bg-[#2C2C30]/90 border-black/[0.05] dark:border-white/[0.07] hover:bg-black/[0.03] dark:hover:bg-white/[0.06]"
                      }`}
                    >
                      <View class="flex-row items-center gap-1.5 min-w-0">
                        <View class={`px-1.5 py-0.5 rounded-[5px] shrink-0 ${statusBadgeStyle(entry.status)}`}>
                          <Text style={TABULAR_NUMS_STYLE} class="text-[10.5px] font-semibold">
                            {entry.status}
                          </Text>
                        </View>
                        <Text class="text-[11px] font-semibold text-[#515156] dark:text-[#AEAEB2] shrink-0">
                          {entry.method}
                        </Text>
                        <Text class="text-[12.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate flex-1 min-w-0">
                          {title}
                        </Text>
                      </View>
                      <Text
                        style={TABULAR_NUMS_STYLE}
                        class="text-[10.5px] text-[#5C5C62] dark:text-[#8E8E93] truncate"
                      >
                        {subtitle}
                      </Text>
                    </View>
                  );
                })}
              </Scroll>
            )}
          </View>

          {/* Right Detail */}
          <View class="flex-1 min-w-0 h-full flex-col gap-2.5">
            {selectedItem() ? (
              <View class="flex-1 min-h-0 flex-col gap-2.5">
                {/* Summary metadata */}
                <View class="rounded-[11px] border border-black/[0.06] dark:border-white/[0.08] bg-black/[0.02] dark:bg-white/[0.03] p-3 flex-col gap-1.5 shrink-0">
                  <View class="flex-row items-center gap-3">
                    <Text class="w-[56px] text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] shrink-0">
                      {t("aiHistoryLabelEndpoint")}
                    </Text>
                    <Text
                      style={TABULAR_NUMS_STYLE}
                      class="flex-1 min-w-0 text-[12px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate"
                    >
                      {selectedItem()!.method} {selectedItem()!.route}
                    </Text>
                    <Text class="w-[72px] text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] shrink-0">
                      {t("aiHistoryLabelStatusLatency")}
                    </Text>
                    <View class="w-[152px] flex-row items-center gap-2 shrink-0">
                      <View class={`px-1.5 py-0.5 rounded-[5px] shrink-0 ${statusBadgeStyle(selectedItem()!.status)}`}>
                        <Text style={TABULAR_NUMS_STYLE} class="text-[10.5px] font-semibold">
                          {`HTTP ${selectedItem()!.status}`}
                        </Text>
                      </View>
                      <Text
                        style={TABULAR_NUMS_STYLE}
                        class="text-[11.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                      >
                        {selectedItem()!.durationMs} ms
                      </Text>
                    </View>
                  </View>

                  <View class="flex-row items-center gap-3">
                    <Text class="w-[56px] text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] shrink-0">
                      {t("aiHistoryLabelCapability")}
                    </Text>
                    <Text class="flex-1 min-w-0 text-[12px] text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                      {selectedItem()!.capability ?? "—"}
                    </Text>
                    <Text class="w-[72px] text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] shrink-0">
                      {t("aiHistoryLabelTime")}
                    </Text>
                    <Text
                      style={TABULAR_NUMS_STYLE}
                      class="w-[152px] text-[11.5px] text-[#515156] dark:text-[#AEAEB2] shrink-0 truncate"
                    >
                      {formatFullTime(selectedItem()!.timestampMs)}
                    </Text>
                  </View>

                  <View class="flex-row items-center gap-3">
                    <Text class="w-[56px] text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] shrink-0">
                      {t("aiHistoryLabelTarget")}
                    </Text>
                    <Text class="flex-1 min-w-0 text-[12px] text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                      {selectedItem()!.target ?? "—"}
                    </Text>
                    <Text class="w-[72px] text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] shrink-0">
                      RequestId
                    </Text>
                    <Text
                      style={TABULAR_NUMS_STYLE}
                      class="w-[152px] text-[11px] font-mono text-[#5C5C62] dark:text-[#8E8E93] shrink-0 truncate"
                    >
                      {selectedItem()!.requestId}
                    </Text>
                  </View>
                </View>

                {/* Tab switch + Monospace JSON inspector */}
                <View class="flex-1 min-h-0 rounded-[11px] border border-black/[0.06] dark:border-white/[0.08] bg-black/[0.02] dark:bg-white/[0.03] flex-col overflow-hidden">
                  <View class="px-3 py-2 border-b border-black/[0.05] dark:border-white/[0.06] flex-row items-center justify-between shrink-0">
                    <AppleSegmented<DetailTab>
                      size="sm"
                      class="w-[210px]"
                      value={detailTab()}
                      options={[
                        { value: "response", label: t("aiHistoryResponse") },
                        { value: "request", label: t("aiHistoryRequest") },
                      ]}
                      onChange={(tab) => detailTab.set(tab)}
                    />
                    <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93]">
                      {t("aiHistoryMaxSizeNote")}
                    </Text>
                  </View>

                  <Scroll class="h-[296px]" contentClass="p-3">
                    <Text
                      style={TABULAR_NUMS_STYLE}
                      class="text-[11.5px] leading-[17px] font-mono select-text text-[#1D1D1F] dark:text-[#E5E5EA]"
                    >
                      {detailTab() === "response"
                        ? selectedItem()!.responseDetail.trim() || t("aiHistoryNoResponseBody")
                        : selectedItem()!.requestDetail.trim() || t("aiHistoryNoRequestBody")}
                    </Text>
                  </Scroll>
                </View>
              </View>
            ) : (
              <View class="h-full rounded-[11px] border border-black/[0.06] dark:border-white/[0.08] bg-black/[0.02] dark:bg-white/[0.03] items-center justify-center px-6">
                <Text class="text-[12.5px] text-[#5C5C62] dark:text-[#8E8E93]">
                  {t("aiHistoryEmptyDetail")}
                </Text>
              </View>
            )}
          </View>
        </View>
      </View>
    </View>
  );
}
