package dev.rerbr.android;

import android.app.Activity;
import android.os.Bundle;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.TextView;

import java.io.File;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;

/**
 * The Controls menu: the touch layout, the steering feel, the gamepad mapping, and a live test.
 *
 * Everything here is written to `settings.txt` as it changes, and the native side reads the same keys at its next
 * start — the touch layout, the deadzone and the sensitivity are what the game applies. The gamepad mapping is stored
 * and testable here, but the native side has no gamepad input path yet, and this screen says so rather than
 * pretending otherwise.
 */
public class ControlsActivity extends Activity {
    /** The actions a gamepad can be mapped to. */
    private static final String[] ACTIONS = {"throttle", "brake", "steer_left", "steer_right", "handbrake"};
    private static final String[] ACTION_NAMES = {"Throttle", "Brake", "Steer left", "Steer right", "Handbrake"};

    private File settings;
    private TouchLayoutView layout;
    private TextView test;
    private final Map<String, TextView> rows = new LinkedHashMap<>();
    /** The action waiting for a button, or null. */
    private String capturing;

    @Override
    protected void onCreate(final Bundle state) {
        super.onCreate(state);
        settings = settingsFile();
        build();
    }

    /** The settings file the game reads: beside the installed folder, in the app's media directory. */
    private File settingsFile() {
        final File[] media = getExternalMediaDirs();
        final File base = media.length > 0 && media[0] != null ? media[0] : new File(getFilesDir(), "media");
        return new File(base, "settings.txt");
    }

    private void build() {
        final Theme.Screen screen = Theme.screen(this);
        final LinearLayout column = screen.column;
        column.addView(Theme.heading(this, "Controls"));

        column.addView(Theme.body(this,
                "Drag a box to move it. The slider resizes the box you touched. The game uses these exact "
                        + "fractions of the screen.",
                false));
        layout = new TouchLayoutView(this);
        final LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, Theme.dp(this, 200));
        params.setMargins(0, Theme.dp(this, 4), 0, Theme.dp(this, 12));
        layout.setLayoutParams(params);
        layout.load(settings);
        column.addView(layout);

        column.addView(slider("Size of the selected box", 12, 60,
                (int) Math.round(layout.box(layout.selected())[2] * 100), value -> {
                    final float fraction = value / 100f;
                    layout.resize(fraction, fraction);
                    saveLayout();
                }));
        layout.setListener(() -> {
            test.setText(String.format(Locale.US, "touch: %s at %.2f, %.2f",
                    TouchLayoutView.NAMES[layout.selected()],
                    layout.box(layout.selected())[0], layout.box(layout.selected())[1]));
            saveLayout();
        });

        column.addView(slider("Steering sensitivity", 25, 200,
                Math.round(Settings.number(settings, "steering_sensitivity", 1f) * 100), value -> {
                    Settings.set(settings, "steering_sensitivity", String.format(Locale.US, "%.2f", value / 100f));
                    changed();
                }));
        column.addView(slider("Steering deadzone", 0, 40,
                Math.round(Settings.number(settings, "steering_deadzone", 0.08f) * 100), value -> {
                    Settings.set(settings, "steering_deadzone", String.format(Locale.US, "%.2f", value / 100f));
                    changed();
                }));
        column.addView(slider("Gamepad stick deadzone", 0, 50,
                Math.round(Settings.number(settings, "pad_deadzone", 0.15f) * 100), value -> {
                    Settings.set(settings, "pad_deadzone", String.format(Locale.US, "%.2f", value / 100f));
                    changed();
                }));

        column.addView(Theme.heading(this, "Gamepad"));
        column.addView(Theme.body(this,
                "Tap an action, then press the button on the pad. Stored now; the game does not read the pad yet — "
                        + "that comes with the renderer.",
                false));
        for (int i = 0; i < ACTIONS.length; i++) {
            final String action = ACTIONS[i];
            final TextView row = row(ACTION_NAMES[i], action);
            rows.put(action, row);
            column.addView(row);
        }

        test = Theme.body(this, "Live test: press a pad button or drag a box.", false);
        column.addView(test);

