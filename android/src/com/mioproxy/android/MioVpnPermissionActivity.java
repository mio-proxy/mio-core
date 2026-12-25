package com.mioproxy.android;

import android.app.Activity;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;

public class MioVpnPermissionActivity extends Activity {
    public static final String APPROVAL_EXTRA = "approval";
    private static final int REQUEST_CODE = 23141;

    @SuppressWarnings("deprecation")
    private Intent extractApprovalIntent() {
        Intent src = getIntent();
        if (src == null) {
            return null;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return src.getParcelableExtra(APPROVAL_EXTRA, Intent.class);
        }
        return src.getParcelableExtra(APPROVAL_EXTRA);
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        Intent approval = extractApprovalIntent();
        if (approval == null) {
            MioVpnBridge.markWanted(getApplicationContext(), false);
            MioVpnBridge.updateLocalState("error: VPN authorization request was lost");
            finish();
            return;
        }
        startActivityForResult(approval, REQUEST_CODE);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (requestCode != REQUEST_CODE || resultCode != RESULT_OK) {
            MioVpnBridge.markWanted(getApplicationContext(), false);
            MioVpnBridge.updateLocalState("error: Android VPN authorization was denied");
        } else {
            MioVpnBridge.launchService(getApplicationContext());
        }
        finish();
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        MioVpnBridge.markWanted(getApplicationContext(), false);
        MioVpnBridge.updateLocalState("error: Android VPN authorization was denied");
        finish();
    }
}
