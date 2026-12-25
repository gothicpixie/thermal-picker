package com.github.gothicpixie.thermalpicker;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.util.Locale;

/** Lets the apps that someone shares an exported photo with read it, and nothing else. */
public class ExportedFiles extends ContentProvider {
    /** `path` is that of a file in the folder for exports. */
    static Uri uri(String path) {
        return new Uri.Builder()
                .scheme("content")
                .authority("com.github.gothicpixie.thermalpicker.files")
                .path(path)
                .build();
    }

    private File file(Uri uri) throws FileNotFoundException {
        File file = new File(getContext().getCacheDir(), "export");
        for (String name : uri.getPathSegments()) {
            // Also keeps ".." and the like out.
            File[] found = file.listFiles((parent, other) -> other.equals(name));
            if (found == null || found.length != 1) {
                throw new FileNotFoundException(uri.getPath());
            }
            file = found[0];
        }
        if (!file.isFile()) {
            throw new FileNotFoundException(uri.getPath());
        }
        return file;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String where, String[] with, String order) {
        try {
            File file = file(uri);
            if (columns == null) {
                columns = new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
            }
            MatrixCursor found = new MatrixCursor(columns, 1);
            // Anything else that is asked for stays empty.
            found.newRow()
                    .add(OpenableColumns.DISPLAY_NAME, file.getName())
                    .add(OpenableColumns.SIZE, file.length());
            return found;
        } catch (FileNotFoundException error) {
            return null;
        }
    }

    @Override
    public String getType(Uri uri) {
        String name = String.valueOf(uri.getLastPathSegment()).toLowerCase(Locale.ROOT);
        if (name.endsWith(".csv")) {
            return "text/csv";
        }
        if (name.endsWith(".png")) {
            return "image/png";
        }
        return name.endsWith(".jpg") || name.endsWith(".jpeg")
                ? "image/jpeg" : "application/octet-stream";
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String where, String[] with) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String where, String[] with) {
        throw new UnsupportedOperationException();
    }
}
