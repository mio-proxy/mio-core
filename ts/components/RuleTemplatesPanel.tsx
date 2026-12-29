import { Scroll, Text, View, createMotion, signal } from "nsh";
import { AlertDialog, Input } from "nsh/base";
import {
  AppleButton,
  AppleCard,
  AppleIconButton,
  AppleSegmented,
  AppleSelect,
  AppleSwitch,
  TABULAR_NUMS_STYLE,
  inputSurfaceClass,
  isDark,
} from "./AppleUI";
import {
  CheckIcon,
  ChevronDownIcon,
  ChevronUpIcon,
  CopyIcon,
  EditIcon,
  EyeIcon,
  FileCodeIcon,
  PlusIcon,
  TrashIcon,
  XIcon,
} from "./Icons";
import {
  addToast,
  allRuleTemplates,
  copyToClipboard,
  deleteCustomRuleTemplate,
  duplicateRuleTemplate,
  getAppBrand,
  saveCustomRuleTemplate,
  t,
} from "../store";
import { findUnusedTemplateGroups } from "../ruleTemplates";
import type {
  CustomRuleItem,
  CustomRuleMatchType,
  CustomRulePosition,
  RuleSetBehavior,
  RuleTemplateGroupItem,
  RuleTemplateItem,
  RuleTemplateSetItem,
} from "../types";

const FIELD_CLS =
  "h-[32px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]";

type DrawerTab = "basic" | "rulesets" | "inline";

