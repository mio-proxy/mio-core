import { List, Text, View, computed, signal } from "nsh";
import { Input } from "nsh/base";
import {
  AppleButton,
  AppleCard,
  TABULAR_NUMS_STYLE,
  inputSurfaceClass,
  isDark,
  isFrostedGlass,
} from "../components/AppleUI";
import {
  CheckIcon,
  ChevronRightIcon,
  LayersIcon,
  SearchIcon,
  ZapIcon,
} from "../components/Icons";
import { shouldDisplayGroup } from "../config";
import {
  availableModes,
  groups,
  preferences,
  selectGroupNode,
  setAllGroupsExpanded,
  t,
  testAllGroupNodes,
  testGroupNodes,
  testSingleNodeDelay,
  toggleGroupExpanded,
  unfixGroupNode,
  updatePreferences,
} from "../store";
import { useAccentPalette } from "../theme";
import type { OutboundGroup, OutboundNode } from "../types";

function delayDotClass(delay: number): string {
  if (delay < 0) return "bg-[#C7C7CC] dark:bg-[#48484A]";
  if (delay === 0) return "bg-[#FF3B30] dark:bg-[#FF453A]";
  if (delay < 180) return "bg-[#34C759] dark:bg-[#30D158]";
  if (delay < 450) return "bg-[#FF9500] dark:bg-[#FF9F0A]";
  return "bg-[#FF3B30] dark:bg-[#FF453A]";
}

function delayTextClass(delay: number): string {
  if (delay < 0) return "text-[#5C5C62] dark:text-[#8E8E93]";
  if (delay === 0) return "text-[#FF3B30] dark:text-[#FF453A]";
  if (delay < 180) return "text-[#248A3D] dark:text-[#30D158]";
  if (delay < 450) return "text-[#C96400] dark:text-[#FF9F0A]";
  return "text-[#FF3B30] dark:text-[#FF453A]";
}

export function sortGroupNodesByDelay(nodes: OutboundNode[]): OutboundNode[] {
  const rank = (delay: number): number => (delay > 0 ? 0 : delay < 0 ? 1 : 2);
  return [...nodes].sort((a, b) => {
    const ra = rank(a.delay);
    const rb = rank(b.delay);
    if (ra !== rb) return ra - rb;
    if (ra === 0) return a.delay - b.delay;
    return 0;
  });
}

type GroupVirtualRow =
  | { kind: "header"; key: string; group: OutboundGroup; isFirst: boolean }
  | { kind: "preview"; key: string; group: OutboundGroup }
  | {
      kind: "nodeRow";
      key: string;
      groupName: string;
      selectable: boolean;
      canFix: boolean;
      now: string;
      nodes: OutboundNode[];
      isFirstRow: boolean;
      isLastRow: boolean;
    };

