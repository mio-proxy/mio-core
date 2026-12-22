import { List, Text, View, computed, signal } from "nsh";
import { Input } from "nsh/base";
import {
  AppleButton,
  AppleCard,
  AppleIconButton,
  TABULAR_NUMS_STYLE,
  inputSurfaceClass,
  isDark,
  isFrostedGlass,
} from "../components/AppleUI";
import {
  ArrowUpDownIcon,
  CheckIcon,
  ChevronRightIcon,
  ChevronsDownUpIcon,
  ChevronsUpDownIcon,
  LayersIcon,
  SearchIcon,
  UnlinkIcon,
  XIcon,
  ZapIcon,
} from "../components/Icons";
import { shouldDisplayGroup } from "../config";
import { maskNodeName } from "../privacy";
import {
  availableModes,
  groups,
  preferences,
  privacyMode,
  selectGroupNode,
  serviceStatus,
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

export type DelayDisplayState =
  | { kind: "testing"; text: string; className: string }
  | { kind: "latency"; text: string; className: string }
  | { kind: "timeout"; text: string; className: string }
  | { kind: "none"; text: string; className: string };

export function resolveDelayDisplay(delay: number, testing: boolean): DelayDisplayState {
  if (testing) {
    return {
      kind: "testing",
      text: "...",
      className: "text-[#5C5C62] dark:text-[#8E8E93]",
    };
  }
  if (delay > 0) {
    return {
      kind: "latency",
      text: `${delay} ms`,
      className: delayTextClass(delay),
    };
  }
  if (delay === 0) {
    return {
      kind: "timeout",
      text: t("timeout"),
      className: "text-[#FF3B30] dark:text-[#FF453A]",
    };
  }
  return {
    kind: "none",
    text: "—",
    className: "text-[#5C5C62] dark:text-[#8E8E93]",
  };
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
  let prevGroupRows = new Map<
    string,
    {
      group: OutboundGroup;
      shouldSort: boolean;
      isFirst: boolean;
      rows: GroupVirtualRow[];
    }
  >();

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
    const nextCache = new Map<
      string,
      {
        group: OutboundGroup;
        shouldSort: boolean;
        isFirst: boolean;
        rows: GroupVirtualRow[];
      }
    >();

    for (let gIdx = 0; gIdx < matched.length; gIdx++) {
      const baseGroup = matched[gIdx]!;
      const isFirst = gIdx === 0;
      const prevEntry = !q ? prevGroupRows.get(baseGroup.name) : undefined;
      if (
        prevEntry &&
        prevEntry.group === baseGroup &&
        prevEntry.shouldSort === shouldSort &&
        prevEntry.isFirst === isFirst
      ) {
        nextCache.set(baseGroup.name, prevEntry);
        for (const r of prevEntry.rows) out.push(r);
        continue;
      }

      const orderedNodes = shouldSort ? sortGroupNodesByDelay(baseGroup.nodes) : baseGroup.nodes;
      const g = orderedNodes === baseGroup.nodes ? baseGroup : { ...baseGroup, nodes: orderedNodes };
      const groupRows: GroupVirtualRow[] = [];
      groupRows.push({ kind: "header", key: `h:${g.name}`, group: g, isFirst });
      if (!g.expanded) {
        groupRows.push({ kind: "preview", key: `p:${g.name}`, group: g });
      } else {
        let prevRowsByKey: Map<string, Extract<GroupVirtualRow, { kind: "nodeRow" }>> | null = null;
        if (prevEntry && prevEntry.shouldSort === shouldSort) {
          prevRowsByKey = new Map();
          for (const pr of prevEntry.rows) {
            if (pr.kind === "nodeRow") prevRowsByKey.set(pr.key, pr);
          }
        }
        const totalRows = Math.ceil(g.nodes.length / 3);
        const canFix = Boolean(g.canFix);
        for (let rIdx = 0; rIdx < totalRows; rIdx++) {
          const slice = g.nodes.slice(rIdx * 3, rIdx * 3 + 3);
          const rowKey = `r:${g.name}:${rIdx}`;
          const isFirstRow = rIdx === 0;
          const isLastRow = rIdx === totalRows - 1;
          const prevRow = prevRowsByKey?.get(rowKey);
          if (
            prevRow &&
            prevRow.now === g.now &&
            prevRow.selectable === g.selectable &&
            prevRow.canFix === canFix &&
            prevRow.isFirstRow === isFirstRow &&
            prevRow.isLastRow === isLastRow &&
            prevRow.nodes.length === slice.length &&
            prevRow.nodes.every((n, i) => n === slice[i])
          ) {
            groupRows.push(prevRow);
          } else {
            groupRows.push({
              kind: "nodeRow",
              key: rowKey,
              groupName: g.name,
              selectable: g.selectable,
              canFix,
              now: g.now,
              nodes: slice,
              isFirstRow,
              isLastRow,
            });
          }
        }
      }

      if (!q) {
        nextCache.set(baseGroup.name, {
          group: baseGroup,
          shouldSort,
          isFirst,
          rows: groupRows,
        });
      }
      for (const r of groupRows) out.push(r);
    }

    if (!q) {
      prevGroupRows = nextCache;
    }
    return out;
  });

  const groupNameSet = computed(() => new Set(groups().map((g) => g.name.toLowerCase())));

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
          {query().length > 0 && (
            <View
              role="button"
              accessible
              accessibilityLabel={t("cancel")}
              onPress={() => query.set("")}
              class="p-1 rounded-[5px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
            >
              <XIcon size={12} color={dark() ? "#98989D" : "#515156"} />
            </View>
          )}
        </View>

        <View class="flex-row items-center gap-1.5 shrink-0">
          <AppleIconButton
            size="md"
            active={sortByDelay()}
            accessibilityLabel={t("groupsSortByDelay")}
            icon={
              <ArrowUpDownIcon
                size={15}
                color={sortByDelay() ? "#FFFFFF" : dark() ? "#E5E5EA" : "#1D1D1F"}
              />
            }
            onPress={() => sortByDelay.update((v) => !v)}
          />
          <AppleIconButton
            size="md"
            active={preferences().autoDisconnectOnSwitch}
            accessibilityLabel={t("groupsAutoDisconnect")}
            icon={
              <UnlinkIcon
                size={15}
                color={preferences().autoDisconnectOnSwitch ? "#FFFFFF" : dark() ? "#E5E5EA" : "#1D1D1F"}
              />
            }
            onPress={() =>
              void updatePreferences({ autoDisconnectOnSwitch: !preferences().autoDisconnectOnSwitch })
            }
          />
          <AppleIconButton
            size="md"
            variant="secondary"
            accessibilityLabel={t("groupsExpandAll")}
            icon={<ChevronsUpDownIcon size={15} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
            onPress={() => setAllGroupsExpanded(true)}
          />
          <AppleIconButton
            size="md"
            variant="secondary"
            accessibilityLabel={t("groupsCollapseAll")}
            icon={<ChevronsDownUpIcon size={15} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
            onPress={() => setAllGroupsExpanded(false)}
          />
          <AppleIconButton
            size="md"
            variant="primary"
            accessibilityLabel={t("groupsTestAll")}
            icon={
              <View class={groups().some((g) => g.testing) ? "animate-pulse motion-reduce:animate-none" : ""}>
                <ZapIcon size={15} color="#FFFFFF" />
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
                {serviceStatus() !== "running" ? t("groupsEmptyStoppedTitle") : t("groupsEmptyTitle")}
              </Text>
              <Text class="text-[12.5px] text-[#5C5C62] dark:text-[#98989D] text-center max-w-[380px]">
                {serviceStatus() !== "running" ? t("groupsEmptyStoppedDesc") : t("groupsEmptyDesc")}
              </Text>
            </View>
          </AppleCard>
        }
      >
        {(getRow) => {
          const kind = computed(() => getRow().kind);
          return (
            <View class="w-full">
              {kind() === "header" ? (
                <GroupHeaderRow
                  getRow={() => getRow() as Extract<GroupVirtualRow, { kind: "header" }>}
                  surfaceCls={surfaceCls}
                  dark={dark}
                  groupNameSet={groupNameSet}
                />
              ) : kind() === "preview" ? (
                <GroupPreviewRow
                  getRow={() => getRow() as Extract<GroupVirtualRow, { kind: "preview" }>}
                  surfaceCls={surfaceCls}
                />
              ) : (
                <GroupNodeRow
                  getRow={() => getRow() as Extract<GroupVirtualRow, { kind: "nodeRow" }>}
                  surfaceCls={surfaceCls}
                  groupNameSet={groupNameSet}
                />
              )}
            </View>
          );
        }}
      </List>
    </View>
  );
}

