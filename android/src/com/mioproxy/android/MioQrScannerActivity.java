package com.mioproxy.android;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.ImageFormat;
import android.graphics.SurfaceTexture;
import android.graphics.drawable.GradientDrawable;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Log;
import android.util.Size;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Pure-SDK Android QR code scanner (Camera2 + TextureView + ImageReader + Gallery fallback).
 * Decoding runs in Rust (`rqrr`) via {@link MioVpnBridge#nativeDecodeQr(byte[], int, int)}.
 */
public class MioQrScannerActivity extends Activity {
    private static final String TAG = "MioQrScannerActivity";
    private static final int REQ_CAMERA = 24101;
    private static final int REQ_GALLERY = 24102;
    private static final long DECODE_INTERVAL_MS = 180L;
    private static final int MAX_GALLERY_DIM = 1024;

    private TextureView previewView;
    private TextView hintLabel;
    private TextView grantCamBtn;

    private HandlerThread bgThread;
    private Handler bgHandler;
    private CameraDevice cameraDevice;
    private CameraCaptureSession captureSession;
    private ImageReader imageReader;
    private Size previewSize = new Size(640, 480);

    private final AtomicBoolean delivered = new AtomicBoolean(false);
    private final AtomicBoolean decoding = new AtomicBoolean(false);
    private volatile long lastDecodeMs = 0L;

    private boolean isZh() {
        Locale loc = getResources().getConfiguration().locale;
        return loc != null && loc.getLanguage() != null && loc.getLanguage().startsWith("zh");
    }

    private int dp(float v) {
        return Math.round(
            TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP,
                v,
                getResources().getDisplayMetrics()
            )
        );
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);

        previewView = new TextureView(this);
        root.addView(
            previewView,
            new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        );

        // Centered viewfinder frame
        int frameSize = Math.min(getResources().getDisplayMetrics().widthPixels, dp(248));
        View box = new View(this);
        GradientDrawable boxBg = new GradientDrawable();
        boxBg.setColor(Color.TRANSPARENT);
        boxBg.setCornerRadius(dp(18));
        boxBg.setStroke(dp(2.5f), Color.argb(230, 255, 255, 255));
        box.setBackground(boxBg);
        FrameLayout.LayoutParams boxLp = new FrameLayout.LayoutParams(frameSize, frameSize);
        boxLp.gravity = Gravity.CENTER;
        root.addView(box, boxLp);

        // Instruction hint below viewfinder
        hintLabel = new TextView(this);
        hintLabel.setText(isZh() ? "将二维码放入框内自动识别" : "Align QR code inside the frame");
        hintLabel.setTextColor(Color.argb(230, 255, 255, 255));
        hintLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        hintLabel.setGravity(Gravity.CENTER);
        hintLabel.setPadding(dp(20), dp(8), dp(20), dp(8));
        FrameLayout.LayoutParams hintLp = new FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.WRAP_CONTENT
        );
        hintLp.gravity = Gravity.CENTER;
        hintLp.topMargin = frameSize / 2 + dp(34);
        root.addView(hintLabel, hintLp);

        // Top close button
        TextView closeBtn = new TextView(this);
        closeBtn.setText("×");
        closeBtn.setTextColor(Color.WHITE);
        closeBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 24);
        closeBtn.setGravity(Gravity.CENTER);
        GradientDrawable closeBg = new GradientDrawable();
        closeBg.setShape(GradientDrawable.OVAL);
        closeBg.setColor(Color.argb(140, 28, 28, 30));
        closeBtn.setBackground(closeBg);
        closeBtn.setOnClickListener(v -> finishWithResult(""));
        FrameLayout.LayoutParams closeLp = new FrameLayout.LayoutParams(dp(42), dp(42));
        closeLp.gravity = Gravity.TOP | Gravity.START;
        closeLp.topMargin = dp(42);
        closeLp.leftMargin = dp(18);
        root.addView(closeBtn, closeLp);

        // Bottom action bar: optional "Grant Camera" button (shown when denied) + gallery picker
        LinearLayout bottomBar = new LinearLayout(this);
        bottomBar.setOrientation(LinearLayout.HORIZONTAL);
        bottomBar.setGravity(Gravity.CENTER);

        grantCamBtn = new TextView(this);
        grantCamBtn.setText(isZh() ? "去授权相机" : "Grant Camera");
        grantCamBtn.setTextColor(Color.WHITE);
        grantCamBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        grantCamBtn.setGravity(Gravity.CENTER);
        grantCamBtn.setPadding(dp(22), dp(12), dp(22), dp(12));
        GradientDrawable grantBg = new GradientDrawable();
        grantBg.setColor(Color.argb(235, 0, 122, 255));
        grantBg.setCornerRadius(dp(24));
        grantCamBtn.setBackground(grantBg);
        grantCamBtn.setVisibility(View.GONE);
        grantCamBtn.setOnClickListener(v -> {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M &&
                shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)) {
                requestPermissions(new String[] { Manifest.permission.CAMERA }, REQ_CAMERA);
            } else {
                try {
                    Intent settingsIntent = new Intent(
                        android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.fromParts("package", getPackageName(), null)
                    );
                    startActivity(settingsIntent);
                } catch (Throwable ignored) {
                }
            }
        });
        LinearLayout.LayoutParams grantLp = new LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        );
        grantLp.rightMargin = dp(12);
        bottomBar.addView(grantCamBtn, grantLp);

        TextView galleryBtn = new TextView(this);
        galleryBtn.setText(isZh() ? "从相册选择" : "Choose from Gallery");
        galleryBtn.setTextColor(Color.WHITE);
        galleryBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        galleryBtn.setGravity(Gravity.CENTER);
        galleryBtn.setPadding(dp(24), dp(12), dp(24), dp(12));
        GradientDrawable pillBg = new GradientDrawable();
        pillBg.setColor(Color.argb(190, 28, 28, 30));
        pillBg.setCornerRadius(dp(24));
        pillBg.setStroke(dp(1), Color.argb(90, 255, 255, 255));
        galleryBtn.setBackground(pillBg);
        galleryBtn.setOnClickListener(v -> openGalleryPicker());
        bottomBar.addView(
            galleryBtn,
            new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            )
        );

        FrameLayout.LayoutParams barLp = new FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.WRAP_CONTENT,
            FrameLayout.LayoutParams.WRAP_CONTENT
        );
        barLp.gravity = Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL;
        barLp.bottomMargin = dp(52);
        root.addView(bottomBar, barLp);

        setContentView(root);
        startBgThread();
        setupTextureListener();
    }

    private void setupTextureListener() {
        previewView.setSurfaceTextureListener(new TextureView.SurfaceTextureListener() {
            @Override
            public void onSurfaceTextureAvailable(SurfaceTexture surface, int width, int height) {
                ensureCameraAndOpen();
            }

            @Override
            public void onSurfaceTextureSizeChanged(SurfaceTexture surface, int width, int height) {
            }

            @Override
            public boolean onSurfaceTextureDestroyed(SurfaceTexture surface) {
                closeCamera();
                return true;
            }

            @Override
            public void onSurfaceTextureUpdated(SurfaceTexture surface) {
            }
        });
        if (previewView.isAvailable()) {
            ensureCameraAndOpen();
        }
    }

    private void ensureCameraAndOpen() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M &&
            checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] { Manifest.permission.CAMERA }, REQ_CAMERA);
            return;
        }
        openCamera();
    }

    @Override
    protected void onResume() {
        super.onResume();
        boolean hasCam =
            Build.VERSION.SDK_INT < Build.VERSION_CODES.M ||
            checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED;
        if (hasCam) {
            if (grantCamBtn != null) {
                grantCamBtn.setVisibility(View.GONE);
            }
            if (hintLabel != null) {
                hintLabel.setText(isZh() ? "将二维码放入框内自动识别" : "Align QR code inside the frame");
            }
            if (cameraDevice == null && previewView != null && previewView.isAvailable()) {
                openCamera();
            }
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQ_CAMERA) {
            if (grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                if (grantCamBtn != null) {
                    grantCamBtn.setVisibility(View.GONE);
                }
                showHint(isZh() ? "将二维码放入框内自动识别" : "Align QR code inside the frame");
                openCamera();
            } else {
                if (grantCamBtn != null) {
                    grantCamBtn.setVisibility(View.VISIBLE);
                }
                showHint(isZh() ? "未授予相机权限，可从相册选择二维码" : "Camera permission denied. Use Gallery instead.");
            }
        }
    }

    private void openGalleryPicker() {
        Intent intent = new Intent(Intent.ACTION_GET_CONTENT);
        intent.setType("image/*");
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        try {
            startActivityForResult(intent, REQ_GALLERY);
        } catch (Throwable t) {
            showHint(isZh() ? "无法打开相册" : "Failed to open gallery");
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQ_GALLERY || resultCode != RESULT_OK || data == null) {
            return;
        }
        Uri uri = data.getData();
        if (uri == null) {
            return;
        }
        Handler h = bgHandler;
        if (h == null) {
            return;
        }
        h.post(() -> decodeGalleryUri(uri));
    }

    private void decodeGalleryUri(Uri uri) {
        try {
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            try (InputStream is = getContentResolver().openInputStream(uri)) {
                if (is == null) {
                    showHint(isZh() ? "读取图片失败" : "Failed to read image");
                    return;
                }
                BitmapFactory.decodeStream(is, null, bounds);
            }
            int sample = 1;
            int maxDim = Math.max(bounds.outWidth, bounds.outHeight);
            while (maxDim / sample > MAX_GALLERY_DIM) {
                sample *= 2;
            }
            BitmapFactory.Options opts = new BitmapFactory.Options();
            opts.inSampleSize = sample;
            Bitmap bmp;
            try (InputStream is = getContentResolver().openInputStream(uri)) {
                if (is == null) {
                    showHint(isZh() ? "读取图片失败" : "Failed to read image");
                    return;
                }
                bmp = BitmapFactory.decodeStream(is, null, opts);
            }
            if (bmp == null) {
                showHint(isZh() ? "无法解析图片" : "Unable to decode image");
                return;
            }
            int w = bmp.getWidth();
            int h = bmp.getHeight();
            int[] pixels = new int[w * h];
            bmp.getPixels(pixels, 0, w, 0, 0, w, h);
            bmp.recycle();

            byte[] luma = new byte[w * h];
            for (int i = 0; i < pixels.length; i++) {
                int p = pixels[i];
                int r = (p >> 16) & 0xFF;
                int g = (p >> 8) & 0xFF;
                int b = p & 0xFF;
                luma[i] = (byte) ((r * 77 + g * 150 + b * 29) >> 8);
            }
            String decoded = MioVpnBridge.nativeDecodeQr(luma, w, h);
            if (decoded != null && !decoded.trim().isEmpty()) {
                finishWithResult(decoded.trim());
            } else {
                showHint(isZh() ? "图片中未识别到二维码" : "No QR code found in image");
            }
        } catch (Throwable t) {
            Log.w(TAG, "Gallery QR decode failed: " + t.getMessage());
            showHint(isZh() ? "二维码解析失败" : "QR decode failed");
        }
    }

    private void showHint(String message) {
        runOnUiThread(() -> {
            if (hintLabel != null) {
                hintLabel.setText(message);
            }
        });
    }

    private void startBgThread() {
        if (bgThread != null) {
            return;
        }
        bgThread = new HandlerThread("mio-qr-camera");
        bgThread.start();
        bgHandler = new Handler(bgThread.getLooper());
    }

    private void stopBgThread() {
        HandlerThread t = bgThread;
        bgThread = null;
        bgHandler = null;
        if (t != null) {
            t.quitSafely();
            try {
                t.join(400);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        }
    }

    private void openCamera() {
        if (cameraDevice != null || delivered.get()) {
            return;
        }
        CameraManager cm = (CameraManager) getSystemService(Context.CAMERA_SERVICE);
        if (cm == null) {
            showHint(isZh() ? "相机不可用，请从相册选择" : "Camera unavailable. Use Gallery instead.");
            return;
        }
        try {
            String targetId = null;
            for (String id : cm.getCameraIdList()) {
                CameraCharacteristics cc = cm.getCameraCharacteristics(id);
                Integer facing = cc.get(CameraCharacteristics.LENS_FACING);
                if (facing != null && facing == CameraCharacteristics.LENS_FACING_BACK) {
                    targetId = id;
                    break;
                }
            }
            if (targetId == null) {
                String[] all = cm.getCameraIdList();
                if (all.length > 0) {
                    targetId = all[0];
                }
            }
            if (targetId == null) {
                showHint(isZh() ? "未检测到相机，请从相册选择" : "No camera detected. Use Gallery instead.");
                return;
            }

            CameraCharacteristics cc = cm.getCameraCharacteristics(targetId);
            StreamConfigurationMap map = cc.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            if (map != null) {
                Size[] yuvSizes = map.getOutputSizes(ImageFormat.YUV_420_888);
                if (yuvSizes != null && yuvSizes.length > 0) {
                    previewSize = pickScanSize(yuvSizes);
                }
            }

            imageReader = ImageReader.newInstance(
                previewSize.getWidth(),
                previewSize.getHeight(),
                ImageFormat.YUV_420_888,
                2
            );
            imageReader.setOnImageAvailableListener(reader -> {
                Image img = reader.acquireLatestImage();
                if (img == null) {
                    return;
                }
                try {
                    long now = System.currentTimeMillis();
                    if (delivered.get() || now - lastDecodeMs < DECODE_INTERVAL_MS || !decoding.compareAndSet(false, true)) {
                        return;
                    }
                    lastDecodeMs = now;
                    try {
                        Image.Plane yPlane = img.getPlanes()[0];
                        int w = img.getWidth();
                        int h = img.getHeight();
                        ByteBuffer buf = yPlane.getBuffer();
                        int rowStride = yPlane.getRowStride();
                        int pixelStride = yPlane.getPixelStride();
                        byte[] luma = new byte[w * h];
                        if (pixelStride == 1 && rowStride == w) {
                            buf.get(luma, 0, w * h);
                        } else {
                            byte[] rowBuf = new byte[rowStride];
                            for (int y = 0; y < h; y++) {
                                buf.position(y * rowStride);
                                int copyLen = Math.min(rowStride, buf.remaining());
                                buf.get(rowBuf, 0, copyLen);
                                for (int x = 0; x < w; x++) {
                                    luma[y * w + x] = rowBuf[x * pixelStride];
                                }
                            }
                        }
                        String decoded = MioVpnBridge.nativeDecodeQr(luma, w, h);
                        if (decoded != null && !decoded.trim().isEmpty()) {
                            finishWithResult(decoded.trim());
                        }
                    } finally {
                        decoding.set(false);
                    }
                } catch (Throwable t) {
                    Log.w(TAG, "Frame decode error: " + t.getMessage());
                } finally {
                    img.close();
                }
            }, bgHandler);

            cm.openCamera(targetId, new CameraDevice.StateCallback() {
                @Override
                public void onOpened(CameraDevice camera) {
                    cameraDevice = camera;
                    startPreviewSession();
                }

                @Override
                public void onDisconnected(CameraDevice camera) {
                    camera.close();
                    cameraDevice = null;
                }

                @Override
                public void onError(CameraDevice camera, int error) {
                    camera.close();
                    cameraDevice = null;
                    showHint(isZh() ? "打开相机失败，请从相册选择" : "Camera error. Use Gallery instead.");
                }
            }, bgHandler);
        } catch (Throwable t) {
            Log.w(TAG, "openCamera failed: " + t.getMessage());
            showHint(isZh() ? "打开相机失败，请从相册选择" : "Camera unavailable. Use Gallery instead.");
        }
    }

    private Size pickScanSize(Size[] choices) {
        Size best = choices[0];
        int bestScore = Integer.MAX_VALUE;
        for (Size s : choices) {
            int w = s.getWidth();
            int h = s.getHeight();
            if (w < 320 || h < 240) {
                continue;
            }
            int score = Math.abs(w - 640) + Math.abs(h - 480);
            if (score < bestScore) {
                bestScore = score;
                best = s;
            }
        }
        return best;
    }

    private void startPreviewSession() {
        CameraDevice cam = cameraDevice;
        ImageReader reader = imageReader;
        SurfaceTexture tex = previewView != null ? previewView.getSurfaceTexture() : null;
        if (cam == null || reader == null || tex == null) {
            return;
        }
        try {
            tex.setDefaultBufferSize(previewSize.getWidth(), previewSize.getHeight());
            Surface previewSurface = new Surface(tex);
            Surface readerSurface = reader.getSurface();
            CaptureRequest.Builder req = cam.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            req.addTarget(previewSurface);
            req.addTarget(readerSurface);
            req.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);

            cam.createCaptureSession(
                Arrays.asList(previewSurface, readerSurface),
                new CameraCaptureSession.StateCallback() {
                    @Override
                    public void onConfigured(CameraCaptureSession session) {
                        if (cameraDevice == null) {
                            return;
                        }
                        captureSession = session;
                        try {
                            session.setRepeatingRequest(req.build(), null, bgHandler);
                        } catch (Throwable t) {
                            Log.w(TAG, "Repeating request failed: " + t.getMessage());
                        }
                    }

                    @Override
                    public void onConfigureFailed(CameraCaptureSession session) {
                        showHint(isZh() ? "相机预览初始化失败，请从相册选择" : "Preview init failed. Use Gallery instead.");
                    }
                },
                bgHandler
            );
        } catch (Throwable t) {
            Log.w(TAG, "startPreviewSession failed: " + t.getMessage());
        }
    }

    private void closeCamera() {
        CameraCaptureSession sess = captureSession;
        captureSession = null;
        if (sess != null) {
            try {
                sess.close();
            } catch (Throwable ignored) {
            }
        }
        CameraDevice cam = cameraDevice;
        cameraDevice = null;
        if (cam != null) {
            try {
                cam.close();
            } catch (Throwable ignored) {
            }
        }
        ImageReader reader = imageReader;
        imageReader = null;
        if (reader != null) {
            try {
                reader.close();
            } catch (Throwable ignored) {
            }
        }
    }

    private void finishWithResult(String value) {
        if (delivered.compareAndSet(false, true)) {
            MioVpnBridge.deliverQrResult(value != null ? value : "");
        }
        runOnUiThread(() -> {
            closeCamera();
            finish();
        });
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        finishWithResult("");
    }

    @Override
    protected void onDestroy() {
        if (delivered.compareAndSet(false, true)) {
            MioVpnBridge.deliverQrResult("");
        }
        closeCamera();
        stopBgThread();
        super.onDestroy();
    }
}
