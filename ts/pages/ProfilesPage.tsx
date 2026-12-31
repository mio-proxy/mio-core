import { Clipboard, Picker, Scroll, Text, View, createMotion, effect, openUrl, platform, signal } from "nsh";
import { AlertDialog, Editor, Input, Menu, MenuItem, MenuSeparator, type EditorRef, type EditorSearchResult } from "nsh/base";
import { BackHandler } from "nsh/mobile";
import {
  AppleButton,
  AppleCard,
  AppleIconButton,
  AppleProgressBar,
  AppleSegmented,
  AppleSelect,
  AppleSwitch,
  TABULAR_NUMS_STYLE,
  cardSurfaceClass,
  isDark,
  isFrostedGlass,
} from "../components/AppleUI";
import {
  CheckIcon,
  ChevronDownIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  ChevronUpIcon,
  CopyIcon,
  ExternalLinkIcon,
  EyeIcon,
  FileCodeIcon,
  FolderIcon,
  MoreHorizontalIcon,
  PlusIcon,
  QrCodeIcon,
  RefreshCwIcon,
  SearchIcon,
  TrashIcon,
  XIcon,
} from "../components/Icons";
import { OverridesPanel } from "../components/OverridesPanel";
import { RuleTemplatesPanel } from "../components/RuleTemplatesPanel";
import { RulesProvidersPanel } from "../components/RulesProvidersPanel";
import { DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES } from "../config";
import { formatBytes, formatDateTime } from "../format";
import { DEFAULT_RULE_TEMPLATE_ID } from "../ruleTemplates";
import {
  addToast,
  allRuleTemplates,
  copyProfileAsLocal,
  deleteProfile,
  fetchAndPrepareSubscription,
  getAppBrand,
  getSampleProfileText,
  importProfileFromRawInput,
  inspectAndFormatDraft,
  openProfileInExternalEditor,
  overrides,
  pendingProfilesSegment,
  preferences,
  prepareLocalProfileContent,
  previewRuntimeConfig,
  privacyMode,
  profiles,
  readProfileContent,
  recordProfileSubscriptionMeta,
  saveProfile,
  scanAndroidQrAndImport,
  selectedProfile,
  serviceStatus,
  setProfileOverrides,
  subscriptionMetaMap,
  syncRemoteProfile,
  t,
  updatePreferences,
  validateProfileContent,
} from "../store";
import { useAccentPalette } from "../theme";
import type { ConfigFormat, ConvertRuleMode, OverrideLogLine, ProfileConvertConfig, ProfileItem, ProfileType } from "../types";

