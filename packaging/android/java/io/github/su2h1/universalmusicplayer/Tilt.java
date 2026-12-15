package io.github.su2h1.universalmusicplayer;

import android.app.Activity;
import android.content.Context;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.util.Log;
import android.view.Surface;

/**
 * Android 1.3.0 (the user's ask of 2026-12-15: the jacket moving as the phone tilts): the phone's
 * gravity sensor (the accelerometer where there is none), turned around with the screen, for the
 * full-screen player's tilting cover (phonetilt.rs). The app asks for it only while that player
 * shows ({@link #listen}); it also stops while the app is in the background ({@link #pause}) and
 * comes back with it ({@link #resume}).
 */
final class Tilt implements SensorEventListener {
    private static final Tilt INSTANCE = new Tilt();
    /** the app wants the sensor, and it is registered */
    private static boolean wanted, registered;
    /** the last reading: gravity along the screen's x (right) and y (up), in g; NaN before one */
    private static volatile float x = Float.NaN, y = Float.NaN;
    private static Activity activity;

    private Tilt() {}

    /** The app starts or stops wanting the sensor (on the UI thread). */
    static void listen(Activity a, boolean on) {
        activity = a;
        wanted = on;
        if (on) {
            register();
        } else {
            unregister();
            x = Float.NaN;
            y = Float.NaN;
        }
    }

    /** The app went to the background: the sensor stops. */
    static void pause() {
        unregister();
    }

    /** The app came back: the sensor starts again if the app still wants it. */
    static void resume() {
        if (wanted) {
            register();
        }
    }

    /** The last reading, both packed into one long (x in the high half); NaN before one. */
    static long now() {
        return ((long) Float.floatToIntBits(x) << 32) | (Float.floatToIntBits(y) & 0xFFFFFFFFL);
    }

    private static void register() {
        if (registered || activity == null) {
            return;
        }
        try {
            SensorManager sm = (SensorManager) activity.getSystemService(Context.SENSOR_SERVICE);
            if (sm == null) {
                return;
            }
            Sensor s = sm.getDefaultSensor(Sensor.TYPE_GRAVITY);
            if (s == null) {
                s = sm.getDefaultSensor(Sensor.TYPE_ACCELEROMETER);
            }
            if (s != null) {
                registered = sm.registerListener(INSTANCE, s, SensorManager.SENSOR_DELAY_GAME);
            }
        } catch (RuntimeException e) {
            Log.w("UniversalMusicPlayer", "The motion sensor could not be used: " + e);
        }
    }

    private static void unregister() {
        if (!registered || activity == null) {
            return;
        }
        registered = false;
        SensorManager sm = (SensorManager) activity.getSystemService(Context.SENSOR_SERVICE);
        if (sm != null) {
            sm.unregisterListener(INSTANCE);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onSensorChanged(SensorEvent e) {
        float dx = e.values[0] / SensorManager.GRAVITY_EARTH, dy = e.values[1] / SensorManager.GRAVITY_EARTH;
        int rotation = activity == null ? Surface.ROTATION_0 : activity.getWindowManager().getDefaultDisplay().getRotation();
        // the device's axes as the screen shows them (turned with it)
        switch (rotation) {
            case Surface.ROTATION_90:
                x = -dy;
                y = dx;
                break;
            case Surface.ROTATION_180:
                x = -dx;
                y = -dy;
                break;
            case Surface.ROTATION_270:
                x = dy;
                y = -dx;
                break;
            default:
                x = dx;
                y = dy;
                break;
        }
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}
}
