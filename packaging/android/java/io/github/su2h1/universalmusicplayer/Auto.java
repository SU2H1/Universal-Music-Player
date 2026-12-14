package io.github.su2h1.universalmusicplayer;

import android.content.Context;
import android.media.MediaDescription;
import android.media.browse.MediaBrowser;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;

/**
 * Android Auto (APK 1.1, issue #13 item 38): the library as a car's screen browses it, and what is
 * chosen there. The app writes its library as a tree to {@link #TREE} whenever it changes
 * (androidauto.rs: the tabs Recently Played, Playlists, Albums and Artists, each item with its id,
 * title, subtitle, cover and whether it is played or opened), so the car can browse it even
 * while the app is not running; {@link AutoService} hands it to the car, and the covers come
 * from {@link ArtProvider}. Playing goes to the app through {@link UmpActivity#autoPlay} and
 * {@link UmpActivity#autoSearch}; when the app is not running, the car shows the app's message
 * that it must be opened on the phone (Android does not let a service open it by itself).
 */
final class Auto {
    /** The tree, under the app's files folder (XDG_DATA_HOME = files/data, then "realhires"). */
    static final String TREE = "data/realhires/android-auto.json";
    /** The covers folder of the app (covers::cache_dir() on Android). */
    static final String COVERS = "data/realhires/covers/";
    /** ArtProvider's authority (AndroidManifest.xml). */
    static final String ART = "io.github.su2h1.universalmusicplayer.art";
    // the content style hints of Android Auto (androidx.media.utils.MediaConstants)
    static final String BROWSABLE_HINT = "android.media.browse.CONTENT_STYLE_BROWSABLE_HINT";
    static final String PLAYABLE_HINT = "android.media.browse.CONTENT_STYLE_PLAYABLE_HINT";
    static final int LIST = 1, GRID = 2;

    private static JSONObject tree;
    private static long treeTime = -1;
    // the app's texts in its language, from the tree (English until it has been written)
    static String notRunning = "Open Universal Music Player on your phone, then choose the music here again.";
    static String noLibrary = "Open Universal Music Player on your phone once, so that its library can be listed here.";

    private Auto() {}

    private static String read(File f) throws IOException {
        InputStream in = new FileInputStream(f);
        try {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) > 0) {
                out.write(buf, 0, n);
            }
            return out.toString("UTF-8");
        } finally {
            in.close();
        }
    }

    /** The tree as the app wrote it last (read again when the file changed), or null. */
    static synchronized JSONObject tree(Context c) {
        File f = new File(c.getFilesDir(), TREE);
        long t = f.lastModified(); // 0 when there is none
        if (t != treeTime) {
            treeTime = t;
            tree = null;
            if (t != 0) {
                try {
                    tree = new JSONObject(read(f));
                    JSONObject texts = tree.optJSONObject("texts");
                    if (texts != null) {
                        notRunning = texts.optString("not_running", notRunning);
                        noLibrary = texts.optString("no_library", noLibrary);
                    }
                } catch (IOException | JSONException e) {
                    Log.w("UniversalMusicPlayer", "The library for Android Auto could not be read: " + e);
                }
            }
        }
        return tree;
    }

    /** The items under `parent` ("root" for the tabs). */
    static List<MediaBrowser.MediaItem> children(Context c, String parent) {
        List<MediaBrowser.MediaItem> out = new ArrayList<>();
        JSONObject t = tree(c);
        JSONObject nodes = t == null ? null : t.optJSONObject("nodes");
        JSONArray items = nodes == null ? null : nodes.optJSONArray(parent);
        if (items == null) {
            return out;
        }
        for (int i = 0; i < items.length(); i++) {
            JSONObject o = items.optJSONObject(i);
            if (o == null) {
                continue;
            }
            MediaDescription.Builder d = new MediaDescription.Builder()
                    .setMediaId(o.optString("id"))
                    .setTitle(o.optString("title"));
            String sub = o.optString("subtitle", "");
            if (!sub.isEmpty()) {
                d.setSubtitle(sub);
            }
            String art = o.optString("art", "");
            if (!art.isEmpty()) {
                d.setIconUri(new Uri.Builder().scheme("content").authority(ART).appendPath(art).build());
            }
            boolean browse = o.optBoolean("browse"), play = o.optBoolean("play");
            if (browse) {
                // how the item's own children are shown: albums as a grid, songs as a list
                Bundle extras = new Bundle();
                extras.putInt(BROWSABLE_HINT, "grid".equals(o.optString("kids")) ? GRID : LIST);
                extras.putInt(PLAYABLE_HINT, LIST);
                d.setExtras(extras);
            }
            int flags = (browse ? MediaBrowser.MediaItem.FLAG_BROWSABLE : 0) | (play ? MediaBrowser.MediaItem.FLAG_PLAYABLE : 0);
            out.add(new MediaBrowser.MediaItem(d.build(), flags));
        }
        return out;
    }

    /** An item chosen in the car: the app plays it, or the car says to open the app. */
    static void play(Context c, String id) {
        boolean taken;
        try {
            taken = UmpActivity.autoPlay(id == null ? "" : id);
        } catch (UnsatisfiedLinkError e) {
            taken = false; // the app's code is not running
        }
        if (!taken) {
            Media.error(c, tree(c) == null ? noLibrary : notRunning);
        }
    }

    /** "Play … on Universal Music Player" (a voice command): the app finds it and plays it. */
    static void search(Context c, String query) {
        boolean taken;
        try {
            taken = UmpActivity.autoSearch(query == null ? "" : query);
        } catch (UnsatisfiedLinkError e) {
            taken = false;
        }
        if (!taken) {
            Media.error(c, tree(c) == null ? noLibrary : notRunning);
        }
    }
}
