package io.github.su2h1.linktest;

import android.app.Activity;
import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/** One page: the code the PC shows, and what the test finds. */
public class Main extends Activity {
    static {
        System.loadLibrary("linktest");
    }

    static native void start(Context context, String code);

    static native String log();

    private final Handler handler = new Handler(Looper.getMainLooper());
    private String network = "";
    private boolean running;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        int pad = (int) (16 * getResources().getDisplayMetrics().density);
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(pad, pad, pad, pad);
        page.setFitsSystemWindows(true);
        TextView help = new TextView(this);
        help.setText("On the residence Wi-Fi, type the code. The test starts by itself and takes about a minute.");
        EditText code = new EditText(this);
        code.setHint("Code, for example K7QF 92MD");
        code.setSingleLine(true);
        code.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        Button go = new Button(this);
        go.setText("Test again");
        TextView result = new TextView(this);
        result.setTextIsSelectable(true);
        ScrollView scroll = new ScrollView(this);
        scroll.addView(result);
        page.addView(help);
        page.addView(code);
        page.addView(go);
        page.addView(scroll, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1));
        setContentView(page);

        go.setOnClickListener(v -> {
            String typed = code.getText().toString().replaceAll("[^A-Za-z0-9]", "");
            if (typed.length() != 8) {
                result.setText("The code has eight letters and digits.");
                return;
            }
            ((InputMethodManager) getSystemService(INPUT_METHOD_SERVICE)).hideSoftInputFromWindow(code.getWindowToken(), 0);
            network = network();
            running = true;
            go.setEnabled(false);
            start(getApplicationContext(), typed);
        });
        code.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                if (!running && s.toString().replaceAll("[^A-Za-z0-9]", "").length() == 8) {
                    go.performClick();
                }
            }
        });
        handler.post(new Runnable() {
            @Override
            public void run() {
                if (running) {
                    String text = log();
                    result.setText(network + "\n" + text);
                    if (text.contains("\nDONE")) {
                        running = false;
                        go.setEnabled(true);
                    }
                }
                handler.postDelayed(this, 500);
            }
        });
    }

    /** What the phone is connected through, since a VPN or mobile data would give another answer. */
    private String network() {
        ConnectivityManager manager = (ConnectivityManager) getSystemService(CONNECTIVITY_SERVICE);
        Network active = manager.getActiveNetwork();
        NetworkCapabilities can = active == null ? null : manager.getNetworkCapabilities(active);
        if (can == null) {
            return "Phone: no network";
        }
        String text = "Phone:";
        if (can.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) {
            text += " Wi-Fi";
        }
        if (can.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) {
            text += " mobile data";
        }
        if (can.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) {
            text += " (ZeroTier or another VPN is on)";
        }
        return text;
    }
}
