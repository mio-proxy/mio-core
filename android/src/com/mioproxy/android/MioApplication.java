package com.mioproxy.android;

import android.app.Application;
import android.os.Build;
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
    }
}
