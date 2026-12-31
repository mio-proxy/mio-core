package com.mioproxy.android;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.TrafficStats;
import android.net.VpnService;
import android.os.Build;
import android.os.Debug;
import android.os.IBinder;
import android.os.ParcelFileDescriptor;
import android.os.PowerManager;
import android.os.Process;
import android.util.Log;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.net.InetAddress;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.TimeUnit;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Isolated `:vpn` process service hosting the embedded proxy core (`libmio_vpn.so`).
 * NEVER loads `libnsh.so` or any UI framework.
 */
public class MioVpnService extends VpnService {
    private static final String TAG = "MioVpnService";
    public static final String ACTION_START = "com.mioproxy.android.action.START";
    public static final String ACTION_STOP = "com.mioproxy.android.action.STOP";
    public static final String EXTRA_START_SEQ = "com.mioproxy.android.extra.START_SEQ";
    public static final String CONFIG_FILE_NAME = "vpn-last-config";
    public static final String PER_APP_FILE_NAME = "vpn-per-app.json";
    public static final String WANTED_FILE_NAME = "vpn-wanted";
    public static final String STATE_FILE_NAME = "vpn-state.json";
    public static final String MEMORY_FILE_NAME = "vpn-memory";
    public static final String NOTIFICATION_SPEED_FILE_NAME = "vpn-notif-speed";

    private static final String CHANNEL_ID = "mio-proxy-vpn";
    private static final int NOTIFICATION_ID = 1001;

    private static volatile MioVpnService activeService = null;
    private static volatile String liveState = "stopped";
    private static volatile long startedAtMs = 0L;
    private static volatile long handledStartSeq = 0L;
    private static volatile long lastMemSampleMs = 0L;
    private static volatile boolean notificationSpeedEnabled = true;

    private ScheduledExecutorService speedScheduler = null;
    private volatile long lastRxBytes = -1L;
    private volatile long lastTxBytes = -1L;
    private volatile long lastSpeedTsMs = 0L;
    private volatile String lastNotifText = "";

