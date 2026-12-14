package io.github.su2h1.universalmusicplayer;

import android.content.pm.PackageManager;
import android.media.browse.MediaBrowser;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.service.media.MediaBrowserService;

import java.util.List;

/**
 * Android Auto connects here (APK 1.1, issue #13 item 38): the app's media session (the one of
 * the lock screen and the notification, {@link Media}) and the library to browse
 * ({@link Auto#children}): four tabs (Recently Played, Playlists, Albums, Artists), albums as
 * a grid and songs as a list. Only Android Auto, the Google app (voice), the system and the app
 * itself may browse it, so other apps cannot read the library's titles.
 */
public class AutoService extends MediaBrowserService {
    private static final String ROOT = "root";
    /** Android Auto, the Google app and Assistant in the car, Android's own media controls. */
    private static final String[] CALLERS = {
        "com.google.android.projection.gearhead",
        "com.google.android.googlequicksearchbox",
        "com.google.android.carassistant",
        "com.android.systemui",
    };
    private final Handler main = new Handler(Looper.getMainLooper());

    @Override
    public void onCreate() {
        super.onCreate();
        setSessionToken(Media.session(this).getSessionToken());
    }

    private boolean allowed(String pkg, int uid) {
        if (uid == Process.myUid() || uid == Process.SYSTEM_UID) {
            return true;
        }
        for (String k : CALLERS) {
            if (k.equals(pkg)) {
                return true;
            }
        }
        // a car's own media app (Android Automotive), signed with the system's key
        return getPackageManager().checkSignatures("android", pkg) == PackageManager.SIGNATURE_MATCH;
    }

    @Override
    public BrowserRoot onGetRoot(String clientPackageName, int clientUid, Bundle rootHints) {
        if (!allowed(clientPackageName, clientUid)) {
            return null;
        }
        Bundle extras = new Bundle();
        extras.putInt(Auto.BROWSABLE_HINT, Auto.GRID);
        extras.putInt(Auto.PLAYABLE_HINT, Auto.LIST);
        return new BrowserRoot(ROOT, extras);
    }

    @Override
    public void onLoadChildren(final String parentId, final Result<List<MediaBrowser.MediaItem>> result) {
        // the tree is read away from the main thread, and the answer goes back on it
        result.detach();
        new Thread(new Runnable() {
            @Override
            public void run() {
                final List<MediaBrowser.MediaItem> items = Auto.children(AutoService.this, parentId);
                main.post(new Runnable() {
                    @Override
                    public void run() {
                        result.sendResult(items);
                    }
                });
            }
        }, "android-auto-tree").start();
    }
}
