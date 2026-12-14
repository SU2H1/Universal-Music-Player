package io.github.su2h1.universalmusicplayer;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;

/**
 * The log's day files for Android's share sheet (Show Log's Share Log..., the user's report on
 * 1.1 of 2026-12-14: "Open log folder" did nothing, as the folder lies in the app's own storage):
 * content://io.github.su2h1.universalmusicplayer.logs/2026-12-14.log is that day's file in the
 * log folder (applog::folder(): the app's files, data/realhires/logs). Only such names are
 * served, only to read, and only to an app that was granted them by a share (the provider is not
 * exported); its name and size are answered for the apps that ask (OpenableColumns).
 */
public class LogProvider extends ContentProvider {
    static final String AUTHORITY = "io.github.su2h1.universalmusicplayer.logs";
    /** XDG_DATA_HOME is the files folder's data/ (android.rs), the log is realhires/logs/ in it. */
    static final String LOGS = "data/realhires/logs/";

    /** A day file's name: 2026-12-14.log (applog::file_name()). */
    static boolean isLogName(String name) {
        return name != null && name.matches("[0-9]{4}-[0-9]{2}-[0-9]{2}\\.log");
    }

    static Uri uri(String name) {
        return Uri.parse("content://" + AUTHORITY + "/" + name);
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    /** The day file of `uri`, which must lie in the log folder, also after resolving links. */
    private File file(Uri uri) throws FileNotFoundException {
        String name = uri.getLastPathSegment();
        if (!isLogName(name) || getContext() == null) {
            throw new FileNotFoundException(String.valueOf(uri));
        }
        String path;
        try {
            String dir = new File(getContext().getFilesDir(), LOGS).getCanonicalPath() + File.separator;
            path = new File(dir, name).getCanonicalPath();
            if (!path.startsWith(dir)) {
                throw new FileNotFoundException(String.valueOf(uri));
            }
        } catch (IOException e) {
            throw new FileNotFoundException(String.valueOf(uri));
        }
        File f = new File(path);
        if (!f.isFile()) {
            throw new FileNotFoundException(String.valueOf(uri));
        }
        return f;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException(String.valueOf(uri));
        }
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public String getType(Uri uri) {
        return "text/plain";
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        File f;
        try {
            f = file(uri);
        } catch (FileNotFoundException e) {
            return null;
        }
        String[] columns = projection != null ? projection : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        Object[] row = new Object[columns.length];
        for (int i = 0; i < columns.length; i++) {
            if (OpenableColumns.DISPLAY_NAME.equals(columns[i])) {
                row[i] = "Universal Music Player " + f.getName();
            } else if (OpenableColumns.SIZE.equals(columns[i])) {
                row[i] = f.length();
            }
        }
        MatrixCursor cursor = new MatrixCursor(columns, 1);
        cursor.addRow(row);
        return cursor;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        return 0;
    }
}
