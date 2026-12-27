package io.github.su2h1.universalmusicplayer;

import android.Manifest;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.HapticFeedbackConstants;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

import java.util.ArrayList;

/**
 * The Android version's activity (issue #13 item 9): Android's NativeActivity, which starts the
 * app's library (rust/crates/android), plus a view that the keyboard types into.
 *
 * NativeActivity's own view takes only key events, so a keyboard that composes text (Japanese,
 * Chinese, Korean, and suggestions or gesture typing on other keyboards) could not hand the app
 * what was typed (the user's ask of 2026-12-13: Japanese typing). The keyboard talks to
 * {@link Typing} instead, whose connection hands the text being composed, the text typed and the
 * keys pressed to the app (android.rs registers the native methods when it starts and turns them
 * into egui's IME and key events). The app asks for the keyboard with {@link #showKeyboard}
 * whenever one of its text boxes has the focus, and puts it away when none has.
 *
 * The phone's media controls (the lock screen, the notification, headset buttons) and playing in
 * the background are {@link Media} and {@link PlaybackService}: the app tells
 * {@link #mediaState} what plays, and their buttons come back through {@link #mediaAction}.
 */
public class UmpActivity extends NativeActivity {
    private Typing typing;

    /** The text being composed (empty: the composition ended). */
    static native void imePreedit(String text);

    /** Text typed: inserted where the cursor is, in place of the text being composed. */
    static native void imeCommit(String text);

    /** A key the keyboard pressed (KeyEvent.KEYCODE_*: Delete, Forward Delete, Enter, arrows). */
    static native void imeKey(int keyCode);

    /** Characters to delete before and after the cursor. */
    static native void imeDelete(int before, int after);

    /** Android 1.3.1: a line for the app's log (a warning, or an entry of Debug mode), such as
     *  why the keyboard did not come up or what another app's sound did to the music. */
    static native void logLine(boolean warning, String line);

    /** {@link #logLine}, left out when the app's library has not registered it yet. */
    static void log(boolean warning, String line) {
        try {
            logLine(warning, line);
        } catch (Throwable e) {
            // (the app's library is not running yet: nothing to write to)
        }
    }

    /** A button of the phone's media controls ({@link Media#PLAY}…; for SEEK_TO the position in ms). */
    static native void mediaAction(int action, long arg);

    /** APK 1.1, Android Auto: an item chosen in the car (androidmedia.rs); false when the app's
     *  player is not there to take it. */
    static native boolean autoPlay(String id);

    /** APK 1.1, Android Auto: a voice command's words ("" = play something). */
    static native boolean autoSearch(String query);