function ProfileContentEditor(props: {
  initialContent: string;
  readOnly: boolean;
  language: ConfigFormat;
  busy: () => boolean;
  dark: () => boolean;
  onBack: (latestContent: string | null) => void;
  onValidate: (content: string) => Promise<void>;
  onFormat: (content: string) => Promise<string | null>;
  onSave: (content: string) => Promise<void>;
}) {
  let editorRef: EditorRef | null = null;
  const searchOpen = signal(false);
  const searchQuery = signal("");
  const searchCaseSensitive = signal(false);
  const searchResult = signal<EditorSearchResult>({ count: 0, current: null });
  const highlightActive = signal(true);
  let highlightTimer: ReturnType<typeof setTimeout> | null = null;

  const editorFontSize = () => Math.min(22, Math.max(10, preferences().editorFontSize || 13));
  const editorLineHeight = () => Math.round(editorFontSize() * 1.55);

  const readCurrentValue = async (): Promise<string> => {
    if (!editorRef) return props.initialContent;
    return await editorRef.value();
  };

  const adjustEditorFontSize = (delta: number) => {
    const next = Math.min(22, Math.max(10, editorFontSize() + delta));
    if (next === editorFontSize()) return;
    if (highlightTimer !== null) {
      clearTimeout(highlightTimer);
      highlightTimer = null;
    }
    // nsh-base 0.10.0 resets its syntax highlighter on font change without rescheduling;
    // toggling highlighting off for one frame re-triggers off-thread tokenization cleanly.
    highlightActive.set(false);
    void updatePreferences({ editorFontSize: next });
    highlightTimer = setTimeout(() => {
      highlightTimer = null;
      highlightActive.set(true);
    }, 16);
  };

  const handleBack = async () => {
    if (highlightTimer !== null) {
      clearTimeout(highlightTimer);
      highlightTimer = null;
    }
    if (props.readOnly || !editorRef) {
      props.onBack(null);
      return;
    }
    const dirty = await editorRef.canUndo();
    if (!dirty) {
      props.onBack(null);
      return;
    }
    const current = await editorRef.value();
    props.onBack(current);
  };

  const handleValidateClick = async () => {
    const current = await readCurrentValue();
    await props.onValidate(current);
  };

  const handleFormatClick = async () => {
    const current = await readCurrentValue();
    const formatted = await props.onFormat(current);
    if (formatted !== null) {
      editorRef?.setValue(formatted);
    }
  };

  const handleSaveClick = async () => {
    const current = await readCurrentValue();
    await props.onSave(current);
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
            {props.readOnly ? t("profilesContentTitleView") : t("profilesContentTitleEdit")}
          </Text>
        </View>

        <View class="flex-row items-center gap-2 shrink-0">
          <View class="flex-row items-center gap-1 px-1.5 h-[28px] rounded-[7px] bg-black/[0.04] dark:bg-white/[0.07] border border-black/[0.07] dark:border-white/[0.1]">
            <View
              role="button"
              accessible
              accessibilityLabel="Decrease font size"
              onPress={() => adjustEditorFontSize(-1)}
              class="px-1.5 py-0.5 rounded-[5px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
            >
              <Text class="text-[11.5px] font-semibold text-[#515156] dark:text-[#AEAEB2]">A-</Text>
            </View>
            <Text
              class="text-[11px] font-medium text-[#515156] dark:text-[#98989D] px-0.5"
              style={TABULAR_NUMS_STYLE}
            >
              {editorFontSize()}px
            </Text>
            <View
              role="button"
              accessible
              accessibilityLabel="Increase font size"
              onPress={() => adjustEditorFontSize(1)}
              class="px-1.5 py-0.5 rounded-[5px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
            >
              <Text class="text-[11.5px] font-semibold text-[#515156] dark:text-[#AEAEB2]">A+</Text>
            </View>
          </View>
          <AppleButton
            size="sm"
            variant={searchOpen() ? "primary" : "secondary"}
            label={t("editorFind")}
            icon={<SearchIcon size={12} color={searchOpen() ? "#FFFFFF" : props.dark() ? "#E5E5EA" : "#1D1D1F"} />}
            onPress={() => {
              const next = !searchOpen();
              searchOpen.set(next);
              if (!next) {
                searchResult.set({ count: 0, current: null });
              }
            }}
          />
          <AppleButton
            size="sm"
            variant="secondary"
            disabled={props.busy()}
            label={t("profilesValidate")}
            onPress={() => void handleValidateClick()}
          />
          {!props.readOnly && (
            <>
              <AppleButton
                size="sm"
                variant="secondary"
                label={t("profilesFormat")}
                onPress={() => void handleFormatClick()}
              />
              <AppleButton
                size="md"
                variant="primary"
                disabled={props.busy()}
                label={t("profilesSave")}
                icon={<CheckIcon size={14} color="#FFFFFF" />}
                onPress={() => void handleSaveClick()}
              />
            </>
          )}
        </View>
      </View>

      {searchOpen() && (
        <View class="flex-row items-center gap-2 px-2.5 py-1.5 rounded-[9px] bg-white/86 dark:bg-[#242428]/90 border border-black/[0.08] dark:border-white/[0.10] shrink-0">
          <SearchIcon size={13} color={props.dark() ? "#98989D" : "#515156"} />
          <Input
            value={searchQuery()}
            onChange={({ value }) => {
              searchQuery.set(value);
              if (!value) {
                searchResult.set({ count: 0, current: null });
              }
            }}
            onSubmit={() => editorRef?.run("findNext")}
            placeholder={t("editorFindPlaceholder")}
            class="flex-1 h-[26px] px-2 rounded-[6px] bg-black/[0.04] dark:bg-white/[0.08] text-[12px] text-[#1D1D1F] dark:text-[#F5F5F7]"
          />
          <Text
            class="text-[11px] font-medium text-[#5C5C62] dark:text-[#8E8E93] min-w-[44px] text-center"
            style={TABULAR_NUMS_STYLE}
          >
            {searchQuery()
              ? searchResult().count > 0 && typeof searchResult().current === "number"
                ? `${searchResult().current! + 1}/${searchResult().count}`
                : `0/${searchResult().count}`
              : "0/0"}
          </Text>
          <View
            role="button"
            accessible
            accessibilityLabel={t("editorMatchCase")}
            onPress={() => searchCaseSensitive.update((v) => !v)}
            class={`h-[24px] px-2 rounded-[6px] items-center justify-center border ${
              searchCaseSensitive()
                ? "bg-[#007AFF]/14 border-[#007AFF]/35 dark:bg-[#0A84FF]/22 dark:border-[#0A84FF]/45"
                : "bg-black/[0.03] border-black/[0.07] dark:bg-white/[0.06] dark:border-white/[0.08]"
            }`}
          >
            <Text
              class={`text-[11px] font-semibold ${
                searchCaseSensitive()
                  ? "text-[#0066CC] dark:text-[#64D2FF]"
                  : "text-[#515156] dark:text-[#AEAEB2]"
              }`}
            >
              Aa
            </Text>
          </View>
          <AppleIconButton
            size="xs"
            variant="ghost"
            accessibilityLabel="Prev"
            tooltip="Previous"
            icon={<ChevronUpIcon size={13} color={props.dark() ? "#E5E5EA" : "#1D1D1F"} />}
            disabled={!searchQuery() || searchResult().count === 0}
            onPress={() => editorRef?.run("findPrevious")}
          />
          <AppleIconButton
            size="xs"
            variant="ghost"
            accessibilityLabel="Next"
            tooltip="Next"
            icon={<ChevronDownIcon size={13} color={props.dark() ? "#E5E5EA" : "#1D1D1F"} />}
            disabled={!searchQuery() || searchResult().count === 0}
            onPress={() => editorRef?.run("findNext")}
          />
          <View
            role="button"
            accessible
            accessibilityLabel={t("cancel")}
            onPress={() => {
              searchOpen.set(false);
              searchResult.set({ count: 0, current: null });
            }}
            class="p-1 rounded-[5px] hover:bg-black/[0.06] dark:hover:bg-white/[0.10]"
          >
            <XIcon size={12} color={props.dark() ? "#98989D" : "#515156"} />
          </View>
        </View>
      )}

      <View class="flex-1 min-h-0 rounded-[12px] overflow-hidden border border-black/[0.08] dark:border-white/[0.1] bg-[#FAFAFC]/92 dark:bg-[#1A1A1D]/92 shadow-[0_1px_3px_rgba(0,0,0,0.05)]">
        <Editor
          ref={(r) => {
            editorRef = r;
          }}
          defaultValue={props.initialContent}
          readOnly={props.readOnly}
          language={props.language}
          lineNumbers
          softWrap={false}
          scrollBeyondLastLine={false}
          highlighting={highlightActive()}
          fontSize={editorFontSize()}
          lineHeight={editorLineHeight()}
          accessibilityLabel="Profile config editor"
          search={
            searchOpen() && searchQuery().length > 0
              ? { query: searchQuery(), caseSensitive: searchCaseSensitive() }
              : null
          }
          onSearchChange={({ result }) => searchResult.set(result)}
          onFindWithSelection={({ query }) => {
            searchOpen.set(true);
            if (query) {
              searchQuery.set(query);
            }
          }}
          class="flex-1"
        />
      </View>
    </View>
  );
}