function GroupHeaderRow(props: {
  getRow: () => Extract<GroupVirtualRow, { kind: "header" }>;
  surfaceCls: () => string;
  dark: () => boolean;
  groupNameSet: () => ReadonlySet<string>;
}) {
  const isFirst = computed(() => props.getRow().isFirst);
  const name = computed(() => props.getRow().group.name);
  const groupType = computed(() => props.getRow().group.type);
  const now = computed(() => props.getRow().group.now);
  const nowDisplay = computed(() => maskNodeName(now(), privacyMode(), props.groupNameSet()));
  const hasNow = computed(() => Boolean(now()));
  const expanded = computed(() => props.getRow().group.expanded);
  const hasFixed = computed(() => Boolean(props.getRow().group.fixed));
  const testing = computed(() => Boolean(props.getRow().group.testing));

  return (
    <View
      class={`${isFirst() ? "" : "mt-3"} px-4 pt-3.5 pb-2.5 rounded-t-[14px] border-t border-x ${props.surfaceCls()} flex-row items-center justify-between gap-2`}
    >
      <View
        role="button"
        accessible
        onPress={() => toggleGroupExpanded(name())}
        class="flex-1 flex-row items-center gap-2 min-w-0 py-0.5"
      >
        <View
          class={`transition-transform duration-150 motion-reduce:transition-none ${
            expanded() ? "rotate-90" : "rotate-0"
          }`}
        >
          <ChevronRightIcon size={15} color={props.dark() ? "#AEAEB2" : "#515156"} />
        </View>
        <Text class="text-[13.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
          {name()}
        </Text>
        <View class="px-2 py-0.5 rounded-full bg-black/[0.05] dark:bg-white/[0.08] shrink-0">
          <Text class="text-[11px] font-medium text-[#515156] dark:text-[#AEAEB2]">
            {groupType()}
          </Text>
        </View>
        {hasNow() && (
          <View class="px-2 py-0.5 rounded-full bg-black/[0.065] dark:bg-white/[0.11] max-w-[200px]">
            <Text class="text-[11px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
              {nowDisplay()}
            </Text>
          </View>
        )}
      </View>

      <View class="flex-row items-center gap-1.5 shrink-0">
        {hasFixed() && (
          <AppleButton
            size="sm"
            variant="secondary"
            label={t("groupsUnfix")}
            onPress={() => void unfixGroupNode(name())}
          />
        )}
        <AppleIconButton
          size="sm"
          variant="ghost"
          accessibilityLabel={t("groupsTestGroup")}
          icon={
            <View class={testing() ? "animate-pulse motion-reduce:animate-none" : ""}>
              <ZapIcon size={14} color={props.dark() ? "#E5E5EA" : "#1D1D1F"} />
            </View>
          }
          onPress={() => void testGroupNodes(name())}
        />
      </View>
    </View>
  );
}

