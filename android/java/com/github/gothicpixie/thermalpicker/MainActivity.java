package com.github.gothicpixie.thermalpicker;

import android.Manifest;
import android.app.NativeActivity;
import android.app.PendingIntent;
import android.content.ActivityNotFoundException;
import android.content.BroadcastReceiver;
import android.content.ClipData;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Insets;
import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.view.WindowInsets;
import android.window.OnBackInvokedDispatcher;
import java.io.ByteArrayOutputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;

/** Shows the app, which is written in Rust, and asks Android for what only Java can. */
public class MainActivity extends NativeActivity {
    static {
        System.loadLibrary("thermal_picker");
    }

    private static final int CHOOSE = 1;
    private static final int ALLOW = 2;
    private static final String ANSWERED = "com.github.gothicpixie.thermalpicker.ANSWERED";
    /** No thermal photo is nearly as large, and phones have little memory. */
    private static final int LARGEST = 64 << 20;

    /** The photo that was chosen last. */
    private Uri latest;

    /**
     * The cameras that are open, and their names. Whoever opens them holds this lock while Android
     * asks for permission, so the main thread must never wait for it.
     */
    private final List<UsbDeviceConnection> cameras = new ArrayList<>();
    private final List<String> cameraNames = new ArrayList<>();
    /** Opens once Android has the answer to whether the app may use cameras. */
    private volatile CountDownLatch answered = new CountDownLatch(0);

    // These are in src/system/android.rs.

    /** A photo was chosen. Either `file` or `problem` is null. */
    private static native void chosen(String name, byte[] file, String problem);

    /** How many pixels are covered by the clock, the keyboard and so on. */
    private static native void covered(int left, int top, int right, int bottom);

    /** The app sleeps while it is not in front. */
    private static native void inFront(boolean is);

