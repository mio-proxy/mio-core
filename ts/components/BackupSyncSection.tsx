import { Text, View, linkedSignal, platform } from "nsh";
import { AlertDialog, Input } from "nsh/base";
import { formatBytes } from "../format";
import {
  backupBusy,
  clearCloudSyncAction,
  cloudSyncConfig,
  exportLocalBackupAction,
  getAppBrand,
  inspectCloudSyncAction,
  pickAndInspectLocalBackupAction,
  cleanupStagedBackupFile,
  preferences,
  privacyMode,
  restoreCloudSyncAction,
  restoreLocalBackupAction,
  saveCloudSyncConfigAction,
  t,
  testCloudSyncAction,
  updatePreferences,
  uploadCloudSyncAction,
} from "../store";
import type { BackupPreview, CloudSyncProviderCode, SaveCloudSyncInput } from "../types";
import { AppleButton, AppleCard, AppleSegmented, AppleSwitch, TABULAR_NUMS_STYLE, isDark } from "./AppleUI";
import { CheckIcon, DownloadIcon, RefreshCwIcon, TrashIcon, UploadIcon } from "./Icons";

const FIELD_CLS =
  "w-full h-[32px] px-2.5 rounded-[8px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[12.5px] text-[#1D1D1F] dark:text-[#F5F5F7]";
const MOBILE_FIELD_CLS =
  "w-full h-[46px] px-3.5 rounded-[11px] bg-black/[0.04] dark:bg-white/[0.08] border border-black/[0.08] dark:border-white/[0.1] text-[16px] text-[#1D1D1F] dark:text-[#F5F5F7]";