export function RuleTemplatesPanel() {
  const brand = getAppBrand();
  const isYaml = brand.configFormat === "yaml";
  const dark = () => isDark();

  const drawerOpen = signal(false);
  const drawerTab = signal<DrawerTab>("basic");
  const readOnly = signal(false);
  const editingId = signal<string | undefined>(undefined);
  const draftName = signal("");
  const draftDesc = signal("");
  const draftPrimaryGroup = signal(t("ruleGroupPrimary"));
  const draftAutoGroup = signal(t("ruleGroupAuto"));
  const draftFinalTarget = signal("PROXY");
  const draftExtraGroups = signal<RuleTemplateGroupItem[]>([]);
  const draftRuleSets = signal<RuleTemplateSetItem[]>([]);
  const draftInlineRules = signal<CustomRuleItem[]>([]);

  const newGroupName = signal("");
  const newIrMatchType = signal<CustomRuleMatchType>("domain-suffix");
  const newIrValue = signal("");
  const newIrTarget = signal("DIRECT");
  const newIrPosition = signal<CustomRulePosition>("prepend");
  const newRsTag = signal("");
  const newRsBehavior = signal<RuleSetBehavior>("classical");
  const newRsUrl = signal("");
  const newRsTarget = signal("PROXY");
  const expandedRuleSetId = signal<string | null>(null);
  const busy = signal(false);

  const drawerMotion = createMotion({ initial: { opacity: 0, translateX: 24 } });
  const slideDrawerIn = () => {
    drawerMotion.opacity.set(0.15);
    drawerMotion.translateX.set(28);
    setTimeout(() => {
      void drawerMotion.opacity.timing(1, { duration: 180 });
      void drawerMotion.translateX.spring(0, { stiffness: 420, damping: 32, mass: 0.85 });
    }, 0);
  };

  const resetAddFields = () => {
    newGroupName.set("");
    newIrMatchType.set("domain-suffix");
    newIrValue.set("");
    newIrTarget.set("DIRECT");
    newIrPosition.set("prepend");
    newRsTag.set("");
    newRsBehavior.set("classical");
    newRsUrl.set("");
    newRsTarget.set("PROXY");
  };

  const openTemplate = (tpl: RuleTemplateItem) => {
    editingId.set(tpl.builtin ? undefined : tpl.id);
    readOnly.set(Boolean(tpl.builtin));
    draftName.set(tpl.name);
    draftDesc.set(tpl.description);
    draftPrimaryGroup.set(tpl.primaryGroupName);
    draftAutoGroup.set(tpl.autoGroupName);
    draftFinalTarget.set(tpl.finalTarget);
    draftExtraGroups.set(tpl.extraGroups.map((g) => ({ ...g })));
    draftRuleSets.set(tpl.ruleSets.map((r) => ({ ...r })));
    draftInlineRules.set((tpl.inlineRules ?? []).map((r) => ({ ...r })));
    expandedRuleSetId.set(null);
    drawerTab.set("basic");
    resetAddFields();
    drawerOpen.set(true);
    slideDrawerIn();
  };

  const openNew = () => {
    editingId.set(undefined);
    readOnly.set(false);
    draftName.set("");
    draftDesc.set("");
    draftPrimaryGroup.set(t("ruleGroupPrimary"));
    draftAutoGroup.set(t("ruleGroupAuto"));
    draftFinalTarget.set("PROXY");
    draftExtraGroups.set([]);
    draftRuleSets.set([]);
    draftInlineRules.set([]);
    expandedRuleSetId.set(null);
    drawerTab.set("basic");
    resetAddFields();
    drawerOpen.set(true);
    slideDrawerIn();
  };

  const handleDuplicate = async (tplId: string) => {
    busy.set(true);
    try {
      const cloned = await duplicateRuleTemplate(tplId);
      if (cloned) {
        addToast("success", t("ruleTemplatesSavedOk"), cloned.name);
        openTemplate(cloned);
      }
    } finally {
      busy.set(false);
    }
  };

  const handleSave = async () => {
    if (readOnly()) {
      drawerOpen.set(false);
      return;
    }
    const unusedGroups = findUnusedTemplateGroups({
      extraGroups: draftExtraGroups(),
      ruleSets: draftRuleSets(),
      inlineRules: draftInlineRules(),
      finalTarget: draftFinalTarget(),
    });
    if (unusedGroups.length > 0) {
      const res = await AlertDialog.show({
        title: t("ruleTemplatesUnusedGroupsTitle"),
        description: t("ruleTemplatesUnusedGroupsDesc", {
          groups: unusedGroups.join("、"),
        }),
        actions: [
          { id: "cancel", label: t("ruleTemplatesUnusedGroupsBack"), role: "cancel" },
          { id: "save", label: t("ruleTemplatesUnusedGroupsSaveAnyway") },
        ],
      });
      if (res.action !== "save") return;
    }
    busy.set(true);
    try {
      const saved = await saveCustomRuleTemplate({
        id: editingId(),
        name: draftName(),
        description: draftDesc(),
        primaryGroupName: draftPrimaryGroup(),
        autoGroupName: draftAutoGroup(),
        extraGroups: draftExtraGroups(),
        ruleSets: draftRuleSets(),
        inlineRules: draftInlineRules(),
        finalTarget: draftFinalTarget(),
      });
      addToast("success", t("ruleTemplatesSavedOk"), saved.name);
      drawerOpen.set(false);
    } finally {
      busy.set(false);
    }
  };

  const confirmDelete = async (tpl: RuleTemplateItem) => {
    const res = await AlertDialog.show({
      title: t("ruleTemplatesDeleteConfirmTitle"),
      description: t("ruleTemplatesDeleteConfirmDesc", { name: tpl.name }),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "delete", label: t("delete"), role: "destructive" },
      ],
    });
    if (res.action === "delete") {
      await deleteCustomRuleTemplate(tpl.id);
      if (editingId() === tpl.id) drawerOpen.set(false);
    }
  };

  const targetChoices = () => {
    const items = [
      { value: "DIRECT", title: t("customRuleTargetDirect") },
      { value: "PROXY", title: t("customRuleTargetProxy") },
      { value: "REJECT", title: t("customRuleTargetReject") },
    ];
    for (const g of draftExtraGroups()) {
      const name = g.name.trim();
      if (name && !items.some((i) => i.value === name)) {
        items.push({ value: name, title: name });
      }
    }
    return items;
  };

  const handleAddGroup = () => {
    const name = newGroupName().trim();
    if (!name) return;
    if (!draftExtraGroups().some((g) => g.name === name)) {
      draftExtraGroups.update((list) => [...list, { name, preferDirect: false }]);
    }
    newGroupName.set("");
  };

  const handleAddInlineRule = () => {
    const value = newIrValue().trim();
    if (!value) return;
    const item: CustomRuleItem = {
      id: `ir-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
      enabled: true,
      matchType: newIrMatchType(),
      value,
      target: newIrTarget().trim() || "PROXY",
      position: newIrPosition(),
    };
    draftInlineRules.update((list) => [...list, item]);
    newIrValue.set("");
  };

  const moveInlineRule = (idx: number, dir: -1 | 1) => {
    const next = idx + dir;
    const list = [...draftInlineRules()];
    if (next < 0 || next >= list.length) return;
    const tmp = list[idx]!;
    list[idx] = list[next]!;
    list[next] = tmp;
    draftInlineRules.set(list);
  };

  const handleAddRuleSet = () => {
    const tag = newRsTag().trim();
    const url = newRsUrl().trim();
    if (!tag || !url) return;
    const item: RuleTemplateSetItem = {
      id: `rs-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
      tag,
      enabled: true,
      behavior: newRsBehavior(),
      clashUrl: isYaml ? url : "",
      singboxUrl: isYaml ? "" : url,
      target: newRsTarget().trim() || "PROXY",
    };
    draftRuleSets.update((list) => [...list, item]);
    newRsTag.set("");
    newRsUrl.set("");
  };

  const updateRuleSet = (id: string, patch: Partial<RuleTemplateSetItem>) => {
    draftRuleSets.update((list) =>
      list.map((item) => (item.id === id ? { ...item, ...patch } : item)),
    );
  };

  const moveRuleSet = (idx: number, dir: -1 | 1) => {
    const next = idx + dir;
    const list = [...draftRuleSets()];
    if (next < 0 || next >= list.length) return;
    const tmp = list[idx]!;
    list[idx] = list[next]!;
    list[next] = tmp;
    draftRuleSets.set(list);
  };

  return (
    <View class="relative flex-1 flex-col min-h-0 min-w-0">
      <Scroll class="flex-1 min-h-0" contentClass="p-3.5 flex-col gap-3 pb-8">
        <AppleCard
          title={t("ruleTemplatesTitle")}
          subtitle={t("ruleTemplatesDesc")}
          icon={<FileCodeIcon size={15} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
          right={
            <AppleButton
              size="sm"
              variant="primary"
              label={t("ruleTemplatesNewBtn")}
              icon={<PlusIcon size={12} color="#FFFFFF" />}
              onPress={openNew}
            />
          }
        >
          <View class="flex-col gap-2">
            {allRuleTemplates().map((tpl) => (
              <View class="rounded-[12px] px-3.5 py-3 bg-black/[0.025] dark:bg-white/[0.04] border border-black/[0.06] dark:border-white/[0.07] flex-row items-center justify-between gap-3">
                <View class="flex-1 min-w-0 gap-1">
                  <View class="flex-row items-center gap-2 flex-wrap">
                    <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                      {tpl.name}
                    </Text>
                    <View
                      class={`px-2 py-0.5 rounded-full shrink-0 ${
                        tpl.builtin
                          ? "bg-[#007AFF]/14 dark:bg-[#0A84FF]/22"
                          : "bg-[#34C759]/14 dark:bg-[#30D158]/20"
                      }`}
                    >
                      <Text
                        class={`text-[10.5px] font-semibold ${
                          tpl.builtin
                            ? "text-[#0066CC] dark:text-[#64D2FF]"
                            : "text-[#1F7A35] dark:text-[#30D158]"
                        }`}
                      >
                        {tpl.builtin ? t("ruleTemplatesBuiltinBadge") : t("ruleTemplatesCustomBadge")}
                      </Text>
                    </View>
                  </View>
                  <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93]">{tpl.description}</Text>
                  <Text class="text-[11px] text-[#515156] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                    {t("ruleTemplatesRulesCount", { count: String(tpl.ruleSets.length) })} ·{" "}
                    {t("ruleTemplatesGroupsCount", { count: String(tpl.extraGroups.length) })}
                    {(tpl.inlineRules?.length ?? 0) > 0
                      ? ` · ${t("ruleTemplatesInlineRulesCount", { count: String(tpl.inlineRules!.length) })}`
                      : ""}
                    {" · "}
                    {t("ruleTemplatesFinalTarget")}: {tpl.finalTarget}
                  </Text>
                </View>

                <View class="flex-row items-center gap-1.5 shrink-0">
                  <AppleButton
                    size="sm"
                    variant="secondary"
                    label={tpl.builtin ? t("ruleTemplatesViewBtn") : t("profilesEdit")}
                    icon={
                      tpl.builtin ? (
                        <EyeIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                      ) : (
                        <EditIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                      )
                    }
                    onPress={() => openTemplate(tpl)}
                  />
                  <AppleIconButton
                    size="sm"
                    variant="secondary"
                    accessibilityLabel={t("ruleTemplatesDuplicateBtn")}
                    tooltip={t("ruleTemplatesDuplicateBtn")}
                    icon={<CopyIcon size={13} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                    onPress={() => void handleDuplicate(tpl.id)}
                  />
                  {!tpl.builtin && (
                    <AppleIconButton
                      size="sm"
                      variant="destructive"
                      accessibilityLabel={t("delete")}
                      icon={<TrashIcon size={13} color="#FF3B30" />}
                      onPress={() => void confirmDelete(tpl)}
                    />
                  )}
                </View>
              </View>
            ))}
          </View>
        </AppleCard>
      </Scroll>

      {drawerOpen() && (
        <View class="absolute inset-0 flex-row justify-end p-3.5">
          <View
            accessible
            accessibilityLabel={t("cancel")}
            onPress={() => drawerOpen.set(false)}
            class="absolute inset-0 bg-black/[0.14] dark:bg-black/[0.34]"
          />
          <View
            class="relative w-[520px] max-w-[94%] h-full flex-col rounded-[14px] bg-white/96 dark:bg-[#262629]/96 border border-black/[0.08] dark:border-white/[0.12] shadow-[0_12px_36px_rgba(0,0,0,0.18)] dark:shadow-[0_14px_40px_rgba(0,0,0,0.48)]"
            style={drawerMotion.style}
          >
            <View class="flex-row items-center justify-between gap-2 px-4 pt-3.5 pb-2.5 border-b border-black/[0.06] dark:border-white/[0.08] shrink-0">
              <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                {readOnly()
                  ? draftName()
                  : editingId()
                    ? t("ruleTemplatesEditTitle")
                    : t("ruleTemplatesNewTitle")}
              </Text>
              <View
                role="button"
                accessible
                accessibilityLabel={t("cancel")}
                onPress={() => drawerOpen.set(false)}
                class="p-1.5 rounded-[7px] hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
              >
                <XIcon size={13} color={dark() ? "#98989D" : "#5C5C62"} />
              </View>
            </View>

            <View class="px-4 py-2.5 border-b border-black/[0.06] dark:border-white/[0.08] shrink-0">
              <AppleSegmented<DrawerTab>
                size="sm"
                class="w-full"
                value={drawerTab()}
                options={[
                  { value: "basic", label: t("ruleTemplatesTabBasic") },
                  {
                    value: "rulesets",
                    label: `${t("ruleTemplatesTabRuleSets")} (${draftRuleSets().length})`,
                  },
                  {
                    value: "inline",
                    label: `${t("ruleTemplatesTabInlineRules")} (${draftInlineRules().length})`,
                  },
                ]}
                onChange={drawerTab.set}
              />
            </View>

            <Scroll class="flex-1 min-h-0" contentClass="p-4 flex-col gap-3.5">
              {readOnly() && (
                <View class="px-3 py-2 rounded-[9px] bg-[#007AFF]/[0.08] dark:bg-[#0A84FF]/[0.14]">
                  <Text class="text-[11.5px] text-[#0066CC] dark:text-[#64D2FF]">
                    {t("ruleTemplatesReadOnlyHint")}
                  </Text>
                </View>
              )}

              {drawerTab() === "basic" && (
                <View class="flex-col gap-3.5">
                  <View class="flex-col gap-1.5">
                    <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                      {t("ruleTemplatesName")}
                    </Text>
                    <Input
                      testID="tpl-name-input"
                      value={draftName()}
                      readonly={readOnly()}
                      onChange={({ value }) => draftName.set(value)}
                      class={FIELD_CLS}
                    />
                  </View>

                  <View class="flex-col gap-1.5">
                    <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                      {t("ruleTemplatesDescription")}
                    </Text>
                    <Input
                      value={draftDesc()}
                      readonly={readOnly()}
                      onChange={({ value }) => draftDesc.set(value)}
                      class={FIELD_CLS}
                    />
                  </View>

                  <View class="flex-col gap-1.5">
                    <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                      {t("ruleTemplatesFinalTarget")}
                    </Text>
                    <AppleSelect
                      disabled={readOnly()}
                      value={draftFinalTarget()}
                      items={targetChoices()}
                      onChange={draftFinalTarget.set}
                    />
                  </View>

                  <View class="flex-col gap-2 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
                    <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                      {t("ruleTemplatesExtraGroups")}
                    </Text>
                    <View class="flex-row items-center gap-1.5 flex-wrap">
                      {draftExtraGroups().map((g) => (
                        <View class="flex-row items-center gap-1 px-2.5 py-1 rounded-full bg-black/[0.05] dark:bg-white/[0.08]">
                          <Text class="text-[11.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                            {g.name}
                          </Text>
                          {!readOnly() && (
                            <View
                              role="button"
                              onPress={() =>
                                draftExtraGroups.update((list) => list.filter((x) => x.name !== g.name))
                              }
                            >
                              <XIcon size={10} color={dark() ? "#98989D" : "#5C5C62"} />
                            </View>
                          )}
                        </View>
                      ))}
                    </View>
                    {!readOnly() && (
                      <View class="flex-row items-center gap-2">
                        <View class={`flex-1 h-[32px] px-2.5 rounded-[8px] ${inputSurfaceClass()} justify-center`}>
                          <Input
                            value={newGroupName()}
                            onChange={({ value }) => newGroupName.set(value)}
                            onSubmit={handleAddGroup}
                            placeholder={t("ruleTemplatesGroupPlaceholder")}
                            class="flex-1 text-[12px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                          />
                        </View>
                        <AppleButton
                          size="sm"
                          variant="secondary"
                          label={t("ruleTemplatesAddGroupBtn")}
                          onPress={handleAddGroup}
                        />
                      </View>
                    )}
                  </View>
                </View>
              )}

              {drawerTab() === "inline" && (
              <View class="flex-col gap-2">
                <View class="flex-col gap-0.5">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("ruleTemplatesInlineRules")}
                  </Text>
                  <Text class="text-[11px] text-[#6E6E73] dark:text-[#8E8E93]">
                    {t("ruleTemplatesInlineRulesHint")}
                  </Text>
                </View>

                {!readOnly() && (
                  <View class="flex-col gap-2 p-2.5 rounded-[10px] bg-black/[0.03] dark:bg-white/[0.05] border border-black/[0.05] dark:border-white/[0.07]">
                    <View class="flex-row items-center gap-2">
                      <AppleSelect
                        class="flex-1"
                        value={newIrMatchType()}
                        items={[
                          { value: "domain-suffix", title: "domain-suffix" },
                          { value: "domain", title: "domain" },
                          { value: "domain-keyword", title: "domain-keyword" },
                          { value: "ip-cidr", title: "ip-cidr" },
                          { value: "process-name", title: "process-name" },
                          { value: "raw", title: "raw" },
                        ]}
                        onChange={(v) => newIrMatchType.set(v as CustomRuleMatchType)}
                      />
                      <AppleSelect
                        class="w-[126px]"
                        value={newIrTarget()}
                        items={targetChoices()}
                        onChange={newIrTarget.set}
                      />
                      <AppleSelect
                        class="w-[100px]"
                        value={newIrPosition()}
                        items={[
                          { value: "prepend", title: t("customRulePosPrepend") },
                          { value: "append", title: t("customRulePosAppend") },
                        ]}
                        onChange={(v) => newIrPosition.set(v as CustomRulePosition)}
                      />
                    </View>
                    <View class="flex-row items-center gap-2">
                      <Input
                        value={newIrValue()}
                        onChange={({ value }) => newIrValue.set(value)}
                        onSubmit={handleAddInlineRule}
                        placeholder={
                          newIrMatchType() === "ip-cidr"
                            ? "e.g. 192.168.0.0/16"
                            : newIrMatchType() === "process-name"
                              ? "e.g. curl"
                              : "e.g. example.com"
                        }
                        class={`flex-1 ${FIELD_CLS}`}
                      />
                      <AppleButton
                        size="sm"
                        variant="primary"
                        disabled={!newIrValue().trim()}
                        label={t("ruleTemplatesAddInlineRule")}
                        onPress={handleAddInlineRule}
                      />
                    </View>
                  </View>
                )}

                {draftInlineRules().length === 0 ? (
                  <Text class="text-[11px] text-[#6E6E73] dark:text-[#8E8E93] px-1">
                    {t("ruleTemplatesInlineRulesEmpty")}
                  </Text>
                ) : (
                  <View class="flex-col gap-1.5">
                    {draftInlineRules().map((ir, idx) => (
                      <View class="px-2.5 py-2 rounded-[9px] bg-black/[0.025] dark:bg-white/[0.04] border border-black/[0.05] dark:border-white/[0.06] flex-row items-center justify-between gap-2">
                        <View class="flex-row items-center gap-2 flex-1 min-w-0">
                          <AppleSwitch
                            checked={ir.enabled}
                            disabled={readOnly()}
                            accessibilityLabel={ir.value}
                            onChange={(next) =>
                              draftInlineRules.update((list) =>
                                list.map((item) => (item.id === ir.id ? { ...item, enabled: next } : item)),
                              )
                            }
                          />
                          <View
                            class={`px-1.5 py-0.5 rounded-[5px] shrink-0 ${
                              ir.position === "append"
                                ? "bg-[#FF9500]/14 dark:bg-[#FF9F0A]/20"
                                : "bg-[#007AFF]/14 dark:bg-[#0A84FF]/22"
                            }`}
                          >
                            <Text
                              class={`text-[10px] font-medium ${
                                ir.position === "append"
                                  ? "text-[#B25E00] dark:text-[#FFD60A]"
                                  : "text-[#0066CC] dark:text-[#64D2FF]"
                              }`}
                            >
                              {ir.position === "append"
                                ? t("customRulePosAppend")
                                : t("customRulePosPrepend")}
                            </Text>
                          </View>
                          <View class="flex-1 min-w-0">
                            <Text class="text-[11.5px] font-mono text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                              {ir.matchType}, {ir.value}
                            </Text>
                          </View>
                          <View class="px-1.5 py-0.5 rounded-[5px] bg-black/[0.06] dark:bg-white/[0.10] shrink-0">
                            <Text class="text-[10px] font-medium text-[#515156] dark:text-[#AEAEB2]">
                              {ir.target}
                            </Text>
                          </View>
                        </View>
                        {!readOnly() && (
                          <View class="flex-row items-center gap-0.5 shrink-0">
                            <AppleIconButton
                              size="xs"
                              variant="ghost"
                              disabled={idx === 0}
                              accessibilityLabel={t("overridesMoveUp")}
                              icon={<ChevronUpIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                              onPress={() => moveInlineRule(idx, -1)}
                            />
                            <AppleIconButton
                              size="xs"
                              variant="ghost"
                              disabled={idx === draftInlineRules().length - 1}
                              accessibilityLabel={t("overridesMoveDown")}
                              icon={<ChevronDownIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                              onPress={() => moveInlineRule(idx, 1)}
                            />
                            <AppleIconButton
                              size="xs"
                              variant="ghost"
                              accessibilityLabel={t("delete")}
                              icon={<TrashIcon size={12} color="#FF3B30" />}
                              onPress={() =>
                                draftInlineRules.update((list) => list.filter((item) => item.id !== ir.id))
                              }
                            />
                          </View>
                        )}
                      </View>
                    ))}
                  </View>
                )}
              </View>
              )}

              {drawerTab() === "rulesets" && (
              <View class="flex-col gap-2">
                <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                  {t("ruleTemplatesRuleSets")}
                </Text>

                {!readOnly() && (
                  <View class="flex-col gap-2 p-2.5 rounded-[10px] bg-black/[0.03] dark:bg-white/[0.05] border border-black/[0.05] dark:border-white/[0.07]">
                    <View class="flex-row items-center gap-2">
                      <Input
                        value={newRsTag()}
                        onChange={({ value }) => newRsTag.set(value)}
                        placeholder="Tag (e.g. OpenAI)"
                        class={`flex-1 ${FIELD_CLS}`}
                      />
                      <AppleSelect
                        class="w-[116px]"
                        value={newRsBehavior()}
                        items={[
                          { value: "classical", title: "classical" },
                          { value: "domain", title: "domain" },
                          { value: "ipcidr", title: "ipcidr" },
                        ]}
                        onChange={(v) => newRsBehavior.set(v as RuleSetBehavior)}
                      />
                      <AppleSelect
                        class="w-[126px]"
                        value={newRsTarget()}
                        items={targetChoices()}
                        onChange={newRsTarget.set}
                      />
                    </View>
                    <View class="flex-row items-center gap-2">
                      <Input
                        value={newRsUrl()}
                        onChange={({ value }) => newRsUrl.set(value)}
                        placeholder={isYaml ? "https://.../*.yaml" : "https://.../*.srs"}
                        class={`flex-1 ${FIELD_CLS}`}
                      />
                      <AppleButton
                        size="sm"
                        variant="primary"
                        disabled={!newRsTag().trim() || !newRsUrl().trim()}
                        label={t("ruleTemplatesAddRuleSet")}
                        onPress={handleAddRuleSet}
                      />
                    </View>
                  </View>
                )}

                <View class="flex-col gap-1.5">
                  {draftRuleSets().map((rs, idx) => {
                    const displayUrl = isYaml
                      ? rs.clashUrl || rs.singboxUrl
                      : rs.singboxUrl || rs.clashUrl;
                    const isExpanded = () => expandedRuleSetId() === rs.id;
                    return (
                      <View class="px-2.5 py-2 rounded-[9px] bg-black/[0.025] dark:bg-white/[0.04] border border-black/[0.05] dark:border-white/[0.06] flex-col gap-1.5">
                        <View class="flex-row items-center justify-between gap-2">
                          <View class="flex-row items-center gap-2 flex-1 min-w-0">
                            <AppleSwitch
                              checked={rs.enabled}
                              disabled={readOnly()}
                              accessibilityLabel={rs.tag}
                              onChange={(next) => updateRuleSet(rs.id, { enabled: next })}
                            />
                            <Text class="text-[12px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                              {rs.tag}
                            </Text>
                            <View class="px-1.5 py-0.5 rounded-[5px] bg-black/[0.06] dark:bg-white/[0.10] shrink-0">
                              <Text class="text-[10px] font-medium text-[#515156] dark:text-[#AEAEB2]">
                                {rs.target}
                              </Text>
                            </View>
                          </View>
                          <View class="flex-row items-center gap-0.5 shrink-0">
                            <AppleIconButton
                              size="xs"
                              variant="ghost"
                              disabled={!displayUrl}
                              accessibilityLabel={t("ruleTemplatesCopyUrl")}
                              tooltip={t("ruleTemplatesCopyUrl")}
                              icon={<CopyIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                              onPress={() => void copyToClipboard(displayUrl)}
                            />
                            <AppleIconButton
                              size="xs"
                              variant="ghost"
                              accessibilityLabel={
                                readOnly()
                                  ? t("ruleTemplatesViewUrl")
                                  : t("ruleTemplatesEditRuleSet")
                              }
                              tooltip={
                                readOnly()
                                  ? t("ruleTemplatesViewUrl")
                                  : t("ruleTemplatesEditRuleSet")
                              }
                              icon={
                                readOnly() ? (
                                  <EyeIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                                ) : (
                                  <EditIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                                )
                              }
                              onPress={() => expandedRuleSetId.set(isExpanded() ? null : rs.id)}
                            />
                            {!readOnly() && (
                              <>
                                <AppleIconButton
                                  size="xs"
                                  variant="ghost"
                                  disabled={idx === 0}
                                  accessibilityLabel={t("overridesMoveUp")}
                                  icon={<ChevronUpIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                                  onPress={() => moveRuleSet(idx, -1)}
                                />
                                <AppleIconButton
                                  size="xs"
                                  variant="ghost"
                                  disabled={idx === draftRuleSets().length - 1}
                                  accessibilityLabel={t("overridesMoveDown")}
                                  icon={<ChevronDownIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                                  onPress={() => moveRuleSet(idx, 1)}
                                />
                                <AppleIconButton
                                  size="xs"
                                  variant="ghost"
                                  accessibilityLabel={t("delete")}
                                  icon={<TrashIcon size={12} color="#FF3B30" />}
                                  onPress={() => {
                                    if (expandedRuleSetId() === rs.id) {
                                      expandedRuleSetId.set(null);
                                    }
                                    draftRuleSets.update((list) =>
                                      list.filter((item) => item.id !== rs.id),
                                    );
                                  }}
                                />
                              </>
                            )}
                          </View>
                        </View>
                        {isExpanded() ? (
                          readOnly() ? (
                            <View class="flex-row items-center gap-2 pt-0.5">
                              <Input
                                value={displayUrl}
                                readonly
                                class={`flex-1 ${FIELD_CLS} font-mono text-[11px]`}
                              />
                              <AppleButton
                                size="sm"
                                variant="secondary"
                                disabled={!displayUrl}
                                label={t("ruleTemplatesCopyUrl")}
                                icon={<CopyIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                                onPress={() => void copyToClipboard(displayUrl)}
                              />
                            </View>
                          ) : (
                            <View class="flex-col gap-2 pt-1 border-t border-black/[0.04] dark:border-white/[0.06]">
                              <View class="flex-row items-center gap-2">
                                <Input
                                  value={rs.tag}
                                  onChange={({ value }) => updateRuleSet(rs.id, { tag: value })}
                                  placeholder="Tag"
                                  class={`flex-1 ${FIELD_CLS}`}
                                />
                                <AppleSelect
                                  class="w-[116px]"
                                  value={rs.behavior}
                                  items={[
                                    { value: "classical", title: "classical" },
                                    { value: "domain", title: "domain" },
                                    { value: "ipcidr", title: "ipcidr" },
                                  ]}
                                  onChange={(v) =>
                                    updateRuleSet(rs.id, { behavior: v as RuleSetBehavior })
                                  }
                                />
                                <AppleSelect
                                  class="w-[126px]"
                                  value={rs.target}
                                  items={targetChoices()}
                                  onChange={(v) => updateRuleSet(rs.id, { target: v })}
                                />
                              </View>
                              <View class="flex-row items-center gap-2">
                                <Input
                                  value={isYaml ? rs.clashUrl : rs.singboxUrl}
                                  onChange={({ value }) =>
                                    updateRuleSet(
                                      rs.id,
                                      isYaml ? { clashUrl: value } : { singboxUrl: value },
                                    )
                                  }
                                  placeholder={isYaml ? "https://.../*.yaml" : "https://.../*.srs"}
                                  class={`flex-1 ${FIELD_CLS} font-mono text-[11.5px]`}
                                />
                                <AppleButton
                                  size="sm"
                                  variant="primary"
                                  label={t("ruleTemplatesDone")}
                                  icon={<CheckIcon size={12} color="#FFFFFF" />}
                                  onPress={() => expandedRuleSetId.set(null)}
                                />
                              </View>
                            </View>
                          )
                        ) : (
                          <Text class="text-[10.5px] font-mono text-[#6E6E73] dark:text-[#8E8E93]">
                            {displayUrl}
                          </Text>
                        )}
                      </View>
                    );
                  })}
                </View>
              </View>
              )}
            </Scroll>

            <View class="flex-row items-center gap-2 px-4 py-3 border-t border-black/[0.06] dark:border-white/[0.08] shrink-0">
              <AppleButton
                size="sm"
                variant="secondary"
                class="flex-1"
                label={t("cancel")}
                onPress={() => drawerOpen.set(false)}
              />
              {readOnly() ? (
                <AppleButton
                  size="sm"
                  variant="primary"
                  class="flex-1"
                  label={t("ruleTemplatesDuplicateBtn")}
                  icon={<CopyIcon size={12} color="#FFFFFF" />}
                  onPress={() => {
                    const current = allRuleTemplates().find((x) => x.name === draftName() && x.builtin);
                    if (current) void handleDuplicate(current.id);
                  }}
                />
              ) : (
                <AppleButton
                  size="sm"
                  variant="primary"
                  class="flex-1"
                  disabled={busy()}
                  label={t("profilesSave")}
                  icon={<CheckIcon size={13} color="#FFFFFF" />}
                  onPress={() => void handleSave()}
                />
              )}
            </View>
          </View>
        </View>
      )}
    </View>
  );
}
