package com.mioproxy.android;

/**
 * Lightweight JNI bridge loaded ONLY inside the `:vpn` process.
 * Does NOT depend on libnsh.so, Skia, QuickJS, or ndk-context.
 */
final class MioVpnCore {
    static {
        System.loadLibrary("mio_vpn");
    }

    private MioVpnCore() {}

    static native String nativeCoreVersion(String libDir);
    static native String nativeCheckConfig(String libDir, String config, String dataDir);
    static native String nativeStart(
        MioVpnService service,
        String libDir,
        String config,
        int tunFd,
        String dataDir
    );
    static native String nativeStop();
    static native void nativeNetworkChanged(String[] dnsServers, boolean interfaceChanged);
}