export function ProfilesPage() {
  const brand = getAppBrand();
  const isMobile = !platform.desktop;
  const isYaml = brand.configFormat === "yaml";
  const defaultPlaceholderName = isYaml ? "config.yaml" : "config.json";

  const subTab = signal<"profiles" | "templates" | "overrides" | "liveRules">("profiles");
  effect(() => {
    const req = pendingProfilesSegment();
    if (!req) return;
    queueMicrotask(() => {
      subTab.set(req);
      pendingProfilesSegment.set(null);
    });
  });
  const previewOpen = signal(false);
  const previewError = signal("");
  const previewMeta = signal<{ overrides: number; rules: number }>({ overrides: 0, rules: 0 });
  const previewLogs = signal<OverrideLogLine[]>([]);
  let previewContentText = "";
  const previewBusy = signal(false);

  const openRuntimePreview = async (target?: ProfileItem) => {
    previewBusy.set(true);
    try {
      const res = await previewRuntimeConfig(target ?? editingProfile() ?? selectedProfile());
      previewContentText = res.content;
      previewError.set(res.error ?? "");
      previewMeta.set({ overrides: res.appliedOverrides, rules: res.appliedRules });
      previewLogs.set(res.logs);
      previewOpen.set(true);
    } finally {
      previewBusy.set(false);
    }
  };

  const inspectorOpen = signal(false);
  const contentOpen = signal(false);
  const editingId = signal<string | undefined>(undefined);
  const draftName = signal("");
  const draftType = signal<ProfileType>("local");
  const draftLocalMode = signal<"blank" | "import">("blank");
  const draftPickedFileName = signal("");
  const draftUrl = signal("");
  const draftAutoUpdate = signal(true);
  const draftInterval = signal(String(DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES));
  const draftConvertEnabled = signal(false);
  const draftConvertRuleMode = signal<ConvertRuleMode>("preserve");
  const draftConvertTemplateId = signal(DEFAULT_RULE_TEMPLATE_ID);
  const draftConvertAutoRegion = signal(true);
  const draftConvertFilterInfo = signal(true);
  const pendingRuleProfileId = signal<string | undefined>(undefined);
  const fileDragging = signal(false);

  if (isMobile) {
    BackHandler.on("press", () => {
      if (previewOpen()) {
        previewOpen.set(false);
        return true;
      }
      if (contentOpen()) {
        contentOpen.set(false);
        return true;
      }
      if (inspectorOpen()) {
        inspectorOpen.set(false);
        return true;
      }
      return false;
    });
  }
  const draftUpdatedAt = signal("");
  // Keep profile text non-reactive so draft updates never unmount or re-mount <Editor>.
  let draftContentText = getSampleProfileText();
  const contentLoaded = signal(false);
  const busyAction = signal(false);
  const syncingProfileId = signal<string | null>(null);

  const runSyncProfile = (id: string, onSynced?: () => void) => {
    syncingProfileId.set(id);
    void syncRemoteProfile(id)
      .then(() => {
        onSynced?.();
      })
      .finally(() => {
        if (syncingProfileId() === id) syncingProfileId.set(null);
      });
  };

  const inspectorMotion = createMotion({
    initial: { opacity: 0, translateX: 18 },
  });

  const playInspectorSlide = () => {
    inspectorMotion.opacity.set(0.15);
    inspectorMotion.translateX.set(32);
    setTimeout(() => {
      void inspectorMotion.opacity.timing(1, { duration: 180 });
      void inspectorMotion.translateX.spring(0, { stiffness: 420, damping: 32, mass: 0.85 });
    }, 0);
  };

  const dark = () => isDark();
  const isEditingExisting = () => editingId() !== undefined;
  const editingProfile = (): ProfileItem | undefined => {
    const id = editingId();
    return id ? profiles().find((p) => p.id === id) : undefined;
  };
  const isRemoteEditing = () => isEditingExisting() && draftType() === "remote";

  const closeInspector = () => {
    inspectorOpen.set(false);
    contentOpen.set(false);
  };

  const openCreate = () => {
    const wasOpen = inspectorOpen();
    editingId.set(undefined);
    draftName.set("");
    draftType.set("local");
    draftLocalMode.set("blank");
    draftPickedFileName.set("");
    draftUrl.set("");
    draftAutoUpdate.set(true);
    draftInterval.set(String(DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES));
    draftConvertEnabled.set(false);
    draftConvertRuleMode.set("preserve");
    draftConvertTemplateId.set(DEFAULT_RULE_TEMPLATE_ID);
    draftConvertAutoRegion.set(true);
    draftConvertFilterInfo.set(true);
    draftUpdatedAt.set("");
    draftContentText = getSampleProfileText();
    contentLoaded.set(true);
    contentOpen.set(false);
    inspectorOpen.set(true);
    if (!wasOpen) playInspectorSlide();
  };

  const openEdit = (item: ProfileItem) => {
    const wasOpen = inspectorOpen();
    editingId.set(item.id);
    draftName.set(item.name);
    draftType.set(item.type);
    draftLocalMode.set("blank");
    draftPickedFileName.set("");
    draftUrl.set(item.url ?? "");
    draftAutoUpdate.set(item.autoUpdate ?? true);
    draftInterval.set(String(item.autoUpdateIntervalMinutes ?? DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES));
    draftConvertEnabled.set(item.convertConfig?.enabled ?? false);
    draftConvertRuleMode.set(item.convertConfig?.ruleMode ?? "preserve");
    draftConvertTemplateId.set(item.convertConfig?.templateId ?? DEFAULT_RULE_TEMPLATE_ID);
    draftConvertAutoRegion.set(item.convertConfig?.autoRegionGroups ?? true);
    draftConvertFilterInfo.set(item.convertConfig?.filterInfoNodes ?? true);
    draftUpdatedAt.set(item.updatedAt);
    contentLoaded.set(false);
    contentOpen.set(false);
    inspectorOpen.set(true);
    if (!wasOpen) playInspectorSlide();
  };

  const openContentView = async () => {
    const existing = editingProfile();
    if (existing && !contentLoaded()) {
      busyAction.set(true);
      try {
        draftContentText = await readProfileContent(existing);
        contentLoaded.set(true);
      } catch (err) {
        addToast("error", t("profilesEdit"), err instanceof Error ? err.message : String(err));
        return;
      } finally {
        busyAction.set(false);
      }
    }
    contentOpen.set(true);
  };

  const handleBrowseLocalFile = async () => {
    const picked = await Picker.pickFiles({ multiple: false });
    const first = picked[0];
    if (!first?.file) return;
    try {
      const text = await first.file.text();
      draftContentText = text;
      draftPickedFileName.set(first.name);
      contentLoaded.set(true);
      if (!draftName().trim()) {
        draftName.set(first.name.replace(/\.(json|ya?ml|txt)$/i, ""));
      }
    } catch (err) {
      addToast("error", t("profilesInvalidSyntax"), err instanceof Error ? err.message : String(err));
    }
  };

  const handleFormatContent = async (raw: string): Promise<string | null> => {
    try {
      const formatted = await inspectAndFormatDraft(raw);
      draftContentText = formatted;
      return formatted;
    } catch (err) {
      addToast("error", t("profilesInvalidSyntax"), err instanceof Error ? err.message : String(err));
      return null;
    }
  };

  const handleValidateContent = async (raw: string) => {
    draftContentText = raw;
    busyAction.set(true);
    try {
      const res = await validateProfileContent(raw);
      addToast(res.ok ? "success" : "error", res.ok ? t("profilesValidOk") : t("profilesInvalidSyntax"), res.message);
    } finally {
      busyAction.set(false);
    }
  };

  const parsedInterval = () => {
    const n = Number(draftInterval().trim());
    return Number.isFinite(n) && n >= 1 ? Math.round(n) : DEFAULT_PROFILE_UPDATE_INTERVAL_MINUTES;
  };

  const handleSaveForm = async () => {
    const name = draftName().trim();
    if (!name) {
      addToast("warning", t("profilesInvalidName"));
      return;
    }
    const type = draftType();
    const url = draftUrl().trim();
    if (type === "remote" && !/^https?:\/\//i.test(url)) {
      addToast("warning", t("profilesInvalidUrl"));
      return;
    }
    if (!isEditingExisting() && type === "local" && draftLocalMode() === "import" && !draftPickedFileName()) {
      addToast("warning", t("profilesPickFileFirst"));
      return;
    }

    busyAction.set(true);
    try {
      const showConvert =
        type === "remote" || (!isEditingExisting() && type === "local" && draftLocalMode() === "import");
      const convertConfig: ProfileConvertConfig | undefined = showConvert
        ? {
            enabled: draftConvertEnabled(),
            ruleMode: draftConvertRuleMode(),
            templateId: draftConvertTemplateId(),
            autoRegionGroups: draftConvertAutoRegion(),
            filterInfoNodes: draftConvertFilterInfo(),
          }
        : undefined;
      const prevConvert = editingProfile()?.convertConfig;
      const convertChanged =
        isEditingExisting() &&
        type === "remote" &&
        JSON.stringify(prevConvert ?? null) !== JSON.stringify(convertConfig ?? null);
      let contentToSave: string | undefined;
      let fetchedMeta: Awaited<ReturnType<typeof fetchAndPrepareSubscription>>["userinfo"];
      let convertedSummary: string | undefined;
      if (!isEditingExisting()) {
        if (type === "remote") {
          const fetched = await fetchAndPrepareSubscription(url, {
            useProxy: preferences().useProxyForRemoteUpdates,
            convertConfig,
          });
          contentToSave = fetched.content;
          fetchedMeta = fetched.userinfo;
          convertedSummary = fetched.convertedSummary;
        } else if (draftLocalMode() === "import") {
          const prepared = await prepareLocalProfileContent(draftContentText, convertConfig);
          contentToSave = prepared.content;
          convertedSummary = prepared.convertedSummary;
        } else {
          contentToSave = draftContentText;
        }
      }

      const saved = await saveProfile({
        id: editingId(),
        name,
        type,
        url,
        autoUpdate: draftAutoUpdate(),
        autoUpdateIntervalMinutes: parsedInterval(),
        convertConfig: type === "remote" ? convertConfig : undefined,
        content: contentToSave,
      });
      if (fetchedMeta) {
        await recordProfileSubscriptionMeta(saved.id, fetchedMeta);
      }
      if (convertChanged) {
        await syncRemoteProfile(saved.id);
      } else {
        addToast("success", convertedSummary || t("profilesSavedOk"));
      }
      inspectorOpen.set(false);
    } catch (err) {
      addToast("error", t("profilesSave"), err instanceof Error ? err.message : String(err));
    } finally {
      busyAction.set(false);
    }
  };

  const handleSaveContent = async (rawContent: string) => {
    draftContentText = rawContent;
    const existing = editingProfile();
    const name = draftName().trim() || existing?.name || "Profile";
    if (!existing) {
      try {
        draftContentText = await inspectAndFormatDraft(rawContent);
        contentOpen.set(false);
      } catch (err) {
        addToast("error", t("profilesInvalidSyntax"), err instanceof Error ? err.message : String(err));
      }
      return;
    }

    busyAction.set(true);
    try {
      const formatted = await inspectAndFormatDraft(rawContent);
      draftContentText = formatted;
      const saved = await saveProfile({
        id: existing.id,
        name,
        type: existing.type,
        url: draftUrl().trim(),
        autoUpdate: draftAutoUpdate(),
        autoUpdateIntervalMinutes: parsedInterval(),
        content: formatted,
      });
      draftUpdatedAt.set(saved.updatedAt);
      addToast("success", t("profilesSavedOk"));
      contentOpen.set(false);
    } catch (err) {
      addToast("error", t("profilesInvalidSyntax"), err instanceof Error ? err.message : String(err));
    } finally {
      busyAction.set(false);
    }
  };

  const confirmDelete = async (item: ProfileItem) => {
    const result = await AlertDialog.show({
      title: t("profilesDeleteConfirmTitle"),
      description: t("profilesDeleteConfirmDesc", { name: item.name }),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "delete", label: t("delete"), role: "destructive" },
      ],
    });
    if (result.action === "delete") {
      if (editingId() === item.id) {
        closeInspector();
      }
      await deleteProfile(item.id);
    }
  };

  const renderFormatConversionSection = () => (
    <View class="flex-col gap-2 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
      <View class="flex-row items-center justify-between gap-2">
        <View class="flex-1 min-w-0">
          <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
            {t("convertEnable")}
          </Text>
          <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93]">
            {t("convertEnableDesc")}
          </Text>
        </View>
        <AppleSwitch
          checked={draftConvertEnabled()}
          accessibilityLabel={t("convertEnable")}
          onChange={draftConvertEnabled.set}
        />
      </View>
      {draftConvertEnabled() && (
        <View class="flex-col gap-2 pt-1">
          <AppleSegmented<ConvertRuleMode>
            size="sm"
            value={draftConvertRuleMode()}
            options={[
              { value: "preserve", label: t("convertRulePreserve") },
              { value: "overwrite", label: t("convertRuleOverwrite") },
            ]}
            onChange={draftConvertRuleMode.set}
          />
          <Text class="text-[11px] text-[#5C5C62] dark:text-[#8E8E93]">
            {draftConvertRuleMode() === "preserve"
              ? t("convertRuleHintPreserve")
              : t("convertRuleHintOverwrite")}
          </Text>
          {draftConvertRuleMode() === "overwrite" && (
            <View class="flex-col gap-1">
              <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2]">
                {t("convertSelectTemplate")}
              </Text>
              <AppleSelect
                value={draftConvertTemplateId()}
                items={allRuleTemplates().map((tpl) => ({ value: tpl.id, title: tpl.name }))}
                accessibilityLabel={t("convertSelectTemplate")}
                onChange={draftConvertTemplateId.set}
              />
            </View>
          )}
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2]">{t("convertAutoRegion")}</Text>
            <AppleSwitch
              checked={draftConvertAutoRegion()}
              accessibilityLabel={t("convertAutoRegion")}
              onChange={draftConvertAutoRegion.set}
            />
          </View>
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2]">{t("convertFilterInfo")}</Text>
            <AppleSwitch
              checked={draftConvertFilterInfo()}
              accessibilityLabel={t("convertFilterInfo")}
              onChange={draftConvertFilterInfo.set}
            />
          </View>
        </View>
      )}
    </View>
  );

  const renderInspectorDrawer = () => (
    <View class="absolute inset-0 flex-row justify-end p-3.5">
      <View
        accessible
        accessibilityLabel={t("cancel")}
        onPress={closeInspector}
        class="absolute inset-0 bg-black/[0.14] dark:bg-black/[0.34]"
      />

      <View
        class="relative w-[380px] max-w-[92%] h-full flex-col rounded-[14px] bg-white/96 dark:bg-[#262629]/96 border border-black/[0.08] dark:border-white/[0.12] shadow-[0_12px_36px_rgba(0,0,0,0.18)] dark:shadow-[0_14px_40px_rgba(0,0,0,0.48)]"
        style={inspectorMotion.style}
      >
        <View class="flex-row items-center justify-between gap-2 px-4 pt-3.5 pb-2.5 border-b border-black/[0.06] dark:border-white/[0.08] shrink-0">
          <Text class="text-[14px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
            {isEditingExisting() ? t("profilesEditTitle") : t("profilesNewTitle")}
          </Text>
          <View
            role="button"
            accessible
            accessibilityLabel={t("cancel")}
            onPress={closeInspector}
            class="p-1.5 rounded-[7px] hover:bg-black/[0.06] dark:hover:bg-white/[0.08]"
          >
            <XIcon size={13} color={dark() ? "#98989D" : "#5C5C62"} />
          </View>
        </View>

        <Scroll class="flex-1 min-h-0" contentClass="p-4 flex-col gap-3.5">
          <View class="flex-col gap-1.5">
            <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("profilesName")}</Text>
            <Input
              value={draftName()}
              onChange={({ value }) => draftName.set(value)}
              placeholder={t("profilesNamePlaceholder")}
              class="h-[34px] px-3 rounded-[9px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.06] dark:border-white/[0.09] text-[13px] text-[#1D1D1F] dark:text-[#F5F5F7]"
            />
          </View>

          <View class="flex-col gap-1.5 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
            <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("profilesType")}</Text>
            <AppleSegmented<ProfileType>
              size="sm"
              disabled={isEditingExisting()}
              value={draftType()}
              options={[
                { value: "local", label: t("profilesLocal") },
                { value: "remote", label: t("profilesRemote") },
              ]}
              onChange={draftType.set}
            />
          </View>

          {!isEditingExisting() && draftType() === "local" && (
            <View class="flex-col gap-2.5 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
              <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                {t("profilesCreateMode")}
              </Text>
              <AppleSegmented<"blank" | "import">
                size="sm"
                value={draftLocalMode()}
                options={[
                  { value: "blank", label: t("profilesCreateBlank") },
                  { value: "import", label: t("profilesCreateImport") },
                ]}
                onChange={draftLocalMode.set}
              />

              {draftLocalMode() === "import" ? (
                <View class="flex-col gap-2.5 pt-1">
                  <View class="flex-row items-center gap-2 min-w-0">
                    <View class="flex-1 h-[32px] px-2.5 rounded-[8px] bg-black/[0.03] dark:bg-white/[0.06] border border-black/[0.06] dark:border-white/[0.08] justify-center min-w-0">
                      <Text
                        class={`text-[12px] truncate ${
                          draftPickedFileName()
                            ? "text-[#1D1D1F] dark:text-[#F5F5F7]"
                            : "text-[#6E6E73] dark:text-[#8E8E93]"
                        }`}
                      >
                        {draftPickedFileName() || defaultPlaceholderName}
                      </Text>
                    </View>
                    <AppleButton
                      size="sm"
                      variant="secondary"
                      label={t("profilesBrowseFile")}
                      icon={<FolderIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                      onPress={() => void handleBrowseLocalFile()}
                    />
                  </View>
                  {renderFormatConversionSection()}
                </View>
              ) : (
                <View class="flex-row items-center pt-1">
                  <AppleButton
                    size="sm"
                    variant="secondary"
                    class="w-full"
                    label={t("profilesEditContent")}
                    icon={<FileCodeIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                    onPress={() => void openContentView()}
                  />
                </View>
              )}
            </View>
          )}

          {draftType() === "remote" && (
            <View class="flex-col gap-3 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
              <View class="flex-col gap-1.5">
                <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("profilesUrl")}</Text>
                <Input
                  masked={privacyMode()}
                  value={draftUrl()}
                  onChange={({ value }) => draftUrl.set(value)}
                  placeholder={t("profilesUrlPlaceholder")}
                  class="h-[34px] px-3 rounded-[9px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.06] dark:border-white/[0.09] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                />
              </View>

              <View class="flex-row items-center justify-between gap-2">
                <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                  {t("profilesAutoUpdate")}
                </Text>
                <AppleSwitch
                  checked={draftAutoUpdate()}
                  accessibilityLabel={t("profilesAutoUpdate")}
                  onChange={draftAutoUpdate.set}
                />
              </View>

              <View class="flex-row items-center justify-between gap-2">
                <Text class="text-[12.5px] text-[#515156] dark:text-[#98989D]">
                  {t("profilesUpdateInterval")}
                </Text>
                <Input
                  value={draftInterval()}
                  onChange={({ value }) => draftInterval.set(value)}
                  class="w-[82px] h-[30px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.06] dark:border-white/[0.09] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]"
                  style={TABULAR_NUMS_STYLE}
                />
              </View>

              {isEditingExisting() && Boolean(draftUpdatedAt()) && (
                <View class="flex-row items-center justify-between gap-2">
                  <Text class="text-[12px] text-[#515156] dark:text-[#98989D]">{t("profilesUpdatedAt")}</Text>
                  <Text class="text-[12px] text-[#515156] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                    {formatDateTime(draftUpdatedAt())}
                  </Text>
                </View>
              )}

              {renderFormatConversionSection()}
            </View>
          )}

          {isEditingExisting() && (() => {
            const prof = editingProfile();
            const profileScoped = overrides().filter((o) => o.scope === "profile");
            if (!prof) return null;
            const bound = prof.overrideIds ?? [];
            return (
              <View class="flex-col gap-2 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
                <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">
                  {t("profileBoundOverrides")}
                </Text>
                {profileScoped.length === 0 ? (
                  <Text class="text-[11.5px] text-[#6E6E73] dark:text-[#8E8E93]">
                    {t("profileBoundOverridesEmpty")}
                  </Text>
                ) : (
                  profileScoped.map((ov) => {
                    const checked = bound.includes(ov.id);
                    return (
                      <View class="flex-row items-center justify-between gap-2">
                        <Text class="text-[12px] text-[#1D1D1F] dark:text-[#F5F5F7] truncate flex-1">
                          {ov.name} ({ov.kind === "script" ? "JS" : "Merge"})
                        </Text>
                        <AppleSwitch
                          checked={checked}
                          accessibilityLabel={ov.name}
                          onChange={(next) => {
                            const nextIds = next
                              ? [...bound, ov.id]
                              : bound.filter((id) => id !== ov.id);
                            void setProfileOverrides(prof.id, nextIds);
                          }}
                        />
                      </View>
                    );
                  })
                )}
              </View>
            );
          })()}

          {isEditingExisting() && (
            <View class="flex-col gap-2 pt-2.5 border-t border-black/[0.05] dark:border-white/[0.06]">
              <Text class="text-[12px] font-medium text-[#515156] dark:text-[#98989D]">{t("profilesActions")}</Text>
              <AppleButton
                size="sm"
                variant="secondary"
                class="w-full"
                label={t("profileManageRules")}
                icon={<FileCodeIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => {
                  const id = editingId();
                  if (id) {
                    pendingRuleProfileId.set(id);
                    closeInspector();
                    subTab.set("overrides");
                  }
                }}
              />
              <AppleButton
                size="sm"
                variant="secondary"
                class="w-full"
                disabled={busyAction()}
                label={isRemoteEditing() ? t("profilesViewContent") : t("profilesEditContent")}
                icon={<FileCodeIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => void openContentView()}
              />
              {!isRemoteEditing() && (
                <AppleButton
                  size="sm"
                  variant="secondary"
                  class="w-full"
                  label={t("profilesOpenExternal")}
                  icon={<ExternalLinkIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                  onPress={() => {
                    const prof = editingProfile();
                    if (prof) void openProfileInExternalEditor(prof);
                  }}
                />
              )}
              {isRemoteEditing() && (
                <>
                  <AppleButton
                    size="sm"
                    variant="secondary"
                    class="w-full"
                    label={t("profilesCopyAsLocal")}
                    icon={<CopyIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                    onPress={() => {
                      const prof = editingProfile();
                      if (prof) {
                        void copyProfileAsLocal(prof).then(() => inspectorOpen.set(false));
                      }
                    }}
                  />
                  <AppleButton
                    size="sm"
                    variant="secondary"
                    class="w-full"
                    label={t("profilesUpdateNow")}
                    icon={
                      <View
                        class={
                          editingId() && syncingProfileId() === editingId()
                            ? "animate-spin motion-reduce:animate-none"
                            : ""
                        }
                      >
                        <RefreshCwIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                      </View>
                    }
                    onPress={() => {
                      const prof = editingProfile();
                      if (prof) {
                        runSyncProfile(prof.id, () => {
                          const refreshed = editingProfile();
                          if (refreshed) draftUpdatedAt.set(refreshed.updatedAt);
                        });
                      }
                    }}
                  />
                </>
              )}
            </View>
          )}
        </Scroll>

        <View class="flex-row items-center gap-2 px-4 py-3 border-t border-black/[0.06] dark:border-white/[0.08] shrink-0">
          <AppleButton
            size="sm"
            variant="secondary"
            class="flex-1"
            disabled={busyAction()}
            label={t("cancel")}
            onPress={closeInspector}
          />
          <AppleButton
            size="sm"
            variant="primary"
            class="flex-1"
            disabled={busyAction()}
            label={isEditingExisting() ? t("profilesSave") : t("profilesCreateBtn")}
            icon={<CheckIcon size={13} color="#FFFFFF" />}
            onPress={() => void handleSaveForm()}
          />
        </View>
      </View>
    </View>
  );

  const renderMasterDetail = () => (
    <View class="relative flex-1 flex-col min-h-0 min-w-0">
      <Scroll class="flex-1 min-h-0" contentClass={isMobile ? "px-4 pt-3 flex-col gap-3 pb-6" : "p-3.5 flex-col gap-3 pb-6"}>
        <View class="flex-row items-center justify-between">
          <Text class={`${isMobile ? "text-[15px]" : "text-[13px]"} font-medium text-[#636366] dark:text-[#AEAEB2]`}>
            {t("profilesCountLabel", { count: String(profiles().length) })}
          </Text>
          <AppleButton
            size="md"
            variant="primary"
            label={t("profilesAdd")}
            icon={<PlusIcon size={14} color="#FFFFFF" />}
            onPress={openCreate}
          />
        </View>

        {profiles().length === 0 ? (
          <AppleCard>
            <View class="py-10 items-center justify-center gap-2">
              <FileCodeIcon size={24} color={dark() ? "#98989D" : "#86868B"} />
              <Text class={`${isMobile ? "text-[17px]" : "text-[14px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] mt-1`}>
                {t("profilesEmptyTitle")}
              </Text>
              <Text class={`${isMobile ? "text-[14.5px]" : "text-[12.5px]"} text-[#636366] dark:text-[#AEAEB2] text-center max-w-[360px]`}>
                {t("profilesEmptyDesc")}
              </Text>
            </View>
          </AppleCard>
        ) : (
          profiles().map((item) => {
            const active = () => selectedProfile()?.id === item.id;
            const inspected = () => inspectorOpen() && editingId() === item.id;
            const canDelete = () => !(serviceStatus() === "running" && active());
            const cardStateClass = () =>
              inspected()
                ? isFrostedGlass()
                  ? "border-black/[0.24] dark:border-white/[0.32] bg-white/68 dark:bg-white/[0.15]"
                  : "border-black/[0.22] dark:border-white/[0.28] bg-white/95 dark:bg-[#343438]/90"
                : isFrostedGlass()
                  ? "hover:bg-white/68 hover:border-black/[0.12] dark:hover:bg-white/[0.14] dark:hover:border-white/[0.18]"
                  : "hover:bg-[#F2F2F7]/92 hover:border-black/[0.12] dark:hover:bg-[#36363A]/88 dark:hover:border-white/[0.16]";
            return (
              <View
                class={`${
                  isMobile
                    ? "rounded-[16px] bg-white dark:bg-[#1C1C1E] flex-row items-center overflow-hidden min-w-0"
                    : `rounded-[14px] ${cardSurfaceClass()} overflow-hidden min-w-0 flex-row items-center transition-colors duration-150 ${cardStateClass()}`
                }`}
              >
                <View
                  role="button"
                  accessible
                  accessibilityLabel={item.name}
                  onPress={() => openEdit(item)}
                  class={
                    isMobile
                      ? "flex-1 flex-row items-center gap-3 min-w-0 pl-3.5 pr-2 py-3.5"
                      : "flex-1 flex-row items-center gap-3 min-w-0 pl-4 pr-2 py-3.5"
                  }
                >
                  <View
                    class="w-9 h-9 rounded-[10px] items-center justify-center shrink-0"
                    style={
                      active()
                        ? { backgroundColor: useAccentPalette().softBg }
                        : { backgroundColor: dark() ? "rgba(255,255,255,0.08)" : "rgba(0,0,0,0.05)" }
                    }
                  >
                    <FileCodeIcon
                      size={17}
                      color={active() ? useAccentPalette().icon : dark() ? "#98989D" : "#515156"}
                    />
                  </View>

                  <View class="flex-1 min-w-0 gap-0.5">
                    <View class="flex-row items-center gap-2 min-w-0">
                      <Text class={`${isMobile ? "text-[16.5px]" : "text-[13.5px]"} font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate`}>
                        {item.name}
                      </Text>
                      <View class="px-2 py-0.5 rounded-full bg-black/[0.05] dark:bg-white/[0.08] shrink-0">
                        <Text class={`${isMobile ? "text-[13px]" : "text-[10.5px]"} font-medium text-[#515156] dark:text-[#AEAEB2]`}>
                          {item.type === "remote" ? t("profilesRemote") : t("profilesLocal")}
                        </Text>
                      </View>
                      {active() && (
                        <View class="px-2 py-0.5 rounded-full bg-[#1A7F37]/12 dark:bg-[#30D158]/20 shrink-0">
                          <Text class={`${isMobile ? "text-[13px]" : "text-[10.5px]"} font-semibold text-[#146C2E] dark:text-[#30D158]`}>
                            {t("profilesInUse")}
                          </Text>
                        </View>
                      )}
                    </View>
                    <Text class={`${isMobile ? "text-[13.5px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2] truncate`} style={TABULAR_NUMS_STYLE}>
                      {t("profilesUpdatedAt")} {formatDateTime(item.updatedAt)}
                    </Text>
                    {(() => {
                      const meta = item.type === "remote" ? subscriptionMetaMap()[item.id] : undefined;
                      if (!meta) return null;
                      const used = (meta.upload ?? 0) + (meta.download ?? 0);
                      const total = meta.total ?? 0;
                      const pct = total > 0 ? Math.min(100, Math.round((used / total) * 100)) : 0;
                      const remainText =
                        meta.expire && meta.expire > 0
                          ? (() => {
                              const diffDays = Math.ceil((meta.expire * 1000 - Date.now()) / 86_400_000);
                              return diffDays < 0
                                ? t("subInfoExpired")
                                : t("subInfoRemainDays", { days: String(diffDays) });
                            })()
                          : "";
                      return (
                        <View class="flex-col gap-1 pt-1">
                          {total > 0 && <AppleProgressBar value={pct} accessibilityLabel={item.name} />}
                          <View class="flex-row items-center gap-2 flex-wrap">
                            {total > 0 && (
                              <Text class="text-[11px] text-[#515156] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                                {t("subInfoUsed", { used: formatBytes(used), total: formatBytes(total) })}
                              </Text>
                            )}
                            {Boolean(remainText) && (
                              <Text
                                class={`text-[10.5px] font-medium ${
                                  remainText === t("subInfoExpired")
                                    ? "text-[#C92A22] dark:text-[#FF6961]"
                                    : "text-[#636366] dark:text-[#8E8E93]"
                                }`}
                                style={TABULAR_NUMS_STYLE}
                              >
                                {remainText}
                              </Text>
                            )}
                          </View>
                        </View>
                      );
                    })()}
                  </View>

                  {!isMobile && <ChevronRightIcon size={14} color={dark() ? "#636366" : "#AEAEB2"} />}
                </View>

                {isMobile ? (
                  <View class="flex-row items-center gap-1 pr-2.5 shrink-0">
                    {item.type === "remote" && (
                      <View
                        role="button"
                        accessible
                        accessibilityLabel={t("profilesSync")}
                        onPress={() => runSyncProfile(item.id)}
                        class="w-[36px] h-[36px] rounded-[10px] items-center justify-center active:bg-black/[0.06] dark:active:bg-white/[0.10]"
                      >
                        <View class={syncingProfileId() === item.id ? "animate-spin motion-reduce:animate-none" : ""}>
                          <RefreshCwIcon size={16} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                        </View>
                      </View>
                    )}
                    <Menu
                      placement="bottom"
                      align="end"
                      popupClass="min-w-[164px] p-1.5 rounded-[14px] bg-white/98 dark:bg-[#2C2C2E]/98 shadow-[0_10px_30px_rgba(0,0,0,0.22)]"
                      trigger={
                        <View
                          role="button"
                          accessible
                          accessibilityLabel="More"
                          class="w-[36px] h-[36px] rounded-[10px] items-center justify-center active:bg-black/[0.06] dark:active:bg-white/[0.10]"
                        >
                          <MoreHorizontalIcon size={18} color={dark() ? "#AEAEB2" : "#515156"} />
                        </View>
                      }
                    >
                      <MenuItem class="px-3.5 py-3 rounded-[9px]" onSelect={() => openEdit(item)}>
                        <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("profilesEdit")}</Text>
                      </MenuItem>
                      {item.type === "remote" && (
                        <MenuItem class="px-3.5 py-3 rounded-[9px]" onSelect={() => runSyncProfile(item.id)}>
                          <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("profilesUpdateNow")}</Text>
                        </MenuItem>
                      )}
                      {item.type === "remote" && subscriptionMetaMap()[item.id]?.webPageUrl && (
                        <MenuItem
                          class="px-3.5 py-3 rounded-[9px]"
                          onSelect={() => {
                            const site = subscriptionMetaMap()[item.id]?.webPageUrl;
                            if (site) void openUrl(site);
                          }}
                        >
                          <Text class="text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]">{t("subInfoOpenSite")}</Text>
                        </MenuItem>
                      )}
                      {canDelete() && (
                        <>
                          <MenuSeparator class="my-1 h-[1px] bg-black/[0.08] dark:bg-white/[0.10]" />
                          <MenuItem class="px-3.5 py-3 rounded-[9px]" onSelect={() => void confirmDelete(item)}>
                            <Text class="text-[16px] text-[#D70015] dark:text-[#FF453A]">{t("profilesDelete")}</Text>
                          </MenuItem>
                        </>
                      )}
                    </Menu>
                  </View>
                ) : (
                  <View class="flex-row items-center gap-1.5 pr-4 pl-1 py-3.5 shrink-0">
                    {item.type === "remote" && subscriptionMetaMap()[item.id]?.webPageUrl && (
                      <AppleIconButton
                        size="sm"
                        variant="ghost"
                        accessibilityLabel={t("subInfoOpenSite")}
                        icon={<ExternalLinkIcon size={13} color={dark() ? "#AEAEB2" : "#515156"} />}
                        onPress={() => {
                          const site = subscriptionMetaMap()[item.id]?.webPageUrl;
                          if (site) void openUrl(site);
                        }}
                      />
                    )}
                    {item.type === "remote" && (
                      <AppleIconButton
                        size="sm"
                        variant="secondary"
                        accessibilityLabel={t("profilesSync")}
                        icon={
                          <View class={syncingProfileId() === item.id ? "animate-spin motion-reduce:animate-none" : ""}>
                            <RefreshCwIcon size={13} color={dark() ? "#E5E5EA" : "#1D1D1F"} />
                          </View>
                        }
                        onPress={() => runSyncProfile(item.id)}
                      />
                    )}
                    <AppleIconButton
                      size="sm"
                      variant="destructive"
                      disabled={!canDelete()}
                      accessibilityLabel={t("profilesDelete")}
                      icon={<TrashIcon size={13} color="#FF3B30" />}
                      onPress={() => void confirmDelete(item)}
                    />
                  </View>
                )}
              </View>
            );
          })
        )}
      </Scroll>

      {inspectorOpen() && renderInspectorDrawer()}
    </View>
  );

  const renderRuntimePreview = () => (
    <View class="flex-1 flex-col min-h-0 min-w-0 p-3.5 gap-3">
      <View class="flex-row items-center justify-between gap-3 shrink-0 flex-wrap">
        <View class="flex-row items-center gap-2.5 min-w-0">
          <AppleButton
            size="sm"
            variant="secondary"
            label={t("profilesCancel")}
            icon={<ChevronLeftIcon size={13} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
            onPress={() => previewOpen.set(false)}
          />
          <Text class="text-[15px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
            {t("runtimePreviewTitle")}
          </Text>
          {!previewError() && (
            <View class="px-2 py-0.5 rounded-full bg-black/[0.05] dark:bg-white/[0.08]">
              <Text class="text-[11px] font-medium text-[#515156] dark:text-[#AEAEB2]" style={TABULAR_NUMS_STYLE}>
                {t("runtimePreviewSummary", {
                  overrides: String(previewMeta().overrides),
                  rules: String(previewMeta().rules),
                })}
              </Text>
            </View>
          )}
        </View>
      </View>

      {Boolean(previewError()) && (
        <AppleCard>
          <Text class="text-[12.5px] text-[#C92A22] dark:text-[#FF6961]">{previewError()}</Text>
        </AppleCard>
      )}

      {previewLogs().length > 0 && (
        <View class="rounded-[10px] px-3 py-2 bg-black/[0.03] dark:bg-white/[0.05] border border-black/[0.06] dark:border-white/[0.08] flex-col gap-1 shrink-0 max-h-[120px]">
          <Text class="text-[11px] font-semibold text-[#515156] dark:text-[#98989D]">
            {t("runtimePreviewLogs")}
          </Text>
          <Scroll class="flex-1 min-h-0">
            {previewLogs().map((line) => (
              <Text class="text-[11.5px] font-mono text-[#1D1D1F] dark:text-[#E5E5EA]">
                [{line.level}] [{line.source}] {line.message}
              </Text>
            ))}
          </Scroll>
        </View>
      )}

      {!previewError() && (
        <View class="flex-1 min-h-0 rounded-[12px] overflow-hidden border border-black/[0.08] dark:border-white/[0.1] bg-[#FAFAFC]/92 dark:bg-[#1A1A1D]/92">
          <Editor
            defaultValue={previewContentText}
            readOnly
            language={brand.configFormat}
            lineNumbers
            softWrap={false}
            scrollBeyondLastLine={false}
            fontSize={Math.min(22, Math.max(10, preferences().editorFontSize || 13))}
            lineHeight={Math.round(Math.min(22, Math.max(10, preferences().editorFontSize || 13)) * 1.55)}
            accessibilityLabel={t("runtimePreviewTitle")}
            class="flex-1"
          />
        </View>
      )}
    </View>
  );

  return (
    <View
      class="relative flex-1 flex-col min-h-0 min-w-0"
      onFileDragEnter={() => fileDragging.set(true)}
      onFileDragLeave={() => fileDragging.set(false)}
      onFileDrop={(ev) => {
        fileDragging.set(false);
        const first = ev.files?.[0];
        if (first?.file) {
          void first.file
            .text()
            .then((text) =>
              importProfileFromRawInput(text, {
                preferredName: first.name?.replace(/\.(ya?ml|json|txt)$/i, ""),
              }),
            )
            .catch(() => undefined);
        }
      }}
    >
      {previewOpen() ? (
        renderRuntimePreview()
      ) : contentOpen() ? (
        <ProfileContentEditor
          initialContent={draftContentText}
          readOnly={isRemoteEditing()}
          language={brand.configFormat}
          busy={busyAction}
          dark={dark}
          onBack={(latest) => {
            if (latest !== null) {
              draftContentText = latest;
            }
            contentOpen.set(false);
          }}
          onValidate={handleValidateContent}
          onFormat={handleFormatContent}
          onSave={handleSaveContent}
        />
      ) : (
        <View class="flex-1 flex-col min-h-0 min-w-0">
          <View
            class={
              isMobile
                ? "px-4 pt-1.5 pb-2 flex-col gap-2.5 shrink-0"
                : "px-3.5 pt-2.5 pb-2 border-b border-black/[0.06] dark:border-white/[0.08] flex-row items-center justify-between gap-3 shrink-0 flex-wrap"
            }
          >
            <AppleSegmented<"profiles" | "templates" | "overrides" | "liveRules">
              size="sm"
              class={isMobile ? "w-full" : "w-[410px]"}
              value={subTab()}
              options={[
                { value: "profiles", label: t("profilesSubTabList") },
                { value: "templates", label: t("profilesSubTabTemplates") },
                { value: "overrides", label: t("profilesSubTabOverrides") },
                { value: "liveRules", label: t("profilesTabLiveRules") },
              ]}
              onChange={subTab.set}
            />
            <View class={isMobile ? "flex-row items-center gap-2" : "flex-row items-center gap-2 shrink-0 flex-wrap"}>
              {platform.os === "android" && (
                <AppleButton
                  size="sm"
                  variant="secondary"
                  class={isMobile ? "flex-1" : undefined}
                  label={t("quickImportScanQr")}
                  icon={<QrCodeIcon size={13} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                  onPress={() => void scanAndroidQrAndImport()}
                />
              )}
              <AppleButton
                size="sm"
                variant="secondary"
                class={isMobile ? "flex-1" : undefined}
                label={t("quickImportClipboard")}
                icon={<CopyIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => {
                  void Clipboard.readText()
                    .then((text) => importProfileFromRawInput(text || ""))
                    .catch((err) =>
                      addToast("error", t("quickImportTitle"), err instanceof Error ? err.message : String(err)),
                    );
                }}
              />
              <AppleButton
                size="sm"
                variant="secondary"
                class={isMobile ? "flex-1" : undefined}
                disabled={previewBusy() || !selectedProfile()}
                label={t("profilesPreviewRuntime")}
                icon={<EyeIcon size={13} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => void openRuntimePreview()}
              />
            </View>
          </View>
          {subTab() === "templates" ? (
            <RuleTemplatesPanel />
          ) : subTab() === "overrides" ? (
            <OverridesPanel
              initialRuleProfileId={pendingRuleProfileId()}
              onConsumeInitialRuleProfile={() => pendingRuleProfileId.set(undefined)}
            />
          ) : subTab() === "liveRules" ? (
            <View class={isMobile ? "flex-1 min-h-0 px-3 pt-2 pb-3 flex-col" : "flex-1 min-h-0 p-3.5 flex-col"}>
              <RulesProvidersPanel />
            </View>
          ) : (
            renderMasterDetail()
          )}
        </View>
      )}
      {fileDragging() && (
        <View class="pointer-events-none absolute inset-3 rounded-[14px] border-2 border-dashed border-[#007AFF] bg-[#007AFF]/[0.08] items-center justify-center">
          <Text class="text-[14px] font-semibold text-[#0066CC] dark:text-[#64D2FF]">
            {t("quickImportDropHint")}
          </Text>
        </View>
      )}
    </View>
  );
}
