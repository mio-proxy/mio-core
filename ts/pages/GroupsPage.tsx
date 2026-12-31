import { List, Text, View, computed, platform, signal } from "nsh";
import { Input, Menu, MenuItem, MenuSeparator } from "nsh/base";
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
  EyeOffIcon,
  LayersIcon,
  MoreHorizontalIcon,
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

function delayTextClass(delay: number, mobile = false): string {
  if (delay < 0) return "text-[#5C5C62] dark:text-[#8E8E93]";
  if (delay === 0) return mobile ? "text-[#D70015] dark:text-[#FF453A]" : "text-[#FF3B30] dark:text-[#FF453A]";
  if (delay < 180) return mobile ? "text-[#1A7F37] dark:text-[#30D158]" : "text-[#248A3D] dark:text-[#30D158]";
  if (delay < 450) return mobile ? "text-[#B54B00] dark:text-[#FF9F0A]" : "text-[#C96400] dark:text-[#FF9F0A]";
  return mobile ? "text-[#D70015] dark:text-[#FF453A]" : "text-[#FF3B30] dark:text-[#FF453A]";
}

export type DelayDisplayState =
  | { kind: "testing"; text: string; className: string }
  | { kind: "latency"; text: string; className: string }
  | { kind: "timeout"; text: string; className: string }
  | { kind: "none"; text: string; className: string };

export function resolveDelayDisplay(delay: number, testing: boolean, mobile = false): DelayDisplayState {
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
      className: delayTextClass(delay, mobile),
    };
  }
  if (delay === 0) {
    return {
      kind: "timeout",
      text: t("timeout"),
      className: mobile ? "text-[#D70015] dark:text-[#FF453A]" : "text-[#FF3B30] dark:text-[#FF453A]",
    };
  }
  return {
    kind: "none",
    text: "—",
    className: "text-[#5C5C62] dark:text-[#8E8E93]",
  };
}

