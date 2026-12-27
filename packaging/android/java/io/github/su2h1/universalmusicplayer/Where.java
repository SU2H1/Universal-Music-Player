package io.github.su2h1.universalmusicplayer;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.location.Address;
import android.location.Geocoder;
import android.location.Location;
import android.location.LocationListener;
import android.location.LocationManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;

import java.io.IOException;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.Executor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;

/**
 * Where the phone is, for Settings, Playback, Remember where songs were played (Android 1.15.1, the
 * user's report of 2026-12-27: the place looked up by the internet address was not the phone's).
 * Android's approximate location (ACCESS_COARSE_LOCATION, about 2 km) is asked once, never followed,
 * and only while the app is shown: in the background Android gives none without a permission of its
 * own. Android's Geocoder names the town.
 */
final class Where {
    private static final String PERMISSION = Manifest.permission.ACCESS_COARSE_LOCATION;
    /** How old a location Android knows already may be to be taken instead of finding a new one. */
    private static final long FRESH_MS = 10 * 60 * 1000L;
    /** ... and when no new one is found. */
    private static final long USABLE_MS = 2 * 60 * 60 * 1000L;
    /** How long a new location is waited for. */
    private static final long WAIT_S = 20;

    private Where() {
    }

    static boolean allowed(Context c) {
        return c.checkSelfPermission(PERMISSION) == PackageManager.PERMISSION_GRANTED;
    }

    /**
     * Android's question whether the app may know the approximate location. {@code how}: 0 only if it
     * was never asked before, 1 if Android still shows the question, 2 as 1, else the app's page of
     * the system's settings (Android shows the question no more once it was refused twice).
     */
    static void ask(Activity a, int how) {
        SharedPreferences kept = a.getSharedPreferences("where", Context.MODE_PRIVATE);
        boolean before = kept.getBoolean("asked", false);
        if (allowed(a) || (how == 0 && before)) {
            return;
        }
        if (!before || a.shouldShowRequestPermissionRationale(PERMISSION)) {
            kept.edit().putBoolean("asked", true).apply();
            a.requestPermissions(new String[] {PERMISSION}, 10);
        } else if (how == 2) {
            a.startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", a.getPackageName(), null)));
        }
    }

    /**
     * The place, waited for (never on the main thread): the lines "ok", city, region, country, country
     * code, latitude, longitude; or one line that says why there is none: "denied", "off", "none" (no
     * location was found), "unnamed" (nothing could name it).
     */
    static String now(Context c) {
        if (!allowed(c)) {
            return "denied";
        }
        LocationManager lm = (LocationManager) c.getSystemService(Context.LOCATION_SERVICE);
        if (lm == null) {
            return "none";
        }
        if (Build.VERSION.SDK_INT >= 28 && !lm.isLocationEnabled()) {
            return "off";
        }
        Location at = known(lm, FRESH_MS);
        if (at == null) {
            at = found(lm);
        }
        if (at == null) {
            at = known(lm, USABLE_MS);
        }
        return at == null ? "none" : named(c, at);
    }

    /** The newest location Android knows already, at most {@code within} old. */
    private static Location known(LocationManager lm, long within) {
        Location best = null;
        for (String provider : lm.getAllProviders()) {
            try {
                Location l = lm.getLastKnownLocation(provider);
                if (l != null && (best == null || l.getElapsedRealtimeNanos() > best.getElapsedRealtimeNanos())) {
                    best = l;
                }
            } catch (SecurityException | IllegalArgumentException e) {
                // (a provider for the precise location only)
            }
        }
        boolean young = best != null && (SystemClock.elapsedRealtimeNanos() - best.getElapsedRealtimeNanos()) / 1000000L <= within;
        return young ? best : null;
    }

    /** A new location, from Android's fused provider or the network's; null when none comes in time. */
    @SuppressWarnings("deprecation") // (requestSingleUpdate: Android 8 to 10 have nothing newer)
    private static Location found(LocationManager lm) {
        String provider = null;
        List<String> on = lm.getProviders(true);
        for (String p : new String[] {"fused", LocationManager.NETWORK_PROVIDER}) {
            if (provider == null && on.contains(p)) {
                provider = p;
            }
        }
        if (provider == null) {
            return null;
        }
        final AtomicReference<Location> got = new AtomicReference<Location>();
        final CountDownLatch done = new CountDownLatch(1);
        LocationListener listener = new LocationListener() {
            @Override
            public void onLocationChanged(Location l) {
                got.set(l);
                done.countDown();
            }

            @Override
            public void onStatusChanged(String p, int status, Bundle extras) {
            }

            @Override
            public void onProviderEnabled(String p) {
            }

            @Override
            public void onProviderDisabled(String p) {
                done.countDown();
            }
        };
        android.os.CancellationSignal cancel = new android.os.CancellationSignal();
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                lm.getCurrentLocation(provider, cancel, new Executor() {
                    @Override
                    public void execute(Runnable r) {
                        r.run();
                    }
                }, new Consumer<Location>() {
                    @Override
                    public void accept(Location l) {
                        got.set(l);
                        done.countDown();
                    }
                });
            } else {
                lm.requestSingleUpdate(provider, listener, Looper.getMainLooper());
            }
            done.await(WAIT_S, TimeUnit.SECONDS);
        } catch (SecurityException | IllegalArgumentException e) {
            UmpActivity.log(true, "No location: " + e);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        cancel.cancel();
        lm.removeUpdates(listener);
        return got.get();
    }

    /** The lines of {@link #now}: the town at {@code at}, in English as the plays' other places are. */
    @SuppressWarnings("deprecation") // (the answer waited for: this runs in a thread of its own)
    private static String named(Context c, Location at) {
        try {
            List<Address> all = new Geocoder(c, Locale.ENGLISH).getFromLocation(at.getLatitude(), at.getLongitude(), 5);
            Address first = all == null || all.isEmpty() ? null : all.get(0);
            if (first == null) {
                return "unnamed";
            }
            String city = null;
            for (Address a : all) {
                city = city == null ? a.getLocality() : city;
            }
            for (Address a : all) {
                city = city == null ? a.getSubAdminArea() : city;
            }
            return "ok\n" + line(city) + line(first.getAdminArea()) + line(first.getCountryName()) + line(first.getCountryCode())
                    + at.getLatitude() + "\n" + at.getLongitude();
        } catch (IOException | IllegalArgumentException e) {
            UmpActivity.log(true, "The location has no name: " + e);
            return "unnamed";
        }
    }

    private static String line(String text) {
        return (text == null ? "" : text.replace('\n', ' ')) + "\n";
    }
}
