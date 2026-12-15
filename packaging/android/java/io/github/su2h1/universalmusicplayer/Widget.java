package io.github.su2h1.universalmusicplayer;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapShader;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Shader;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.ForegroundColorSpan;
import android.util.Log;
import android.widget.RemoteViews;

/**
 * Android 1.3.0, the home-screen widget (the user's ask of 2026-12-15, "Be able to make widget
 * like this for app", another app's widget as an idea only): a wide rounded bar in the colour of
 * the playing song's cover, the cover at its left, "title – artist" along its top, and Dislike,
 * Previous, Play or Pause, Next and Like under it (the app's own heart and thumb, filled once the
 * song is liked or disliked). A tap on the cover or the song opens the app.
 *
 * {@link Media#update} redraws it when the song, the state or the like changes. The buttons go
 * to {@link Button}, which hands them to the app's player as the media controls' buttons
 * ({@link UmpActivity#mediaAction}; Like and Dislike as {@link Media#LIKE} and DISLIKE). While
 * nothing is loaded, or the app is not running, every part of it opens the app.
 *
 * The APK is linked without an R class, so its layout (res/layout/ump_widget.xml), the ids in it
 * and the icons (res/drawable/widget_*.xml) are looked up by name.
 */
public class Widget extends AppWidgetProvider {
    static final String PRESS = "io.github.su2h1.universalmusicplayer.WIDGET_";
    static final String EXTRA_ACTION = "action";
    /** the colour of the bar while nothing plays, or the cover has none */
    private static final int PLAIN = Color.rgb(44, 44, 50);
    /** the cover drawn last and what was made of it (its rounded picture and its colour) */
    private static String madeFor;
    private static Bitmap madeCover;
    private static int madeColour = PLAIN;

    @Override
    public void onUpdate(Context c, AppWidgetManager m, int[] ids) {
        m.updateAppWidget(ids, views(c));
    }

    /** Shows what plays now on every widget of the app (on the UI thread). */
    static void refresh(Context c) {
        try {
            AppWidgetManager m = AppWidgetManager.getInstance(c);
            int[] ids = m == null ? null : m.getAppWidgetIds(new ComponentName(c, Widget.class));
            if (ids != null && ids.length > 0) {
                m.updateAppWidget(ids, views(c));
            }
        } catch (RuntimeException e) {
            Log.w("UniversalMusicPlayer", "The widget could not be shown: " + e);
        }
    }

    private static int id(Context c, String name, String type) {
        return c.getResources().getIdentifier(name, type, c.getPackageName());
    }