export function filterAvailableNodes(nodes: OutboundNode[], currentNow: string): OutboundNode[] {
  return nodes.filter((n) => n.delay !== 0 || n.name === currentNow);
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
  const isMobile = !platform.desktop;
  const colCount = isMobile ? 2 : 3;
  const query = signal("");
  const sortByDelay = signal(false);
  const hideUnavailable = signal(false);
  const dark = () => isDark();
  let prevGroupRows = new Map<
    string,
    {
      group: OutboundGroup;
      shouldSort: boolean;
      shouldHideUnavailable: boolean;
      isFirst: boolean;
      rows: GroupVirtualRow[];
    }
  >();

  const virtualRows = computed<GroupVirtualRow[]>(() => {
    const q = query().trim().toLowerCase();
    const shouldSort = sortByDelay();
    const shouldHideUnavailable = hideUnavailable();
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
        shouldHideUnavailable: boolean;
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
        prevEntry.shouldHideUnavailable === shouldHideUnavailable &&
        prevEntry.isFirst === isFirst
      ) {
        nextCache.set(baseGroup.name, prevEntry);
        for (const r of prevEntry.rows) out.push(r);
        continue;
      }

      const visibleNodes = shouldHideUnavailable
        ? filterAvailableNodes(baseGroup.nodes, baseGroup.now)
        : baseGroup.nodes;
      const orderedNodes = shouldSort ? sortGroupNodesByDelay(visibleNodes) : visibleNodes;
      const g = orderedNodes === baseGroup.nodes ? baseGroup : { ...baseGroup, nodes: orderedNodes };
      const groupRows: GroupVirtualRow[] = [];
      groupRows.push({ kind: "header", key: `h:${g.name}`, group: g, isFirst });
      if (!g.expanded) {
        if (!isMobile) {
          groupRows.push({ kind: "preview", key: `p:${g.name}`, group: g });
        }
      } else {
        let prevRowsByKey: Map<string, Extract<GroupVirtualRow, { kind: "nodeRow" }>> | null = null;
        if (
          prevEntry &&
          prevEntry.shouldSort === shouldSort &&
          prevEntry.shouldHideUnavailable === shouldHideUnavailable
        ) {
          prevRowsByKey = new Map();
          for (const pr of prevEntry.rows) {
            if (pr.kind === "nodeRow") prevRowsByKey.set(pr.key, pr);
          }
        }
        const totalRows = Math.ceil(g.nodes.length / colCount);
        const canFix = Boolean(g.canFix);
        for (let rIdx = 0; rIdx < totalRows; rIdx++) {
          const slice = g.nodes.slice(rIdx * colCount, rIdx * colCount + colCount);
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
          shouldHideUnavailable,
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
    <View class={isMobile ? "flex-1 flex-col min-h-0 px-4 pt-2 gap-3" : "flex-1 flex-col min-h-0 p-4 gap-3.5"}>
      <View class="flex-row items-center justify-between gap-2 shrink-0">
        <View class={`flex-1 min-w-0 ${isMobile ? "h-[44px] px-3.5 rounded-[12px]" : "h-[34px] px-3 rounded-[9px]"} ${inputSurfaceClass()} flex-row items-center gap-2`}>
          <SearchIcon size={isMobile ? 18 : 14} color={dark() ? "#AEAEB2" : "#5A5A60"} />
          <Input
            value={query()}
            onChange={({ value }) => query.set(value)}
            placeholder={t("groupsSearchPlaceholder")}
            style={isMobile ? { placeholderColor: dark() ? "#AEAEB2" : "#5A5A60" } : undefined}
            class={`flex-1 ${isMobile ? "text-[16px]" : "text-[13px]"} text-[#1D1D1F] dark:text-[#F5F5F7]`}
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

        {isMobile ? (
          <View class="flex-row items-center gap-2 shrink-0">
            <View
              role="button"
              accessible
              accessibilityLabel={t("groupsTestAll")}
              onPress={() => {
                if (serviceStatus() === "running") void testAllGroupNodes();
              }}
              class={`w-[44px] h-[44px] rounded-[12px] items-center justify-center ${
                serviceStatus() === "running"
                  ? "active:opacity-75"
                  : "bg-black/[0.05] dark:bg-[#1C1C1E] opacity-55"
              }`}
              style={serviceStatus() === "running" ? { backgroundColor: useAccentPalette().softBg } : undefined}
            >
              <View class={groups().some((g) => g.testing) ? "animate-pulse motion-reduce:animate-none" : ""}>
                <ZapIcon
                  size={19}
                  color={serviceStatus() === "running" ? useAccentPalette().icon : dark() ? "#636366" : "#8E8E93"}
                />
              </View>
            </View>
            <Menu
              placement="bottom"
              align="end"
              popupClass="min-w-[196px] p-1.5 rounded-[14px] bg-white/98 dark:bg-[#2C2C2E]/98 shadow-[0_10px_30px_rgba(0,0,0,0.22)]"
              trigger={
                <View
                  role="button"
                  accessible
                  accessibilityLabel="More"
                  class="w-[44px] h-[44px] rounded-[12px] bg-[#E5E5EA]/75 dark:bg-[#1C1C1E] items-center justify-center active:opacity-75"
                >
                  <MoreHorizontalIcon size={20} color={dark() ? "#F5F5F7" : "#1D1D1F"} />
                </View>
              }
            >
              <MenuItem
                class="px-3.5 py-3 rounded-[9px]"
                onSelect={() => sortByDelay.update((v) => !v)}
              >
                <View class="flex-row items-center justify-between gap-3 w-full">
                  <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("groupsSortByDelay")}</Text>
                  {sortByDelay() && <CheckIcon size={16} color={useAccentPalette().icon} />}
                </View>
              </MenuItem>
              <MenuItem
                class="px-3.5 py-3 rounded-[9px]"
                onSelect={() => hideUnavailable.update((v) => !v)}
              >
                <View class="flex-row items-center justify-between gap-3 w-full">
                  <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("groupsHideUnavailable")}</Text>
                  {hideUnavailable() && <CheckIcon size={16} color={useAccentPalette().icon} />}
                </View>
              </MenuItem>
              <MenuItem
                class="px-3.5 py-3 rounded-[9px]"
                onSelect={() =>
                  void updatePreferences({ autoDisconnectOnSwitch: !preferences().autoDisconnectOnSwitch })
                }
              >
                <View class="flex-row items-center justify-between gap-3 w-full">
                  <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("groupsAutoDisconnect")}</Text>
                  {preferences().autoDisconnectOnSwitch && <CheckIcon size={16} color={useAccentPalette().icon} />}
                </View>
              </MenuItem>
              <MenuSeparator class="my-1 h-[1px] bg-black/[0.08] dark:bg-white/[0.10]" />
              <MenuItem class="px-3.5 py-3 rounded-[9px]" onSelect={() => setAllGroupsExpanded(true)}>
                <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("groupsExpandAll")}</Text>
              </MenuItem>
              <MenuItem class="px-3.5 py-3 rounded-[9px]" onSelect={() => setAllGroupsExpanded(false)}>
                <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("groupsCollapseAll")}</Text>
              </MenuItem>
            </Menu>
          </View>
        ) : (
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
              active={hideUnavailable()}
              accessibilityLabel={t("groupsHideUnavailable")}
              icon={
                <EyeOffIcon
                  size={15}
                  color={hideUnavailable() ? "#FFFFFF" : dark() ? "#E5E5EA" : "#1D1D1F"}
                />
              }
              onPress={() => hideUnavailable.update((v) => !v)}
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
        )}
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
              <Text class={`${isMobile ? "text-[16px]" : "text-[14px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] mt-1`}>
                {serviceStatus() !== "running" ? t("groupsEmptyStoppedTitle") : t("groupsEmptyTitle")}
              </Text>
              <Text class={`${isMobile ? "text-[14px]" : "text-[12.5px]"} text-[#5C5C62] dark:text-[#98989D] text-center max-w-[380px]`}>
                {serviceStatus() !== "running"
                  ? t(isMobile ? "groupsEmptyStoppedDescMobile" : "groupsEmptyStoppedDesc")
                  : t("groupsEmptyDesc")}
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
                  isMobile={isMobile}
                />
              ) : kind() === "preview" ? (
                <GroupPreviewRow
                  getRow={() => getRow() as Extract<GroupVirtualRow, { kind: "preview" }>}
                  surfaceCls={surfaceCls}
                  isMobile={isMobile}
                />
              ) : (
                <GroupNodeRow
                  getRow={() => getRow() as Extract<GroupVirtualRow, { kind: "nodeRow" }>}
                  surfaceCls={surfaceCls}
                  groupNameSet={groupNameSet}
                  colCount={colCount}
                  isMobile={isMobile}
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
  isMobile: boolean;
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

  const nodeCount = computed(() => props.getRow().group.nodes.length);

  if (props.isMobile) {
    return (
      <View
        class={`${isFirst() ? "" : "mt-3"} px-4 ${
          expanded() ? "pt-3.5 pb-2.5 rounded-t-[16px]" : "py-3.5 rounded-[16px]"
        } bg-white dark:bg-[#1C1C1E] flex-row items-center justify-between gap-2`}
      >
        <View
          role="button"
          accessible
          onPress={() => toggleGroupExpanded(name())}
          class="flex-1 flex-row items-center justify-between gap-2 min-w-0"
        >
          <View class="flex-col min-w-0 flex-1 gap-0.5">
            <Text class="text-[17px] font-semibold text-[#000000] dark:text-[#FFFFFF] truncate">
              {name()}
            </Text>
            <Text class="text-[13.5px] text-[#636366] dark:text-[#AEAEB2] truncate">
              {`${groupType()} · ${nodeCount()}`}
            </Text>
          </View>
          {hasNow() && (
            <Text
              class="text-[14.5px] font-medium max-w-[155px] truncate shrink-0 text-[#636366] dark:text-[#AEAEB2]"
            >
              {nowDisplay()}
            </Text>
          )}
        </View>

        <View class="flex-row items-center gap-1 shrink-0">
          {hasFixed() && (
            <AppleButton
              size="sm"
              variant="secondary"
              label={t("groupsUnfix")}
              onPress={() => void unfixGroupNode(name())}
            />
          )}
          <View
            role="button"
            accessible
            accessibilityLabel={t("groupsTestGroup")}
            onPress={() => void testGroupNodes(name())}
            class="w-[36px] h-[36px] rounded-full items-center justify-center active:bg-black/[0.06] dark:active:bg-white/[0.10]"
          >
            <View class={testing() ? "animate-pulse motion-reduce:animate-none" : ""}>
              <ZapIcon size={17} color={props.dark() ? "#AEAEB2" : "#636366"} />
            </View>
          </View>
          <View
            role="button"
            accessible
            accessibilityLabel={name()}
            onPress={() => toggleGroupExpanded(name())}
            class={`p-1 transition-transform duration-150 motion-reduce:transition-none ${
              expanded() ? "rotate-90" : "rotate-0"
            }`}
          >
            <ChevronRightIcon size={17} color={props.dark() ? "#8E8E93" : "#AEAEB2"} />
          </View>
        </View>
      </View>
    );
  }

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
        <Text class={`${props.isMobile ? "text-[16px]" : "text-[13.5px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate`}>
          {name()}
        </Text>
        <View class="px-2 py-0.5 rounded-full bg-black/[0.05] dark:bg-white/[0.08] shrink-0">
          <Text class={`${props.isMobile ? "text-[12.5px]" : "text-[11px]"} font-medium text-[#515156] dark:text-[#AEAEB2]`}>
            {groupType()}
          </Text>
        </View>
        {hasNow() && (
          <View class="px-2 py-0.5 rounded-full bg-black/[0.065] dark:bg-white/[0.11] max-w-[200px]">
            <Text class={`${props.isMobile ? "text-[12.5px]" : "text-[11px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate`}>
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
  isMobile: boolean;
}) {
  const previewCount = computed(() => props.getRow().group.nodes.length);
  const extraCount = computed(() => Math.max(0, previewCount() - 42));
  const hasExtra = computed(() => extraCount() > 0);
  const previewNodes = computed(() => props.getRow().group.nodes.slice(0, 42));
  const now = computed(() => props.getRow().group.now);

  return (
    <View class={`${props.isMobile ? "px-3" : "px-4"} pb-3.5 pt-1 rounded-b-[14px] border-x border-b ${props.surfaceCls()}`}>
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
  isMobile?: boolean;
}) {
  const hasNode = computed(() => Boolean(props.getRow().nodes[props.colIdx]));
  const name = computed(() => props.getRow().nodes[props.colIdx]?.name ?? "");
  const displayName = computed(() => maskNodeName(name(), privacyMode(), props.groupNameSet()));
  const nodeType = computed(() => props.getRow().nodes[props.colIdx]?.type ?? "");
  const delay = computed(() => props.getRow().nodes[props.colIdx]?.delay ?? -1);
  const testing = computed(() => Boolean(props.getRow().nodes[props.colIdx]?.testing));
  const isSelected = computed(() => hasNode() && props.getRow().now === name());
  const delayDisplay = computed(() => resolveDelayDisplay(delay(), testing(), Boolean(props.isMobile)));

  if (props.isMobile) {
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
            class={`w-full min-w-0 overflow-hidden rounded-[12px] p-3.5 transition-transform duration-100 active:scale-[0.97] ${
              isSelected()
                ? "border-[1.5px]"
                : "bg-[#F2F2F7] dark:bg-[#2C2C2E] border-[1.5px] border-transparent"
            }`}
            style={
              isSelected()
                ? {
                    backgroundColor: useAccentPalette().softBg,
                    borderColor: useAccentPalette().solid,
                  }
                : undefined
            }
          >
            <View class="flex-row items-center justify-between gap-1.5 min-w-0">
              <Text
                class={`text-[15.5px] flex-1 min-w-0 truncate ${
                  isSelected()
                    ? "font-semibold text-[#000000] dark:text-[#FFFFFF]"
                    : "font-medium text-[#1D1D1F] dark:text-[#E5E5EA]"
                }`}
              >
                {displayName()}
              </Text>
              {isSelected() && (
                <View
                  class="w-[19px] h-[19px] rounded-full items-center justify-center shrink-0"
                  style={{ backgroundColor: useAccentPalette().solid }}
                >
                  <CheckIcon size={12} color="#FFFFFF" />
                </View>
              )}
            </View>

            <View class="flex-row items-center justify-between gap-1.5 mt-2 min-w-0">
              <Text class="text-[13px] flex-1 min-w-0 text-[#636366] dark:text-[#AEAEB2] truncate">
                {nodeType()}
              </Text>
              <Text
                class={`text-[13.5px] shrink-0 font-semibold ${delayDisplay().className}`}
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
          class={`w-full min-w-0 overflow-hidden ${props.isMobile ? "rounded-[12px] p-3.5" : "rounded-[10px] p-2.5"} border transition-all duration-150 active:scale-[0.98] ${
            isSelected()
              ? "bg-black/[0.06] border-black/[0.22] dark:bg-white/[0.10] dark:border-white/[0.28]"
              : "bg-black/[0.025] hover:bg-black/[0.05] border-black/[0.05] dark:bg-white/[0.04] dark:hover:bg-white/[0.08] dark:border-white/[0.06]"
          }`}
        >
          <View class="flex-row items-center justify-between gap-1.5 min-w-0">
            <Text
              class={`${props.isMobile ? "text-[14.5px]" : "text-[12.5px]"} flex-1 min-w-0 truncate ${
                isSelected()
                  ? "font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                  : "font-medium text-[#3A3A3C] dark:text-[#D1D1D6]"
              }`}
            >
              {displayName()}
            </Text>
            {isSelected() && (
              <View class="shrink-0">
                <CheckIcon size={props.isMobile ? 15 : 12} color={useAccentPalette().icon} />
              </View>
            )}
          </View>

          <View class="flex-row items-center justify-between gap-1.5 mt-1.5 min-w-0">
            <Text class={`${props.isMobile ? "text-[12.5px]" : "text-[11px]"} flex-1 min-w-0 text-[#5C5C62] dark:text-[#8E8E93] truncate`}>
              {nodeType()}
            </Text>
            <Text
              class={`${props.isMobile ? "text-[13px]" : "text-[11px]"} shrink-0 font-semibold ${delayDisplay().className}`}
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
  colCount: number;
  isMobile: boolean;
}) {
  const isFirstRow = computed(() => props.getRow().isFirstRow);
  const isLastRow = computed(() => props.getRow().isLastRow);

  if (props.isMobile) {
    return (
      <View
        class={`px-3.5 bg-white dark:bg-[#1C1C1E] ${
          isFirstRow() ? "pt-1" : "pt-2.5"
        } ${isLastRow() ? "pb-3.5 rounded-b-[16px]" : ""}`}
      >
        <View class="grid grid-cols-2 gap-2.5 w-full">
          <GroupNodeCard getRow={props.getRow} colIdx={0} groupNameSet={props.groupNameSet} isMobile />
          <GroupNodeCard getRow={props.getRow} colIdx={1} groupNameSet={props.groupNameSet} isMobile />
        </View>
      </View>
    );
  }

  return (
    <View
      class={`${props.isMobile ? "px-3" : "px-4"} border-x ${props.surfaceCls()} ${
        isFirstRow()
          ? "pt-3 border-t border-black/[0.05] dark:border-white/[0.06]"
          : "pt-2"
      } ${
        isLastRow()
          ? "pb-3.5 rounded-b-[14px] border-b"
          : ""
      }`}
    >
      {props.colCount === 2 ? (
        <View class="grid grid-cols-2 gap-2.5 w-full">
          <GroupNodeCard getRow={props.getRow} colIdx={0} groupNameSet={props.groupNameSet} isMobile />
          <GroupNodeCard getRow={props.getRow} colIdx={1} groupNameSet={props.groupNameSet} isMobile />
        </View>
      ) : (
        <View class="grid grid-cols-3 gap-2 w-full">
          <GroupNodeCard getRow={props.getRow} colIdx={0} groupNameSet={props.groupNameSet} />
          <GroupNodeCard getRow={props.getRow} colIdx={1} groupNameSet={props.groupNameSet} />
          <GroupNodeCard getRow={props.getRow} colIdx={2} groupNameSet={props.groupNameSet} />
        </View>
      )}
    </View>
  );
}
