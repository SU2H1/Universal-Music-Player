package io.github.su2h1.universalmusicplayer;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioMixerAttributes;
import android.os.Build;
import java.util.List;

/**
 * Bit-perfect playback on a USB DAC (APK 1.1; the user's ask of 2026-12-13, "bit-perfect
 * output"): Android 14 and later let an app ask that the mixer of a USB device pass its music
 * through unchanged (AudioMixerAttributes.MIXER_BEHAVIOR_BIT_PERFECT, set for USAGE_MEDIA with
 * AudioManager.setPreferredMixerAttributes). Android then sends the app's own playback of the
 * same format, rate and channels to the device as it is, without mixing, volume or effects.
 * The app's androidbitperfect.rs asks for the formats here, sets the one it plays in before it
 * opens its stream, and clears it when the stream closes. Called from the app's own threads.
 */
final class BitPerfect {
    private BitPerfect() {
    }

    /** The music playback the preference is for (Android allows only USAGE_MEDIA). */
    private static AudioAttributes music() {
        return new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build();
    }

    private static AudioDeviceInfo device(AudioManager audio, int id) {
        for (AudioDeviceInfo d : audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS)) {
            if (d.getId() == id) {
                return d;
            }
        }
        return null;
    }

    /**
     * The bit-perfect formats the device takes, one per line: "encoding TAB sample rate TAB
     * channels" (encoding: AudioFormat.ENCODING_*). The first line is "ok", or the reason there
     * are none: "android" (older than Android 14), "gone" (no such output now) or "error".
     */
    static String modes(Context context, int id) {
        if (Build.VERSION.SDK_INT < 34) {
            return "android";
        }
        AudioManager audio = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        AudioDeviceInfo d = audio == null ? null : device(audio, id);
        if (d == null) {
            return "gone";
        }
        StringBuilder out = new StringBuilder("ok");
        try {
            for (AudioMixerAttributes m : audio.getSupportedMixerAttributes(d)) {
                if (m.getMixerBehavior() != AudioMixerAttributes.MIXER_BEHAVIOR_BIT_PERFECT) {
                    continue;
                }
                AudioFormat f = m.getFormat();
                out.append('\n').append(f.getEncoding()).append('\t').append(f.getSampleRate()).append('\t')
                        .append(f.getChannelCount());
            }
        } catch (RuntimeException e) {
            return "error\t" + e;
        }
        return out.toString();
    }

    /**
     * Sets the device's bit-perfect mixer to this format for the app's music. "" when Android
     * took it, else the reason: "android", "gone", "format" (the device does not offer it),
     * "refused" (Android said no) or "error".
     */
    static String prefer(Context context, int id, int encoding, int rate, int channels) {
        if (Build.VERSION.SDK_INT < 34) {
            return "android";
        }
        AudioManager audio = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        AudioDeviceInfo d = audio == null ? null : device(audio, id);
        if (d == null) {
            return "gone";
        }
        try {
            List<AudioMixerAttributes> offered = audio.getSupportedMixerAttributes(d);
            for (AudioMixerAttributes m : offered) {
                AudioFormat f = m.getFormat();
                if (m.getMixerBehavior() == AudioMixerAttributes.MIXER_BEHAVIOR_BIT_PERFECT
                        && f.getEncoding() == encoding && f.getSampleRate() == rate
                        && f.getChannelCount() == channels) {
                    return audio.setPreferredMixerAttributes(music(), d, m) ? "" : "refused";
                }
            }
            return "format";
        } catch (RuntimeException e) {
            return "error\t" + e;
        }
    }

    /** Gives the device's mixer back to Android (mixed playback again). */
    static void clear(Context context, int id) {
        if (Build.VERSION.SDK_INT < 34) {
            return;
        }
        AudioManager audio = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        AudioDeviceInfo d = audio == null ? null : device(audio, id);
        if (d == null) {
            return;
        }
        try {
            audio.clearPreferredMixerAttributes(music(), d);
        } catch (RuntimeException e) {
            // the device went away meanwhile: nothing is left to clear
        }
    }
}