export function GroupsPage() {
  const query = signal("");
  const sortByDelay = signal(false);
  const dark = () => isDark();

  const virtualRows = computed<GroupVirtualRow[]>(() => {
    const q = query().trim().toLowerCase();
    const shouldSort = sortByDelay();
    const currentMode = preferences().outboundMode;
    const modeList = availableModes();
    const list = groups().filter((g) => shouldDisplayGroup(g.name, currentMode, modeList));
    const matched = !q
      ? list
      : list
          .map((g) => {
            if (g.name.toLowerCase().includes(q)) return g;
            const matchedNodes = g.nodes.filter((n) => n.name.toLowerCase().includes(q));
            if (matchedNodes.length > 0) return { ...g, nodes: matchedNodes, expanded: true };
            return null;
          })
          .filter((x): x is OutboundGroup => x !== null);

    const out: GroupVirtualRow[] = [];
    for (let gIdx = 0; gIdx < matched.length; gIdx++) {
      const baseGroup = matched[gIdx]!;
      const orderedNodes = shouldSort ? sortGroupNodesByDelay(baseGroup.nodes) : baseGroup.nodes;
      const g = orderedNodes === baseGroup.nodes ? baseGroup : { ...baseGroup, nodes: orderedNodes };
      out.push({ kind: "header", key: `h:${g.name}`, group: g, isFirst: gIdx === 0 });
      if (!g.expanded) {
        out.push({ kind: "preview", key: `p:${g.name}`, group: g });
      } else {
        const totalRows = Math.ceil(g.nodes.length / 3);
        for (let rIdx = 0; rIdx < totalRows; rIdx++) {
          const slice = g.nodes.slice(rIdx * 3, rIdx * 3 + 3);
          out.push({
            kind: "nodeRow",
            key: `r:${g.name}:${rIdx}`,
            groupName: g.name,
            selectable: g.selectable,
            canFix: Boolean(g.canFix),
            now: g.now,
            nodes: slice,
            isFirstRow: rIdx === 0,
            isLastRow: rIdx === totalRows - 1,
          });
        }
      }
    }
    return out;
  });

  const surfaceCls = () =>
    isFrostedGlass()
      ? "bg-white/46 dark:bg-white/[0.08] border-white/45 dark:border-white/[0.12]"
      : "bg-white/84 dark:bg-[#2B2B2E]/78 border-black/[0.06] dark:border-white/[0.09]";

  return (
    <View class="flex-1 flex-col min-h-0 p-4 gap-3.5">
      <View class="flex-row items-center justify-between gap-2.5 shrink-0 flex-wrap">
        <View class={`flex-1 min-w-[200px] h-[34px] px-3 rounded-[9px] ${inputSurfaceClass()} flex-row items-center gap-2`}>
          <SearchIcon size={14} color={dark() ? "#8E8E93" : "#5C5C62"} />
          <Input
            value={query()}
            onChange={({ value }) => query.set(value)}
            placeholder={t("groupsSearchPlaceholder")}
            class="flex-1 text-[13px] text-[#1D1D1F] dark:text-[#F5F5F7]"
          />
        </View>

        <View class="flex-row items-center gap-2 shrink-0">
          <AppleButton
            size="sm"
            variant={sortByDelay() ? "primary" : "secondary"}
            label={t("groupsSortByDelay")}
            onPress={() => sortByDelay.update((v) => !v)}
          />
          <AppleButton
            size="sm"
            variant={preferences().autoDisconnectOnSwitch ? "primary" : "secondary"}
            label={t("groupsAutoDisconnect")}
            onPress={() =>
              void updatePreferences({ autoDisconnectOnSwitch: !preferences().autoDisconnectOnSwitch })
            }
          />
          <AppleButton
            size="sm"
            variant="secondary"
            label={t("groupsExpandAll")}
            onPress={() => setAllGroupsExpanded(true)}
          />
          <AppleButton
            size="sm"
            variant="secondary"
            label={t("groupsCollapseAll")}
            onPress={() => setAllGroupsExpanded(false)}
          />
          <AppleButton
            size="sm"
            variant="primary"
            label={t("groupsTestAll")}
            icon={
              <View class={groups().some((g) => g.testing) ? "animate-pulse motion-reduce:animate-none" : ""}>
                <ZapIcon size={13} color="#FFFFFF" />
              </View>
            }
            onPress={() => void testAllGroupNodes()}
          />
        </View>
      </View>

      <List
        testID="groups-list"
        class="flex-1 min-h-0"
        contentClass="pb-2"
        estimatedItemSize={54}
        each={virtualRows()}
        keyExtractor={(row) => row.key}
        empty={
          <AppleCard class="mt-4">
            <View class="py-10 items-center justify-center gap-2">
              <View class="w-11 h-11 rounded-full bg-black/[0.05] dark:bg-white/[0.08] items-center justify-center">
                <LayersIcon size={20} color={dark() ? "#98989D" : "#5C5C62"} />
              </View>
              <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] mt-1">
                {t("groupsEmptyTitle")}
              </Text>
              <Text class="text-[12.5px] text-[#5C5C62] dark:text-[#98989D] text-center max-w-[380px]">
                {t("groupsEmptyDesc")}
              </Text>
            </View>
          </AppleCard>
        }
      >
        {(getRow) => {
          const row = () => getRow();
          return (
            <View>
              {row().kind === "header" ? (
                <View
                  class={`${(row() as Extract<GroupVirtualRow, { kind: "header" }>).isFirst ? "" : "mt-3"} px-4 pt-3.5 pb-2.5 rounded-t-[14px] border-t border-x ${surfaceCls()} flex-row items-center justify-between gap-2`}
                >
                  <View
                    role="button"
                    accessible
                    onPress={() =>
                      toggleGroupExpanded((row() as Extract<GroupVirtualRow, { kind: "header" }>).group.name)
                    }
                    class="flex-1 flex-row items-center gap-2 min-w-0 py-0.5"
                  >
                    <View
                      class={`transition-transform duration-150 motion-reduce:transition-none ${
                        (row() as Extract<GroupVirtualRow, { kind: "header" }>).group.expanded ? "rotate-90" : "rotate-0"
                      }`}
                    >
                      <ChevronRightIcon size={15} color={dark() ? "#AEAEB2" : "#515156"} />
                    </View>
                    <Text class="text-[13.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                      {(row() as Extract<GroupVirtualRow, { kind: "header" }>).group.name}
                    </Text>
                    <View class="px-2 py-0.5 rounded-full bg-black/[0.05] dark:bg-white/[0.08] shrink-0">
                      <Text class="text-[11px] font-medium text-[#515156] dark:text-[#AEAEB2]">
                        {(row() as Extract<GroupVirtualRow, { kind: "header" }>).group.type}
                      </Text>
                    </View>
                    {Boolean((row() as Extract<GroupVirtualRow, { kind: "header" }>).group.now) && (
                      <View class="px-2 py-0.5 rounded-full bg-black/[0.065] dark:bg-white/[0.11] max-w-[200px]">
                        <Text class="text-[11px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                          {(row() as Extract<GroupVirtualRow, { kind: "header" }>).group.now}
                        </Text>
                      </View>
                    )}
                  </View>

                  <View class="flex-row items-center gap-1.5 shrink-0">
                    {Boolean((row() as Extract<GroupVirtualRow, { kind: "header" }>).group.fixed) && (
                      <AppleButton
                        size="sm"
                        variant="secondary"
                        label={t("groupsUnfix")}
                        onPress={() =>
                          void unfixGroupNode(
                            (row() as Extract<GroupVirtualRow, { kind: "header" }>).group.name,
                          )
                        }
                      />
                    )}
                    <AppleButton
                      size="sm"
                      variant="ghost"
                      label={
                        (row() as Extract<GroupVirtualRow, { kind: "header" }>).group.testing
                          ? "..."
                          : t("groupsTestGroup")
                      }
                      icon={
                        <View
                          class={
                            (row() as Extract<GroupVirtualRow, { kind: "header" }>).group.testing
                              ? "animate-pulse motion-reduce:animate-none"
                              : ""
                          }
                        >
                          <ZapIcon size={13} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                        </View>
                      }
                      onPress={() =>
                        void testGroupNodes(
                          (row() as Extract<GroupVirtualRow, { kind: "header" }>).group.name,
                        )
                      }
                    />
                  </View>
                </View>
              ) : row().kind === "preview" ? (
                <View class={`px-4 pb-3.5 pt-1 rounded-b-[14px] border-x border-b ${surfaceCls()}`}>
                  <View class="flex-row items-center gap-1.5 flex-wrap">
                    {(row() as Extract<GroupVirtualRow, { kind: "preview" }>).group.nodes
                      .slice(0, 42)
                      .map((n) => {
                        const g = () => (row() as Extract<GroupVirtualRow, { kind: "preview" }>).group;
                        return (
                          <View
                            class={`w-2 h-2 rounded-full ${delayDotClass(n.delay)} ${
                              g().now === n.name ? "ring-1 ring-[#1D1D1F] dark:ring-[#F5F5F7]" : ""
                            }`}
                          />
                        );
                      })}
                    {(row() as Extract<GroupVirtualRow, { kind: "preview" }>).group.nodes.length > 42 && (
                      <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93] ml-1" style={TABULAR_NUMS_STYLE}>
                        +{(row() as Extract<GroupVirtualRow, { kind: "preview" }>).group.nodes.length - 42}
                      </Text>
                    )}
                  </View>
                </View>
              ) : (
                <View
                  class={`px-4 border-x ${surfaceCls()} ${
                    (row() as Extract<GroupVirtualRow, { kind: "nodeRow" }>).isFirstRow
                      ? "pt-3 border-t border-black/[0.05] dark:border-white/[0.06]"
                      : "pt-2"
                  } ${
                    (row() as Extract<GroupVirtualRow, { kind: "nodeRow" }>).isLastRow
                      ? "pb-3.5 rounded-b-[14px] border-b"
                      : ""
                  }`}
                >
                  <View class="flex-row gap-2 min-w-0">
                    {[0, 1, 2].map((colIdx) => {
                      const nr = () => row() as Extract<GroupVirtualRow, { kind: "nodeRow" }>;
                      const node = () => nr().nodes[colIdx];
                      const isSelected = () => Boolean(node() && nr().now === node()!.name);
                      return node() ? (
                        <View
                          role="button"
                          onPress={() => {
                            const n = node();
                            if (!n) return;
                            if (nr().selectable || nr().canFix) {
                              void selectGroupNode(nr().groupName, n.name);
                            } else {
                              void testSingleNodeDelay(nr().groupName, n.name);
                            }
                          }}
                          class={`flex-1 min-w-0 rounded-[10px] p-2.5 border transition-all duration-150 active:scale-[0.98] ${
                            isSelected()
                              ? "bg-black/[0.06] border-black/[0.22] dark:bg-white/[0.10] dark:border-white/[0.28]"
                              : "bg-black/[0.025] hover:bg-black/[0.05] border-black/[0.05] dark:bg-white/[0.04] dark:hover:bg-white/[0.08] dark:border-white/[0.06]"
                          }`}
                        >
                          <View class="flex-row items-center justify-between gap-1.5">
                            <Text
                              class={`text-[12.5px] flex-1 truncate ${
                                isSelected()
                                  ? "font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                                  : "font-medium text-[#3A3A3C] dark:text-[#D1D1D6]"
                              }`}
                            >
                              {node()!.name}
                            </Text>
                            {isSelected() && <CheckIcon size={12} color={useAccentPalette().icon} />}
                          </View>

                          <View class="flex-row items-center justify-between gap-1.5 mt-1.5">
                            <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93] truncate">
                              {node()!.type}
                            </Text>
                            <Text
                              class={`text-[11px] font-semibold ${delayTextClass(node()!.delay)}`}
                              style={TABULAR_NUMS_STYLE}
                            >
                              {node()!.testing
                                ? "..."
                                : node()!.delay < 0
                                  ? "—"
                                  : node()!.delay === 0
                                    ? t("timeout")
                                    : `${node()!.delay} ms`}
                            </Text>
                          </View>
                        </View>
                      ) : (
                        <View class="flex-1 min-w-0" />
                      );
                    })}
                  </View>
                </View>
              )}
            </View>
          );
        }}
      </List>
    </View>
  );
}