    private final ExecutorService worker = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "mio-vpn-worker");
        t.setDaemon(false);
        return t;
    });

    private volatile ParcelFileDescriptor tunnel = null;
    private ConnectivityManager.NetworkCallback networkCallback = null;
    private volatile Network lastUnderlyingNetwork = null;

    static String getLiveState(Context context) {
        String st = liveState;
        if (st != null && !st.isEmpty()) {
            return st;
        }
        return readPersistedState(context);
    }

    static long getStartedAtMs() {
        return startedAtMs;
    }

    static long getHandledStartSeq() {
        return handledStartSeq;
    }

    static void stopActiveSync(Context context) {
        clearWanted(context);
        MioVpnService svc = activeService;
        if (svc != null) {
            CountDownLatch latch = new CountDownLatch(1);
            Runnable task = () -> {
                try {
                    svc.unregisterNetworkCallback();
                    svc.shutdownCoreSync();
                    svc.writeState("stopped", 0L);
                    svc.stopForegroundCompat();
                    svc.stopSelf();
                } finally {
                    latch.countDown();
                }
            };
            try {
                svc.worker.execute(task);
                try {
                    latch.await(5, TimeUnit.SECONDS);
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                }
            } catch (RejectedExecutionException ignored) {
                svc.unregisterNetworkCallback();
                svc.shutdownCoreSync();
                svc.writeState("stopped", 0L);
                svc.stopForegroundCompat();
                svc.stopSelf();
            }
        } else {
            try {
                MioVpnCore.nativeStop();
            } catch (Throwable ignored) {
            }
            writeStateStatic(context, "stopped", 0L);
        }
    }

    static String readFileUtf8(File file) throws IOException {
        if (file == null || !file.isFile()) {
            return "";
        }
        try (FileInputStream fis = new FileInputStream(file)) {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            byte[] buf = new byte[8192];
            int n;
            while ((n = fis.read(buf)) > 0) {
                bos.write(buf, 0, n);
            }
            return new String(bos.toByteArray(), StandardCharsets.UTF_8);
        }
    }

    static void writeFileAtomic(File dest, String content) throws IOException {
        File parent = dest.getParentFile();
        if (parent != null && !parent.exists()) {
            parent.mkdirs();
        }
        File tmp = new File(parent, dest.getName() + ".tmp");
        try (FileOutputStream fos = new FileOutputStream(tmp)) {
            fos.write(content.getBytes(StandardCharsets.UTF_8));
            fos.getFD().sync();
        }
        if (!tmp.renameTo(dest)) {
            if (dest.exists()) {
                dest.delete();
            }
            if (!tmp.renameTo(dest)) {
                throw new IOException("Failed to move " + tmp + " -> " + dest);
            }
        }
    }

    static void writeWanted(Context context, boolean wanted) {
        if (context == null) {
            return;
        }
        File wantedFile = new File(context.getFilesDir(), WANTED_FILE_NAME);
        try {
            if (wanted) {
                writeFileAtomic(wantedFile, "1");
            } else if (wantedFile.exists()) {
                wantedFile.delete();
            }
        } catch (IOException ignored) {
        }
    }

    static void clearWanted(Context context) {
        writeWanted(context, false);
    }

    static boolean isWanted(Context context) {
        return new File(context.getFilesDir(), WANTED_FILE_NAME).isFile();
    }

    static String readPersistedState(Context context) {
        try {
            File f = new File(context.getFilesDir(), STATE_FILE_NAME);
            if (!f.isFile()) {
                return "stopped";
            }
            JSONObject obj = new JSONObject(readFileUtf8(f));
            return obj.optString("state", "stopped");
        } catch (Throwable ignored) {
            return "stopped";
        }
    }

    static void refreshMemoryMetric(Context context, boolean force) {
        if (context == null) {
            return;
        }
        long now = System.currentTimeMillis();
        if (!force && now - lastMemSampleMs < 2000L) {
            return;
        }
        lastMemSampleMs = now;
        try {
            Debug.MemoryInfo info = new Debug.MemoryInfo();
            Debug.getMemoryInfo(info);
            long bytes = Math.max(0L, (long) info.getTotalPrivateDirty() * 1024L);
            if (force) {
                Log.i(TAG, "VPN privateDirty=" + (bytes / 1024L) + " KB");
            }
            writeFileAtomic(new File(context.getFilesDir(), MEMORY_FILE_NAME), String.valueOf(bytes));
        } catch (Throwable ignored) {
        }
    }

    static void clearMemoryMetric(Context context) {
        lastMemSampleMs = 0L;
        if (context == null) {
            return;
        }
        try {
            writeFileAtomic(new File(context.getFilesDir(), MEMORY_FILE_NAME), "0");
        } catch (Throwable ignored) {
        }
    }

    private static void writeStateStatic(Context context, String nextState, long nextStartedAt) {
        liveState = nextState;
        startedAtMs = nextStartedAt;
        if ("running".equals(nextState)) {
            refreshMemoryMetric(context, true);
        } else if ("stopped".equals(nextState) || (nextState != null && nextState.startsWith("error:"))) {
            clearMemoryMetric(context);
        }
        try {
            JSONObject obj = new JSONObject();
            obj.put("state", nextState);
            obj.put("pid", Process.myPid());
            obj.put("startedAt", nextStartedAt);
            writeFileAtomic(new File(context.getFilesDir(), STATE_FILE_NAME), obj.toString());
        } catch (Throwable t) {
            Log.w(TAG, "Failed persisting VPN state: " + t.getMessage());
        }
        MioVpnTileService.requestTileSync(context);
    }

    private void writeState(String nextState, long nextStartedAt) {
        writeStateStatic(this, nextState, nextStartedAt);
    }

    private String resolveAppLabel() {
        CharSequence label = getApplicationInfo().loadLabel(getPackageManager());
        if (label == null || label.length() == 0) {
            return "Mio Proxy";
        }
        return label.toString();
    }

    @Override
    public void onCreate() {
        super.onCreate();
        activeService = this;
        createNotificationChannel();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent != null ? intent.getAction() : null;
        if (ACTION_STOP.equals(action)) {
            clearWanted(this);
            requestShutdown(true);
            return Service.START_NOT_STICKY;
        }

        // System OOM restart passes intent == null. Only resume if user still wants VPN active.
        if (intent == null && !isWanted(this)) {
            writeState("stopped", 0L);
            stopForegroundCompat();
            stopSelf(startId);
            return Service.START_NOT_STICKY;
        }

        final String config;
        try {
            File cfgFile = new File(getFilesDir(), CONFIG_FILE_NAME);
            config = readFileUtf8(cfgFile);
        } catch (IOException e) {
            writeState("error: failed reading VPN config: " + e.getMessage(), 0L);
            stopSelf(startId);
            return Service.START_NOT_STICKY;
        }

        if (config.trim().isEmpty()) {
            writeState("error: missing VPN configuration", 0L);
            stopSelf(startId);
            return Service.START_NOT_STICKY;
        }

        final long seq = intent != null ? intent.getLongExtra(EXTRA_START_SEQ, 0L) : 0L;
        if (seq > handledStartSeq) {
            handledStartSeq = seq;
        }
        startVpnForeground();
        writeState("starting", 0L);

        final String libDir = getApplicationInfo().nativeLibraryDir;
        final String dataPath = getFilesDir().getAbsolutePath();
        final MioVpnService self = this;

        worker.execute(() -> {
            if (seq > 0L && seq < handledStartSeq) {
                return;
            }
            unregisterNetworkCallback();
            shutdownCoreSync();

            final ParcelFileDescriptor descriptor = establishTunnel();
            if (descriptor == null) {
                clearWanted(self);
                writeState("error: Android rejected the VPN interface", 0L);
                stopForegroundCompat();
                stopSelf();
                return;
            }
            tunnel = descriptor;

            String error;
            try {
                error = MioVpnCore.nativeStart(self, libDir, config, descriptor.getFd(), dataPath);
            } catch (Throwable t) {
                error = t.getMessage() != null ? t.getMessage() : t.getClass().getSimpleName();
            }

            if (seq > 0L && seq < handledStartSeq) {
                shutdownCoreSync();
                return;
            }

            if (error == null || error.trim().isEmpty()) {
                registerNetworkCallback();
                writeState("running", System.currentTimeMillis());
                if (notificationSpeedEnabled) {
                    startSpeedTicker();
                }
                Log.i(TAG, "VPN core started in isolated :vpn process (pid=" + Process.myPid() + ")");
            } else {
                Log.e(TAG, "Embedded VPN core failed to start: " + error);
                clearWanted(self);
                shutdownCoreSync();
                writeState("error: " + error, 0L);
                stopForegroundCompat();
                stopSelf();
            }
        });

        return Service.START_STICKY;
    }

    @Override
    public void onRevoke() {
        clearWanted(this);
        requestShutdown(true);
        super.onRevoke();
    }

    @Override
    public void onDestroy() {
        unregisterNetworkCallback();
        shutdownCoreSync();
        if (activeService == this) {
            activeService = null;
        }
        if ("running".equals(liveState) || "starting".equals(liveState)) {
            writeState("stopped", 0L);
        }
        worker.shutdown();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return super.onBind(intent);
    }

    private void requestShutdown(boolean stopService) {
        worker.execute(() -> {
            unregisterNetworkCallback();
            shutdownCoreSync();
            writeState("stopped", 0L);
            if (stopService) {
                stopForegroundCompat();
                stopSelf();
            }
        });
    }

    private void shutdownCoreSync() {
        stopSpeedTicker();
        closeTunnel();
        try {
            MioVpnCore.nativeStop();
        } catch (Throwable ignored) {
        }
    }

    private ParcelFileDescriptor establishTunnel() {
        Builder builder = new Builder()
            .setSession(resolveAppLabel())
            .setMtu(1500)
            .addAddress("172.19.0.1", 30)
            .addAddress("fdfe:dcba:9876::1", 126)
            .addRoute("0.0.0.0", 0)
            .addRoute("::", 0)
            .addDnsServer("172.19.0.2");

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            builder.setMetered(false);
        }

        if (!applyPerAppRules(builder)) {
            return null;
        }
        return builder.establish();
    }

    private boolean applyPerAppRules(Builder builder) {
        String selfPkg = getPackageName();
        String mode = "off";
        List<String> packages = new ArrayList<>();
        try {
            File cfgFile = new File(getFilesDir(), PER_APP_FILE_NAME);
            if (cfgFile.isFile()) {
                JSONObject obj = new JSONObject(readFileUtf8(cfgFile));
                String rawMode = obj.optString("mode", "off").trim().toLowerCase();
                if ("bypass".equals(rawMode) || "proxy".equals(rawMode)) {
                    mode = rawMode;
                }
                JSONArray arr = obj.optJSONArray("packages");
                if (arr != null) {
                    for (int i = 0; i < arr.length(); i++) {
                        String pkg = arr.optString(i, "").trim();
                        if (!pkg.isEmpty() && !selfPkg.equals(pkg)) {
                            packages.add(pkg);
                        }
                    }
                }
            }
        } catch (Throwable t) {
            Log.w(TAG, "Failed reading per-app proxy config, falling back to off: " + t.getMessage());
            mode = "off";
            packages.clear();
        }

        if ("proxy".equals(mode)) {
            int added = 0;
            for (String pkg : packages) {
                try {
                    builder.addAllowedApplication(pkg);
                    added++;
                } catch (PackageManager.NameNotFoundException ignored) {
                }
            }
            if (added > 0) {
                return true;
            }
            // Android forbids mixing addAllowedApplication and addDisallowedApplication on the same Builder.
            Log.w(TAG, "Per-app proxy whitelist matched 0 installed apps; falling back to global mode");
        }

        try {
            builder.addDisallowedApplication(selfPkg);
        } catch (PackageManager.NameNotFoundException e) {
            Log.e(TAG, "Unable to exclude app package from VPN: " + e.getMessage());
            return false;
        }

        if ("bypass".equals(mode)) {
            for (String pkg : packages) {
                try {
                    builder.addDisallowedApplication(pkg);
                } catch (PackageManager.NameNotFoundException ignored) {
                }
            }
        }
        return true;
    }

    private void closeTunnel() {
        ParcelFileDescriptor pfd = tunnel;
        tunnel = null;
        if (pfd != null) {
            try {
                pfd.close();
            } catch (IOException ignored) {
            }
        }
    }

    private void registerNetworkCallback() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.N) {
            return;
        }
        final ConnectivityManager cm = getSystemService(ConnectivityManager.class);
        if (cm == null) {
            return;
        }
        unregisterNetworkCallback();
        lastUnderlyingNetwork = null;

        ConnectivityManager.NetworkCallback cb = new ConnectivityManager.NetworkCallback() {
            @Override
            public void onAvailable(Network network) {
                handleUnderlyingNetwork(cm, network);
            }

            @Override
            public void onLinkPropertiesChanged(Network network, LinkProperties linkProperties) {
                handleNetworkUpdate(network, linkProperties, false);
            }
        };
        try {
            cm.registerDefaultNetworkCallback(cb);
            networkCallback = cb;
        } catch (Throwable t) {
            Log.w(TAG, "registerDefaultNetworkCallback failed: " + t.getMessage());
        }
    }

    private void handleUnderlyingNetwork(ConnectivityManager cm, Network network) {
        if (network == null) {
            return;
        }
        NetworkCapabilities caps = cm.getNetworkCapabilities(network);
        if (caps != null && caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) {
            return;
        }
        boolean changed = lastUnderlyingNetwork != null && !lastUnderlyingNetwork.equals(network);
        lastUnderlyingNetwork = network;
        handleNetworkUpdate(network, cm.getLinkProperties(network), changed);
    }

    private void handleNetworkUpdate(Network network, LinkProperties lp, boolean interfaceChanged) {
        if (network == null || !"running".equals(liveState)) {
            return;
        }
        List<String> dnsList = new ArrayList<>();
        if (lp != null) {
            for (InetAddress addr : lp.getDnsServers()) {
                String host = addr.getHostAddress();
                if (host != null && !host.isEmpty() && !"172.19.0.2".equals(host)) {
                    dnsList.add(host);
                }
            }
        }
        final String[] dnsArr = dnsList.toArray(new String[0]);
        final boolean changed = interfaceChanged;
        if (!changed && dnsArr.length == 0) {
            return;
        }
        if (!worker.isShutdown()) {
            worker.execute(() -> {
                try {
                    MioVpnCore.nativeNetworkChanged(dnsArr, changed);
                } catch (Throwable ignored) {
                }
            });
        }
    }

    private void unregisterNetworkCallback() {
        ConnectivityManager.NetworkCallback cb = networkCallback;
        networkCallback = null;
        lastUnderlyingNetwork = null;
        if (cb != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            ConnectivityManager cm = getSystemService(ConnectivityManager.class);
            if (cm != null) {
                try {
                    cm.unregisterNetworkCallback(cb);
                } catch (Throwable ignored) {
                }
            }
        }
    }

    private void createNotificationChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return;
        }
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager == null) {
            return;
        }
        manager.createNotificationChannel(
            new NotificationChannel(
                CHANNEL_ID,
                resolveAppLabel() + " VPN",
                NotificationManager.IMPORTANCE_LOW
            )
        );
    }

    private void stopForegroundCompat() {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                stopForeground(Service.STOP_FOREGROUND_REMOVE);
            } else {
                stopForeground(true);
            }
        } catch (Throwable ignored) {
        }
    }

    private static boolean readNotificationSpeedFlag(Context context) {
        try {
            File f = new File(context.getFilesDir(), NOTIFICATION_SPEED_FILE_NAME);
            if (!f.isFile()) {
                return true;
            }
            String s = readFileUtf8(f).trim();
            return !"0".equals(s) && !"false".equalsIgnoreCase(s);
        } catch (Throwable ignored) {
            return true;
        }
    }

    static void setNotificationSpeedLive(Context context, boolean enabled) {
        notificationSpeedEnabled = enabled;
        try {
            writeFileAtomic(new File(context.getFilesDir(), NOTIFICATION_SPEED_FILE_NAME), enabled ? "1" : "0");
        } catch (Throwable ignored) {
        }
        MioVpnService svc = activeService;
        if (svc == null || !"running".equals(liveState)) {
            return;
        }
        if (enabled) {
            svc.startSpeedTicker();
        } else {
            svc.stopSpeedTicker();
            svc.updateNotificationText("VPN 已连接");
        }
    }

    private static String formatRate(long bytesPerSec) {
        if (bytesPerSec < 1024L) {
            return bytesPerSec + " B/s";
        }
        if (bytesPerSec < 1024L * 1024L) {
            return String.format(Locale.US, "%.1f KB/s", bytesPerSec / 1024.0);
        }
        return String.format(Locale.US, "%.2f MB/s", bytesPerSec / (1024.0 * 1024.0));
    }

    private synchronized void startSpeedTicker() {
        if (speedScheduler != null || !notificationSpeedEnabled) {
            return;
        }
        int uid = Process.myUid();
        lastRxBytes = TrafficStats.getUidRxBytes(uid);
        lastTxBytes = TrafficStats.getUidTxBytes(uid);
        lastSpeedTsMs = System.currentTimeMillis();
        ScheduledExecutorService sched = Executors.newSingleThreadScheduledExecutor(r -> {
            Thread t = new Thread(r, "mio-vpn-speed");
            t.setDaemon(true);
            return t;
        });
        speedScheduler = sched;
        sched.scheduleAtFixedRate(() -> {
            try {
                if (!notificationSpeedEnabled || activeService != this) {
                    return;
                }
                PowerManager pm = getSystemService(PowerManager.class);
                if (pm != null && !pm.isInteractive()) {
                    return;
                }
                long now = System.currentTimeMillis();
                long rx = TrafficStats.getUidRxBytes(uid);
                long tx = TrafficStats.getUidTxBytes(uid);
                if (rx < 0 || tx < 0) {
                    return;
                }
                long prevRx = lastRxBytes;
                long prevTx = lastTxBytes;
                long prevTs = lastSpeedTsMs;
                lastRxBytes = rx;
                lastTxBytes = tx;
                lastSpeedTsMs = now;
                if (prevRx < 0 || prevTx < 0 || now <= prevTs) {
                    return;
                }
                double sec = (now - prevTs) / 1000.0;
                long downBps = Math.max(0L, Math.round((rx - prevRx) / sec));
                long upBps = Math.max(0L, Math.round((tx - prevTx) / sec));
                updateNotificationText("↑ " + formatRate(upBps) + "  ↓ " + formatRate(downBps));
            } catch (Throwable ignored) {
            }
        }, 2000L, 2000L, TimeUnit.MILLISECONDS);
    }

    private synchronized void stopSpeedTicker() {
        ScheduledExecutorService sched = speedScheduler;
        speedScheduler = null;
        if (sched != null) {
            sched.shutdownNow();
        }
    }

    private Notification buildVpnNotification(String contentText) {
        int smallIcon = getResources().getIdentifier("ic_mio_vpn", "drawable", getPackageName());
        if (smallIcon == 0) {
            smallIcon = getApplicationInfo().icon;
        }

        int piFlags = PendingIntent.FLAG_UPDATE_CURRENT;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            piFlags |= PendingIntent.FLAG_IMMUTABLE;
        }

        PendingIntent contentIntent = null;
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
            contentIntent = PendingIntent.getActivity(this, 0, launch, piFlags);
        }

        Intent stopIntent = new Intent(this, MioVpnService.class).setAction(ACTION_STOP);
        PendingIntent stopPi = PendingIntent.getService(this, 1, stopIntent, piFlags);

        Notification.Builder builder = new Notification.Builder(this, CHANNEL_ID)
            .setContentTitle(resolveAppLabel())
            .setContentText(contentText)
            .setSmallIcon(smallIcon)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(new Notification.Action.Builder(smallIcon, "停止", stopPi).build());

        if (contentIntent != null) {
            builder.setContentIntent(contentIntent);
        }
        return builder.build();
    }

    private void updateNotificationText(String text) {
        if (text == null || text.equals(lastNotifText)) {
            return;
        }
        lastNotifText = text;
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager != null) {
            try {
                manager.notify(NOTIFICATION_ID, buildVpnNotification(text));
            } catch (Throwable ignored) {
            }
        }
    }

    private void startVpnForeground() {
        notificationSpeedEnabled = readNotificationSpeedFlag(this);
        String initialText = "VPN 已连接";
        lastNotifText = initialText;
        Notification notification = buildVpnNotification(initialText);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            );
        } else {
            startForeground(NOTIFICATION_ID, notification);
        }
    }
}
