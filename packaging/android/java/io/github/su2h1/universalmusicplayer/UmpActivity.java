package io.github.su2h1.universalmusicplayer;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.HapticFeedbackConstants;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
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

    /** A button of the phone's media controls ({@link Media#PLAY}…; for SEEK_TO the position in ms). */
    static native void mediaAction(int action, long arg);

    /** APK 1.1, Android Auto: an item chosen in the car (androidmedia.rs); false when the app's
     *  player is not there to take it. */
    static native boolean autoPlay(String id);

    /** APK 1.1, Android Auto: a voice command's words ("" = play something). */
    static native boolean autoSearch(String query);

    /**
     * Called by the app from its own thread: what plays now ({@link Media#update}; state
     * {@link Media#STOPPED}, PAUSED or PLAYING; cover: a picture file, or null).
     */
    public void mediaState(final String title, final String artist, final String album, final long lengthMs,
            final String cover, final int state, final long positionMs) {
        final Context app = getApplicationContext();
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Media.update(app, title, artist, album, lengthMs, cover, state, positionMs);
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

    /** Called by the app once: the notification's texts in the app's language. */
    public void mediaTexts(final String channel, final String play, final String pause, final String next,
            final String previous) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Media.channelName = channel;
                Media.playText = play;
                Media.pauseText = pause;
                Media.nextText = next;
                Media.previousText = previous;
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
     * on 1.0 of 2026-12-14: no haptic feedback). Android leaves it out when the phone's touch
     * feedback is turned off.
     */
    public void haptic(final int kind) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                View view = getWindow().getDecorView();
                view.performHapticFeedback(kind == 1 ? HapticFeedbackConstants.LONG_PRESS : HapticFeedbackConstants.VIRTUAL_KEY);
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

    /** Called by the app from its own thread: show the keyboard for its text box, or hide it. */
    public void showKeyboard(final boolean show) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm == null || typing == null) {
                    return;
                }
                if (show) {
                    typing.composing = "";
                    typing.requestFocus();
                    imm.restartInput(typing);
                    imm.showSoftInput(typing, 0);
                } else {
                    typing.composing = "";
                    imm.hideSoftInputFromWindow(typing.getWindowToken(), 0);
                }
            }
        });
    }

    /** The view the keyboard is connected to: one pixel, never drawn into. */
    static class Typing extends View {
        String composing = "";

        Typing(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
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
