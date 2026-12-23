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

/** Lets the apps that someone shares an exported photo with read it, and nothing else. */
public class ExportedFiles extends ContentProvider {
    static Uri uri(String name) {
        return new Uri.Builder()
                .scheme("content")
                .authority("com.github.gothicpixie.thermalpicker.files")
                .appendPath(name)
                .build();
    }

    private File file(Uri uri) throws FileNotFoundException {
        String name = uri.getLastPathSegment();
        // Also keeps ".." and the like out.
        File folder = new File(getContext().getFilesDir(), "export");
        File[] files = folder.listFiles((parent, other) -> other.equals(name));
        if (files == null || files.length != 1) {
            throw new FileNotFoundException(name);
        }
        return files[0];
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String where, String[] with, String order) {
        try {
            File file = file(uri);
            String[] both = {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
            MatrixCursor found = new MatrixCursor(both, 1);
            found.addRow(new Object[] {file.getName(), file.length()});
            return found;
        } catch (FileNotFoundException error) {
            return null;
        }
    }

    @Override
    public String getType(Uri uri) {
        return uri.getLastPathSegment().endsWith(".csv") ? "text/csv" : "image/png";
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
