package io.github.su2h1.universalmusicplayer;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.drawable.Icon;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.SystemClock;

/**
 * The phone's media controls (issue #13 item 9; the user's ask of 2026-12-13): the lock screen,
 * the notification and the headset's buttons (APK 1.1: and Android Auto, {@link Auto}). The app tells {@link #update} what plays (from
 * UmpActivity.mediaState, on the UI thread), which goes to a MediaSession (the lock screen, the
 * quick settings' player, Bluetooth and wired headsets, cars) and to the notification of
 * {@link PlaybackService}, which keeps the app running while the music plays with the screen off
 * or another app in front. What is pressed there goes back to the app through
 * UmpActivity.mediaAction (androidmedia.rs).
 */
final class Media {
    // what the controls ask for (androidmedia.rs reads the same numbers)
    static final int PLAY = 1, PAUSE = 2, TOGGLE = 3, NEXT = 4, PREVIOUS = 5, STOP = 6, SEEK_TO = 7;
    // Android 1.3.0: the home-screen widget's ({@link Widget})
    static final int LIKE = 8, DISLIKE = 9;
    // what the app says it does
    static final int STOPPED = 0, PAUSED = 1, PLAYING = 2;
    // what the controls may ask for (APK 1.1: also an item or a search from Android Auto)
    static final long ACTIONS = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
            | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS
            | PlaybackState.ACTION_SEEK_TO | PlaybackState.ACTION_STOP
            | PlaybackState.ACTION_PLAY_FROM_MEDIA_ID | PlaybackState.ACTION_PLAY_FROM_SEARCH;
    static final String CHANNEL = "playback";
    static final int NOTIFICATION = 1;

    private static MediaSession session;
    static String title = "", artist = "", album = "";
    static String cover;
    static long length;
    static Bitmap art;
    static int state = STOPPED;
    // Android 1.3.0, for the widget: 1 liked, -1 disliked, 0 neither
    static int opinion;
    // whether the app's player takes the buttons (it gave its texts: UmpActivity.mediaTexts)
    static volatile boolean listening;
    // where the song was when the app said so last (ms, and when), and how often it said so
    static long position, positionAt, stateTold;
    // the texts the app gives in its language (UmpActivity.mediaTexts)
    static String channelName = "Playback", playText = "Play", pauseText = "Pause", nextText = "Next",
            previousText = "Previous", likeText = "Like", dislikeText = "Dislike";

    private Media() {}

    static MediaSession session(Context c) {
        if (session == null) {
            final Context app = c.getApplicationContext();
            session = new MediaSession(c, "Universal Music Player");
            session.setFlags(MediaSession.FLAG_HANDLES_MEDIA_BUTTONS | MediaSession.FLAG_HANDLES_TRANSPORT_CONTROLS);
            session.setCallback(new MediaSession.Callback() {
                @Override
                public void onPlay() {
                    UmpActivity.mediaAction(PLAY, 0);
                }

                @Override
                public void onPause() {
                    UmpActivity.mediaAction(PAUSE, 0);
                }

                @Override
                public void onStop() {
                    UmpActivity.mediaAction(STOP, 0);
                }

                @Override
                public void onSkipToNext() {
                    UmpActivity.mediaAction(NEXT, 0);
                }

                @Override
                public void onSkipToPrevious() {
                    UmpActivity.mediaAction(PREVIOUS, 0);
                }

                @Override
                public void onSeekTo(long position) {
                    UmpActivity.mediaAction(SEEK_TO, position);
                }

                // APK 1.1: Android Auto (an item chosen in the car, a voice command)
                @Override
                public void onPlayFromMediaId(String mediaId, Bundle extras) {
                    Auto.play(app, mediaId);
                }

                @Override
                public void onPlayFromSearch(String query, Bundle extras) {
                    Auto.search(app, query);
                }
            });
            session.setSessionActivity(openApp(c));
        }
        return session;
    }

