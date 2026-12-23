package com.github.gothicpixie.thermalpicker;

import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.provider.OpenableColumns;
import android.view.WindowInsets;
import android.window.OnBackInvokedDispatcher;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.ArrayList;

/** Shows the app, which is written in Rust, and asks Android for what only Java can. */
public class MainActivity extends NativeActivity {
    static {
        System.loadLibrary("thermal_picker");
    }

    private static final int CHOOSE = 1;
    /** No thermal photo is nearly as large, and phones have little memory. */
    private static final int LARGEST = 64 << 20;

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
            // It may have to be downloaded first.
            new Thread(() -> read(uri)).start();
        }
    }

    private void read(Uri uri) {
        String name = "Photo";
        try {
            name = nameOf(uri);
            try (InputStream input = getContentResolver().openInputStream(uri)) {
                ByteArrayOutputStream file = new ByteArrayOutputStream();
                byte[] part = new byte[1 << 16];
                for (int count = input.read(part); count >= 0; count = input.read(part)) {
                    file.write(part, 0, count);
                    if (file.size() > LARGEST) {
                        chosen(name, null, name + " is too large to be a thermal photo.");
                        return;
                    }
                }
                chosen(name, file.toByteArray(), null);
            }
        } catch (Exception error) {
            chosen(name, null, name + " could not be opened: " + error.getLocalizedMessage());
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
    void share(String[] names) {
        ArrayList<Uri> files = new ArrayList<>();
        for (String name : names) {
            files.add(ExportedFiles.uri(name));
        }
        Intent intent = new Intent(Intent.ACTION_SEND_MULTIPLE)
                .setType("*/*")
                .putParcelableArrayListExtra(Intent.EXTRA_STREAM, files)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        ClipData clip = ClipData.newUri(getContentResolver(), names[0], files.get(0));
        for (Uri file : files.subList(1, files.size())) {
            clip.addItem(getContentResolver(), new ClipData.Item(file));
        }
        intent.setClipData(clip);
        runOnUiThread(() -> startActivity(Intent.createChooser(intent, null)));
    }
}