    // Android 14 and older still need to be told to show the app behind their bars.
    @SuppressWarnings("deprecation")
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().getDecorView().setOnApplyWindowInsetsListener((view, all) -> {
            Insets now = all.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            covered(now.left, now.top, now.right, now.bottom);
            return all;
        });
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::onBackPressed);
        }
    }

    // NativeActivity then waits for the Rust side, which has to know by that time.

    @Override
    protected void onResume() {
        inFront(true);
        super.onResume();
    }

    @Override
    protected void onPause() {
        inFront(false);
        super.onPause();
    }

    /** Leaves the app as the home button does. Otherwise the open photo would be gone. */
    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        moveTaskToBack(true);
    }

    /**
     * Android wants to wait here until the Rust side has ended, but winit never ends it, and it
     * could not start a second time in this process. Everything is saved by now. If the app is
     * needed again, Android starts a new process.
     */
    @Override
    protected void onDestroy() {
        Process.killProcess(Process.myPid());
        super.onDestroy();
    }

    /** Shows the system's file picker. The app can only read what is chosen there. */
    void choose() {
        runOnUiThread(() -> {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*")
                    // Android does not know the files of some cameras.
                    .putExtra(Intent.EXTRA_MIME_TYPES,
                            new String[] {"image/*", "application/octet-stream"});
            try {
                startActivityForResult(intent, CHOOSE);
            } catch (ActivityNotFoundException error) {
                chosen("", null, "This device has no app to choose a photo with.");
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request == CHOOSE && result == RESULT_OK && data != null && data.getData() != null) {
            Uri uri = data.getData();
            synchronized (this) {
                latest = uri;
            }
            // It may have to be downloaded first.
            new Thread(() -> read(uri)).start();
        }
    }

    private void read(Uri uri) {
        String name = "Photo";
        byte[] file = null;
        String problem = null;
        try {
            name = nameOf(uri);
            file = contentOf(uri);
            if (file == null) {
                problem = name + " is too large to be a thermal photo.";
            }
        } catch (Exception | OutOfMemoryError error) {
            String why = error.getLocalizedMessage();
            problem = name + " could not be opened" + (why == null ? "." : ": " + why);
        }
        // Another photo may have been chosen while this one was downloaded.
        synchronized (this) {
            if (uri == latest) {
                chosen(name, file, problem);
            }
        }
    }

    /** Null if it is too large. */
    private byte[] contentOf(Uri uri) throws IOException {
        try (InputStream input = getContentResolver().openInputStream(uri)) {
            if (input == null) {
                throw new IOException();
            }
            ByteArrayOutputStream file = new ByteArrayOutputStream();
            byte[] part = new byte[1 << 16];
            for (int count = input.read(part); count >= 0; count = input.read(part)) {
                if (file.size() + count > LARGEST) {
                    return null;
                }
                file.write(part, 0, count);
            }
            return file.toByteArray();
        }
    }

    private String nameOf(Uri uri) {
        String[] columns = {OpenableColumns.DISPLAY_NAME};
        try (Cursor found = getContentResolver().query(uri, columns, null, null, null)) {
            boolean hasName = found != null && found.moveToFirst() && !found.isNull(0);
            return hasName ? found.getString(0) : "Photo";
        }
    }

    /** Shows what can be done with these files, which are in the folder of ExportedFiles. */
    void share(String[] paths) {
        ArrayList<Uri> files = new ArrayList<>();
        for (String path : paths) {
            files.add(ExportedFiles.uri(path));
        }
        Intent intent = new Intent()
                .setType("*/*")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (files.size() == 1) {
            intent.setAction(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, files.get(0));
        } else {
            intent.setAction(Intent.ACTION_SEND_MULTIPLE)
                    .putParcelableArrayListExtra(Intent.EXTRA_STREAM, files);
        }
        ClipData clip = ClipData.newUri(getContentResolver(), null, files.get(0));
        for (Uri file : files.subList(1, files.size())) {
            clip.addItem(getContentResolver(), new ClipData.Item(file));
        }
        intent.setClipData(clip);
        runOnUiThread(() -> startActivity(Intent.createChooser(intent, null)));
    }

    /**
     * Opens every USB camera. Asks for permission if needed, and waits for the answers, so this
     * must not be called in the main thread. Returns how many there are, or -1 if the app is not
     * allowed to use any of them.
     */
    int openCameras() throws InterruptedException {
        synchronized (cameras) {
            closeCameras();
            UsbManager usb = getSystemService(UsbManager.class);
            List<UsbDevice> found = new ArrayList<>();
            if (usb != null) {
                for (UsbDevice device : usb.getDeviceList().values()) {
                    if (isCamera(device)) {
                        found.add(device);
                    }
                }
            }
            if (found.isEmpty()) {
                return 0;
            }
            // Without this, Android refuses USB cameras without asking.
            if (!mayUseCameras()) {
                answered = new CountDownLatch(1);
                runOnUiThread(() ->
                        requestPermissions(new String[] {Manifest.permission.CAMERA}, ALLOW));
                answered.await();
                if (!mayUseCameras()) {
                    return -1;
                }
            }
            boolean isRefused = false;
            for (UsbDevice device : found) {
                if (!usb.hasPermission(device)) {
                    ask(usb, device);
                }
                if (!usb.hasPermission(device)) {
                    // It may also have been unplugged.
                    isRefused |= usb.getDeviceList().containsKey(device.getDeviceName());
                    continue;
                }
                UsbDeviceConnection camera = usb.openDevice(device);
                if (camera != null) {
                    String name = device.getProductName();
                    cameras.add(camera);
                    cameraNames.add(name == null ? "USB camera" : name);
                }
            }
            return cameras.isEmpty() && isRefused ? -1 : cameras.size();
        }
    }

    String cameraName(int i) {
        return cameraNames.get(i);
    }

    /** The number of the open file, which the Rust side uses to talk to the camera. */
    int cameraFile(int i) {
        return cameras.get(i).getFileDescriptor();
    }

    void closeCameras() {
        synchronized (cameras) {
            for (UsbDeviceConnection camera : cameras) {
                camera.close();
            }
            cameras.clear();
            cameraNames.clear();
        }
    }

    private static boolean isCamera(UsbDevice device) {
        for (int i = 0; i < device.getInterfaceCount(); i++) {
            if (device.getInterface(i).getInterfaceClass() == UsbConstants.USB_CLASS_VIDEO) {
                return true;
            }
        }
        return false;
    }

    private boolean mayUseCameras() {
        return checkSelfPermission(Manifest.permission.CAMERA)
                == PackageManager.PERMISSION_GRANTED;
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        if (request == ALLOW) {
            answered.countDown();
        }
    }

    /** Asks whether the app may use this device, and waits for the answer. */
    private void ask(UsbManager usb, UsbDevice device) throws InterruptedException {
        CountDownLatch done = new CountDownLatch(1);
        BroadcastReceiver receiver = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                done.countDown();
            }
        };
        IntentFilter filter = new IntentFilter(ANSWERED);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED);
        } else {
            registerReceiver(receiver, filter);
        }
        try {
            Intent intent = new Intent(ANSWERED).setPackage(getPackageName());
            usb.requestPermission(device, PendingIntent.getBroadcast(
                    this, 0, intent, PendingIntent.FLAG_IMMUTABLE));
            done.await();
        } finally {
            unregisterReceiver(receiver);
        }
    }

    /** Returns what went wrong, or null. No permission is needed for the app's own photos. */
    String savePhoto(String name, byte[] file) {
        ContentValues about = new ContentValues();
        about.put(MediaStore.Images.Media.DISPLAY_NAME, name);
        about.put(MediaStore.Images.Media.MIME_TYPE, "image/png");
        about.put(MediaStore.Images.Media.RELATIVE_PATH,
                Environment.DIRECTORY_PICTURES + "/Thermal Picker");
        // Other apps do not see it until it is complete.
        about.put(MediaStore.Images.Media.IS_PENDING, 1);
        Uri photo = null;
        try {
            photo = getContentResolver().insert(
                    MediaStore.Images.Media.EXTERNAL_CONTENT_URI, about);
            if (photo == null) {
                return "Android has no place for it.";
            }
            try (ParcelFileDescriptor place = getContentResolver().openFileDescriptor(photo, "w")) {
                if (place == null) {
                    throw new IOException("Android has no place for it.");
                }
                try (FileOutputStream output = new FileOutputStream(place.getFileDescriptor())) {
                    output.write(file);
                    // Otherwise it would be empty if the battery ran out in the next seconds.
                    output.getFD().sync();
                }
            }
            ContentValues done = new ContentValues();
            done.put(MediaStore.Images.Media.IS_PENDING, 0);
            getContentResolver().update(photo, done, null, null);
            return null;
        } catch (Exception error) {
            try {
                if (photo != null) {
                    getContentResolver().delete(photo, null, null);
                }
            } catch (Exception ignored) {
                // What went wrong first says more.
            }
            String why = error.getLocalizedMessage();
            return why == null ? error.toString() : why;
        }
    }
}
