package dev.rerbr.android;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.view.Gravity;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Date;
import java.util.List;
import java.util.Locale;

/**
 * Saves and settings: the graphics level, the overlay, and the save files.
 *
 * The game cannot write a save yet — this milestone has not reached driving — and the screen says so instead of
 * showing an empty list with no explanation. The file operations below are real: they work on any file put in the
 * saves folder, so import, export, backup, restore and delete can all be tested now.
 */
public class SavesActivity extends Activity {
    private static final int IMPORT = 0x2001;
    private static final int EXPORT = 0x2002;

    private File settings;
    private File saves;
    private File backups;
    private LinearLayout list;
    private TextView overlayState;
    private File exporting;

    @Override
    protected void onCreate(final Bundle state) {
        super.onCreate(state);
        final File[] media = getExternalMediaDirs();
        final File base = media.length > 0 && media[0] != null ? media[0] : new File(getFilesDir(), "media");
        settings = new File(base, "settings.txt");
        saves = new File(base, "saves");
        backups = new File(saves, ".backup");
        saves.mkdirs();
        backups.mkdirs();
        build();
    }

    private void build() {
        final Theme.Screen screen = Theme.screen(this);
        final LinearLayout column = screen.column;
        column.addView(Theme.heading(this, "Saves and settings"));

        column.addView(Theme.body(this, "Graphics quality", false));
        final LinearLayout quality = new LinearLayout(this);
        quality.setOrientation(LinearLayout.HORIZONTAL);
        quality.setGravity(Gravity.START);
        for (final String level : new String[] {"low", "medium", "high", "auto"}) {
            quality.addView(Theme.text(this, level, view -> {
                if ("auto".equals(level)) {
                    Settings.remove(settings, "quality");
                } else {
                    Settings.set(settings, "quality", level);
                }
                say("Saved", "quality = " + ("auto".equals(level) ? "chosen from the GPU" : level)
                        + "\n\nTakes effect at the next start of the game.");
            }));
        }
        column.addView(quality);
        column.addView(Theme.body(this, "now: " + Settings.get(settings, "quality", "auto (from the GPU)"), false));

        column.addView(Theme.body(this, "FPS overlay", false));
        overlayState = Theme.body(this, "", false);
        column.addView(overlayState);
        column.addView(Theme.text(this, "Turn the overlay on or off", view -> {
            final boolean on = !Settings.off(settings, "hud");
            Settings.set(settings, "hud", on ? "off" : "on");
            showOverlayState();
        }));

        column.addView(Theme.heading(this, "Saves"));
        column.addView(Theme.body(this,
                "The game cannot create a save yet — it has not reached driving. These buttons work on any file in "
                        + saves.getAbsolutePath() + ", so the machinery can be tested now.",
                false));
        list = new LinearLayout(this);
        list.setOrientation(LinearLayout.VERTICAL);
        column.addView(list);
        column.addView(Theme.text(this, "Import a save file", view -> importSave()));
        column.addView(Theme.text(this, "Back", view -> finish()));
        setContentView(screen.outer);
        showOverlayState();
        refresh();
    }

    private void showOverlayState() {
        overlayState.setText(Settings.off(settings, "hud") ? "now: off" : "now: on");
    }

