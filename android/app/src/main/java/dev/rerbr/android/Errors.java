package dev.rerbr.android;

import android.app.Activity;
import android.app.AlertDialog;
import java.util.concurrent.CountDownLatch;

/**
 * A startup failure said on the screen.
 *
 * The native side cannot draw one: a failure to make a GPU device is exactly the case where there is nothing to draw
 * with, so the message is a dialog over the activity, in the system's own look.
 */
public final class Errors {
    private static final int THEME = android.R.style.Theme_DeviceDefault_Dialog_Alert;

    private Errors() {}

    /** Shows the message. Close finishes the activity, which is what ends the loop and the process. */
    public static void show(final Activity activity, final String text) {
        activity.runOnUiThread(() -> new AlertDialog.Builder(activity, THEME)
                .setTitle("ReRBR could not start")
                .setMessage(text)
                .setCancelable(false)
                .setPositiveButton("Close", (dialog, which) -> activity.finish())
                .show());
    }

    /**
     * Shows the message with a button that opens the folder chooser: the app is up, the game files are not, and the
     * player is the one who knows where they put them.
     */
    public static void showWithPicker(final Activity activity, final String text) {
        activity.runOnUiThread(() -> new AlertDialog.Builder(activity, THEME)
                .setTitle("ReRBR needs the game files")
                .setMessage(text)
                .setCancelable(false)
                .setPositiveButton("Choose folder", (dialog, which) -> Picker.chooseOrAsk(activity))
                .setNegativeButton("Close", (dialog, which) -> activity.finish())
                .show());
    }

    /** Shows the message and blocks the calling thread until Close is tapped. */
    public static void showAndWait(final Activity activity, final String text) throws InterruptedException {
        final CountDownLatch closed = new CountDownLatch(1);
        activity.runOnUiThread(() -> new AlertDialog.Builder(activity, THEME)
                .setTitle("ReRBR could not start")
                .setMessage(text)
                .setCancelable(false)
                .setPositiveButton("Close", (dialog, which) -> closed.countDown())
                .show());
        closed.await();
    }
}