    /** A button's press: to {@link Button} (or the app, when it cannot take it now). */
    private static PendingIntent press(Context c, int what, boolean live) {
        if (!live) {
            return Media.openApp(c);
        }
        Intent i = new Intent(c, Button.class).setAction(PRESS + what).putExtra(EXTRA_ACTION, what);
        return PendingIntent.getBroadcast(c, 100 + what, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /** The widget as it is now. */
    static RemoteViews views(Context c) {
        RemoteViews v = new RemoteViews(c.getPackageName(), id(c, "ump_widget", "layout"));
        boolean loaded = Media.state != Media.STOPPED && Media.title != null && !Media.title.isEmpty();
        boolean live = loaded && Media.listening;
        // the cover and the colour
        makeCover(c);
        int cover = id(c, "widget_cover", "id");
        if (loaded && madeCover != null) {
            v.setImageViewBitmap(cover, madeCover);
        } else {
            v.setImageViewResource(cover, id(c, "widget_note", "drawable"));
        }
        v.setInt(id(c, "widget_bg", "id"), "setColorFilter", loaded ? madeColour : PLAIN);
        // "title – artist"
        CharSequence line;
        if (loaded) {
            SpannableStringBuilder b = new SpannableStringBuilder(Media.title);
            if (Media.artist != null && !Media.artist.isEmpty()) {
                int from = b.length();
                b.append(" – ").append(Media.artist);
                b.setSpan(new ForegroundColorSpan(Color.argb(190, 255, 255, 255)), from, b.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            line = b;
        } else {
            line = "Universal Music Player";
        }
        int title = id(c, "widget_title", "id");
        v.setTextViewText(title, line);
        v.setOnClickPendingIntent(title, Media.openApp(c));
        v.setOnClickPendingIntent(cover, Media.openApp(c));
        // the buttons
        boolean playing = Media.state == Media.PLAYING;
        button(c, v, "widget_dislike", Media.opinion < 0 ? "widget_disliked" : "widget_dislike", Media.dislikeText, Media.DISLIKE, live, loaded);
        button(c, v, "widget_previous", "widget_previous", Media.previousText, Media.PREVIOUS, live, loaded);
        button(c, v, "widget_play", playing ? "widget_pause" : "widget_play", playing ? Media.pauseText : Media.playText,
                playing ? Media.PAUSE : Media.PLAY, live, true);
        button(c, v, "widget_next", "widget_next", Media.nextText, Media.NEXT, live, loaded);
        button(c, v, "widget_like", Media.opinion > 0 ? "widget_liked" : "widget_like", Media.likeText, Media.LIKE, live, loaded);
        return v;
    }

    private static void button(Context c, RemoteViews v, String view, String icon, String label, int what, boolean live, boolean bright) {
        int at = id(c, view, "id");
        v.setImageViewResource(at, id(c, icon, "drawable"));
        v.setContentDescription(at, label);
        v.setInt(at, "setImageAlpha", bright ? 255 : 110);
        v.setOnClickPendingIntent(at, press(c, what, live));
    }

    /** The cover with its left corners rounded, and its colour, once per cover. */
    private static void makeCover(Context c) {
        String now = Media.cover;
        if (now == null ? madeFor == null : now.equals(madeFor)) {
            return;
        }
        madeFor = now;
        madeCover = null;
        madeColour = PLAIN;
        Bitmap art = Media.art;
        if (art == null) {
            return;
        }
        try {
            int side = Math.min(256, Math.min(art.getWidth(), art.getHeight()));
            Bitmap square = Bitmap.createScaledBitmap(art, side, side, true);
            Bitmap out = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888);
            Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
            paint.setShader(new BitmapShader(square, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP));
            float r = side * 0.26f;
            Path path = new Path();
            path.addRoundRect(new RectF(0, 0, side, side), new float[] {r, r, 0, 0, 0, 0, r, r}, Path.Direction.CW);
            new Canvas(out).drawPath(path, paint);
            madeCover = out;
            madeColour = colourOf(square);
        } catch (RuntimeException e) {
            Log.w("UniversalMusicPlayer", "The widget's cover could not be made: " + e);
        }
    }

    /**
     * The bar's colour from the cover: its average colour, a little more saturated and dark
     * enough for white text and icons on it.
     */
    static int colourOf(Bitmap cover) {
        Bitmap small = Bitmap.createScaledBitmap(cover, 12, 12, true);
        long r = 0, g = 0, b = 0, n = 0;
        for (int y = 0; y < 12; y++) {
            for (int x = 0; x < 12; x++) {
                int p = small.getPixel(x, y);
                r += Color.red(p);
                g += Color.green(p);
                b += Color.blue(p);
                n++;
            }
        }
        float[] hsv = new float[3];
        Color.RGBToHSV((int) (r / n), (int) (g / n), (int) (b / n), hsv);
        hsv[1] = Math.min(1f, hsv[1] * 1.25f);
        hsv[2] = Math.max(0.22f, Math.min(hsv[2], 0.5f));
        return Color.HSVToColor(hsv);
    }

    /**
     * A button of the widget pressed (not exported: only the widget's own buttons reach it). The
     * app's player takes it; when the app is not running (Android ended it), the app opens.
     */
    public static class Button extends BroadcastReceiver {
        @Override
        public void onReceive(Context c, Intent intent) {
            int what = intent.getIntExtra(EXTRA_ACTION, 0);
            if (Media.listening && what != 0) {
                try {
                    UmpActivity.mediaAction(what, 0);
                    return;
                } catch (UnsatisfiedLinkError e) {
                    Media.listening = false;
                }
            }
            try {
                Media.openApp(c).send();
            } catch (PendingIntent.CanceledException | RuntimeException e) {
                Log.w("UniversalMusicPlayer", "The app could not be opened from the widget: " + e);
            }
            refresh(c);
        }
    }
}
