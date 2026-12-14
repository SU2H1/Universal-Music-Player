package io.github.su2h1.universalmusicplayer;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.os.Build;
import java.util.List;

/**
 * The phone's output devices (issue #13 item 9; the user's ask of 2026-12-13, "Output device
 * choice, preset per device"): what the app's androidaudio.rs names and lists in Settings,
 * Playback info and the Equalizer, and the device music plays on now, which the equalizer's
 * paired preset follows.
 */
final class Outputs {
    private Outputs() {
    }

    /**
     * The first line is the id of the device that music plays on now (Android 13 and later say
     * it; -1 otherwise, and the app then goes by the order Android routes music in), then one
     * line per output device: "id TAB type TAB product name TAB address" (type:
     * AudioDeviceInfo.TYPE_*). Called by the app from its own threads.
     */
    static String list(Context context) {
        AudioManager audio = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        if (audio == null) {
            return "-1";
        }
        StringBuilder out = new StringBuilder();
        out.append(route(audio));
        for (AudioDeviceInfo d : audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS)) {
            String address = Build.VERSION.SDK_INT >= 28 ? d.getAddress() : "";
            out.append('\n').append(d.getId()).append('\t').append(d.getType()).append('\t')
                    .append(clean(d.getProductName())).append('\t').append(clean(address));
        }
        return out.toString();
    }

    /** The id of the device music plays on now, or -1 when Android does not say. */
    private static int route(AudioManager audio) {
        if (Build.VERSION.SDK_INT < 33) {
            return -1;
        }
        try {
            AudioAttributes music = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build();
            List<AudioDeviceInfo> now = audio.getAudioDevicesForAttributes(music);
            return now.isEmpty() ? -1 : now.get(0).getId();
        } catch (RuntimeException e) {
            return -1;
        }
    }

    private static String clean(CharSequence text) {
        return text == null ? "" : text.toString().replace('\t', ' ').replace('\n', ' ').replace('\r', ' ').trim();
    }
}
