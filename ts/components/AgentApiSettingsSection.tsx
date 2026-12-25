import { Text, View, signal } from "nsh";
import { AlertDialog, Input } from "nsh/base";
import type { SkillTargetStatus } from "../types";
import {
  agentApiStatus,
  copyAgentBaseUrl,
  copyAgentSkillMarkdown,
  installAgentSkillTarget,
  installAgentSkillToCustomDir,
  openAgentSkillDir,
  refreshAgentApiHistory,
  refreshAgentApiStatus,
  setAgentApiEnabled,
  uninstallAgentSkillTarget,
} from "../agentApiBridge";
import { t } from "../store";
import { AgentApiHistoryModal } from "./AgentApiHistoryModal";
import {
  AppleButton,
  AppleCard,
  AppleSwitch,
  TABULAR_NUMS_STYLE,
  inputSurfaceClass,
  isDark,
} from "./AppleUI";
import {
  CheckIcon,
  CopyIcon,
  FileCodeIcon,
  FolderIcon,
  RotateCcwIcon,
  TerminalSquareIcon,
  TrashIcon,
} from "./Icons";

function skillBadge(state: string): { label: string; cls: string } {
  switch (state) {
    case "current":
      return {
        label: t("aiSkillStateCurrent"),
        cls: "bg-[#34C759]/12 text-[#248A3D] dark:bg-[#30D158]/20 dark:text-[#30D158]",
      };
    case "outdated":
      return {
        label: t("aiSkillStateOutdated"),
        cls: "bg-[#FF9500]/14 text-[#B25E00] dark:bg-[#FF9F0A]/20 dark:text-[#FFB340]",
      };
    case "unmanaged":
      return {
        label: t("aiSkillStateUnmanaged"),
        cls: "bg-[#FF3B30]/12 text-[#C92A22] dark:bg-[#FF453A]/20 dark:text-[#FF6961]",
      };
    default:
      return {
        label: t("aiSkillStateMissing"),
        cls: "bg-black/[0.06] text-[#5C5C62] dark:bg-white/[0.10] dark:text-[#98989D]",
      };
  }
}

function targetActionLabel(target: SkillTargetStatus): string {
  if (target.current) return t("aiSkillInstalledBtn");
  if (target.installed && target.managed) return t("aiSkillUpdateBtn");
  return t("aiSkillInstallBtn");
}