function GroupPreviewRow(props: {
  getRow: () => Extract<GroupVirtualRow, { kind: "preview" }>;
  surfaceCls: () => string;
}) {
  const previewCount = computed(() => props.getRow().group.nodes.length);
  const extraCount = computed(() => Math.max(0, previewCount() - 42));
  const hasExtra = computed(() => extraCount() > 0);
  const previewNodes = computed(() => props.getRow().group.nodes.slice(0, 42));
  const now = computed(() => props.getRow().group.now);

  return (
    <View class={`px-4 pb-3.5 pt-1 rounded-b-[14px] border-x border-b ${props.surfaceCls()}`}>
      <View class="flex-row items-center gap-1.5 flex-wrap">
        {previewNodes().map((n) => (
          <View
            class={`w-2 h-2 rounded-full ${delayDotClass(n.delay)} ${
              now() === n.name ? "ring-1 ring-[#1D1D1F] dark:ring-[#F5F5F7]" : ""
            }`}
          />
        ))}
        {hasExtra() && (
          <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93] ml-1" style={TABULAR_NUMS_STYLE}>
            +{extraCount()}
          </Text>
        )}
      </View>
    </View>
  );
}

function GroupNodeCard(props: {
  getRow: () => Extract<GroupVirtualRow, { kind: "nodeRow" }>;
  colIdx: number;
  groupNameSet: () => ReadonlySet<string>;
}) {
  const hasNode = computed(() => Boolean(props.getRow().nodes[props.colIdx]));
  const name = computed(() => props.getRow().nodes[props.colIdx]?.name ?? "");
  const displayName = computed(() => maskNodeName(name(), privacyMode(), props.groupNameSet()));
  const nodeType = computed(() => props.getRow().nodes[props.colIdx]?.type ?? "");
  const delay = computed(() => props.getRow().nodes[props.colIdx]?.delay ?? -1);
  const testing = computed(() => Boolean(props.getRow().nodes[props.colIdx]?.testing));
  const isSelected = computed(() => hasNode() && props.getRow().now === name());
  const delayDisplay = computed(() => resolveDelayDisplay(delay(), testing()));

  return (
    <View class="min-w-0 overflow-hidden">
      {hasNode() && (
        <View
          testID={`card-${name()}`}
          role="button"
          onPress={() => {
            const nr = props.getRow();
            const nodeName = name();
            if (!nodeName) return;
            if (nr.selectable || nr.canFix) {
              void selectGroupNode(nr.groupName, nodeName);
            } else {
              void testSingleNodeDelay(nr.groupName, nodeName);
            }
          }}
          class={`w-full min-w-0 overflow-hidden rounded-[10px] p-2.5 border transition-all duration-150 active:scale-[0.98] ${
            isSelected()
              ? "bg-black/[0.06] border-black/[0.22] dark:bg-white/[0.10] dark:border-white/[0.28]"
              : "bg-black/[0.025] hover:bg-black/[0.05] border-black/[0.05] dark:bg-white/[0.04] dark:hover:bg-white/[0.08] dark:border-white/[0.06]"
          }`}
        >
          <View class="flex-row items-center justify-between gap-1.5 min-w-0">
            <Text
              class={`text-[12.5px] flex-1 min-w-0 truncate ${
                isSelected()
                  ? "font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                  : "font-medium text-[#3A3A3C] dark:text-[#D1D1D6]"
              }`}
            >
              {displayName()}
            </Text>
            {isSelected() && (
              <View class="shrink-0">
                <CheckIcon size={12} color={useAccentPalette().icon} />
              </View>
            )}
          </View>

          <View class="flex-row items-center justify-between gap-1.5 mt-1.5 min-w-0">
            <Text class="text-[11px] flex-1 min-w-0 text-[#5C5C62] dark:text-[#8E8E93] truncate">
              {nodeType()}
            </Text>
            <Text
              class={`text-[11px] shrink-0 font-semibold ${delayDisplay().className}`}
              style={TABULAR_NUMS_STYLE}
            >
              {delayDisplay().text}
            </Text>
          </View>
        </View>
      )}
    </View>
  );
}

function GroupNodeRow(props: {
  getRow: () => Extract<GroupVirtualRow, { kind: "nodeRow" }>;
  surfaceCls: () => string;
  groupNameSet: () => ReadonlySet<string>;
}) {
  const isFirstRow = computed(() => props.getRow().isFirstRow);
  const isLastRow = computed(() => props.getRow().isLastRow);

  return (
    <View
      class={`px-4 border-x ${props.surfaceCls()} ${
        isFirstRow()
          ? "pt-3 border-t border-black/[0.05] dark:border-white/[0.06]"
          : "pt-2"
      } ${
        isLastRow()
          ? "pb-3.5 rounded-b-[14px] border-b"
          : ""
      }`}
    >
      <View class="grid grid-cols-3 gap-2 w-full">
        <GroupNodeCard getRow={props.getRow} colIdx={0} groupNameSet={props.groupNameSet} />
        <GroupNodeCard getRow={props.getRow} colIdx={1} groupNameSet={props.groupNameSet} />
        <GroupNodeCard getRow={props.getRow} colIdx={2} groupNameSet={props.groupNameSet} />
      </View>
    </View>
  );
}
