package com.mioproxy.android;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Process;
import java.io.File;

/**
 * Synchronous cross-process Binder IPC endpoint living inside `:vpn`.
 */
public class MioVpnProvider extends ContentProvider {
    public static final String METHOD_STATUS = "status";
    public static final String METHOD_STOP = "stop";
    public static final String METHOD_CORE_VERSION = "coreVersion";
    public static final String METHOD_CHECK_CONFIG = "checkConfig";
    public static final String METHOD_SET_NOTIFICATION_SPEED = "set_notif_speed";

    public static final String KEY_STATE = "state";
    public static final String KEY_PID = "pid";
    public static final String KEY_STARTED_AT = "startedAt";
    public static final String KEY_SEQ = "seq";
    public static final String KEY_VERSION = "version";
    public static final String KEY_ERROR = "error";
    public static final String KEY_DATA_DIR = "dataDir";
    public static final String KEY_ENABLED = "enabled";

    public static final String VALIDATE_CONFIG_FILE = "vpn-validate-config";

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Bundle call(String method, String arg, Bundle extras) {
        Context ctx = getContext();
        Bundle out = new Bundle();
        if (ctx == null || method == null) {
            return out;
        }
        String libDir = ctx.getApplicationInfo().nativeLibraryDir;

        switch (method) {
            case METHOD_STATUS: {
                String st = MioVpnService.getLiveState(ctx);
                if ("running".equals(st)) {
                    MioVpnService.refreshMemoryMetric(ctx, false);
                }
                out.putString(KEY_STATE, st);
                out.putInt(KEY_PID, Process.myPid());
                out.putLong(KEY_STARTED_AT, MioVpnService.getStartedAtMs());
                out.putLong(KEY_SEQ, MioVpnService.getHandledStartSeq());
                break;
            }
            case METHOD_STOP: {
                MioVpnService.stopActiveSync(ctx);
                out.putString(KEY_STATE, "stopped");
                break;
            }
            case METHOD_CORE_VERSION: {
                try {
                    String ver = MioVpnCore.nativeCoreVersion(libDir);
                    out.putString(KEY_VERSION, ver != null ? ver : "");
                } catch (Throwable t) {
                    out.putString(KEY_VERSION, "");
                    out.putString(KEY_ERROR, t.getMessage());
                }
                break;
            }
            case METHOD_CHECK_CONFIG: {
                try {
                    File file = new File(ctx.getFilesDir(), VALIDATE_CONFIG_FILE);
                    String cfg = MioVpnService.readFileUtf8(file);
                    String dataDir = extras != null ? extras.getString(KEY_DATA_DIR) : null;
                    if (dataDir == null || dataDir.trim().isEmpty()) {
                        dataDir = ctx.getFilesDir().getAbsolutePath();
                    }
                    String err = MioVpnCore.nativeCheckConfig(libDir, cfg, dataDir);
                    if (err != null && !err.trim().isEmpty()) {
                        out.putString(KEY_ERROR, err);
                    }
                } catch (Throwable t) {
                    out.putString(KEY_ERROR, t.getMessage() != null ? t.getMessage() : "checkConfig failed");
                }
                break;
            }
            case METHOD_SET_NOTIFICATION_SPEED: {
                boolean enabled = extras == null || extras.getBoolean(KEY_ENABLED, true);
                MioVpnService.setNotificationSpeedLive(ctx, enabled);
                break;
            }
            default:
                break;
        }
        return out;
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        return null;
    }

    @Override
    public String getType(Uri uri) {
        return null;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        return 0;
    }
}