export function AgentApiSettingsSection() {
  const historyOpen = signal(false);
  const customOpen = signal(false);
  const customDir = signal("");
  const dark = () => isDark();
  const status = () => agentApiStatus();

  const primaryTarget = (): SkillTargetStatus | null =>
    status().skillTargets.find((item) => item.recommended || item.id === "agents") ??
    status().skillTargets[0] ??
    null;

  const extraTargets = (): SkillTargetStatus[] => {
    const primary = primaryTarget();
    return status().skillTargets.filter((item) => item.id !== primary?.id);
  };

  const confirmUninstall = async (target: SkillTargetStatus) => {
    const res = await AlertDialog.show({
      title: t("aiSkillUninstallTitle"),
      description: t("aiSkillUninstallDesc", { path: target.displayPath }),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "confirm", label: t("aiSkillUninstallBtn"), role: "destructive" },
      ],
    });
    if (res.action === "confirm") {
      uninstallAgentSkillTarget(target.id, target.label);
    }
  };

  return (
    <View class="flex-col gap-3">
      <AppleCard
        title={t("aiApiCardTitle")}
        icon={<TerminalSquareIcon size={15} color={dark() ? "#0A84FF" : "#007AFF"} />}
      >
        <View class="flex-col gap-3">
          <View class="flex-row items-center justify-between gap-4">
            <View class="min-w-0 flex-1 flex-col gap-0.5">
              <Text class="text-[13px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                {t("aiApiEnableTitle")}
              </Text>
              <Text
                style={TABULAR_NUMS_STYLE}
                class="text-[11.5px] text-[#5C5C62] dark:text-[#98989D] truncate"
              >
                {status().running
                  ? t("aiApiRunningDesc", {
                      baseUrl: status().baseUrl,
                      inst: status().instanceId.slice(0, 8),
                    })
                  : t("aiApiStoppedDesc", { range: status().portRange || "—" })}
              </Text>
            </View>
            <AppleSwitch
              checked={status().enabled}
              accessibilityLabel={t("aiApiEnableTitle")}
              onChange={(enabled) => {
                setAgentApiEnabled(enabled);
              }}
            />
          </View>

          {Boolean(status().lastError) && (
            <View class="rounded-[9px] bg-[#FF3B30]/10 border border-[#FF3B30]/25 px-3 py-2">
              <Text class="text-[11.5px] text-[#C92A22] dark:text-[#FF6961]">
                {status().lastError}
              </Text>
            </View>
          )}

          <Text class="text-[11.5px] leading-[17px] text-[#5C5C62] dark:text-[#8E8E93]">
            {t("aiApiHint")}
          </Text>

          <View class="flex-row items-center justify-end gap-2 pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
            <AppleButton
              size="sm"
              variant="secondary"
              label={
                status().historyCount > 0
                  ? t("aiApiHistoryCountBtn", { count: String(status().historyCount) })
                  : t("aiApiHistoryBtn")
              }
              onPress={() => {
                refreshAgentApiHistory();
                historyOpen.set(true);
              }}
            />
            <AppleButton
              size="sm"
              variant="secondary"
              icon={<CopyIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
              label={t("aiApiCopyUrlBtn")}
              onPress={() => {
                void copyAgentBaseUrl();
              }}
            />
          </View>
        </View>
      </AppleCard>

      <AppleCard
        title={t("aiSkillCardTitle")}
        icon={<FileCodeIcon size={15} color={dark() ? "#0A84FF" : "#007AFF"} />}
      >
        <View class="flex-col gap-3">
          <View class="flex-row items-center justify-between gap-2 flex-wrap">
            <Text class="text-[11.5px] text-[#5C5C62] dark:text-[#8E8E93] flex-1 min-w-[200px]">
              {t("aiSkillCardDesc")}
            </Text>
            <View class="flex-row items-center gap-1.5 shrink-0">
              <AppleButton
                size="sm"
                variant="secondary"
                icon={<FolderIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
                label={t("aiSkillCustomBtn")}
                onPress={() => {
                  customOpen.set(!customOpen());
                }}
              />
              <AppleButton
                size="sm"
                variant="secondary"
                icon={<CopyIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
                label={t("aiSkillCopyMdBtn")}
                onPress={() => {
                  void copyAgentSkillMarkdown();
                }}
              />
              <AppleButton
                size="sm"
                variant="secondary"
                icon={<RotateCcwIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
                label={t("aiSkillRedetectBtn")}
                onPress={() => {
                  refreshAgentApiStatus();
                }}
              />
            </View>
          </View>

          {customOpen() && (
            <View class="rounded-[10px] border border-black/[0.08] dark:border-white/[0.10] bg-black/[0.02] dark:bg-white/[0.03] p-2.5 flex-row items-center gap-2">
              <Input
                value={customDir()}
                placeholder={t("aiSkillCustomPlaceholder")}
                class={`flex-1 h-[30px] px-2.5 rounded-[8px] text-[12px] ${inputSurfaceClass()}`}
                onChange={({ value }) => customDir.set(value)}
              />
              <AppleButton
                size="sm"
                variant="primary"
                label={t("aiSkillInstallBtn")}
                disabled={customDir().trim().length === 0}
                onPress={() => {
                  const res = installAgentSkillToCustomDir(customDir().trim());
                  if (res?.ok) {
                    customDir.set("");
                    customOpen.set(false);
                  }
                }}
              />
            </View>
          )}

          {primaryTarget() && (() => {
            const p = primaryTarget()!;
            const badge = skillBadge(p.state);
            return (
              <View class="rounded-[11px] bg-[#007AFF]/[0.05] dark:bg-[#0A84FF]/[0.09] border border-[#007AFF]/22 p-3 flex-row items-center justify-between gap-3 flex-wrap">
                <View class="min-w-[200px] flex-1 flex-col gap-1">
                  <View class="flex-row items-center gap-1.5 flex-wrap">
                    <Text class="text-[13px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]">
                      {p.label}
                    </Text>
                    <View class="px-1.5 py-0.5 rounded-[6px] bg-[#007AFF]/14 dark:bg-[#0A84FF]/24">
                      <Text class="text-[10.5px] font-semibold text-[#0066CC] dark:text-[#64D2FF]">
                        {t("aiSkillRecommended")}
                      </Text>
                    </View>
                    <View class={`px-1.5 py-0.5 rounded-[6px] ${badge.cls}`}>
                      <Text class="text-[10.5px] font-semibold">{badge.label}</Text>
                    </View>
                  </View>
                  <Text
                    style={TABULAR_NUMS_STYLE}
                    class="text-[11px] text-[#5C5C62] dark:text-[#AEAEB2] truncate"
                  >
                    {p.dir}
                  </Text>
                </View>

                <View class="flex-row items-center gap-1.5 shrink-0">
                  <AppleButton
                    size="sm"
                    variant="primary"
                    icon={p.current ? <CheckIcon size={13} color="#FFFFFF" /> : undefined}
                    disabled={p.current}
                    label={targetActionLabel(p)}
                    onPress={() => {
                      installAgentSkillTarget(p.id, p.label);
                    }}
                  />
                  {p.installed && (
                    <AppleButton
                      size="sm"
                      variant="secondary"
                      icon={<FolderIcon size={13} color={dark() ? "#F5F5F7" : "#1D1D1F"} />}
                      label={t("aiSkillOpenDirBtn")}
                      onPress={() => {
                        openAgentSkillDir(p.dir);
                      }}
                    />
                  )}
                  {p.installed && p.managed && (
                    <AppleButton
                      size="sm"
                      variant="destructive"
                      icon={<TrashIcon size={13} color={dark() ? "#FF453A" : "#FF3B30"} />}
                      label={t("aiSkillUninstallBtn")}
                      onPress={() => {
                        void confirmUninstall(p);
                      }}
                    />
                  )}
                </View>
              </View>
            );
          })()}

          {extraTargets().length > 0 && (
            <View class="flex-col gap-1.5 pt-1">
              <Text class="text-[11px] font-medium text-[#5C5C62] dark:text-[#8E8E93]">
                {t("aiSkillOtherClients")}
              </Text>
              {extraTargets().map((target) => {
                const badge = skillBadge(target.state);
                return (
                  <View
                    class="rounded-[11px] border border-black/[0.08] dark:border-white/[0.10] bg-black/[0.015] dark:bg-white/[0.025] px-3 py-2 flex-row items-center justify-between gap-2 flex-wrap"
                  >
                    <View class="min-w-[180px] flex-1 flex-col gap-0.5">
                      <View class="flex-row items-center gap-1.5 flex-wrap">
                        <Text class="text-[12.5px] font-medium text-[#1D1D1F] dark:text-[#F5F5F7]">
                          {target.label}
                        </Text>
                        {target.detected && (
                          <View class="px-1.5 py-0.5 rounded-[5px] bg-[#34C759]/10 dark:bg-[#30D158]/16">
                            <Text class="text-[10px] font-medium text-[#248A3D] dark:text-[#30D158]">
                              {t("aiSkillDetected")}
                            </Text>
                          </View>
                        )}
                        <View class={`px-1.5 py-0.5 rounded-[5px] ${badge.cls}`}>
                          <Text class="text-[10px] font-semibold">{badge.label}</Text>
                        </View>
                      </View>
                      <Text
                        style={TABULAR_NUMS_STYLE}
                        class="text-[10.5px] text-[#5C5C62] dark:text-[#8E8E93] truncate"
                      >
                        {target.displayPath}
                      </Text>
                    </View>

                    <View class="flex-row items-center gap-1.5 shrink-0">
                      <AppleButton
                        size="sm"
                        variant={target.current ? "secondary" : "primary"}
                        disabled={target.current}
                        label={targetActionLabel(target)}
                        onPress={() => {
                          installAgentSkillTarget(target.id, target.label);
                        }}
                      />
                      {target.installed && (
                        <AppleButton
                          size="sm"
                          variant="ghost"
                          icon={<FolderIcon size={13} color={dark() ? "#AEAEB2" : "#5C5C62"} />}
                          accessibilityLabel={t("aiSkillOpenDirBtn")}
                          onPress={() => {
                            openAgentSkillDir(target.dir);
                          }}
                        />
                      )}
                      {target.installed && target.managed && (
                        <AppleButton
                          size="sm"
                          variant="ghost"
                          icon={<TrashIcon size={13} color={dark() ? "#FF6961" : "#FF3B30"} />}
                          accessibilityLabel={t("aiSkillUninstallBtn")}
                          onPress={() => {
                            void confirmUninstall(target);
                          }}
                        />
                      )}
                    </View>
                  </View>
                );
              })}
            </View>
          )}
        </View>
      </AppleCard>

      {historyOpen() && (
        <AgentApiHistoryModal open={true} onClose={() => historyOpen.set(false)} />
      )}
    </View>
  );
}
