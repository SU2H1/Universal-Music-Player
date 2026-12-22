package io.github.su2h1.universalmusicplayer;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.UUID;

/**
 * Updates inside the app (APK 1.1; the user's ask of 2026-12-13, "Updates"): the app downloads
 * the new version's .apk from its release page and checks it (updatewin.rs), then hands it to
 * Android's package installer here. Android asks the user to confirm, installs it over this copy
 * (same package and signing key, so every setting and the library stay) and closes the app.
 */
final class Installer {
    private Installer() {
    }

    /** The action of the intent Android answers with (UmpActivity.onNewIntent). */
    static final String ACTION = "io.github.su2h1.universalmusicplayer.UPDATE_STATUS";

    /**
     * What the app reads while it waits: "" nothing asked, "busy" Android has it, "cancelled",
     * or "failed TAB message". On success Android replaces the app, so nothing more is said.
     */
    static volatile String state = "";

    /** The extra that proves an answer to be Android's (1.4.2). */
    private static final String SECRET = "io.github.su2h1.universalmusicplayer.UPDATE_SECRET";

    /**
     * The secret of the update that runs, null without one. The app's activity can be started by
     * every app on the phone, so another app could send it the same action with an intent of its
     * own to start (as this app, past the limits on background starts and into pages that are not
     * for others). Only the PendingIntent given to Android's installer carries the secret.
     */
    private static volatile String secret;

    /**
     * Hands the .apk at path to Android. "" when Android has it (the confirmation follows),
     * "allow" when the user must first let this app install apps (Android's page for that was
     * opened), or "failed TAB message".
     */
    static String start(Activity activity, String path) {
        if (Build.VERSION.SDK_INT >= 26 && !activity.getPackageManager().canRequestPackageInstalls()) {
            Intent allow = new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:" + activity.getPackageName()));
            try {
                activity.startActivity(allow);
            } catch (RuntimeException e) {
                return "failed\t" + e;
            }
            return "allow";
        }
        File apk = new File(path);
        PackageInstaller installer = activity.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params =
                new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(activity.getPackageName());
        params.setSize(apk.length());
        int id = -1;
        try {
            id = installer.createSession(params);
            PackageInstaller.Session session = installer.openSession(id);
            try {
                OutputStream out = session.openWrite("update.apk", 0, apk.length());
                InputStream in = new FileInputStream(apk);
                try {
                    byte[] buffer = new byte[1 << 16];
                    int n;
                    while ((n = in.read(buffer)) > 0) {
                        out.write(buffer, 0, n);
                    }
                    session.fsync(out);
                } finally {
                    in.close();
                    out.close();
                }
                String mine = UUID.randomUUID().toString();
                Intent answer = new Intent(activity, UmpActivity.class).setAction(ACTION).putExtra(SECRET, mine);
                int flags = PendingIntent.FLAG_UPDATE_CURRENT;
                if (Build.VERSION.SDK_INT >= 31) {
                    // the installer fills in the status, so it must be able to change the intent
                    flags |= PendingIntent.FLAG_MUTABLE;
                }
                PendingIntent pending = PendingIntent.getActivity(activity, id, answer, flags);
                secret = mine;
                state = "busy";
                session.commit(pending.getIntentSender());
            } finally {
                session.close();
            }
            return "";
        } catch (IOException | RuntimeException e) {
            if (id >= 0) {
                try {
                    installer.abandonSession(id);
                } catch (RuntimeException ignored) {
                    // already gone
                }
            }
            secret = null;
            state = "";
            return "failed\t" + e;
        }
    }

    /** Android's answer (UmpActivity.onNewIntent): its confirmation, or how it went. */
    @SuppressWarnings("deprecation")
    static void answer(Activity activity, Intent intent) {
        String expected = secret;
        if (expected == null || !expected.equals(intent.getStringExtra(SECRET))) {
            return; // not Android's answer to an update of this app
        }
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) {
                try {
                    activity.startActivity(confirm);
                    return;
                } catch (RuntimeException e) {
                    secret = null;
                    state = "failed\t" + e;
                    return;
                }
            }
        }
        secret = null; // what follows is the last answer
        if (status == PackageInstaller.STATUS_SUCCESS) {
            state = "";
            return;
        }
        String message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
        state = (status == PackageInstaller.STATUS_FAILURE_ABORTED ? "cancelled" : "failed") + "\t"
                + (message == null ? "" : message.replace('\t', ' ').replace('\n', ' '));
    }
}
