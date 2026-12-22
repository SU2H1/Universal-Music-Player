package io.github.su2h1.universalmusicplayer;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

/**
 * Android 1.6 (the user's ask of 2026-12-22: songs copied from the desktop app): keeps the app
 * running while a computer is connected (phonereceive.rs), also with the screen off or another app
 * in front: a foreground service of the type dataSync with a notification, a partial wake lock and
 * a Wi-Fi lock. The app starts it when a computer asks what is on the phone and ends it a while
 * after the last song. While the phone receives at all, a multicast lock lets it answer the
 * computer's search on Wi-Fi (Android drops such packets otherwise).
 */
public class Receiving extends Service {
    private static final String CHANNEL = "receiving";
    private static final int NOTIFICATION = 2;
    private static Receiving running;
    private static WifiManager.MulticastLock multicast;
    private static String title = "", text = "";
    private PowerManager.WakeLock wake;
    private WifiManager.WifiLock wifi;

    /** What the app told last (on the UI thread). */
    static void show(Context c, boolean on, String newTitle, String newText) {
        listen(c.getApplicationContext(), on);
        title = newTitle;
        text = newText;
        if (title.isEmpty()) {
            if (running != null) {
                running.stopSelf();
            }
            return;
        }
        if (running != null) {
            running.refresh();
            return;
        }
        try {
            c.startForegroundService(new Intent(c, Receiving.class));
        } catch (RuntimeException e) {
            // Android 12 and newer refuse it while the app is in the background: the songs still
            // arrive while the app is in front or plays
            UmpActivity.log(true, "Receiving songs cannot go on in the background: " + e);
        }
    }

    private static void listen(Context app, boolean on) {
        try {
            if (multicast == null) {
                WifiManager wm = (WifiManager) app.getSystemService(Context.WIFI_SERVICE);
                if (!on || wm == null) {
                    return;
                }
                multicast = wm.createMulticastLock("UniversalMusicPlayer:receiving");
                multicast.setReferenceCounted(false);
            }
            if (on) {
                multicast.acquire();
            } else {
                multicast.release();
            }
        } catch (RuntimeException e) {
            Log.w("UniversalMusicPlayer", "The phone may not be found on Wi-Fi: " + e);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onCreate() {
        super.onCreate();
        running = this;
        PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
        if (pm != null) {
            wake = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "UniversalMusicPlayer:receiving");
            wake.setReferenceCounted(false);
            wake.acquire();
        }
        WifiManager wm = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
        if (wm != null) {
            wifi = wm.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "UniversalMusicPlayer:receiving");
            wifi.setReferenceCounted(false);
            wifi.acquire();
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        refresh();
        if (title.isEmpty()) {
            stopSelf(); // (it ended before Android had started it)
        }
        return START_NOT_STICKY;
    }

    private void refresh() {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            NotificationChannel ch = new NotificationChannel(CHANNEL, title.isEmpty() ? "Universal Music Player" : title,
                    NotificationManager.IMPORTANCE_LOW);
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch);
        }
        Notification n = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(Media.smallIcon(this))
                .setContentTitle(title)
                .setContentText(text)
                .setContentIntent(Media.openApp(this))
                .setOngoing(true)
                .setShowWhen(false)
                .setOnlyAlertOnce(true)
                .build();
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIFICATION, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            } else {
                startForeground(NOTIFICATION, n);
            }
        } catch (RuntimeException e) {
            // (Android 15 allows such services six hours a day)
            UmpActivity.log(true, "Receiving songs cannot go on in the background: " + e);
            stopSelf();
        }
    }

    /** Android 15: the six hours are over (called by the system, so without an @Override here). */
    public void onTimeout(int startId, int type) {
        stopSelf();
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onDestroy() {
        running = null;
        if (wake != null) {
            wake.release();
        }
        if (wifi != null) {
            wifi.release();
        }
        stopForeground(true);
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
