package dev.rerbr.android;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.DocumentsContract;
import android.provider.Settings;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

/**
 * Choosing the folder the game files are in.
 *
 * The picker is the system's own folder chooser ({@code ACTION_OPEN_DOCUMENT_TREE}), and what it returns is a tree
 * URI: {@code content://com.android.externalstorage.documents/tree/primary%3AGames%2FRBR}. The native side reads the
 * game with ordinary file paths, so the choice is turned into one here and left in {@link #RESULT} inside the app's
 * own folder, where the native side picks it up on its next resume.
 *
 * A folder outside the app's own ({@code Android/media/…}) is unreadable by path without all-files access, so that is
 * asked for first; the picker opens on the next tap. A file manager can still copy the game into
 * {@code Android/media/dev.rerbr.android/} where no permission is needed at all.
 */
final class Picker {
    /** The file the chosen folder's path is written to, inside the app's own folder. */
    static final String RESULT = "picked_folder.txt";

    private static final int REQUEST = 0x5242;

    private Picker() {}

    /** Asks for all-files access when it is missing, then opens the folder chooser. */
    static void chooseOrAsk(final Activity activity) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && !Environment.isExternalStorageManager()) {
            try {
                activity.startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        Uri.parse("package:" + activity.getPackageName())));
                return;
            } catch (Exception e) {
                // No settings page for it on this phone: the picker may still name a folder the app can read.
            }
        }
        choose(activity);
    }

    /** Opens the system's folder chooser. */
    static void choose(final Activity activity) {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
        try {
            activity.startActivityForResult(intent, REQUEST);
        } catch (Exception e) {
            leave(activity, "");
        }
    }

    /** Writes the chosen tree's path for the native side; an empty path when it has none. */
    static void chosen(final Activity activity, final int request, final int result, final Intent data) {
        if (request != REQUEST) {
            return;
        }
        String path = "";
        if (result == Activity.RESULT_OK && data != null && data.getData() != null) {
            path = pathOf(data.getData());
        }
        leave(activity, path);
    }

    private static void leave(final Context context, final String path) {
        try (FileOutputStream out = context.openFileOutput(RESULT, Context.MODE_PRIVATE)) {
            out.write(path.getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) {
            // The native side then finds no file, and says the folder was not chosen.
        }
    }

    /** {@code primary:Games/RBR} as {@code /storage/emulated/0/Games/RBR}; "" when the tree is not a folder of a volume. */
    static String pathOf(final Uri uri) {
        try {
            String id = DocumentsContract.getTreeDocumentId(uri);
            String[] parts = id.split(":", 2);
            String volume = parts[0];
            String rest = parts.length > 1 ? parts[1] : "";
            String base = "primary".equalsIgnoreCase(volume)
                    ? Environment.getExternalStorageDirectory().getAbsolutePath()
                    : "/storage/" + volume;
            return rest.isEmpty() ? base : new File(base, rest).getAbsolutePath();
        } catch (Exception e) {
            return "";
        }
    }
}
