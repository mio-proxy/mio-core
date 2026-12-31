import { Scroll, Text, View, createMotion, effect, signal } from "nsh";
import { AlertDialog, Editor, Input, type EditorRef } from "nsh/base";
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
  ChevronLeftIcon,
  ChevronUpIcon,
  EditIcon,
  FileCodeIcon,
  PlusIcon,
  RefreshCwIcon,
  ShieldIcon,
  SlidersIcon,
  TrashIcon,
  XIcon,
} from "./Icons";
import {
  addCustomRule,
  addToast,
  deleteCustomRule,
  deleteOverrideItem,
  extractProfileGroupNames,
  fetchRemoteSubscription,
  flushFakeIpCacheAction,
  getAppBrand,
  getDefaultOverrideTemplate,
  moveOverrideItem,
  overrides,
  pendingOpenDns,
  preferences,
  privacyMode,
  profiles,
  readOverrideContent,
  saveOverrideItem,
  selectedProfile,
  setProfileOverrides,
  syncRemoteOverride,
  t,
  toggleCustomRule,
  toggleOverrideItem,
  updateDnsOverride,
} from "../store";
import type {
  CustomRuleMatchType,
  CustomRulePosition,
  DnsOverrideMode,
  OverrideItem,
  OverrideKind,
  OverrideScope,
  OverrideSourceType,
} from "../types";

const FIELD_CLS =
  "h-[32px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]";
const MULTILINE_CLS =
  "w-full min-h-[76px] p-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12px] font-mono text-[#1D1D1F] dark:text-[#F5F5F7]";

function ScopeBadge(props: { kind: "global" | "profile" }) {
  return (
    <View
      class={`px-2 py-0.5 rounded-full shrink-0 ${
        props.kind === "profile"
          ? "bg-[#34C759]/14 dark:bg-[#30D158]/20"
          : "bg-[#007AFF]/14 dark:bg-[#0A84FF]/22"
      }`}
    >
      <Text
        class={`text-[10.5px] font-semibold ${
          props.kind === "profile"
            ? "text-[#1F7A35] dark:text-[#30D158]"
            : "text-[#0066CC] dark:text-[#64D2FF]"
        }`}
      >
        {props.kind === "profile" ? t("overridesBadgeProfile") : t("overridesBadgeGlobal")}
      </Text>
    </View>
  );
}

function OverrideContentEditor(props: {
  title: string;
  initialContent: string;
  language: string;
  busy: () => boolean;
  dark: () => boolean;
  onBack: (latest: string) => void;
  onSave: (content: string) => Promise<void>;
}) {
  let editorRef: EditorRef | null = null;
  const editorFontSize = () => Math.min(22, Math.max(10, preferences().editorFontSize || 13));
  const editorLineHeight = () => Math.round(editorFontSize() * 1.55);

  const handleBack = async () => {
    const latest = editorRef ? await editorRef.value() : props.initialContent;
    props.onBack(latest);
  };

  const handleSave = async () => {
    const latest = editorRef ? await editorRef.value() : props.initialContent;
    await props.onSave(latest);
  };

  return (
    <View class="flex-1 flex-col min-h-0 min-w-0 p-3.5 gap-3">
      <View class="flex-row items-center justify-between gap-3 shrink-0">
        <View class="flex-row items-center gap-2.5 min-w-0">
          <AppleButton
            size="sm"
            variant="secondary"
            label={t("profilesCancel")}
            icon={<ChevronLeftIcon size={13} color={props.dark() ? "#E5E5EA" : "#1D1D1F"} />}
            onPress={() => void handleBack()}
          />
          <Text class="text-[15px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
            {props.title}
          </Text>
        </View>
        <AppleButton
          size="md"
          variant="primary"
          disabled={props.busy()}
          label={t("profilesSave")}
          icon={<CheckIcon size={14} color="#FFFFFF" />}
          onPress={() => void handleSave()}
        />
      </View>

      <View class="flex-1 min-h-0 rounded-[12px] overflow-hidden border border-black/[0.08] dark:border-white/[0.1] bg-[#FAFAFC]/92 dark:bg-[#1A1A1D]/92">
        <Editor
          ref={(r) => {
            editorRef = r;
          }}
          defaultValue={props.initialContent}
          language={props.language}
          lineNumbers
          softWrap={false}
          scrollBeyondLastLine={false}
          fontSize={editorFontSize()}
          lineHeight={editorLineHeight()}
          accessibilityLabel={t("overridesContentTitle")}
          class="flex-1"
        />
      </View>
    </View>
  );
}

