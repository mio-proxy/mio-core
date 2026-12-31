package com.mioproxy.android;

import android.app.ActivityManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.net.VpnService;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * UI-process facade communicating with the isolated `:vpn` process over files + Binder IPC.
 * NEVER preloads `libconcord.so` or `libmio_singbox.so` into the UI process.
 */
public final class MioVpnBridge {
    private static final String TAG = "MioVpnBridge";
    private static final String META_ASSET = "mio-core-meta.json";
    private static volatile String localState = "stopped";
    private static volatile long lastStartSeq = 0L;
    private static volatile long pendingStartSeq = 0L;
    private static final Object QR_LOCK = new Object();
    private static volatile CountDownLatch qrLatch = null;
    private static final AtomicReference<String> qrResult = new AtomicReference<>("");

    static {
        try {
            System.loadLibrary("nsh");
        } catch (UnsatisfiedLinkError e) {
            Log.w(TAG, "libnsh.so not yet loaded in static initializer: " + e.getMessage());
        }
    }

    private MioVpnBridge() {}

    private static native void nativeInit(Context context);

    public static native String nativeDecodeQr(byte[] luma, int width, int height);

    private static Uri ipcUri(Context context) {
        return Uri.parse("content://" + context.getPackageName() + ".vpn-ipc");
    }

    private static boolean isVpnProcessAlive(Context context) {
        try {
            ActivityManager am = (ActivityManager) context.getSystemService(Context.ACTIVITY_SERVICE);
            if (am == null) {
                return false;
            }
            String target = context.getPackageName() + ":vpn";
            List<ActivityManager.RunningAppProcessInfo> procs = am.getRunningAppProcesses();
            if (procs == null) {
                return false;
            }
            for (ActivityManager.RunningAppProcessInfo info : procs) {
                if (target.equals(info.processName)) {
                    return true;
                }
            }
        } catch (Throwable ignored) {
        }
        return false;
    }

    public static void attach(Context context) {
        if (context == null) {
            return;
        }
        final Context app = context.getApplicationContext();
        try {
            nativeInit(app);
        } catch (UnsatisfiedLinkError e) {
            Log.w(TAG, "nativeInit unavailable: " + e.getMessage());
        }
    }

    public static String coreVersion(Context context) {
        if (context == null) {
            return "";
        }
        Context app = context.getApplicationContext();
        try (InputStream is = app.getAssets().open(META_ASSET)) {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            byte[] buf = new byte[1024];
            int n;
            while ((n = is.read(buf)) > 0) {
                bos.write(buf, 0, n);
            }
            JSONObject meta = new JSONObject(new String(bos.toByteArray(), StandardCharsets.UTF_8));
            String lib = meta.optString("lib", "");
            String version = meta.optString("version", "");
            if (!lib.isEmpty()) {
                File so = new File(app.getApplicationInfo().nativeLibraryDir, lib);
                if (!so.isFile()) {
                    return "";
                }
            }
            return version;
        } catch (Throwable t) {
            Log.w(TAG, "Failed reading " + META_ASSET + ": " + t.getMessage());
            return "";
        }
    }

    public static String checkConfig(Context context, String config, String dataDir) {
        if (context == null) {
            return "missing Android context";
        }
        Context app = context.getApplicationContext();
        try {
            File file = new File(app.getFilesDir(), MioVpnProvider.VALIDATE_CONFIG_FILE);
            MioVpnService.writeFileAtomic(file, config != null ? config : "");
            Bundle extras = new Bundle();
            if (dataDir != null) {
                extras.putString(MioVpnProvider.KEY_DATA_DIR, dataDir);
            }
            Bundle resp = app.getContentResolver().call(
                ipcUri(app),
                MioVpnProvider.METHOD_CHECK_CONFIG,
                null,
                extras
            );
            if (resp == null) {
                return "";
            }
            String err = resp.getString(MioVpnProvider.KEY_ERROR, "");
            return err != null ? err : "";
        } catch (Throwable t) {
            return t.getMessage() != null ? t.getMessage() : "checkConfig IPC failed";
        }
    }

    public static String setPerAppConfig(Context context, String configJson) {
        if (context == null) {
            return "missing Android context";
        }
        Context app = context.getApplicationContext();
        String payload = (configJson == null || configJson.trim().isEmpty())
            ? "{\"mode\":\"off\",\"packages\":[]}"
            : configJson;
        try {
            File file = new File(app.getFilesDir(), MioVpnService.PER_APP_FILE_NAME);
            MioVpnService.writeFileAtomic(file, payload);
            return "";
        } catch (Throwable t) {
            return t.getMessage() != null ? t.getMessage() : "failed writing per-app config";
        }
    }

