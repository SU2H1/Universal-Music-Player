package io.github.su2h1.universalmusicplayer;

import android.app.Notification;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.media.AudioManager;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

/**
 * Keeps the app running while a song is loaded (issue #13 item 9; the user's ask of 2026-12-13:
 * playing in the background and with the screen off): a foreground service of the type
 * mediaPlayback, which Android does not stop or freeze, with the media notification of
 * {@link Media}, and a partial wake lock while the music plays. The notification's buttons come
 * here as intents and go on to the app; unplugging headphones pauses the music, as on other
 * players. It ends when the app stops playing or closes, or when its task is swiped away.
 */
public class PlaybackService extends Service {
    static final String EXTRA_ACTION = "action";
    private static PlaybackService running;
    private PowerManager.WakeLock wake;
    private boolean noisyListening;

    private final BroadcastReceiver noisy = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(intent.getAction())) {
                UmpActivity.mediaAction(Media.PAUSE, 0);
            }
        }
    };

    static boolean isRunning() {
        return running != null;
    }

    /** Starts the service, or shows the notification again (on the UI thread). */
    static void show(Context c) {
        if (running != null) {
            running.refresh();
            return;
        }
        try {
            c.startForegroundService(new Intent(c, PlaybackService.class));
        } catch (RuntimeException e) {
            // Android 12 and newer refuse it while the app is in the background (and not asked
            // by the notification); the music still plays while the app is in front
            Log.w("UniversalMusicPlayer", "The playback service could not start: " + e);
        }
    }

    /** Ends the service (on the UI thread). */
    static void stop() {
        if (running != null) {
            running.stopSelf();
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        running = this;
        PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
        if (pm != null) {
            wake = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "UniversalMusicPlayer:playback");
            wake.setReferenceCounted(false);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        int action = intent == null ? 0 : intent.getIntExtra(EXTRA_ACTION, 0);
        refresh();
        if (action != 0) {
            UmpActivity.mediaAction(action, 0);
        }
        return START_NOT_STICKY;
    }

    /** The notification as it is now, and the wake lock while the music plays. */
    void refresh() {
        Notification n = Media.notification(this);
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(Media.NOTIFICATION, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        } else {
            startForeground(Media.NOTIFICATION, n);
        }
        boolean playing = Media.state == Media.PLAYING;
        if (wake != null) {
            if (playing) {
                wake.acquire();
            } else {
                wake.release();
            }
        }
        if (playing && !noisyListening) {
            registerReceiver(noisy, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
            noisyListening = true;
        } else if (!playing && noisyListening) {
            unregisterReceiver(noisy);
            noisyListening = false;
        }
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        // the app was swiped away: the music stops with it
        UmpActivity.mediaAction(Media.STOP, 0);
        stopSelf();
        super.onTaskRemoved(rootIntent);
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onDestroy() {
        running = null;
        if (wake != null) {
            wake.release();
        }
        if (noisyListening) {
            unregisterReceiver(noisy);
            noisyListening = false;
        }
        stopForeground(true);
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