export function BackupSyncSection() {
  const brand = getAppBrand();
  const isMobile = !platform.desktop;
  const fieldCls = isMobile ? MOBILE_FIELD_CLS : FIELD_CLS;
  const dark = isDark;
  const busy = backupBusy;
  const activeProvider = () => preferences().cloudSyncProvider;

  const webdavServerUrl = linkedSignal(() => cloudSyncConfig()?.webdav.serverUrl ?? "");
  const webdavRemoteDir = linkedSignal(
    () => cloudSyncConfig()?.webdav.remoteDir || `/${brand.appName}`,
  );
  const webdavUsername = linkedSignal(() => cloudSyncConfig()?.webdav.username ?? "");
  const webdavPassword = linkedSignal(() => (cloudSyncConfig(), ""));

  const s3Endpoint = linkedSignal(() => cloudSyncConfig()?.s3.endpoint ?? "");
  const s3Region = linkedSignal(() => cloudSyncConfig()?.s3.region || "auto");
  const s3Bucket = linkedSignal(() => cloudSyncConfig()?.s3.bucket ?? "");
  const s3Prefix = linkedSignal(() => cloudSyncConfig()?.s3.prefix || brand.appSlug);
  const s3AccessKeyId = linkedSignal(() => cloudSyncConfig()?.s3.accessKeyId ?? "");
  const s3SecretAccessKey = linkedSignal(() => (cloudSyncConfig(), ""));
  const s3PathStyle = linkedSignal(() => cloudSyncConfig()?.s3.pathStyle ?? true);

  const buildInput = (): SaveCloudSyncInput => ({
    activeProvider: activeProvider(),
    webdavServerUrl: webdavServerUrl(),
    webdavRemoteDir: webdavRemoteDir(),
    webdavUsername: webdavUsername(),
    webdavPassword: webdavPassword(),
    s3Endpoint: s3Endpoint(),
    s3Region: s3Region(),
    s3Bucket: s3Bucket(),
    s3Prefix: s3Prefix(),
    s3AccessKeyId: s3AccessKeyId(),
    s3SecretAccessKey: s3SecretAccessKey(),
    s3PathStyle: s3PathStyle(),
  });

  const confirmRestoreDialog = async (title: string, preview: BackupPreview): Promise<boolean> => {
    const res = await AlertDialog.show({
      title,
      description: t("backupConfirmRestoreDesc", {
        source: preview.source === "local" ? ".zip" : preview.source.toUpperCase(),
        version: preview.appVersion || "unknown",
        count: String(preview.profileCount),
        size: formatBytes(preview.bytes),
        device: preview.deviceName || "-",
        time: preview.createdAt || "-",
      }),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "restore", label: t("confirm"), role: "destructive" },
      ],
    });
    return res.action === "restore";
  };

  const handleRestoreLocal = async () => {
    const picked = await pickAndInspectLocalBackupAction();
    if (!picked) return;
    const confirmed = await confirmRestoreDialog(t("backupConfirmLocalTitle"), picked.preview);
    if (confirmed) {
      await restoreLocalBackupAction(picked.stagedPath);
    } else {
      await cleanupStagedBackupFile(picked.stagedPath);
    }
  };

  const handleRestoreCloud = async () => {
    const input = buildInput();
    const preview = await inspectCloudSyncAction(input);
    if (!preview) return;
    const confirmed = await confirmRestoreDialog(t("backupConfirmCloudTitle"), preview);
    if (confirmed) {
      await restoreCloudSyncAction(input);
    }
  };

  const handleClearCloud = async () => {
    const res = await AlertDialog.show({
      title: t("cloudClearConfirmTitle"),
      description: t("cloudClearConfirmDesc"),
      actions: [
        { id: "cancel", label: t("cancel"), role: "cancel" },
        { id: "clear", label: t("delete"), role: "destructive" },
      ],
    });
    if (res.action === "clear") {
      await clearCloudSyncAction(buildInput());
    }
  };

  const activeSyncMeta = () => {
    const cfg = cloudSyncConfig();
    if (!cfg) return null;
    const meta = activeProvider() === 1 ? cfg.s3 : cfg.webdav;
    if (!meta.lastSyncedAtMs) return null;
    const time = new Date(meta.lastSyncedAtMs).toLocaleString();
    const size = meta.lastRemoteBytes != null ? formatBytes(meta.lastRemoteBytes) : "-";
    return { time, size };
  };

  const hasSavedPassword = () => Boolean(cloudSyncConfig()?.webdav.hasPassword);
  const hasSavedSecretKey = () => Boolean(cloudSyncConfig()?.s3.hasSecretKey);

  return (
    <>
      <AppleCard title={t("backupLocalTitle")}>
        <View class="flex-col gap-3">
          <Text class={`${isMobile ? "text-[14px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2]`}>
            {t("backupLocalDesc")}
          </Text>
          <View class="flex-row items-center gap-2 flex-wrap">
            <AppleButton
              size="sm"
              variant="secondary"
              disabled={busy()}
              label={t("backupExportZip")}
              icon={<UploadIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
              onPress={() => void exportLocalBackupAction()}
            />
            <AppleButton
              size="sm"
              variant="secondary"
              disabled={busy()}
              label={t("backupRestoreZip")}
              icon={<DownloadIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
              onPress={() => void handleRestoreLocal()}
            />
          </View>
        </View>
      </AppleCard>

      <AppleCard
        title={t("cloudSyncTitle")}
        right={
          isMobile ? undefined : (
            <AppleSegmented<CloudSyncProviderCode>
              size="sm"
              class="w-[210px]"
              value={activeProvider()}
              options={[
                { value: 0, label: t("cloudProviderWebDav") },
                { value: 1, label: t("cloudProviderS3") },
              ]}
              onChange={(next) => {
                void updatePreferences({ cloudSyncProvider: next });
              }}
            />
          )
        }
      >
        <View class="flex-col gap-3">
          {isMobile && (
            <AppleSegmented<CloudSyncProviderCode>
              size="sm"
              class="w-full"
              value={activeProvider()}
              options={[
                { value: 0, label: t("cloudProviderWebDav") },
                { value: 1, label: t("cloudProviderS3") },
              ]}
              onChange={(next) => {
                void updatePreferences({ cloudSyncProvider: next });
              }}
            />
          )}
          <Text class={`${isMobile ? "text-[14px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2]`}>
            {t("cloudSyncDesc")}
          </Text>

          {activeProvider() === 0 ? (
            <View class="flex-col gap-2.5">
              <View class={isMobile ? "flex-col gap-2.5" : "flex-row items-start gap-2.5"}>
                <View class="flex-1 min-w-0 flex-col gap-1">
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudWebDavServerUrl")}
                  </Text>
                  <Input
                    masked={privacyMode()}
                    value={webdavServerUrl()}
                    onChange={({ value }) => webdavServerUrl.set(value)}
                    placeholder="https://dav.example.com/dav"
                    class={fieldCls}
                  />
                </View>
                <View class={isMobile ? "w-full flex-col gap-1" : "w-[170px] flex-col gap-1"}>
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudWebDavRemoteDir")}
                  </Text>
                  <Input
                    value={webdavRemoteDir()}
                    onChange={({ value }) => webdavRemoteDir.set(value)}
                    placeholder={`/${brand.appName}`}
                    class={fieldCls}
                  />
                </View>
              </View>
              <View class={isMobile ? "flex-col gap-2.5" : "flex-row items-start gap-2.5"}>
                <View class="flex-1 min-w-0 flex-col gap-1">
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudWebDavUsername")}
                  </Text>
                  <Input
                    masked={privacyMode()}
                    value={webdavUsername()}
                    onChange={({ value }) => webdavUsername.set(value)}
                    placeholder="user@example.com"
                    class={fieldCls}
                  />
                </View>
                <View class="flex-1 min-w-0 flex-col gap-1">
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudWebDavPassword")}
                  </Text>
                  <Input
                    masked
                    value={webdavPassword()}
                    onChange={({ value }) => webdavPassword.set(value)}
                    placeholder={hasSavedPassword() ? t("cloudSecretSavedPlaceholder") : "••••••••"}
                    class={fieldCls}
                  />
                </View>
              </View>
            </View>
          ) : (
            <View class="flex-col gap-2.5">
              <View class={isMobile ? "flex-col gap-2.5" : "flex-row items-start gap-2.5"}>
                <View class="flex-1 min-w-0 flex-col gap-1">
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudS3Endpoint")}
                  </Text>
                  <Input
                    masked={privacyMode()}
                    value={s3Endpoint()}
                    onChange={({ value }) => s3Endpoint.set(value)}
                    placeholder="https://s3.amazonaws.com"
                    class={fieldCls}
                  />
                </View>
                <View class={isMobile ? "w-full flex-col gap-1" : "w-[140px] flex-col gap-1"}>
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudS3Region")}
                  </Text>
                  <Input
                    value={s3Region()}
                    onChange={({ value }) => s3Region.set(value)}
                    placeholder="auto"
                    class={fieldCls}
                  />
                </View>
              </View>
              <View class={isMobile ? "flex-col gap-2.5" : "flex-row items-start gap-2.5"}>
                <View class="flex-1 min-w-0 flex-col gap-1">
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudS3Bucket")}
                  </Text>
                  <Input
                    masked={privacyMode()}
                    value={s3Bucket()}
                    onChange={({ value }) => s3Bucket.set(value)}
                    placeholder="my-backups"
                    class={fieldCls}
                  />
                </View>
                <View class={isMobile ? "w-full flex-col gap-1" : "w-[170px] flex-col gap-1"}>
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudS3Prefix")}
                  </Text>
                  <Input
                    value={s3Prefix()}
                    onChange={({ value }) => s3Prefix.set(value)}
                    placeholder={brand.appSlug}
                    class={fieldCls}
                  />
                </View>
              </View>
              <View class={isMobile ? "flex-col gap-2.5" : "flex-row items-start gap-2.5"}>
                <View class="flex-1 min-w-0 flex-col gap-1">
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudS3AccessKeyId")}
                  </Text>
                  <Input
                    masked={privacyMode()}
                    value={s3AccessKeyId()}
                    onChange={({ value }) => s3AccessKeyId.set(value)}
                    placeholder="AKIA..."
                    class={fieldCls}
                  />
                </View>
                <View class="flex-1 min-w-0 flex-col gap-1">
                  <Text class={`${isMobile ? "text-[14px]" : "text-[12px]"} font-medium text-[#1D1D1F] dark:text-[#E5E5EA]`}>
                    {t("cloudS3SecretKey")}
                  </Text>
                  <Input
                    masked
                    value={s3SecretAccessKey()}
                    onChange={({ value }) => s3SecretAccessKey.set(value)}
                    placeholder={hasSavedSecretKey() ? t("cloudSecretSavedPlaceholder") : "••••••••"}
                    class={fieldCls}
                  />
                </View>
              </View>
              <View class="flex-row items-center justify-between gap-3 pt-0.5">
                <Text class={`${isMobile ? "text-[16px]" : "text-[12.5px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7]`}>
                  {t("cloudS3PathStyle")}
                </Text>
                <AppleSwitch
                  checked={s3PathStyle()}
                  accessibilityLabel={t("cloudS3PathStyle")}
                  onChange={(v) => s3PathStyle.set(v)}
                />
              </View>
            </View>
          )}

          <Text class={`${isMobile ? "text-[14px]" : "text-[11.5px]"} text-[#636366] dark:text-[#AEAEB2]`} style={TABULAR_NUMS_STYLE}>
            {activeSyncMeta()
              ? t("cloudLastSynced", activeSyncMeta()!)
              : t("cloudNeverSynced")}
          </Text>

          {isMobile ? (
            <View class="flex-col gap-2 pt-2.5 border-t border-black/[0.06] dark:border-white/[0.07]">
              <View class="grid grid-cols-2 gap-2">
                <AppleButton
                  size="sm"
                  variant="secondary"
                  disabled={busy()}
                  label={t("cloudTestConn")}
                  icon={<RefreshCwIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                  onPress={() => void testCloudSyncAction(buildInput())}
                />
                <AppleButton
                  size="sm"
                  variant="secondary"
                  disabled={busy()}
                  label={t("cloudSaveConfig")}
                  icon={<CheckIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                  onPress={() => void saveCloudSyncConfigAction(buildInput())}
                />
                <AppleButton
                  size="sm"
                  variant="primary"
                  disabled={busy()}
                  label={t("cloudUploadNow")}
                  icon={<UploadIcon size={12} color="#FFFFFF" />}
                  onPress={() => void uploadCloudSyncAction(buildInput())}
                />
                <AppleButton
                  size="sm"
                  variant="secondary"
                  disabled={busy()}
                  label={t("cloudRestoreNow")}
                  icon={<DownloadIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                  onPress={() => void handleRestoreCloud()}
                />
              </View>
              <AppleButton
                size="sm"
                variant="destructive"
                class="w-full"
                disabled={busy()}
                label={t("cloudClearRemote")}
                icon={<TrashIcon size={12} color="#FF3B30" />}
                onPress={() => void handleClearCloud()}
              />
            </View>
          ) : (
            <View class="flex-row items-center gap-2 flex-wrap pt-2 border-t border-black/[0.05] dark:border-white/[0.06]">
              <AppleButton
                size="sm"
                variant="secondary"
                disabled={busy()}
                label={t("cloudTestConn")}
                icon={<RefreshCwIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => void testCloudSyncAction(buildInput())}
              />
              <AppleButton
                size="sm"
                variant="secondary"
                disabled={busy()}
                label={t("cloudSaveConfig")}
                icon={<CheckIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => void saveCloudSyncConfigAction(buildInput())}
              />
              <AppleButton
                size="sm"
                variant="primary"
                disabled={busy()}
                label={t("cloudUploadNow")}
                icon={<UploadIcon size={12} color="#FFFFFF" />}
                onPress={() => void uploadCloudSyncAction(buildInput())}
              />
              <AppleButton
                size="sm"
                variant="secondary"
                disabled={busy()}
                label={t("cloudRestoreNow")}
                icon={<DownloadIcon size={12} color={dark() ? "#E5E5EA" : "#1D1D1F"} />}
                onPress={() => void handleRestoreCloud()}
              />
              <AppleButton
                size="sm"
                variant="destructive"
                disabled={busy()}
                label={t("cloudClearRemote")}
                icon={<TrashIcon size={12} color="#FF3B30" />}
                onPress={() => void handleClearCloud()}
              />
            </View>
          )}
        </View>
      </AppleCard>
    </>
  );
}
