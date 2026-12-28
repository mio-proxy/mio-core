package com.mioproxy.android;

import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.graphics.drawable.Icon;
import android.net.VpnService;
import android.os.Build;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;
import java.io.File;

/**
 * Quick Settings Tile running inside the isolated `:vpn` process.
 * Never references `MioVpnBridge` or `libnsh.so`.
 */
public class MioVpnTileService extends TileService {
    private static final int PI_REQUEST_CODE = 23142;

    public static void requestTileSync(Context context) {
        if (context == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.N) {
            return;
        }
        try {
            requestListeningState(
                context.getApplicationContext(),
                new ComponentName(context.getApplicationContext(), MioVpnTileService.class)
            );
        } catch (Throwable ignored) {
        }
    }

    @Override
    public void onStartListening() {
        super.onStartListening();
        refreshTile();
    }

    @Override
    public void onClick() {
        super.onClick();
        String state = MioVpnService.getLiveState(this);
        if ("running".equals(state) || "starting".equals(state)) {
            updateTileView("stopped");
            MioVpnService.clearWanted(this);
            Intent stopIntent = new Intent(this, MioVpnService.class)
                .setAction(MioVpnService.ACTION_STOP);
            try {
                startService(stopIntent);
            } catch (Throwable ignored) {
            }
            return;
        }

        File cfgFile = new File(getFilesDir(), MioVpnService.CONFIG_FILE_NAME);
        String savedConfig = "";
        try {
            savedConfig = MioVpnService.readFileUtf8(cfgFile);
        } catch (Throwable ignored) {
        }
        if (savedConfig.trim().isEmpty()) {
            Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
            if (launch != null) {
                launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
                startActivityAndCollapseCompat(launch);
            }
            return;
        }

        Intent approval = VpnService.prepare(this);
        if (approval != null) {
            Intent request = new Intent(this, MioVpnPermissionActivity.class)
                .putExtra(MioVpnPermissionActivity.APPROVAL_EXTRA, approval)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_NO_ANIMATION);
            startActivityAndCollapseCompat(request);
            return;
        }

        MioVpnService.writeWanted(this, true);
        updateTileView("starting");
        Intent startIntent = new Intent(this, MioVpnService.class)
            .setAction(MioVpnService.ACTION_START)
            .putExtra(MioVpnService.EXTRA_START_SEQ, System.currentTimeMillis());
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                startForegroundService(startIntent);
            } else {
                startService(startIntent);
            }
        } catch (Throwable ignored) {
            updateTileView("stopped");
        }
    }

    private void refreshTile() {
        String state = MioVpnService.getLiveState(this);
        if (state == null || state.isEmpty()) {
            state = "stopped";
        }
        updateTileView(state);
    }

    private String resolveAppLabel() {
        CharSequence label = getApplicationInfo().loadLabel(getPackageManager());
        if (label == null || label.length() == 0) {
            return "Mio Proxy";
        }
        return label.toString();
    }

    private void updateTileView(String state) {
        Tile tile = getQsTile();
        if (tile == null) {
            return;
        }
        boolean active = "running".equals(state) || "starting".equals(state);
        tile.setState(active ? Tile.STATE_ACTIVE : Tile.STATE_INACTIVE);
        tile.setLabel(resolveAppLabel());

        int iconRes = getResources().getIdentifier("ic_mio_vpn", "drawable", getPackageName());
        if (iconRes != 0) {
            tile.setIcon(Icon.createWithResource(this, iconRes));
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            if ("running".equals(state)) {
                tile.setSubtitle("已连接");
            } else if ("starting".equals(state)) {
                tile.setSubtitle("连接中…");
            } else {
                tile.setSubtitle("未连接");
            }
        }
        tile.updateTile();
    }

    @SuppressWarnings("deprecation")
    private void startActivityAndCollapseCompat(Intent intent) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            PendingIntent pi = PendingIntent.getActivity(
                this,
                PI_REQUEST_CODE,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
            );
            startActivityAndCollapse(pi);
        } else {
            startActivityAndCollapse(intent);
        }
    }
}