    /** Lists the saves, each with what can be done to it. */
    private void refresh() {
        list.removeAllViews();
        final File[] files = saves.listFiles(file -> file.isFile());
        if (files == null || files.length == 0) {
            list.addView(Theme.body(this, "No save files yet.", false));
            return;
        }
        Arrays.sort(files, (a, b) -> Long.compare(b.lastModified(), a.lastModified()));
        for (final File file : files) {
            final int count = backupCount(file);
            final TextView row = new TextView(this);
            row.setText(String.format(Locale.US, "%s\n%.1f KB · %s · %d backup%s", file.getName(),
                    file.length() / 1024.0, new SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US)
                            .format(new Date(file.lastModified())), count, count == 1 ? "" : "s"));
            row.setTextColor(Theme.TEXT);
            row.setTextSize(15f);
            row.setPadding(0, Theme.dp(this, 12), 0, Theme.dp(this, 12));
            row.setOnClickListener(view -> actions(file));
            list.addView(row);
        }
    }

    private int backupCount(final File save) {
        final File[] copies = new File(backups, save.getName()).listFiles();
        return copies == null ? 0 : copies.length;
    }

    private void actions(final File save) {
        final List<String> options = new ArrayList<>(Arrays.asList("Back up", "Export", "Delete"));
        if (backupCount(save) > 0) {
            options.add(1, "Restore a backup");
        }
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(save.getName())
                .setItems(options.toArray(new String[0]), (dialog, which) -> {
                    switch (options.get(which)) {
                        case "Back up":
                            backup(save);
                            break;
                        case "Restore a backup":
                            restore(save);
                            break;
                        case "Export":
                            export(save);
                            break;
                        default:
                            confirmDelete(save);
                            break;
                    }
                })
                .show();
    }

    private void backup(final File save) {
        final File folder = new File(backups, save.getName());
        folder.mkdirs();
        final String stamp = new SimpleDateFormat("yyyyMMdd-HHmmss", Locale.US).format(new Date());
        final File copy = new File(folder, stamp);
        try {
            copy(save, copy);
            refresh();
            say("Backed up", save.getName() + " → " + copy.getAbsolutePath());
        } catch (IOException e) {
            say("Could not back up", String.valueOf(e));
        }
    }

    private void restore(final File save) {
        final File[] copies = new File(backups, save.getName()).listFiles();
        if (copies == null || copies.length == 0) {
            return;
        }
        Arrays.sort(copies, (a, b) -> Long.compare(b.lastModified(), a.lastModified()));
        final String[] names = new String[copies.length];
        for (int i = 0; i < copies.length; i++) {
            names[i] = new SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US).format(new Date(copies[i].lastModified()));
        }
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("Restore over " + save.getName() + "?")
                .setItems(names, (dialog, which) -> new AlertDialog.Builder(this,
                        android.R.style.Theme_DeviceDefault_Dialog_Alert)
                        .setTitle("Overwrite the current file?")
                        .setMessage(save.getName() + " will be replaced by the copy from " + names[which]
                                + ". The current one is kept as a backup first.")
                        .setPositiveButton("Restore", (d, w) -> {
                            try {
                                backup(save);
                                copy(copies[which], save);
                                refresh();
                                say("Restored", save.getName() + " from " + names[which]);
                            } catch (IOException e) {
                                say("Could not restore", String.valueOf(e));
                            }
                        })
                        .setNegativeButton("Cancel", null)
                        .show())
                .show();
    }

    private void confirmDelete(final File save) {
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("Delete " + save.getName() + "?")
                .setMessage("This removes the save and its backups from the phone. It cannot be undone.")
                .setPositiveButton("Delete", (dialog, which) -> {
                    deleteTree(new File(backups, save.getName()));
                    save.delete();
                    refresh();
                })
                .setNegativeButton("Keep", null)
                .show();
    }

    private void importSave() {
        final Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("*/*");
        try {
            startActivityForResult(intent, IMPORT);
        } catch (Exception e) {
            say("No file chooser", String.valueOf(e));
        }
    }

    private void export(final File save) {
        exporting = save;
        final Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("*/*");
        intent.putExtra(Intent.EXTRA_TITLE, save.getName());
        try {
            startActivityForResult(intent, EXPORT);
        } catch (Exception e) {
            say("No file chooser", String.valueOf(e));
        }
    }

    @Override
    protected void onActivityResult(final int request, final int result, final Intent data) {
        super.onActivityResult(request, result, data);
        if (result != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        final Uri uri = data.getData();
        if (request == IMPORT) {
            final String name = nameOf(uri);
            final File target = new File(saves, name);
            if (target.exists()) {
                new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                        .setTitle("Overwrite " + name + "?")
                        .setMessage("A save with that name is already there.")
                        .setPositiveButton("Overwrite", (dialog, which) -> copyIn(uri, target))
                        .setNegativeButton("Cancel", null)
                        .show();
            } else {
                copyIn(uri, target);
            }
        } else if (request == EXPORT && exporting != null) {
            copyOut(exporting, uri);
        }
    }

    private void copyIn(final Uri uri, final File target) {
        try (InputStream in = getContentResolver().openInputStream(uri);
                OutputStream out = new FileOutputStream(target)) {
            if (in == null) {
                throw new IOException("could not read the picked file");
            }
            final byte[] buffer = new byte[64 * 1024];
            int n;
            while ((n = in.read(buffer)) > 0) {
                out.write(buffer, 0, n);
            }
            refresh();
            say("Imported", target.getName() + " into " + saves.getAbsolutePath());
        } catch (IOException e) {
            say("Could not import", String.valueOf(e));
        }
    }

    private void copyOut(final File save, final Uri uri) {
        try (InputStream in = new FileInputStream(save);
                OutputStream out = getContentResolver().openOutputStream(uri)) {
            if (out == null) {
                throw new IOException("could not write the picked file");
            }
            final byte[] buffer = new byte[64 * 1024];
            int n;
            while ((n = in.read(buffer)) > 0) {
                out.write(buffer, 0, n);
            }
            say("Exported", save.getName());
        } catch (IOException e) {
            say("Could not export", String.valueOf(e));
        }
    }

    /** The picked file's own name, made safe for the phone's file system. */
    private String nameOf(final Uri uri) {
        String name = uri.getLastPathSegment();
        if (name == null) {
            name = "save-" + System.currentTimeMillis();
        }
        final int colon = name.lastIndexOf(':');
        if (colon >= 0) {
            name = name.substring(colon + 1);
        }
        name = name.replace('/', '_');
        return name.isEmpty() ? "save" : name;
    }

    private static void copy(final File from, final File to) throws IOException {
        try (InputStream in = new FileInputStream(from); OutputStream out = new FileOutputStream(to)) {
            final byte[] buffer = new byte[64 * 1024];
            int n;
            while ((n = in.read(buffer)) > 0) {
                out.write(buffer, 0, n);
            }
        }
    }

    private static void deleteTree(final File file) {
        final File[] children = file.listFiles();
        if (children != null) {
            for (final File child : children) {
                deleteTree(child);
            }
        }
        file.delete();
    }

    private void say(final String title, final String text) {
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(title)
                .setMessage(text)
                .setPositiveButton("OK", null)
                .show();
    }
}