export function OverridesPanel(props?: {
  initialRuleProfileId?: string;
  onConsumeInitialRuleProfile?: () => void;
}) {
  const brand = getAppBrand();
  const dark = () => isDark();

  // Unified scope state across Custom Rules, JS/Merge Overrides, and DNS indicator
  const scopeTab = signal<"global" | "profile">("global");
  const ruleProfileId = signal<string>(selectedProfile()?.id ?? profiles()[0]?.id ?? "");
  const profileGroupNames = signal<string[]>([]);
  const ruleMatchType = signal<CustomRuleMatchType>("domain-suffix");
  const ruleValue = signal("");
  const ruleTarget = signal("DIRECT");
  const rulePosition = signal<CustomRulePosition>("prepend");

  effect(() => {
    const incoming = props?.initialRuleProfileId;
    if (incoming) {
      queueMicrotask(() => {
        scopeTab.set("profile");
        ruleProfileId.set(incoming);
        props?.onConsumeInitialRuleProfile?.();
      });
    }
  });

  effect(() => {
    if (pendingOpenDns()) {
      queueMicrotask(() => {
        scopeTab.set("global");
        pendingOpenDns.set(false);
      });
    }
  });

  const activeRuleProfile = () => {
    const list = profiles();
    const id = ruleProfileId();
    return list.find((p) => p.id === id) ?? selectedProfile() ?? list[0];
  };

  effect(() => {
    if (scopeTab() !== "profile") return;
    const target = activeRuleProfile();
    if (!target) {
      profileGroupNames.set([]);
      return;
    }
    if (ruleProfileId() !== target.id) {
      ruleProfileId.set(target.id);
    }
    let cancelled = false;
    void extractProfileGroupNames(target).then((names) => {
      if (!cancelled) profileGroupNames.set(names);
    });
    return () => {
      cancelled = true;
    };
  });

  const activeCustomRules = () =>
    scopeTab() === "profile"
      ? (activeRuleProfile()?.customRules ?? [])
      : (preferences().customRules ?? []);

  const scopedOverrides = () =>
    overrides().filter((item) => item.scope === scopeTab());

  const enabledGlobalOverridesCount = () =>
    overrides().filter((item) => item.scope === "global" && item.enabled).length;

  // DNS draft state (root UI remounts cleanly after backup restore via uiRevision)
  const initialDns = preferences().dnsOverride;
  const dnsDomesticDraft = signal(initialDns.domesticServers.join("\n"));
  const dnsOverseasDraft = signal(initialDns.overseasServers.join("\n"));
  const dnsFilterDraft = signal(initialDns.fakeIpFilter.join("\n"));

  // Override drawer & editor state
  const drawerOpen = signal(false);
  const editorOpen = signal(false);
  const editingId = signal<string | undefined>(undefined);
  const draftName = signal("");
  const draftKind = signal<OverrideKind>("script");
  const draftSource = signal<OverrideSourceType>("local");
  const draftScope = signal<OverrideScope>("global");
  const draftUrl = signal("");
  const draftEnabled = signal(true);
  // Keep code text non-reactive so edits never remount <Editor>
  let draftBodyText = getDefaultOverrideTemplate("script");
  const busyAction = signal(false);
  const syncingId = signal<string | null>(null);

  const drawerMotion = createMotion({ initial: { opacity: 0, translateX: 24 } });
  const slideDrawerIn = () => {
    drawerMotion.opacity.set(0.15);
    drawerMotion.translateX.set(28);
    setTimeout(() => {
      void drawerMotion.opacity.timing(1, { duration: 180 });
      void drawerMotion.translateX.spring(0, { stiffness: 420, damping: 32, mass: 0.85 });
    }, 0);
  };

  const matchTypeItems = () => [
    { value: "domain-suffix", title: t("customRuleTypeSuffix") },
    { value: "domain", title: t("customRuleTypeDomain") },
    { value: "domain-keyword", title: t("customRuleTypeKeyword") },
    { value: "ip-cidr", title: t("customRuleTypeIpCidr") },
    { value: "process-name", title: t("customRuleTypeProcess") },
    { value: "raw", title: t("customRuleTypeRaw") },
  ];

  const targetItems = () => {
    const base = [
      { value: "DIRECT", title: t("customRuleTargetDirect") },
      { value: "PROXY", title: t("customRuleTargetProxy") },
      { value: "REJECT", title: t("customRuleTargetReject") },
    ];
    if (scopeTab() !== "profile") return base;
    for (const g of profileGroupNames()) {
      if (g !== "DIRECT" && g !== "PROXY" && g !== "REJECT") {
        base.push({ value: g, title: g });
      }
    }
    return base;
  };

  const positionItems = () => [
    { value: "prepend", title: t("customRulePosPrepend") },
    { value: "append", title: t("customRulePosAppend") },
  ];

  const handleAddRule = async () => {
    const val = ruleValue().trim();
    if (!val) return;
    const pid = scopeTab() === "profile" ? activeRuleProfile()?.id : undefined;
    await addCustomRule(
      {
        matchType: ruleMatchType(),
        value: val,
        target: ruleTarget(),
        position: rulePosition(),
      },
      pid ? { profileId: pid } : undefined,
    );
    ruleValue.set("");
  };

  const openNewOverride = () => {
    editingId.set(undefined);
    draftName.set("");
    draftKind.set("script");
    draftSource.set("local");
    draftScope.set(scopeTab());
    draftUrl.set("");
    draftEnabled.set(true);
    draftBodyText = getDefaultOverrideTemplate("script");
    drawerOpen.set(true);
    slideDrawerIn();
  };

  const openEditOverride = async (item: OverrideItem) => {
    editingId.set(item.id);
    draftName.set(item.name);
    draftKind.set(item.kind);
    draftSource.set(item.sourceType);
    draftScope.set(item.scope);
    draftUrl.set(item.url ?? "");
    draftEnabled.set(item.enabled);
    draftBodyText = await readOverrideContent(item);
    drawerOpen.set(true);
    slideDrawerIn();
  };

  const openEditOverrideContent = async (item: OverrideItem) => {
    editingId.set(item.id);
    draftName.set(item.name);
    draftKind.set(item.kind);
    draftSource.set(item.sourceType);
    draftScope.set(item.scope);
    draftUrl.set(item.url ?? "");
    draftEnabled.set(item.enabled);
    draftBodyText = await readOverrideContent(item);
    drawerOpen.set(false);
    editorOpen.set(true);
  };

  const handleSaveOverride = async (overrideBody?: string) => {
    const name = draftName().trim() || (draftKind() === "script" ? "Script" : "Merge");
    const url = draftUrl().trim();
    if (draftSource() === "remote" && !/^https?:\/\//i.test(url)) {
      addToast("warning", t("profilesInvalidUrl"));
      return;
    }
    busyAction.set(true);
    const wasEditing = Boolean(editingId());
    try {
      let body = overrideBody ?? draftBodyText;
      if (draftSource() === "remote" && overrideBody === undefined && !editingId()) {
        body = await fetchRemoteSubscription(url);
      }
      const saved = await saveOverrideItem({
        id: editingId(),
        name,
        kind: draftKind(),
        sourceType: draftSource(),
        scope: draftScope(),
        enabled: draftEnabled(),
        url,
        content: body,
      });
      if (!wasEditing && saved.scope === "profile" && scopeTab() === "profile") {
        const prof = activeRuleProfile();
        if (prof) {
          const bound = prof.overrideIds ?? [];
          if (!bound.includes(saved.id)) {
            await setProfileOverrides(prof.id, [...bound, saved.id]);
          }
        }
      }
      draftBodyText = body;
      addToast("success", t("overridesSavedOk"), name);
      editorOpen.set(false);
      drawerOpen.set(false);
    } catch (err) {
      addToast("error", t("overridesEditTitle"), err instanceof Error ? err.message : String(err));
    } finally {
      busyAction.set(false);
    }
  };

  const confirmDeleteOverride = async (item: OverrideItem) => {
    const res = await AlertDialog.show({
      title: t("overridesDeleteConfirmTitle"),
      description: t("overridesDeleteConfirmDesc", { name: item.name }),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "delete", label: t("delete"), role: "destructive" },
      ],
    });
    if (res.action === "delete") {
      await deleteOverrideItem(item.id);
      if (editingId() === item.id) {
        editorOpen.set(false);
        drawerOpen.set(false);
      }
    }
  };

  const splitLines = (raw: string): string[] =>
    raw
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter((s) => s.length > 0);

  const applyCustomDnsServers = async () => {
    await updateDnsOverride({
      mode: "custom",
      domesticServers: splitLines(dnsDomesticDraft()),
      overseasServers: splitLines(dnsOverseasDraft()),
      fakeIpFilter: splitLines(dnsFilterDraft()),
    });
    addToast("success", t("dnsAppliedToast"));
  };

  return (
    <View class="relative flex-1 flex-col min-h-0 min-w-0">
      {editorOpen() ? (
        <OverrideContentEditor
          title={draftName().trim() || t("overridesContentTitle")}
          initialContent={draftBodyText}
          language={draftKind() === "script" ? "javascript" : brand.configFormat}
          busy={busyAction}
          dark={dark}
          onBack={(latest) => {
            draftBodyText = latest;
            editorOpen.set(false);
          }}
          onSave={async (content) => {
            draftBodyText = content;
            await handleSaveOverride(content);
          }}
        />
      ) : (
        <>
          {/* Unified Scope Bar */}
          <View class="px-3.5 py-2.5 border-b border-black/[0.06] dark:border-white/[0.08] bg-black/[0.015] dark:bg-white/[0.02] flex-row items-center justify-between gap-3 shrink-0 flex-wrap">
            <View class="flex-row items-center gap-2.5 flex-wrap">
              <AppleSegmented<"global" | "profile">
                size="sm"
                class="w-[210px]"
                value={scopeTab()}
                options={[
                  { value: "global", label: t("overridesScopeTabGlobal") },
                  { value: "profile", label: t("overridesScopeTabProfile") },
                ]}
                onChange={(next) => {
                  scopeTab.set(next);
                  if (next === "global" && !["DIRECT", "PROXY", "REJECT"].includes(ruleTarget())) {
                    ruleTarget.set("PROXY");
                  }
                }}
              />
              {scopeTab() === "profile" &&
                (profiles().length > 0 ? (
                  <AppleSelect
                    class="w-[210px]"
                    value={activeRuleProfile()?.id ?? ""}
                    items={profiles().map((p) => ({ value: p.id, title: p.name }))}
                    accessibilityLabel={t("customRulesSelectProfile")}
                    onChange={(id) => {
                      ruleProfileId.set(id);
                      if (!["DIRECT", "PROXY", "REJECT"].includes(ruleTarget())) {
                        ruleTarget.set("PROXY");
                      }
                    }}
                  />
                ) : (
                  <Text class="text-[11.5px] text-[#6E6E73] dark:text-[#8E8E93]">
                    {t("overridesNoProfileHint")}
                  </Text>
                ))}
            </View>
            <View class="flex-row items-center gap-2 min-w-0">
              <ScopeBadge kind={scopeTab()} />
              <Text class="text-[11.5px] text-[#515156] dark:text-[#AEAEB2] truncate">
                {scopeTab() === "profile"
                  ? t("overridesScopeBannerProfile", {
                      name: activeRuleProfile()?.name ?? "-",
                    })
                  : t("overridesScopeBannerGlobal")}
              </Text>
            </View>
          </View>

      <Scroll class="flex-1 min-h-0" contentClass="p-3.5 flex-col gap-3 pb-8">
        {/* 1. Custom Rules */}
        <AppleCard
          title={t("customRulesTitle")}
          subtitle={scopeTab() === "profile" ? t("customRulesProfileHint") : t("customRulesGlobalHint")}
          icon={<SlidersIcon size={15} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
          right={<ScopeBadge kind={scopeTab()} />}
        >
          <View class="flex-col gap-3">
            {scopeTab() === "profile" && !activeRuleProfile() && (
              <Text class="text-[12px] text-[#6E6E73] dark:text-[#8E8E93]">
                {t("overridesNoProfileHint")}
              </Text>
            )}
            <View class="flex-row items-center gap-2 flex-wrap">
              <AppleSelect
                class="w-[126px]"
                value={ruleMatchType()}
                items={matchTypeItems()}
                accessibilityLabel={t("customRulesTitle")}
                onChange={(v) => ruleMatchType.set(v as CustomRuleMatchType)}
              />
              <View class={`flex-1 min-w-[180px] h-[32px] px-2.5 rounded-[8px] ${inputSurfaceClass()} justify-center`}>
                <Input
                  value={ruleValue()}
                  onChange={({ value }) => ruleValue.set(value)}
                  onSubmit={() => void handleAddRule()}
                  placeholder={t("customRuleValuePlaceholder")}
                  class="flex-1 text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                />
              </View>
              <AppleSelect
                class="w-[150px]"
                value={ruleTarget()}
                items={targetItems()}
                onChange={(v) => ruleTarget.set(v)}
              />
              <AppleSelect
                class="w-[82px]"
                value={rulePosition()}
                items={positionItems()}
                onChange={(v) => rulePosition.set(v as CustomRulePosition)}
              />
              <AppleButton
                size="sm"
                variant="primary"
                disabled={!ruleValue().trim() || (scopeTab() === "profile" && !activeRuleProfile())}
                label={t("customRuleAddBtn")}
                icon={<PlusIcon size={12} color="#FFFFFF" />}
                onPress={() => void handleAddRule()}
              />
            </View>

            {activeCustomRules().length === 0 ? (
              <Text class="text-[12px] text-[#6E6E73] dark:text-[#8E8E93] py-2">
                {t("customRuleEmpty")}
              </Text>
            ) : (
              <View class="flex-col gap-1.5">
                {activeCustomRules().map((rule) => (
                  <View class="flex-row items-center justify-between gap-2 px-3 py-2 rounded-[10px] bg-black/[0.025] dark:bg-white/[0.04] border border-black/[0.05] dark:border-white/[0.06]">
                    <View class="flex-row items-center gap-2 flex-1 min-w-0">
                      <AppleSwitch
                        checked={rule.enabled}
                        accessibilityLabel={rule.value}
                        onChange={(next) =>
                          void toggleCustomRule(
                            rule.id,
                            next,
                            scopeTab() === "profile" ? activeRuleProfile()?.id : undefined,
                          )
                        }
                      />
                      <View class="px-1.5 py-0.5 rounded-[5px] bg-black/[0.06] dark:bg-white/[0.10] shrink-0">
                        <Text class="text-[10.5px] font-semibold uppercase text-[#3A3A3C] dark:text-[#D1D1D6]">
                          {rule.position === "append" ? t("customRulePosAppend") : t("customRulePosPrepend")}
                        </Text>
                      </View>
                      <Text class="text-[11.5px] font-mono text-[#515156] dark:text-[#AEAEB2] shrink-0">
                        {rule.matchType}
                      </Text>
                      <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate flex-1 min-w-0">
                        {rule.value}
                      </Text>
                      <View
                        class={`px-2 py-0.5 rounded-full shrink-0 ${
                          rule.target === "DIRECT"
                            ? "bg-[#34C759]/14 dark:bg-[#30D158]/20"
                            : rule.target === "REJECT"
                              ? "bg-[#FF3B30]/14 dark:bg-[#FF453A]/20"
                              : "bg-[#007AFF]/14 dark:bg-[#0A84FF]/22"
                        }`}
                      >
                        <Text
                          class={`text-[10.5px] font-semibold ${
                            rule.target === "DIRECT"
                              ? "text-[#248A3D] dark:text-[#30D158]"
                              : rule.target === "REJECT"
                                ? "text-[#C92A22] dark:text-[#FF6961]"
                                : "text-[#0066CC] dark:text-[#64D2FF]"
                          }`}
                        >
                          {rule.target}
                        </Text>
                      </View>
                    </View>

                    <AppleIconButton
                      size="xs"
                      variant="ghost"
                      accessibilityLabel={t("delete")}
                      icon={<TrashIcon size={13} color="#FF3B30" />}
                      onPress={() =>
                        void deleteCustomRule(
                          rule.id,
                          scopeTab() === "profile" ? activeRuleProfile()?.id : undefined,
                        )
                      }
                    />
                  </View>
                ))}
              </View>
            )}
          </View>
        </AppleCard>

        {/* 2. JS Override Scripts & Merge */}
        <AppleCard
          title={t("overridesListTitle")}
          subtitle={
            scopeTab() === "profile"
              ? t("overridesListDescProfile", {
                  count: String(enabledGlobalOverridesCount()),
                })
              : t("overridesListDescGlobal")
          }
          icon={<FileCodeIcon size={15} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
          right={
            <View class="flex-row items-center gap-2">
              <ScopeBadge kind={scopeTab()} />
              <AppleButton
                size="sm"
                variant="primary"
                label={t("overridesAddBtn")}
                icon={<PlusIcon size={12} color="#FFFFFF" />}
                onPress={openNewOverride}
              />
            </View>
          }
        >
          {scopedOverrides().length === 0 ? (
            <Text class="text-[12px] text-[#6E6E73] dark:text-[#8E8E93] py-2">
              {scopeTab() === "profile"
                ? t("overridesEmptyProfile")
                : t("overridesEmptyGlobal")}
            </Text>
          ) : (
            <View class="flex-col gap-2">
              {scopedOverrides().map((item) => {
                const globalIdx = overrides().findIndex((o) => o.id === item.id);
                const isProfileScope = scopeTab() === "profile";
                const prof = activeRuleProfile();
                const isBound = () =>
                  Boolean(prof && (prof.overrideIds ?? []).includes(item.id));
                return (
                  <View class="flex-row items-center justify-between gap-2 px-3 py-2.5 rounded-[10px] bg-black/[0.025] dark:bg-white/[0.04] border border-black/[0.05] dark:border-white/[0.06]">
                    <View class="flex-row items-center gap-2.5 flex-1 min-w-0">
                      <AppleSwitch
                        checked={isProfileScope ? isBound() : item.enabled}
                        disabled={isProfileScope && !prof}
                        accessibilityLabel={item.name}
                        onChange={(next) => {
                          if (!isProfileScope) {
                            void toggleOverrideItem(item.id, next);
                            return;
                          }
                          if (!prof) return;
                          const bound = prof.overrideIds ?? [];
                          const nextIds = next
                            ? Array.from(new Set([...bound, item.id]))
                            : bound.filter((id) => id !== item.id);
                          void setProfileOverrides(prof.id, nextIds);
                          if (next && !item.enabled) {
                            void toggleOverrideItem(item.id, true);
                          }
                        }}
                      />
                      <View class="flex-1 min-w-0 gap-0.5">
                        <View class="flex-row items-center gap-1.5 flex-wrap">
                          <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
                            {item.name}
                          </Text>
                          <View class="px-1.5 py-0.5 rounded-[5px] bg-[#007AFF]/12 dark:bg-[#0A84FF]/20">
                            <Text class="text-[10px] font-semibold text-[#0066CC] dark:text-[#64D2FF]">
                              {item.kind === "script" ? "JS" : "Merge"}
                            </Text>
                          </View>
                          {isProfileScope && (
                            <View
                              class={`px-1.5 py-0.5 rounded-[5px] ${
                                isBound()
                                  ? "bg-[#34C759]/14 dark:bg-[#30D158]/20"
                                  : "bg-black/[0.06] dark:bg-white/[0.10]"
                              }`}
                            >
                              <Text
                                class={`text-[10px] font-medium ${
                                  isBound()
                                    ? "text-[#1F7A35] dark:text-[#30D158]"
                                    : "text-[#515156] dark:text-[#AEAEB2]"
                                }`}
                              >
                                {isBound()
                                  ? t("overridesBoundBadge")
                                  : t("overridesUnboundBadge")}
                              </Text>
                            </View>
                          )}
                          {item.sourceType === "remote" && (
                            <View class="px-1.5 py-0.5 rounded-[5px] bg-[#34C759]/12 dark:bg-[#30D158]/20">
                              <Text class="text-[10px] font-medium text-[#248A3D] dark:text-[#30D158]">
                                {t("overridesSourceRemote")}
                              </Text>
                            </View>
                          )}
                        </View>
                      </View>
                    </View>

                    <View class="flex-row items-center gap-1 shrink-0">
                      <AppleIconButton
                        size="xs"
                        variant="ghost"
                        disabled={globalIdx <= 0}
                        accessibilityLabel={t("overridesMoveUp")}
                        icon={<ChevronUpIcon size={13} color={dark() ? "#AEAEB2" : "#515156"} />}
                        onPress={() => void moveOverrideItem(item.id, "up")}
                      />
                      <AppleIconButton
                        size="xs"
                        variant="ghost"
                        disabled={globalIdx < 0 || globalIdx === overrides().length - 1}
                        accessibilityLabel={t("overridesMoveDown")}
                        icon={<ChevronDownIcon size={13} color={dark() ? "#AEAEB2" : "#515156"} />}
                        onPress={() => void moveOverrideItem(item.id, "down")}
                      />
                      {item.sourceType === "remote" && (
                        <AppleIconButton
                          size="xs"
                          variant="ghost"
                          accessibilityLabel={t("profilesSync")}
                          icon={
                            <View class={syncingId() === item.id ? "animate-spin motion-reduce:animate-none" : ""}>
                              <RefreshCwIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                            </View>
                          }
                          onPress={() => {
                            syncingId.set(item.id);
                            void syncRemoteOverride(item.id)
                              .catch((err) =>
                                addToast("error", t("overridesEditTitle"), err instanceof Error ? err.message : String(err)),
                              )
                              .finally(() => {
                                if (syncingId() === item.id) syncingId.set(null);
                              });
                          }}
                        />
                      )}
                      <AppleIconButton
                        size="xs"
                        variant="ghost"
                        accessibilityLabel={t("overridesEditContent")}
                        tooltip={t("overridesEditContent")}
                        icon={<FileCodeIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                        onPress={() => void openEditOverrideContent(item)}
                      />
                      <AppleIconButton
                        size="xs"
                        variant="ghost"
                        accessibilityLabel={t("overridesEditTitle")}
                        tooltip={t("overridesEditTitle")}
                        icon={<EditIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                        onPress={() => void openEditOverride(item)}
                      />
                      <AppleIconButton
                        size="xs"
                        variant="ghost"
                        accessibilityLabel={t("delete")}
                        icon={<TrashIcon size={13} color="#FF3B30" />}
                        onPress={() => void confirmDeleteOverride(item)}
                      />
                    </View>
                  </View>
                );
              })}
            </View>
          )}
        </AppleCard>

        {/* 3. DNS Optimization & Anti-Leak (Global only) */}
        {scopeTab() === "global" && (
        <AppleCard
          title={t("dnsOverrideTitle")}
          subtitle={t("dnsOverrideDesc")}
          icon={<ShieldIcon size={15} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
          right={
            <View class="flex-row items-center gap-2">
              <AppleButton
                size="sm"
                variant="secondary"
                label={t("dnsFlushFakeIp")}
                onPress={() => void flushFakeIpCacheAction()}
              />
              <ScopeBadge kind="global" />
            </View>
          }
        >
          <View class="flex-col gap-3">
            <AppleSegmented<DnsOverrideMode>
              size="sm"
              class="w-[340px] max-w-full"
              value={preferences().dnsOverride.mode}
              options={[
                { value: "follow", label: t("dnsModeFollow") },
                { value: "anti-leak", label: t("dnsModeAntiLeak") },
                { value: "custom", label: t("dnsModeCustom") },
              ]}
              onChange={(mode) => {
                void updateDnsOverride({ mode });
                addToast("success", t("dnsAppliedToast"));
              }}
            />

            {preferences().dnsOverride.mode !== "follow" && (
              <View class="flex-col gap-2.5 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
                <View class="flex-row items-center justify-between gap-3">
                  <View class="flex-1 min-w-0">
                    <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                      {t("dnsFakeIp")}
                    </Text>
                    <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93]">
                      {t("dnsFakeIpDesc")}
                    </Text>
                  </View>
                  <AppleSwitch
                    checked={preferences().dnsOverride.fakeIp}
                    accessibilityLabel={t("dnsFakeIp")}
                    onChange={(fakeIp) => void updateDnsOverride({ fakeIp })}
                  />
                </View>

                <View class="flex-row items-center justify-between gap-3 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
                  <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                    {t("dnsIpv6")}
                  </Text>
                  <AppleSwitch
                    checked={preferences().dnsOverride.ipv6}
                    accessibilityLabel={t("dnsIpv6")}
                    onChange={(ipv6) => void updateDnsOverride({ ipv6 })}
                  />
                </View>

                <View class="flex-row items-center justify-between gap-3 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
                  <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                    {t("dnsRespectRules")}
                  </Text>
                  <AppleSwitch
                    checked={preferences().dnsOverride.respectRules}
                    accessibilityLabel={t("dnsRespectRules")}
                    onChange={(respectRules) => void updateDnsOverride({ respectRules })}
                  />
                </View>
              </View>
            )}

            {preferences().dnsOverride.mode === "custom" && (
              <View class="flex-col gap-2.5 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
                <View class="flex-col gap-1">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("dnsDomesticServers")}
                  </Text>
                  <Input
                    multiline
                    value={dnsDomesticDraft()}
                    onChange={({ value }) => dnsDomesticDraft.set(value)}
                    class={MULTILINE_CLS}
                  />
                </View>
                <View class="flex-col gap-1">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("dnsOverseasServers")}
                  </Text>
                  <Input
                    multiline
                    value={dnsOverseasDraft()}
                    onChange={({ value }) => dnsOverseasDraft.set(value)}
                    class={MULTILINE_CLS}
                  />
                </View>
                <View class="flex-col gap-1">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                    {t("dnsFakeIpFilter")}
                  </Text>
                  <Input
                    multiline
                    value={dnsFilterDraft()}
                    onChange={({ value }) => dnsFilterDraft.set(value)}
                    class={MULTILINE_CLS}
                  />
                </View>
                <View class="flex-row justify-end">
                  <AppleButton
                    size="sm"
                    variant="primary"
                    label={t("dnsApplyBtn")}
                    onPress={() => void applyCustomDnsServers()}
                  />
                </View>
              </View>
            )}
          </View>
        </AppleCard>
        )}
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
            class="relative w-[380px] max-w-[92%] h-full flex-col rounded-[14px] bg-white/96 dark:bg-[#262629]/96 border border-black/[0.08] dark:border-white/[0.12] shadow-[0_12px_36px_rgba(0,0,0,0.18)]"
            style={drawerMotion.style}
          >
            <View class="flex-row items-center justify-between gap-2 px-4 pt-3.5 pb-2.5 border-b border-black/[0.06] dark:border-white/[0.08] shrink-0">
              <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                {editingId() ? t("overridesEditTitle") : t("overridesNewTitle")}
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

            <Scroll class="flex-1 min-h-0" contentClass="p-4 flex-col gap-3">
              <View class="flex-col gap-1">
                <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("overridesName")}</Text>
                <Input
                  value={draftName()}
                  onChange={({ value }) => draftName.set(value)}
                  placeholder={t("overridesNamePlaceholder")}
                  class={FIELD_CLS}
                />
              </View>

              <View class="flex-col gap-1">
                <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("overridesKind")}</Text>
                <AppleSegmented<OverrideKind>
                  size="sm"
                  value={draftKind()}
                  options={[
                    { value: "script", label: t("overridesKindScript") },
                    { value: "merge", label: t("overridesKindMerge") },
                  ]}
                  onChange={(kind) => {
                    draftKind.set(kind);
                    if (!editingId()) {
                      draftBodyText = getDefaultOverrideTemplate(kind);
                    }
                  }}
                />
              </View>

              <View class="flex-col gap-1">
                <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("overridesSource")}</Text>
                <AppleSegmented<OverrideSourceType>
                  size="sm"
                  value={draftSource()}
                  options={[
                    { value: "local", label: t("overridesSourceLocal") },
                    { value: "remote", label: t("overridesSourceRemote") },
                  ]}
                  onChange={draftSource.set}
                />
              </View>

              <View class="flex-col gap-1">
                <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("overridesScope")}</Text>
                <AppleSegmented<OverrideScope>
                  size="sm"
                  value={draftScope()}
                  options={[
                    { value: "global", label: t("overridesScopeGlobal") },
                    { value: "profile", label: t("overridesScopeProfile") },
                  ]}
                  onChange={draftScope.set}
                />
              </View>

              {draftSource() === "remote" && (
                <View class="flex-col gap-1">
                  <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("overridesUrl")}</Text>
                  <Input
                    masked={privacyMode()}
                    value={draftUrl()}
                    onChange={({ value }) => draftUrl.set(value)}
                    placeholder={t("overridesUrlPlaceholder")}
                    class={FIELD_CLS}
                  />
                </View>
              )}

              <AppleButton
                size="sm"
                variant="secondary"
                class="w-full mt-1"
                label={t("overridesEditContent")}
                icon={<FileCodeIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => editorOpen.set(true)}
              />

              <Text class="text-[11px] text-[#6E6E73] dark:text-[#8E8E93]" style={TABULAR_NUMS_STYLE}>
                {draftKind() === "script"
                  ? "function main(config, profileName) { return config; }"
                  : "prepend-rules / append-rules / deep merge"}
              </Text>
            </Scroll>

            <View class="flex-row items-center gap-2 px-4 py-3 border-t border-black/[0.06] dark:border-white/[0.08] shrink-0">
              <AppleButton
                size="sm"
                variant="secondary"
                class="flex-1"
                disabled={busyAction()}
                label={t("cancel")}
                onPress={() => drawerOpen.set(false)}
              />
              <AppleButton
                size="sm"
                variant="primary"
                class="flex-1"
                disabled={busyAction()}
                label={t("profilesSave")}
                icon={<CheckIcon size={13} color="#FFFFFF" />}
                onPress={() => void handleSaveOverride()}
              />
            </View>
          </View>
        </View>
      )}
        </>
      )}
    </View>
  );
}
