package dev.rerbr.android;

import android.app.Activity;
import android.graphics.Color;
import android.os.Debug;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.TextView;

/**
 * The frame rate and the memory, drawn over the surface.
 *
 * Until the game's own renderer exists there is nothing to draw text with, so the line is a TextView over the
 * activity: one view, added once, its text replaced from the native side once a second. It is what a weak phone is
 * judged by — 30 fps and a memory figure the phone can hold.
 */
final class Overlay {
    private static TextView line;
    private static TextView status;
    /** Why the last call failed, for the native side to put in the log: a thrown exception is not a report. */
    private static volatile String failure;

    private Overlay() {}

    /** Why the last call failed, or null. */
    static String failure() {
        return failure;
    }

    /** Sets the line, adding the view the first time. Safe from the native thread; false when it could not be shown. */
    static boolean show(final Activity activity, final String text) {
        return post(activity, () -> {
            if (line == null) {
                line = new TextView(activity);
                line.setTextColor(Color.WHITE);
                line.setShadowLayer(3f, 1f, 1f, Color.BLACK);
                line.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f);
                line.setPadding(32, 24, 32, 24);
                final FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                params.gravity = Gravity.TOP | Gravity.START;
                activity.addContentView(line, params);
            }
            line.setText(text);
        });
    }

    /** Sets the status line at the bottom of the screen: what the game is doing, in words. */
    static boolean status(final Activity activity, final String text) {
        return post(activity, () -> {
            if (status == null) {
                status = new TextView(activity);
                status.setTextColor(Color.WHITE);
                status.setShadowLayer(3f, 1f, 1f, Color.BLACK);
                status.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f);
                status.setPadding(32, 16, 32, 24);
                final FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                params.gravity = Gravity.BOTTOM | Gravity.START;
                activity.addContentView(status, params);
            }
            status.setText(text);
        });
    }

    /**
     * Runs `work` on the UI thread and says whether it got there.
     *
     * A `Throwable` escaping a method called from JNI leaves a pending exception on the native thread, and every later
     * JNI call on that thread then fails — which is how one broken overlay call can take the other line down with it.
     * So nothing is allowed to escape: the reason is kept, and the caller is told.
     */
    private static boolean post(final Activity activity, final Runnable work) {
        try {
            activity.runOnUiThread(() -> {
                try {
                    work.run();
                    failure = null;
                } catch (Throwable e) {
                    failure = e.toString();
                }
            });
            return true;
        } catch (Throwable e) {
            failure = e.toString();
            return false;
        }
    }

    /** The process's proportional set size in bytes: the memory the phone counts against the app. */
    static long memory() {
        try {
            return Debug.getPss() * 1024L;
        } catch (Exception e) {
            return 0L;
        }
    }
}
