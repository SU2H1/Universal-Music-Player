package io.github.su2h1.universalmusicplayer;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.util.Log;

/**
 * Android 1.3.0 (the user's report of 2026-12-15: "When I use YouTube and have UMP playing, UMP
 * still plays even though YT video is playing"): the app asks Android for the audio focus when it
 * starts playing, as music players do, so another app that starts playing (a video, another
 * player, a call) makes it pause.
 *
 * <ul>
 * <li>Another app takes the focus for good (it plays): the music pauses, and stays paused.</li>
 * <li>For a moment (a call, a voice message, a navigation prompt that pauses others): the music
 * pauses and plays on when the focus comes back, unless it was paused by hand meanwhile.</li>
 * <li>"May duck" (a notification sound): Android lowers the music by itself for the moment.</li>
 * <li>Android refuses the focus (a call is going on): the music pauses at once.</li>
 * </ul>
 *
 * {@link Media#update} tells it the app's state; what it asks for goes to the app as the media
 * controls' Pause and Play ({@link UmpActivity#mediaAction}).
 */
final class Focus {
    private static AudioFocusRequest request;
    /** whether the app holds the focus */
    private static boolean held;
    /** whether the music was paused by a passing loss, to play on when the focus comes back */
    private static boolean resume;
    /** what the app said it does last (Media.STOPPED, PAUSED, PLAYING) */
    private static int state = Media.STOPPED;

    private Focus() {}

    private static final AudioManager.OnAudioFocusChangeListener LISTENER = new AudioManager.OnAudioFocusChangeListener() {
        @Override
        public void onAudioFocusChange(int change) {
            // Android 1.3.1 (the user's report of 2026-12-15: the music became louder on
            // Bluetooth when a video app was opened): what another app's sound did, in the log
            // of Debug mode, with the music's state then
            UmpActivity.log(false, "Audio focus: " + name(change) + " while "
                    + (state == Media.PLAYING ? "playing" : state == Media.PAUSED ? "paused" : "stopped") + ".");
            switch (change) {
                case AudioManager.AUDIOFOCUS_LOSS:
                    held = false;
                    resume = false;
                    abandon();
                    if (state == Media.PLAYING) {
                        UmpActivity.mediaAction(Media.PAUSE, 0);
                    }
                    break;
                case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                    // (Play pressed meanwhile asks for the focus again, which Android refuses
                    // during a call)
                    held = false;
                    if (state == Media.PLAYING) {
                        resume = true;
                        UmpActivity.mediaAction(Media.PAUSE, 0);
                    }
                    break;
                case AudioManager.AUDIOFOCUS_GAIN:
                    held = true;
                    if (resume && state == Media.PAUSED) {
                        UmpActivity.mediaAction(Media.PLAY, 0);
                    }
                    resume = false;
                    break;
                default:
                    // AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK: Android lowers the music itself
                    break;
            }
        }
    };

    /** A focus change's name for the log. */
    static String name(int change) {
        switch (change) {
            case AudioManager.AUDIOFOCUS_GAIN:
                return "back to the app (AUDIOFOCUS_GAIN)";
            case AudioManager.AUDIOFOCUS_LOSS:
                return "another app took it (AUDIOFOCUS_LOSS)";
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                return "another app took it for a while (AUDIOFOCUS_LOSS_TRANSIENT)";
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK:
                return "another app plays over the music, which Android turns down (AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK)";
            default:
                return "change " + change;
        }
    }

    private static AudioFocusRequest request() {
        if (request == null) {
            AudioAttributes music = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build();
            request = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(music)
                    .setWillPauseWhenDucked(false)
                    .setOnAudioFocusChangeListener(LISTENER)
                    .build();
        }
        return request;
    }

    private static AudioManager audio;

    /** Gives the focus back (the music stopped, or another app took it for good). */
    private static void abandon() {
        try {
            if (audio != null && request != null) {
                audio.abandonAudioFocusRequest(request);
            }
        } catch (RuntimeException e) {
            Log.w("UniversalMusicPlayer", "The audio focus could not be given back: " + e);
        }
    }

    /** The app's state now (on the UI thread, from {@link Media#update}). */
    static void update(Context c, int now) {
        int before = state;
        state = now;
        if (audio == null) {
            audio = (AudioManager) c.getApplicationContext().getSystemService(Context.AUDIO_SERVICE);
            if (audio == null) {
                return;
            }
            // (Android 1.4.0: the media volume and the phone's players in Debug mode's log)
            SoundWatch.start(audio, c);
        }
        if (now == Media.PLAYING && before != Media.PLAYING) {
            // (playing again by hand while a passing loss lasted: nothing to play on later)
            resume = false;
            if (!held) {
                int answer;
                try {
                    answer = audio.requestAudioFocus(request());
                } catch (RuntimeException e) {
                    Log.w("UniversalMusicPlayer", "The audio focus could not be asked for: " + e);
                    return;
                }
                held = answer == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
                if (answer == AudioManager.AUDIOFOCUS_REQUEST_FAILED) {
                    UmpActivity.mediaAction(Media.PAUSE, 0);
                }
            }
        } else if (now == Media.STOPPED) {
            held = false;
            resume = false;
            abandon();
        }
    }
}
