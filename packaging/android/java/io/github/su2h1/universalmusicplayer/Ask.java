package io.github.su2h1.universalmusicplayer;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.provider.Settings;

/** Android's question for something the app may only do once the user allows it. */
final class Ask {
    private Ask() {
    }

    static boolean allowed(Context c, String permission) {
        return c.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED;
    }

    /**
     * Shows it. {@code how}: 0 only if it was never shown before, 1 if Android still shows it, 2 as
     * 1, else the app's page of the system's settings (Android shows it no more once it was refused
     * twice). {@code kept}: the name under which it is remembered that it was shown.
     */
    static void user(Activity a, String permission, String kept, int how) {
        SharedPreferences told = a.getSharedPreferences(kept, Context.MODE_PRIVATE);
        boolean before = told.getBoolean("asked", false);
        if (allowed(a, permission) || (how == 0 && before)) {
            return;
        }
        if (!before || a.shouldShowRequestPermissionRationale(permission)) {
            told.edit().putBoolean("asked", true).apply();
            a.requestPermissions(new String[] {permission}, 10);
        } else if (how == 2) {
            a.startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", a.getPackageName(), null)));
        }
    }
}