    /** Opens the app (a tap on the notification or on the lock screen's player). */
    static PendingIntent openApp(Context c) {
        Intent open = new Intent(c, UmpActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(c, 0, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private static boolean same(String a, String b) {
        return a == null ? b == null : a.equals(b);
    }

    /** What plays now (on the UI thread). */
    static void update(Context c, String t, String ar, String al, long len, String cov, int st, long position, int op) {
        MediaSession s = session(c);
        boolean songChanged = !same(t, title) || !same(ar, artist) || !same(al, album) || len != length || !same(cov, cover);
        boolean stateChanged = st != state;
        boolean opinionChanged = op != opinion;
        opinion = op;
        if (songChanged) {
            title = t == null ? "" : t;
            artist = ar == null ? "" : ar;
            album = al == null ? "" : al;
            length = len;
            cover = cov;
            art = cov == null ? null : BitmapFactory.decodeFile(cov);
            MediaMetadata.Builder m = new MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                    .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
                    .putString(MediaMetadata.METADATA_KEY_ALBUM, album)
                    .putLong(MediaMetadata.METADATA_KEY_DURATION, len);
            if (art != null) {
                m.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, art);
            }
            s.setMetadata(m.build());
        }
        state = st;
        // Android 1.3.0: the audio focus follows (another app that starts playing pauses the music)
        Focus.update(c, st);
        Media.position = position;
        positionAt = SystemClock.elapsedRealtime();
        stateTold++;
        s.setPlaybackState(playbackState(position, positionAt));
        s.setActive(st != STOPPED);
        if (st == STOPPED) {
            PlaybackService.stop();
        } else if (songChanged || stateChanged || !PlaybackService.isRunning()) {
            PlaybackService.show(c);
        }
        if (songChanged || stateChanged || opinionChanged) {
            Widget.refresh(c);
        }
    }

    /**
     * APK 1.1: a car asked for something the app cannot do now: the car shows `message`. While a
     * song is loaded, its own state comes back a few seconds later.
     */
    static void error(Context c, String message) {
        final MediaSession s = session(c);
        s.setPlaybackState(new PlaybackState.Builder()
                .setActions(ACTIONS)
                .setState(PlaybackState.STATE_ERROR, 0, 0f, SystemClock.elapsedRealtime())
                .setErrorMessage(message)
                .build());
        final long told = stateTold;
        if (state != STOPPED) {
            new Handler(Looper.getMainLooper()).postDelayed(new Runnable() {
                @Override
                public void run() {
                    if (stateTold == told) {
                        long now = SystemClock.elapsedRealtime();
                        long at = position + (state == PLAYING ? now - positionAt : 0);
                        s.setPlaybackState(playbackState(at, now));
                    }
                }
            }, 4000);
        }
    }

    /** The session's state from what the app said last, at `position` ms. */
    private static PlaybackState playbackState(long at, long now) {
        int ps = state == PLAYING ? PlaybackState.STATE_PLAYING : state == PAUSED ? PlaybackState.STATE_PAUSED : PlaybackState.STATE_STOPPED;
        return new PlaybackState.Builder()
                .setActions(ACTIONS)
                .setState(ps, Math.max(at, 0), state == PLAYING ? 1f : 0f, now)
                .build();
    }

    /**
     * The notification's small icon: the app's white music note (res/drawable/ic_stat_music.xml).
     * APK 1.2: it was Android's Play or Pause glyph showing the state, which the media controls
     * draw at their top left, so a paused song showed Pause there beside the big Play button (the
     * user's report of 2026-12-14). The APK is linked without an R class, so it is looked up by
     * name; the app's own icon stands in if it were ever missing.
     */
    static int smallIcon(Context c) {
        int id = c.getResources().getIdentifier("ic_stat_music", "drawable", c.getPackageName());
        return id != 0 ? id : c.getApplicationInfo().icon;
    }

    /** The notification: the song, its cover, Previous, Play or Pause, Next. */
    static Notification notification(Context c) {
        NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            NotificationChannel ch = new NotificationChannel(CHANNEL, channelName, NotificationManager.IMPORTANCE_LOW);
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch); // keeps the user's choices; renames it to the app's language
        }
        boolean playing = state == PLAYING;
        Notification.Builder b = new Notification.Builder(c, CHANNEL)
                .setSmallIcon(smallIcon(c))
                .setContentTitle(title)
                .setContentText(artist)
                .setSubText(album)
                .setContentIntent(openApp(c))
                .setOngoing(playing)
                .setShowWhen(false)
                .setOnlyAlertOnce(true)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .addAction(action(c, android.R.drawable.ic_media_previous, previousText, PREVIOUS))
                .addAction(playing ? action(c, android.R.drawable.ic_media_pause, pauseText, PAUSE)
                        : action(c, android.R.drawable.ic_media_play, playText, PLAY))
                .addAction(action(c, android.R.drawable.ic_media_next, nextText, NEXT))
                .setStyle(new Notification.MediaStyle()
                        .setMediaSession(session(c).getSessionToken())
                        .setShowActionsInCompactView(0, 1, 2));
        if (art != null) {
            b.setLargeIcon(art);
        }
        return b.build();
    }

    private static Notification.Action action(Context c, int icon, String label, int what) {
        Intent i = new Intent(c, PlaybackService.class).putExtra(PlaybackService.EXTRA_ACTION, what);
        PendingIntent p = PendingIntent.getService(c, what, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        return new Notification.Action.Builder(Icon.createWithResource(c, icon), label, p).build();
    }
}
