package io.github.su2h1.universalmusicplayer;

import android.content.Context;
import android.database.ContentObserver;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioPlaybackConfiguration;
import android.media.Spatializer;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.util.Log;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.Executor;

/**
 * Android 1.4.0 (the user's report of 2026-12-16, "Still volume increases", with a log that
 * showed no change inside the app: the music became louder on Bluetooth earphones when a video
 * app was opened, the video not playing): what the phone does around the music, in the log of
 * Debug mode, so the next log tells which it is.
 *
 * <ul>
 * <li>The phone's media volume, whenever it changes ("Media volume: 7 of 15 → 9 of 15."): a
 * louder song with the same volume is the phone's own sound processing (Dolby Atmos or "sound
 * effects", which some phones switch to a video mode), not Android's volume.</li>
 * <li>The players of every app (this one included) whenever one is made, starts, stops or goes
 * away ("Players on the phone: 2 (music, movie)."): a video app's player shows up when it
 * opens, even when its video does not play.</li>
 * <li>Spatial audio (Android 12L and later), whenever it is turned on or off or becomes
 * available or not for the output, and whether it may take the app's stereo music: a Pixel
 * moves music it may spatialize into its spatial audio while a video plays.</li>
 * </ul>
 *
 * Started once by {@link Focus#update}; the lines go to the app's log as Debug mode's
 * ({@link UmpActivity#log}), which keeps them only while Debug mode is on.
 */
final class SoundWatch {
    private static boolean started;
    /** the media volume and the players as last written to the log */
    private static int volume = -1;
    private static String players = "";

    private SoundWatch() {}

    /** Starts watching, once (on the UI thread). */
    static void start(final AudioManager audio, Context c) {
        if (started) {
            return;
        }
        started = true;
        Handler main = new Handler(Looper.getMainLooper());
        try {
            final int max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
            volume = audio.getStreamVolume(AudioManager.STREAM_MUSIC);
            UmpActivity.log(false, "Media volume: " + volume + " of " + max + ".");
            // (Android keeps each output's volume in the system settings, so a change of it,
            // by a key, a slider or Bluetooth, changes them)
            c.getApplicationContext().getContentResolver().registerContentObserver(Settings.System.CONTENT_URI, true, new ContentObserver(main) {
                @Override
                public void onChange(boolean self, Uri uri) {
                    int now;
                    try {
                        now = audio.getStreamVolume(AudioManager.STREAM_MUSIC);
                    } catch (RuntimeException e) {
                        return;
                    }
                    if (now != volume) {
                        UmpActivity.log(false, "Media volume: " + volume + " of " + max + " → " + now + " of " + max + ".");
                        volume = now;
                    }
                }
            });
        } catch (RuntimeException e) {
            Log.w("UniversalMusicPlayer", "The media volume cannot be watched: " + e);
        }
        try {
            audio.registerAudioPlaybackCallback(new AudioManager.AudioPlaybackCallback() {
                @Override
                public void onPlaybackConfigChanged(List<AudioPlaybackConfiguration> configs) {
                    String now = describe(configs);
                    if (!now.equals(players)) {
                        players = now;
                        UmpActivity.log(false, "Players on the phone: " + now + ".");
                    }
                }
            }, main);
            players = describe(audio.getActivePlaybackConfigurations());
            UmpActivity.log(false, "Players on the phone: " + players + ".");
        } catch (RuntimeException e) {
            Log.w("UniversalMusicPlayer", "The phone's players cannot be watched: " + e);
        }
        if (Build.VERSION.SDK_INT >= 32) {
            try {
                spatial(audio, main);
            } catch (RuntimeException e) {
                Log.w("UniversalMusicPlayer", "Spatial audio cannot be watched: " + e);
            }
        }
    }

    /** Spatial audio's state in the log, now and whenever it changes (API 32). */
    private static void spatial(AudioManager audio, final Handler main) {
        final Spatializer s = audio.getSpatializer();
        logSpatial(s);
        Executor onMain = new Executor() {
            @Override
            public void execute(Runnable r) {
                main.post(r);
            }
        };
        s.addOnSpatializerStateChangedListener(onMain, new Spatializer.OnSpatializerStateChangedListener() {
            @Override
            public void onSpatializerEnabledChanged(Spatializer sp, boolean enabled) {
                logSpatial(sp);
            }

            @Override
            public void onSpatializerAvailableChanged(Spatializer sp, boolean available) {
                logSpatial(sp);
            }
        });
    }

    private static void logSpatial(Spatializer s) {
        AudioAttributes music = new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build();
        AudioFormat stereo = new AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
                .setSampleRate(48000)
                .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                .build();
        UmpActivity.log(false, "Spatial audio: " + (s.isEnabled() ? "on" : "off")
                + ", " + (s.isAvailable() ? "available" : "not available") + " for the output now"
                + "; the app's stereo music " + (s.canBeSpatialized(music, stereo) ? "may" : "may not") + " be spatialized.");
    }

    /** "2 (music, movie)": how many players, and what each says it plays. */
    static String describe(List<AudioPlaybackConfiguration> configs) {
        if (configs == null || configs.isEmpty()) {
            return "none";
        }
        List<String> kinds = new ArrayList<>();
        for (AudioPlaybackConfiguration c : configs) {
            AudioAttributes a = c.getAudioAttributes();
            kinds.add(a == null ? "unknown" : kind(a));
        }
        Collections.sort(kinds);
        StringBuilder s = new StringBuilder().append(configs.size()).append(" (");
        for (int i = 0; i < kinds.size(); i++) {
            if (i > 0) {
                s.append(", ");
            }
            s.append(kinds.get(i));
        }
        return s.append(')').toString();
    }

    /** What a player says it plays: its content, and its use when that is not media. */
    static String kind(AudioAttributes a) {
        String content;
        switch (a.getContentType()) {
            case AudioAttributes.CONTENT_TYPE_MUSIC:
                content = "music";
                break;
            case AudioAttributes.CONTENT_TYPE_MOVIE:
                content = "movie";
                break;
            case AudioAttributes.CONTENT_TYPE_SPEECH:
                content = "speech";
                break;
            case AudioAttributes.CONTENT_TYPE_SONIFICATION:
                content = "sounds";
                break;
            default:
                content = "unknown content";
                break;
        }
        switch (a.getUsage()) {
            case AudioAttributes.USAGE_MEDIA:
                return content;
            case AudioAttributes.USAGE_GAME:
                return content + " of a game";
            case AudioAttributes.USAGE_NOTIFICATION:
                return content + " of a notification";
            case AudioAttributes.USAGE_ASSISTANCE_NAVIGATION_GUIDANCE:
                return content + " of navigation";
            case AudioAttributes.USAGE_VOICE_COMMUNICATION:
                return content + " of a call";
            default:
                return content + " (use " + a.getUsage() + ")";
        }
    }
}
