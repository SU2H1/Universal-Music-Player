package io.github.su2h1.universalmusicplayer;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;

/**
 * The albums' covers for Android Auto (APK 1.1, issue #13 item 38): the car reads them as
 * content://io.github.su2h1.universalmusicplayer.art/<name>.png, which is the cover of that name
 * in the app's covers folder (made for the library's pages). Only those files are served, only
 * to read; any other name is refused.
 */
public class ArtProvider extends ContentProvider {
    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        String name = uri.getLastPathSegment();
        if (name == null || name.contains("..") || !name.matches("[0-9a-f]{40}\\.png") || !"r".equals(mode) || getContext() == null) {
            throw new FileNotFoundException(String.valueOf(uri));
        }
        // (and the file must lie in the covers folder, also after resolving links)
        String path;
        try {
            String dir = new File(getContext().getFilesDir(), Auto.COVERS).getCanonicalPath() + File.separator;
            path = new File(dir, name).getCanonicalPath();
            if (!path.startsWith(dir)) {
                throw new FileNotFoundException(String.valueOf(uri));
            }
        } catch (IOException e) {
            throw new FileNotFoundException(String.valueOf(uri));
        }
        File f = new File(path);
        if (f.length() == 0) {
            throw new FileNotFoundException(String.valueOf(uri)); // missing, or the "no cover" mark
        }
        return ParcelFileDescriptor.open(f, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public String getType(Uri uri) {
        return "image/png";
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        return null;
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
