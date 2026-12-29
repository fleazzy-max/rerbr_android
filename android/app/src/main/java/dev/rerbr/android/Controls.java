package dev.rerbr.android;

import android.app.Activity;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

/**
 * The touch controls, drawn where they are touched.
 *
 * The zones have always existed — {@code touch::Layout} is what the game reads — but nothing painted them, so the
 * player drove by tapping four invisible regions. This is a view over the surface that draws the same layout the
 * input uses: a steering strip on the left with its deadzone and a knob where the thumb is, and the brake, throttle
 * and handbrake boxes on the right, lit while they are held.
 *
 * It never takes a touch: it is not clickable, so every finger still reaches the game's own surface view.
 */
public final class Controls extends View {
    /** The layout, in fractions of the screen: steering share, deadzone, then brake, throttle, handbrake x,y,w,h. */
    private static volatile float[] layout;
    /** What the car is being asked for: steering (-1..1), throttle, brake, handbrake (0 or 1). */
    private static volatile float[] state;
    private static volatile Controls view;
    private static volatile String failure;

    private final Paint panel = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rim = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint held = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint amber = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF box = new RectF();

    private Controls(Context context) {
        super(context);
        panel.setStyle(Paint.Style.FILL);
        panel.setColor(Color.argb(64, 0, 0, 0));
        rim.setStyle(Paint.Style.STROKE);
        rim.setStrokeWidth(context.getResources().getDisplayMetrics().density * 2f);
        rim.setColor(Color.argb(140, 255, 255, 255));
        held.setStyle(Paint.Style.FILL);
        held.setColor(Color.argb(96, 255, 255, 255));
        amber.setStyle(Paint.Style.STROKE);
        amber.setStrokeWidth(rim.getStrokeWidth());
        amber.setColor(Color.argb(230, 255, 190, 80));
        text.setColor(Color.argb(220, 255, 255, 255));
        text.setTextAlign(Paint.Align.CENTER);
    }

    /** Why the last call failed, or null, for the native side to put in the log. */
    static String failure() {
        return failure;
    }

    /** Sets the layout and the state, adding the view the first time. Safe from the native thread. */
    static boolean show(final Activity activity, final float[] newLayout, final float[] newState) {
        try {
            layout = newLayout;
            state = newState;
            Controls drawn = view;
            if (drawn == null) {
                activity.runOnUiThread(() -> {
                    try {
                        if (view != null) {
                            return;
                        }
                        final Controls made = new Controls(activity);
                        made.setClickable(false);
                        made.setFocusable(false);
                        final FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(
                                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
                        activity.addContentView(made, params);
                        view = made;
                        made.postInvalidate();
                        failure = null;
                    } catch (Throwable e) {
                        failure = e.toString();
                    }
                });
                return true;
            }
            drawn.postInvalidate();
            failure = null;
            return true;
        } catch (Throwable e) {
            failure = e.toString();
            return false;
        }
    }

    @Override
    protected void onDraw(final Canvas canvas) {
        final float[] l = layout;
        final float[] s = state;
        if (l == null || s == null || l.length < 18 || s.length < 5) {
            return;
        }
        final float w = getWidth();
        final float h = getHeight();
        if (w <= 0f || h <= 0f) {
            return;
        }
        final float radius = Math.min(w, h) * 0.03f;
        text.setTextSize(Math.max(18f, h * 0.055f));

        // The steering strip: the whole left share of the screen is the zone, so draw its edge and its middle.
        final float strip = w * l[0];
        canvas.drawLine(strip, 0f, strip, h, rim);
        final float centre = strip * 0.5f;
        final float dead = strip * l[1] * 0.5f;
        box.set(centre - dead, 0f, centre + dead, h);
        canvas.drawRect(box, panel);
        canvas.drawLine(centre, 0f, centre, h, rim);
        canvas.drawText("<", strip * 0.08f, h * 0.55f, text);
        canvas.drawText(">", strip * 0.92f, h * 0.55f, text);
        // The knob sits where the thumb is: no thumb is the middle of the strip.
        final float knob = centre + Math.max(-1f, Math.min(1f, s[0])) * (strip * 0.5f);
        panel.setStyle(Paint.Style.FILL);
        canvas.drawCircle(knob, h * 0.5f, Math.min(w, h) * 0.05f, rim);
        canvas.drawCircle(knob, h * 0.5f, Math.min(w, h) * 0.038f, held);

        pedals(canvas, w, h, radius, l[2], l[3], l[4], l[5], "BRAKE", s[2]);
        pedals(canvas, w, h, radius, l[6], l[7], l[8], l[9], "THROTTLE", s[1]);
        pedals(canvas, w, h, radius, l[10], l[11], l[12], l[13], "HAND", s[3]);
        // The restart is not a pedal: amber, so a thumb does not find it by accident.
        box.set(l[14] * w, l[15] * h, (l[14] + l[16]) * w, (l[15] + l[17]) * h);
        canvas.drawRoundRect(box, radius, radius, panel);
        canvas.drawRoundRect(box, radius, radius, s[4] > 0.5f ? held : amber);
        text.setTextSize(Math.max(12f, h * 0.04f));
        canvas.drawText("RESTART", box.centerX(), box.centerY() + text.getTextSize() * 0.35f, text);
        text.setTextSize(Math.max(18f, h * 0.055f));
    }

    /** One box: its panel, its rim, its label, and a lit middle while it is held. */
    private void pedals(
            final Canvas canvas,
            final float w,
            final float h,
            final float radius,
            final float x,
            final float y,
            final float width,
            final float height,
            final String label,
            final float amount) {
        box.set(x * w, y * h, (x + width) * w, (y + height) * h);
        canvas.drawRoundRect(box, radius, radius, panel);
        canvas.drawRoundRect(box, radius, radius, rim);
        canvas.drawText(label, box.centerX(), box.centerY() + text.getTextSize() * 0.35f, text);
        if (amount > 0.01f) {
            final float filled = box.bottom - box.height() * Math.max(0f, Math.min(1f, amount));
            box.set(box.left, filled, box.right, box.bottom);
            canvas.drawRoundRect(box, radius, radius, held);
        }
    }
}