    public static String setNotificationSpeed(Context context, boolean enabled) {
        if (context == null) {
            return "missing Android context";
        }
        Context app = context.getApplicationContext();
        try {
            File file = new File(app.getFilesDir(), MioVpnService.NOTIFICATION_SPEED_FILE_NAME);
            MioVpnService.writeFileAtomic(file, enabled ? "1" : "0");
            if (isVpnProcessAlive(app)) {
                Bundle extras = new Bundle();
                extras.putBoolean(MioVpnProvider.KEY_ENABLED, enabled);
                try {
                    app.getContentResolver().call(
                        ipcUri(app),
                        MioVpnProvider.METHOD_SET_NOTIFICATION_SPEED,
                        null,
                        extras
                    );
                } catch (Throwable ignored) {
                }
            }
            return "";
        } catch (Throwable t) {
            return t.getMessage() != null ? t.getMessage() : "failed updating notification speed";
        }
    }

    static void deliverQrResult(String value) {
        synchronized (QR_LOCK) {
            qrResult.set(value != null ? value : "");
            CountDownLatch latch = qrLatch;
            if (latch != null) {
                latch.countDown();
            }
        }
    }

    public static String scanQrCode(Context context) {
        if (context == null) {
            return "error: missing Android context";
        }
        Context app = context.getApplicationContext();
        final CountDownLatch latch = new CountDownLatch(1);
        synchronized (QR_LOCK) {
            CountDownLatch prev = qrLatch;
            if (prev != null) {
                prev.countDown();
            }
            qrResult.set("");
            qrLatch = latch;
        }
        try {
            Intent intent = new Intent(app, MioQrScannerActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            app.startActivity(intent);
        } catch (Throwable t) {
            synchronized (QR_LOCK) {
                if (qrLatch == latch) {
                    qrLatch = null;
                }
            }
            return "error: " + (t.getMessage() != null ? t.getMessage() : "failed to launch QR scanner");
        }
        try {
            boolean done = latch.await(180, TimeUnit.SECONDS);
            synchronized (QR_LOCK) {
                if (qrLatch == latch) {
                    qrLatch = null;
                }
                return done ? qrResult.get() : "";
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            synchronized (QR_LOCK) {
                if (qrLatch == latch) {
                    qrLatch = null;
                }
            }
            return "";
        }
    }

    public static String listInstalledApps(Context context) {
        if (context == null) {
            return "[]";
        }
        Context app = context.getApplicationContext();
        String selfPkg = app.getPackageName();
        PackageManager pm = app.getPackageManager();
        try {
            List<ApplicationInfo> infos = pm.getInstalledApplications(PackageManager.GET_META_DATA);
            List<JSONObject> entries = new ArrayList<>();
            for (ApplicationInfo ai : infos) {
                if (ai == null || ai.packageName == null || ai.packageName.isEmpty()) {
                    continue;
                }
                if (selfPkg.equals(ai.packageName)) {
                    continue;
                }
                CharSequence rawLabel = pm.getApplicationLabel(ai);
                String label = (rawLabel != null && rawLabel.length() > 0)
                    ? rawLabel.toString().trim()
                    : ai.packageName;
                boolean isSystem =
                    ((ai.flags & ApplicationInfo.FLAG_SYSTEM) != 0) &&
                    ((ai.flags & ApplicationInfo.FLAG_UPDATED_SYSTEM_APP) == 0);
                JSONObject item = new JSONObject();
                item.put("packageName", ai.packageName);
                item.put("label", label);
                item.put("system", isSystem);
                entries.add(item);
            }
            entries.sort(
                Comparator
                    .<JSONObject, Boolean>comparing(o -> o.optBoolean("system", false))
                    .thenComparing(o -> o.optString("label", "").toLowerCase())
                    .thenComparing(o -> o.optString("packageName", ""))
            );
            JSONArray out = new JSONArray();
            for (JSONObject item : entries) {
                out.put(item);
            }
            return out.toString();
        } catch (Throwable t) {
            Log.w(TAG, "listInstalledApps failed: " + t.getMessage());
            return "[]";
        }
    }

    public static int start(Context context, String config) {
        if (context == null) {
            localState = "error: missing Android context";
            return -1;
        }
        if (config == null || config.trim().isEmpty()) {
            localState = "error: VPN configuration is empty";
            return -1;
        }
        final Context app = context.getApplicationContext();
        try {
            MioVpnService.writeFileAtomic(new File(app.getFilesDir(), MioVpnService.CONFIG_FILE_NAME), config);
            markWanted(app, true);
        } catch (IOException e) {
            localState = "error: failed writing VPN config: " + e.getMessage();
            return -1;
        }

        if (Looper.myLooper() == Looper.getMainLooper()) {
            return startOnMainThread(app);
        }
        final CountDownLatch latch = new CountDownLatch(1);
        final AtomicInteger result = new AtomicInteger(-1);
        new Handler(Looper.getMainLooper()).post(() -> {
            try {
                result.set(startOnMainThread(app));
            } finally {
                latch.countDown();
            }
        });
        try {
            return latch.await(5, TimeUnit.SECONDS) ? result.get() : -1;
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            localState = "error: VPN start interrupted";
            return -1;
        }
    }

    public static void stop(Context context) {
        pendingStartSeq = 0L;
        localState = "stopped";
        if (context == null) {
            return;
        }
        Context app = context.getApplicationContext();
        markWanted(app, false);
        if (isVpnProcessAlive(app)) {
            boolean stoppedViaIpc = false;
            try {
                Bundle resp = app.getContentResolver().call(ipcUri(app), MioVpnProvider.METHOD_STOP, null, null);
                stoppedViaIpc = (resp != null);
            } catch (Throwable ignored) {
            }
            if (!stoppedViaIpc) {
                try {
                    Intent stopIntent = new Intent(app, MioVpnService.class)
                        .setAction(MioVpnService.ACTION_STOP);
                    app.startService(stopIntent);
                } catch (Throwable ignored) {
                }
            }
        }
    }

    public static String status(Context context) {
        if ("authorization".equals(localState)) {
            return "authorization";
        }
        if (context == null) {
            return localState;
        }
        Context app = context.getApplicationContext();
        long expectedSeq = pendingStartSeq;
        if (isVpnProcessAlive(app)) {
            try {
                Bundle resp = app.getContentResolver().call(ipcUri(app), MioVpnProvider.METHOD_STATUS, null, null);
                if (resp != null) {
                    long remoteSeq = resp.getLong(MioVpnProvider.KEY_SEQ, 0L);
                    String st = resp.getString(MioVpnProvider.KEY_STATE, "stopped");
                    if (expectedSeq > 0L && remoteSeq < expectedSeq) {
                        return "starting";
                    }
                    if (st != null && !st.isEmpty()) {
                        if (expectedSeq > 0L && !"starting".equals(st)) {
                            pendingStartSeq = 0L;
                        }
                        localState = st;
                        return st;
                    }
                }
            } catch (Throwable ignored) {
            }
        }
        if (expectedSeq > 0L) {
            return "starting";
        }
        if (localState.startsWith("error:")) {
            return localState;
        }
        if ("starting".equals(localState)) {
            return "starting";
        }
        String persisted = MioVpnService.readPersistedState(app);
        if ("running".equals(persisted) || "starting".equals(persisted)) {
            // :vpn process is no longer alive.
            return "stopped";
        }
        return persisted != null ? persisted : "stopped";
    }

    static void updateLocalState(String nextState) {
        if (nextState != null) {
            if (nextState.startsWith("error:") || "stopped".equals(nextState)) {
                pendingStartSeq = 0L;
            }
            localState = nextState;
        }
    }

    static void markWanted(Context context, boolean wanted) {
        File f = new File(context.getFilesDir(), MioVpnService.WANTED_FILE_NAME);
        try {
            if (wanted) {
                MioVpnService.writeFileAtomic(f, "1");
            } else if (f.exists()) {
                f.delete();
            }
        } catch (IOException ignored) {
        }
    }

    private static int startOnMainThread(Context context) {
        Intent approval = VpnService.prepare(context);
        if (approval != null) {
            localState = "authorization";
            Intent request = new Intent(context, MioVpnPermissionActivity.class)
                .putExtra(MioVpnPermissionActivity.APPROVAL_EXTRA, approval)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_NO_ANIMATION);
            context.startActivity(request);
            return 1;
        }
        launchService(context);
        return 0;
    }

    static void launchService(Context context) {
        long seq = Math.max(System.currentTimeMillis(), lastStartSeq + 1L);
        lastStartSeq = seq;
        pendingStartSeq = seq;
        localState = "starting";
        Intent intent = new Intent(context, MioVpnService.class)
            .setAction(MioVpnService.ACTION_START)
            .putExtra(MioVpnService.EXTRA_START_SEQ, seq);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.startForegroundService(intent);
        } else {
            context.startService(intent);
        }
    }
}
