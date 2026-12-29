package com.mioproxy.android;

import android.app.Activity;
import android.app.Application;
import android.content.pm.ActivityInfo;
import android.os.Build;
import android.os.Bundle;
import java.io.ByteArrayOutputStream;
import java.io.FileInputStream;

public class MioApplication extends Application {
    private static String currentProcessName() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            String name = Application.getProcessName();
            if (name != null) {
                return name;
            }
        }
        try (FileInputStream fis = new FileInputStream("/proc/self/cmdline")) {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            byte[] buf = new byte[128];
            int n;
            while ((n = fis.read(buf)) > 0) {
                bos.write(buf, 0, n);
            }
            String raw = bos.toString("UTF-8");
            int nul = raw.indexOf('\0');
            return (nul >= 0 ? raw.substring(0, nul) : raw).trim();
        } catch (Throwable ignored) {
            return "";
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        String proc = currentProcessName();
        // Never load libnsh.so / UI engine inside the lightweight `:vpn` process.
        if (proc.endsWith(":vpn")) {
            return;
        }
        MioVpnBridge.attach(this);
        registerActivityLifecycleCallbacks(new ActivityLifecycleCallbacks() {
            @Override
            public void onActivityCreated(Activity activity, Bundle savedInstanceState) {
                try {
                    if (!"com.longbridge.nsh.AppActivity".equals(activity.getClass().getName())) {
                        return;
                    }
                    int sw = activity.getResources().getConfiguration().smallestScreenWidthDp;
                    if (sw > 0 && sw < 600) {
                        activity.setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT);
                    } else {
                        activity.setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_FULL_USER);
                    }
                } catch (Throwable ignored) {
                }
            }

            @Override
            public void onActivityStarted(Activity activity) {}

            @Override
            public void onActivityResumed(Activity activity) {}

            @Override
            public void onActivityPaused(Activity activity) {}

            @Override
            public void onActivityStopped(Activity activity) {}

            @Override
            public void onActivitySaveInstanceState(Activity activity, Bundle outState) {}

            @Override
            public void onActivityDestroyed(Activity activity) {}
        });
    }
}