    /**
     * Called by the app from its own thread: what plays now ({@link Media#update}; state
     * {@link Media#STOPPED}, PAUSED or PLAYING; cover: a picture file, or null; opinion, Android
     * 1.3.0 for the home-screen widget: 1 liked, -1 disliked, 0 neither).
     */
    public void mediaState(final String title, final String artist, final String album, final long lengthMs,
            final String cover, final int state, final long positionMs, final int opinion) {
        final Context app = getApplicationContext();
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Media.update(app, title, artist, album, lengthMs, cover, state, positionMs, opinion);
            }
        });
    }

    /** APK 1.1, Android Auto: a message for the car's screen (from the app's own thread). */
    public void autoError(final String text) {
        final Context app = getApplicationContext();
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Media.error(app, text);
            }
        });
    }

    /**
     * Called by the app once its player takes the buttons: the notification's (and Android 1.3.0,
     * the home-screen widget's) texts in the app's language.
     */
    public void mediaTexts(final String channel, final String play, final String pause, final String next,
            final String previous, final String like, final String dislike) {
        final Context app = getApplicationContext();
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Media.channelName = channel;
                Media.playText = play;
                Media.pauseText = pause;
                Media.nextText = next;
                Media.previousText = previous;
                Media.likeText = like;
                Media.dislikeText = dislike;
                Media.listening = true;
                Widget.refresh(app);
            }
        });
    }

    /** Called by the app from its own threads: the output devices ({@link Outputs#list}). */
    public String audioOutputs() {
        return Outputs.list(getApplicationContext());
    }

    /** Called by the app from its own threads: a USB device's bit-perfect formats ({@link BitPerfect#modes}). */
    public String bitPerfectModes(int id) {
        return BitPerfect.modes(getApplicationContext(), id);
    }

    /** Called by the app from its own threads: the device's mixer passes this format through ({@link BitPerfect#prefer}). */
    public String bitPerfectPrefer(int id, int encoding, int rate, int channels) {
        return BitPerfect.prefer(getApplicationContext(), id, encoding, rate, channels);
    }

    /** Called by the app from its own threads: mixed playback on the device again ({@link BitPerfect#clear}). */
    public void bitPerfectClear(int id) {
        BitPerfect.clear(getApplicationContext(), id);
    }

    /** Called by the app from its own thread: install the downloaded update ({@link Installer#start}). */
    public String installUpdate(String path) {
        return Installer.start(this, path);
    }

    /** Called by the app while it waits for Android to install the update ({@link Installer#state}). */
    public String installState() {
        return Installer.state;
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (intent != null && Installer.ACTION.equals(intent.getAction())) {
            Installer.answer(this, intent);
        }
    }

    @Override
    protected void onCreate(Bundle state) {
        // no title bar (the user's report on 1.0 of 2026-12-14: a band as tall as a title bar
        // stayed empty above the app): NativeActivity draws over the whole window, but Android
        // still laid out the default theme's action bar, so the content rect the app keeps clear
        // of the status bar (android.rs safe_area_insets()) began below an invisible bar; the
        // manifest's theme has none either
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        super.onCreate(state);
        typing = new Typing(this);
        addContentView(typing, new ViewGroup.LayoutParams(1, 1));
    }

    /**
     * Called by the app from its own thread: a light tick for a tap on a button (kind 0), or the
     * long-press buzz for a hold (kind 1), as Android's own buttons give them (the user's report
     * on 1.0 of 2026-12-14: no haptic feedback); since 1.2 also a clock tick (kind 2: a song of
     * Up Next passing a new place while it is moved) and a confirmation (kind 3: it is dropped
     * there, or swiped away), the user's ask of 2026-12-14. Android leaves it out when the
     * phone's touch feedback is turned off.
     */
    public void haptic(final int kind) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                View view = getWindow().getDecorView();
                int constant;
                switch (kind) {
                    case 1:
                        constant = HapticFeedbackConstants.LONG_PRESS;
                        break;
                    case 2:
                        constant = HapticFeedbackConstants.CLOCK_TICK;
                        break;
                    case 3:
                        // (CONFIRM is Android 11's; before it, the tap's)
                        constant = Build.VERSION.SDK_INT >= 30 ? HapticFeedbackConstants.CONFIRM : HapticFeedbackConstants.VIRTUAL_KEY;
                        break;
                    default:
                        constant = HapticFeedbackConstants.VIRTUAL_KEY;
                }
                view.performHapticFeedback(constant);
            }
        });
    }

    /**
     * Called by the app from its own thread: the text it copied (Copy in the log and in Playback
     * info, Copy Diagnostic Information...) put on Android's clipboard, which egui cannot reach
     * on Android (the user's report on 1.1 of 2026-12-14: "Copy button for log doesn't work").
     */
    public void copyText(final String text) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                ClipboardManager clipboard = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
                if (clipboard != null) {
                    clipboard.setPrimaryClip(ClipData.newPlainText("Universal Music Player", text));
                }
            }
        });
    }

    /**
     * Called by the app from its own thread: Android's share sheet with the log's day files
     * (names such as 2026-12-14.log, served by {@link LogProvider} to the app chosen there), to
     * save them in Files, put them in Drive or send them. The log folder lies in the app's own
     * storage, which no file manager opens (the user's report on 1.1 of 2026-12-14: "Open log
     * folder" did nothing). "" once the sheet is open, else what went wrong.
     */
    public String shareLogs(String[] names) {
        try {
            ArrayList<Uri> uris = new ArrayList<Uri>();
            for (String name : names) {
                if (LogProvider.isLogName(name)) {
                    uris.add(LogProvider.uri(name));
                }
            }
            if (uris.isEmpty()) {
                return "no log files";
            }
            Intent send;
            if (uris.size() == 1) {
                send = new Intent(Intent.ACTION_SEND);
                send.putExtra(Intent.EXTRA_STREAM, uris.get(0));
            } else {
                send = new Intent(Intent.ACTION_SEND_MULTIPLE);
                send.putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris);
            }
            send.setType("text/plain");
            send.putExtra(Intent.EXTRA_SUBJECT, "Universal Music Player log");
            // (the app chosen may read these files, and only these, through the clip's grant)
            ClipData clip = ClipData.newRawUri("", uris.get(0));
            for (int i = 1; i < uris.size(); i++) {
                clip.addItem(new ClipData.Item(uris.get(i)));
            }
            send.setClipData(clip);
            send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            startActivity(Intent.createChooser(send, null));
            return "";
        } catch (RuntimeException e) {
            return e.toString();
        }
    }

    /**
     * The user's own logo on the home screen (Settings, Appearance, App logo). Android changes an
     * app's icon only to others built into it, so a picture of the user's own can only be the icon
     * of a shortcut the home screen pins: this asks for it with `ask` (Android shows its own
     * question), or gives one that is pinned already the picture in `png` (an adaptive icon's
     * layer). Returns "asked", "updated", "none" (not pinned, not asked), "unsupported" or what
     * went wrong.
     */
    public String homeShortcut(String png, boolean ask) {
        try {
            android.content.pm.ShortcutManager sm = getSystemService(android.content.pm.ShortcutManager.class);
            if (sm == null) {
                return "unsupported";
            }
            boolean pinned = false;
            for (android.content.pm.ShortcutInfo i : sm.getPinnedShortcuts()) {
                pinned |= HOME_SHORTCUT.equals(i.getId());
            }
            if (!pinned && !ask) {
                return "none";
            }
            android.graphics.Bitmap picture = android.graphics.BitmapFactory.decodeFile(png);
            if (picture == null) {
                return "the picture could not be read";
            }
            android.content.pm.ShortcutInfo info = new android.content.pm.ShortcutInfo.Builder(this, HOME_SHORTCUT)
                    .setShortLabel("Universal Music Player")
                    .setIcon(android.graphics.drawable.Icon.createWithAdaptiveBitmap(picture))
                    .setIntent(new Intent(Intent.ACTION_MAIN).setClass(this, UmpActivity.class))
                    .build();
            if (pinned) {
                java.util.List<android.content.pm.ShortcutInfo> one = java.util.Collections.singletonList(info);
                return sm.updateShortcuts(one) ? "updated" : "Android did not take the picture now";
            }
            if (!sm.isRequestPinShortcutSupported()) {
                return "unsupported";
            }
            return sm.requestPinShortcut(info, null) ? "asked" : "unsupported";
        } catch (RuntimeException e) {
            return e.toString();
        }
    }

    /** The name Android knows that shortcut by. */
    private static final String HOME_SHORTCUT = "own-logo";

    /**
     * Android 1.3.0: whether the network in use costs nothing by the byte (Wi-Fi, Ethernet), for
     * Settings, Library, Download from the internet, On Wi-Fi only. No network counts as not.
     */
    public boolean onUnmeteredNetwork() {
        try {
            android.net.ConnectivityManager cm = (android.net.ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE);
            if (cm == null) {
                return false;
            }
            android.net.Network network = cm.getActiveNetwork();
            if (network == null) {
                return false;
            }
            android.net.NetworkCapabilities caps = cm.getNetworkCapabilities(network);
            return caps != null && caps.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
        } catch (RuntimeException e) {
            return false;
        }
    }

    /**
     * Android 1.3.0 (the user's report of 2026-12-15, "Volume is always 100% while actual volume
     * is 50%"): the phone's media volume in percent, for Playback info's Volume, or -1.
     */
    public int mediaVolume() {
        try {
            android.media.AudioManager am = (android.media.AudioManager) getSystemService(Context.AUDIO_SERVICE);
            if (am == null) {
                return -1;
            }
            int max = am.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC);
            int now = am.getStreamVolume(android.media.AudioManager.STREAM_MUSIC);
            return max > 0 ? Math.round(100f * now / max) : -1;
        } catch (RuntimeException e) {
            return -1;
        }
    }

    /**
     * Called by the app from its own thread (Android 1.3.0): the motion sensor for the full-screen
     * player's tilting cover starts or stops ({@link Tilt}).
     */
    public void tiltListen(final boolean on) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Tilt.listen(UmpActivity.this, on);
            }
        });
    }

    /** Called by the app from its own thread each frame it wants it: the sensor's last reading ({@link Tilt#now}). */
    public long tiltNow() {
        return Tilt.now();
    }

    /**
     * Called by the app from its own thread (Android 1.7, songs copied from a computer over USB):
     * the app's public folder on each storage, one path a line. Android makes them on asking.
     */
    @SuppressWarnings("deprecation") // (the only way to these folders; nothing in them is for MediaStore)
    public String mediaDirs() {
        StringBuilder all = new StringBuilder();
        for (java.io.File dir : getExternalMediaDirs()) {
            if (dir != null) { // (a storage that is not there now)
                all.append(dir.getAbsolutePath()).append('\n');
            }
        }
        return all.toString();
    }

    /**
     * Called by the app from its own thread when it changed (Android 1.6, songs copied from a
     * computer): whether the phone receives songs, and the notification's title and text while a
     * computer is connected (empty: none is) ({@link Receiving}).
     */
    public void receiving(final boolean on, final String title, final String text) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Receiving.show(UmpActivity.this, on, title, text);
            }
        });
    }

    /** Android 1.15.1: whether the app may know the phone's approximate location ({@link Where}). */
    public boolean placeAllowed() {
        return Ask.allowed(this, Where.PERMISSION);
    }

    /** Called by the app from its own thread (Android 1.15.1): Android's question for it ({@link Ask#user}). */
    public void askPlace(int how) {
        ask(Where.PERMISSION, "where", how);
    }

    private void ask(final String permission, final String kept, final int how) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Ask.user(UmpActivity.this, permission, kept, how);
                } catch (RuntimeException e) {
                    log(true, "The question for " + permission + " could not be shown: " + e);
                }
            }
        });
    }

    /** Android 1.17: whether an add-on may hear the microphone (Karaoke). */
    public boolean microphoneAllowed() {
        return Ask.allowed(this, Manifest.permission.RECORD_AUDIO);
    }

    /** Called by the app from any thread (Android 1.17): Android's question for it. */
    public void askMicrophone(int how) {
        ask(Manifest.permission.RECORD_AUDIO, "microphone", how);
    }

    /** Called by the app from its own thread (Android 1.17): the display stays on while the app is shown. */
    public void keepAwake(final boolean on) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                if (on) {
                    getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                } else {
                    getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                }
            }
        });
    }

    /** Called by the app from a thread that may wait (Android 1.15.1): where the phone is ({@link Where#now}). */
    public String placeNow() {
        try {
            return Where.now(getApplicationContext());
        } catch (RuntimeException e) {
            log(true, "No location: " + e);
            return "none";
        }
    }

    @Override
    protected void onPause() {
        Tilt.pause(); // (no motion sensor while the app is in the background)
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        Tilt.resume();
    }

    /**
     * Called by the app from its own thread (Android 1.3.0, a tap on Playback info's Volume): the
     * phone's own volume panel for the music, as its volume buttons show it.
     */
    public void showVolumePanel() {
        final Context app = getApplicationContext();
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    android.media.AudioManager am = (android.media.AudioManager) app.getSystemService(Context.AUDIO_SERVICE);
                    if (am != null) {
                        am.adjustStreamVolume(android.media.AudioManager.STREAM_MUSIC, android.media.AudioManager.ADJUST_SAME,
                                android.media.AudioManager.FLAG_SHOW_UI);
                    }
                } catch (RuntimeException e) {
                    android.util.Log.w("UniversalMusicPlayer", "The volume panel could not be shown: " + e);
                }
            }
        });
    }

    /**
     * APK 1.2 (issue #96): Show Log's Save to Downloads. The log's day files (named as
     * `shareLogs()` takes them, oldest first) are written one after the other, each under a line
     * with its name, into one text file in the phone's Download folder: through MediaStore on
     * Android 10 and later (no permission needed), straight into the folder before that. Returns
     * "OK:" and where it went, or what went wrong.
     */
    public String saveLogs(String[] names, String fileName) {
        try {
            java.io.File dir = new java.io.File(getFilesDir(), LogProvider.LOGS);
            String safe = fileName.replaceAll("[^A-Za-z0-9 ._-]", "_");
            java.io.OutputStream out;
            String where;
            if (Build.VERSION.SDK_INT >= 29) {
                android.content.ContentValues v = new android.content.ContentValues();
                v.put(android.provider.MediaStore.MediaColumns.DISPLAY_NAME, safe);
                v.put(android.provider.MediaStore.MediaColumns.MIME_TYPE, "text/plain");
                v.put(android.provider.MediaStore.MediaColumns.RELATIVE_PATH, android.os.Environment.DIRECTORY_DOWNLOADS);
                Uri item = getContentResolver().insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
                if (item == null) {
                    return "the Download folder could not be written to";
                }
                out = getContentResolver().openOutputStream(item);
                where = android.os.Environment.DIRECTORY_DOWNLOADS + "/" + safe;
            } else {
                java.io.File downloads = android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_DOWNLOADS);
                downloads.mkdirs();
                java.io.File f = new java.io.File(downloads, safe);
                out = new java.io.FileOutputStream(f);
                where = f.getPath();
            }
            if (out == null) {
                return "the Download folder could not be written to";
            }
            try {
                byte[] buf = new byte[65536];
                for (String name : names) {
                    if (!LogProvider.isLogName(name)) {
                        continue;
                    }
                    java.io.File f = new java.io.File(dir, name);
                    if (!f.isFile()) {
                        continue;
                    }
                    out.write(("==== " + name + " ====\n").getBytes("UTF-8"));
                    java.io.InputStream in = new java.io.FileInputStream(f);
                    try {
                        int n;
                        while ((n = in.read(buf)) > 0) {
                            out.write(buf, 0, n);
                        }
                    } finally {
                        in.close();
                    }
                    out.write('\n');
                }
            } finally {
                out.close();
            }
            return "OK:" + where;
        } catch (Exception e) {
            return e.toString();
        }
    }

    /**
     * Coming back to the app with no text box in use puts away a keyboard that Android brought
     * back by itself (it restores the keyboard of the last time the window had the focus).
     */
    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && typing != null && !typing.wanted) {
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) {
                imm.hideSoftInputFromWindow(typing.getWindowToken(), 0);
            }
        }
    }

    /** Called by the app from its own thread: show the keyboard for its text box, or hide it. */
    public void showKeyboard(final boolean show) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm == null || typing == null) {
                    return;
                }
                typing.wanted = show;
                typing.composing = "";
                typing.removeCallbacks(typing.retry);
                typing.removeCallbacks(typing.check);
                if (show) {
                    typing.take(imm);
                    // (once more when Android has caught up with the focus, and a line in the
                    // app's log if the keyboard is still not up after that)
                    typing.postDelayed(typing.retry, 150);
                    typing.postDelayed(typing.check, 800);
                } else {
                    imm.hideSoftInputFromWindow(typing.getWindowToken(), 0);
                    typing.release();
                }
            }
        });
    }

    /**
     * The view the keyboard is connected to: one pixel, never drawn into.
     *
     * Android 1.3.1 (the user's report of 2026-12-15, "Keyboard not appearing", on the Rename
     * page; 1.2 and 1.3.0 had the same with the tag sheet): it is always a text box for Android,
     * as in 1.1, whose keyboard came up; 1.2 made it one only while the app had asked for the
     * keyboard, and since then the keyboard never came up. What 1.2 wanted (the user's report of
     * 2026-12-14: the keyboard came up on the Settings page with no text box in use, because
     * Android brings the keyboard back by itself when the window gains the focus with a text box
     * focused in it) is kept another way: while no text box of the app is in use, this view
     * cannot take the focus at all, so no text box has it.
     */
    final class Typing extends View {
        String composing = "";
        /** whether the app has a text box in use (showKeyboard(true) and not false since) */
        boolean wanted = false;

        /** the keyboard is asked for again if it has not come up (Android was still catching up) */
        final Runnable retry = new Runnable() {
            @Override
            public void run() {
                InputMethodManager imm = (InputMethodManager) UmpActivity.this.getSystemService(Context.INPUT_METHOD_SERVICE);
                if (wanted && imm != null && !keyboardUp(imm)) {
                    take(imm);
                }
            }
        };

        /** what stopped the keyboard goes into the app's log, to find out why on that phone */
        final Runnable check = new Runnable() {
            @Override
            public void run() {
                InputMethodManager imm = (InputMethodManager) UmpActivity.this.getSystemService(Context.INPUT_METHOD_SERVICE);
                if (wanted && imm != null && !keyboardUp(imm)) {
                    log(true, "The keyboard did not come up: Android " + Build.VERSION.SDK_INT
                            + ", " + Build.MANUFACTURER + " " + Build.MODEL
                            + ", focused " + hasFocus() + ", window focused " + hasWindowFocus()
                            + ", connected " + imm.isActive(Typing.this) + ", accepting text "
                            + imm.isAcceptingText() + ", keyboard " + currentKeyboard() + ".");
                }
            }
        };

        Typing(Context context) {
            super(context);
            setFocusable(false);
            setFocusableInTouchMode(false);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        /** Takes the focus as a text box, connects the keyboard to it and asks for it. */
        void take(InputMethodManager imm) {
            setFocusable(true);
            setFocusableInTouchMode(true);
            requestFocus();
            imm.restartInput(this);
            imm.showSoftInput(this, 0);
            if (Build.VERSION.SDK_INT >= 30) {
                android.view.WindowInsetsController insets = UmpActivity.this.getWindow().getInsetsController();
                if (insets != null) {
                    insets.show(android.view.WindowInsets.Type.ime());
                }
            }
        }

        /** Gives the focus up and cannot take it again until the next {@link #take}. */
        void release() {
            // (not focusable first: giving the focus up while still focusable can hand it
            // straight back to this view, the only one that can take it)
            setFocusableInTouchMode(false);
            setFocusable(false);
            if (hasFocus()) {
                clearFocus();
            }
        }

        /** Whether the keyboard is up (before Android 11: connected to this view). */
        boolean keyboardUp(InputMethodManager imm) {
            if (Build.VERSION.SDK_INT >= 30) {
                android.view.WindowInsets insets = getRootWindowInsets();
                return insets != null && insets.isVisible(android.view.WindowInsets.Type.ime());
            }
            return imm.isActive(this) && imm.isAcceptingText();
        }

        /** The keyboard app the phone uses, for the log line. */
        String currentKeyboard() {
            try {
                String id = android.provider.Settings.Secure.getString(UmpActivity.this.getContentResolver(),
                        android.provider.Settings.Secure.DEFAULT_INPUT_METHOD);
                return id == null ? "unknown" : id;
            } catch (Exception e) {
                return "unknown";
            }
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo out) {
            out.inputType = InputType.TYPE_CLASS_TEXT;
            out.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_ACTION_DONE;
            out.initialSelStart = 0;
            out.initialSelEnd = 0;
            return new Connection(this);
        }
    }

    /** What the keyboard does, handed to the app. */
    static class Connection extends BaseInputConnection {
        private final Typing view;

        Connection(Typing view) {
            super(view, false);
            this.view = view;
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition) {
            view.composing = text == null ? "" : text.toString();
            imePreedit(view.composing);
            return true;
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            String s = text == null ? "" : text.toString();
            view.composing = "";
            if (s.equals("\n")) {
                imePreedit("");
                imeKey(KeyEvent.KEYCODE_ENTER);
            } else {
                imeCommit(s);
            }
            return true;
        }

        @Override
        public boolean finishComposingText() {
            // the text being composed stays as it is: typed
            if (!view.composing.isEmpty()) {
                String s = view.composing;
                view.composing = "";
                imeCommit(s);
            }
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            imeDelete(Math.max(before, 0), Math.max(after, 0));
            return true;
        }

        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event.getAction() != KeyEvent.ACTION_DOWN) {
                return true;
            }
            int code = event.getKeyCode();
            switch (code) {
                case KeyEvent.KEYCODE_DEL:
                case KeyEvent.KEYCODE_FORWARD_DEL:
                case KeyEvent.KEYCODE_ENTER:
                case KeyEvent.KEYCODE_NUMPAD_ENTER:
                case KeyEvent.KEYCODE_TAB:
                case KeyEvent.KEYCODE_DPAD_LEFT:
                case KeyEvent.KEYCODE_DPAD_RIGHT:
                case KeyEvent.KEYCODE_DPAD_UP:
                case KeyEvent.KEYCODE_DPAD_DOWN:
                case KeyEvent.KEYCODE_MOVE_HOME:
                case KeyEvent.KEYCODE_MOVE_END:
                case KeyEvent.KEYCODE_ESCAPE:
                    imeKey(code);
                    return true;
                default:
                    int c = event.getUnicodeChar(event.getMetaState());
                    if (c > 0) {
                        imeCommit(new String(Character.toChars(c)));
                    }
                    return true;
            }
        }

        @Override
        public boolean performEditorAction(int actionCode) {
            imeKey(KeyEvent.KEYCODE_ENTER);
            return true;
        }
    }
}