        column.addView(Theme.text(this, "Reset to default", view -> {
            layout.restoreDefaults();
            for (final String key : new String[] {"steering_share", "steering_deadzone", "steering_sensitivity",
                "pad_deadzone"}) {
                Settings.remove(settings, key);
            }
            for (final String action : ACTIONS) {
                Settings.remove(settings, "pad." + action);
            }
            build();
        }));
        column.addView(Theme.text(this, "Back", view -> finish()));
        setContentView(screen.outer);
        showMappings();
    }

    private void saveLayout() {
        final Map<String, String> values = new LinkedHashMap<>();
        for (int i = 0; i < TouchLayoutView.KEYS.length; i++) {
            values.put(TouchLayoutView.KEYS[i], layout.line(i));
        }
        Settings.set(settings, values);
    }

    /** A row that says what an action is bound to, and waits for a press when tapped. */
    private TextView row(final String name, final String action) {
        final TextView view = new TextView(this);
        view.setTextColor(Theme.TEXT);
        view.setTextSize(16f);
        view.setPadding(0, Theme.dp(this, 14), 0, Theme.dp(this, 14));
        view.setOnClickListener(click -> {
            capturing = action;
            view.setText(name + "\npress a button on the pad…");
            view.setTextColor(Theme.CYAN);
        });
        return view;
    }

    private void showMappings() {
        for (int i = 0; i < ACTIONS.length; i++) {
            final TextView view = rows.get(ACTIONS[i]);
            if (view == null) {
                continue;
            }
            view.setTextColor(Theme.TEXT);
            view.setText(ACTION_NAMES[i] + "\n" + Settings.get(settings, "pad." + ACTIONS[i], "not set"));
        }
    }

    private void changed() {
        test.setText("saved to " + settings.getName());
    }

    /** A slider with its own label and value, in whole units of `scale`. */
    private LinearLayout slider(final String name, final int min, final int max, final int value,
            final ValueListener listener) {
        final LinearLayout group = new LinearLayout(this);
        group.setOrientation(LinearLayout.VERTICAL);
        final TextView label = Theme.body(this, name, false);
        group.addView(label);
        final SeekBar bar = new SeekBar(this);
        bar.setMax(max - min);
        bar.setProgress(Math.max(0, Math.min(max - min, value - min)));
        bar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(final SeekBar seekBar, final int progress, final boolean fromUser) {
                final int scaled = min + progress;
                label.setText(name + ": " + scaled);
                if (fromUser) {
                    listener.onValue(scaled);
                }
            }

            @Override
            public void onStartTrackingTouch(final SeekBar seekBar) {}

            @Override
            public void onStopTrackingTouch(final SeekBar seekBar) {}
        });
        label.setText(name + ": " + (min + bar.getProgress()));
        group.addView(bar);
        return group;
    }

    /** Called with the slider's value in whole units. */
    private interface ValueListener {
        void onValue(int value);
    }

    // ---- the pad -----------------------------------------------------------------------------------------------

    @Override
    public boolean dispatchKeyEvent(final KeyEvent event) {
        if (capturing != null && event.getAction() == KeyEvent.ACTION_DOWN) {
            if (event.getKeyCode() == KeyEvent.KEYCODE_BACK) {
                capturing = null;
                showMappings();
                return true;
            }
            if (isFromPad(event)) {
                bind(capturing, KeyEvent.keyCodeToString(event.getKeyCode()));
                return true;
            }
        }
        if (event.getAction() == KeyEvent.ACTION_DOWN && isFromPad(event)) {
            test.setText("pad: " + KeyEvent.keyCodeToString(event.getKeyCode()));
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    public boolean dispatchGenericMotionEvent(final MotionEvent event) {
        if (capturing != null && isFromPad(event)) {
            final float x = event.getAxisValue(MotionEvent.AXIS_X);
            final float y = event.getAxisValue(MotionEvent.AXIS_Y);
            if (Math.abs(x) > 0.6f || Math.abs(y) > 0.6f) {
                bind(capturing, Math.abs(x) > Math.abs(y)
                        ? (x > 0 ? "AXIS_X+" : "AXIS_X-")
                        : (y > 0 ? "AXIS_Y+" : "AXIS_Y-"));
                return true;
            }
        }
        return super.dispatchGenericMotionEvent(event);
    }

    private static boolean isFromPad(final KeyEvent event) {
        return (event.getSource() & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
                || (event.getSource() & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK;
    }

    private static boolean isFromPad(final MotionEvent event) {
        return (event.getSource() & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK;
    }

    private void bind(final String action, final String key) {
        Settings.set(settings, "pad." + action, key);
        capturing = null;
        showMappings();
        test.setText("pad: " + ACTION_NAMES[java.util.Arrays.asList(ACTIONS).indexOf(action)] + " = " + key);
    }
}
