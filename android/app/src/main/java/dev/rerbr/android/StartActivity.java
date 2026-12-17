package dev.rerbr.android;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.ProgressDialog;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.StatFs;
import android.provider.DocumentsContract;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * The start screen: Play, and the three menus, drawn by Android before the renderer or the game exists.
 *
 * It is a plain activity rather than anything the game draws, because it has to work when the game cannot: no GPU
 * device, no game files, nothing loaded. Play stays disabled until the native check says the files are there.
 *
 * Game Files installs a folder the player picks into {@code Android/media/dev.rerbr.android/rbr}, which the app reads
 * with no permission at all: the picker's grant covers reading the source, and the destination is the app's own media
 * folder, so nothing on this path asks for All files access.
 */
public class StartActivity extends Activity {
    /** The folder inside the app's media directory the game is installed into. */
    private static final String GAME = "rbr";
    private static final int PICK_TREE = 0x1001;

    private TextView status;
    private Button play;
    private volatile boolean cancelled;

    @Override
    protected void onCreate(final Bundle state) {
        super.onCreate(state);
        main();
    }

    /** The folder the game is installed into and read from. */
    private File gameFolder() {
        final File[] media = getExternalMediaDirs();
        final File base = media.length > 0 && media[0] != null ? media[0] : new File(getFilesDir(), "media");
        return new File(base, GAME);
    }

    /** The settings file the game reads, beside the folder. */
    private File settingsFile() {
        return new File(gameFolder().getParentFile(), "settings.txt");
    }

    // ---- the screens -------------------------------------------------------------------------------------------

    private void main() {
        final Screen screen = screen();
        final LinearLayout column = screen.column;
        column.addView(title("ReRBR"));
        column.addView(small("version " + version()));
        status = small("");
        column.addView(status);
        play = button("Play", view -> startActivity(new Intent(this, RerbrActivity.class)));
        column.addView(play);
        column.addView(button("Game Files", view -> gameFiles()));
        column.addView(disabled("Controls — next build"));
        column.addView(disabled("Saves — next build"));
        column.addView(button("Close", view -> finish()));
        setContentView(screen.outer);
        refresh();
    }

    private void gameFiles() {
        final Screen screen = screen();
        final LinearLayout column = screen.column;
        column.addView(title("Game Files"));
        column.addView(small("Installed in:\n" + gameFolder().getAbsolutePath()));
        final TextView report = small("");
        column.addView(report);
        column.addView(button("Choose folder and install", view -> chooseSource()));
        column.addView(button("Check again", view -> report.setText(detail(check()))));
        column.addView(button("Delete and reinstall", view -> confirmDelete()));
        column.addView(small(
                "Disc image (RBR.iso): not implemented yet. The game on the disc is inside InstallShield cabinets, "
                        + "and the desktop launcher's importer is not in the app. Use an installed folder for now."));
        column.addView(small(
                "Installing copies the folder you pick, so no storage permission is needed for it. A folder left in "
                        + "place elsewhere is read with All files access, which the game asks for when it needs it."));
        column.addView(button("Back", view -> main()));
        setContentView(screen.outer);
        report.setText(detail(check()));
    }

    // ---- the check ---------------------------------------------------------------------------------------------

    /** `ok` or `missing`, the detail, and the folder. */
    private String[] check() {
        try {
            final String answer = Native.checkGame(gameFolder().getAbsolutePath());
            return answer == null ? new String[] {"missing", "the native check did not answer"} : answer.split("\n", 3);
        } catch (Throwable e) {
            return new String[] {"missing", "the native check failed: " + e};
        }
    }

    private static boolean ready(final String[] check) {
        return check.length > 0 && "ok".equals(check[0]);
    }

    private static String detail(final String[] check) {
        return check.length > 1 ? check[1] : "";
    }

    /** Enables Play only when the files pass, and says what is wrong when they do not. */
    private void refresh() {
        final String[] check = check();
        final boolean ok = ready(check);
        if (play != null) {
            play.setEnabled(ok);
        }
        if (status != null) {
            status.setText(ok
                    ? "Game files: " + detail(check)
                    : "Game files: " + detail(check)
                            + "\n\nUse Game Files to install them. Play stays off until they pass the check.");
        }
    }

    // ---- installing --------------------------------------------------------------------------------------------

    private void chooseSource() {
        final Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
        try {
            startActivityForResult(intent, PICK_TREE);
        } catch (Exception e) {
            say("No folder chooser", "This phone has no app that can pick a folder.\n\n" + e);
        }
    }

    @Override
    protected void onActivityResult(final int request, final int result, final Intent data) {
        super.onActivityResult(request, result, data);
        if (request == PICK_TREE && result == RESULT_OK && data != null && data.getData() != null) {
            install(data.getData());
        }
    }

    /** Copies the picked tree into the app's folder, saying how much, how far, and how much room is left. */
    private void install(final Uri tree) {
        final File target = gameFolder();
        final String gameRoot = findGameRoot(tree, DocumentsContract.getTreeDocumentId(tree));
        if (gameRoot == null) {
            say("Not the game folder",
                    "The folder you picked has no Cars and Maps in it, nor in a folder directly inside it.\n\n"
                            + "Pick the installed game's own folder — the one holding Cars, Maps and misc.rbz.");
            return;
        }
        final long total = size(tree, gameRoot);
        final long free = freeBytes(target.getParentFile());
        if (total > free) {
            say("Not enough room", String.format(Locale.US,
                    "The folder is %.0f MB and the phone has %.0f MB free.\n\nFree some space, then try again.",
                    total / 1048576.0, free / 1048576.0));
            return;
        }
        final ProgressDialog progress = new ProgressDialog(this);
        progress.setTitle("Installing");
        progress.setMessage("Preparing…");
        progress.setProgressStyle(ProgressDialog.STYLE_HORIZONTAL);
        progress.setMax(1000);
        progress.setCancelable(false);
        progress.setButton(ProgressDialog.BUTTON_NEGATIVE, "Cancel", (dialog, which) -> cancelled = true);
        progress.show();
        cancelled = false;
        new Thread(() -> {
            String failure = null;
            try {
                deleteTree(target);
                if (!target.isDirectory() && !target.mkdirs()) {
                    throw new IOException("could not make " + target);
                }
                copy(tree, gameRoot, target, total, new long[] {0}, progress);
            } catch (Cancelled e) {
                failure = "cancelled";
            } catch (Exception e) {
                failure = String.valueOf(e);
            }
            final String outcome = failure;
            runOnUiThread(() -> {
                progress.dismiss();
                refresh();
                if (outcome == null) {
                    saveGame();
                    final String[] check = check();
                    say(ready(check) ? "Installed" : "Installed, but the check fails",
                            ready(check) ? detail(check)
                                    : detail(check) + "\n\nThat usually means the folder picked was not the game's.");
                } else if ("cancelled".equals(outcome)) {
                    say("Cancelled", "Nothing was kept. Install again when you are ready.");
                } else {
                    say("Install failed", outcome);
                }
            });
        }).start();
    }

    private void confirmDelete() {
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("Delete the installed files?")
                .setMessage("This removes " + gameFolder().getAbsolutePath() + " from the phone.\n\nThe folder you "
                        + "picked from is not touched. You can install again afterwards.")
                .setPositiveButton("Delete", (dialog, which) -> {
                    deleteTree(gameFolder());
                    refresh();
                })
                .setNegativeButton("Keep", null)
                .show();
    }

    /** Writes `game = <folder>` into `settings.txt`, keeping every other line. */
    private void saveGame() {
        try {
            final List<String> lines = new ArrayList<>();
            final File file = settingsFile();
            if (file.isFile()) {
                lines.addAll(readLines(file));
            } else {
                lines.add("# ReRBR settings. Uncomment a line, edit it, then restart the app.");
            }
            final String wanted = "game = " + gameFolder().getAbsolutePath();
            boolean replaced = false;
            for (int i = 0; i < lines.size(); i++) {
                final int equals = lines.get(i).indexOf('=');
                if (equals > 0 && lines.get(i).substring(0, equals).trim().equalsIgnoreCase("game")) {
                    lines.set(i, wanted);
                    replaced = true;
                    break;
                }
            }
            if (!replaced) {
                lines.add(wanted);
            }
            final StringBuilder text = new StringBuilder();
            for (final String line : lines) {
                text.append(line).append('\n');
            }
            try (OutputStream out = new FileOutputStream(file)) {
                out.write(text.toString().getBytes("UTF-8"));
            }
        } catch (Exception e) {
            say("Could not save the setting", String.valueOf(e));
        }
    }

    private static List<String> readLines(final File file) throws IOException {
        final List<String> lines = new ArrayList<>();
        final StringBuilder text = new StringBuilder();
        try (InputStream in = new FileInputStream(file)) {
            final byte[] buffer = new byte[8192];
            int n;
            while ((n = in.read(buffer)) > 0) {
                text.append(new String(buffer, 0, n, "UTF-8"));
            }
        }
        for (final String line : text.toString().split("\n", -1)) {
            final String trimmed = line.endsWith("\r") ? line.substring(0, line.length() - 1) : line;
            if (!trimmed.isEmpty()) {
                lines.add(trimmed);
            }
        }
        return lines;
    }

    // ---- the picked tree ---------------------------------------------------------------------------------------

    private static final String[] COLUMNS = {
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
        DocumentsContract.Document.COLUMN_SIZE,
    };

    /** One entry of the picked tree. */
    private static final class Entry {
        String id;
        String name;
        String mime;
        long size;
    }

    private List<Entry> children(final Uri tree, final String parent) {
        final List<Entry> entries = new ArrayList<>();
        final Uri uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent);
        try (Cursor cursor = getContentResolver().query(uri, COLUMNS, null, null, null)) {
            while (cursor != null && cursor.moveToNext()) {
                final Entry entry = new Entry();
                entry.id = cursor.getString(0);
                entry.name = cursor.getString(1);
                entry.mime = cursor.getString(2);
                entry.size = cursor.isNull(3) ? 0 : cursor.getLong(3);
                entries.add(entry);
            }
        } catch (Exception e) {
            // An unreadable folder reads as empty, and the check afterwards says the install is not the game.
        }
        return entries;
    }

    private static boolean isFolder(final Entry entry) {
        return DocumentsContract.Document.MIME_TYPE_DIR.equals(entry.mime);
    }

    /** The picked folder if it is the game's root, else the folder inside it that is; null when neither is. */
    private String findGameRoot(final Uri tree, final String root) {
        if (looksLikeGame(tree, root)) {
            return root;
        }
        for (final Entry entry : children(tree, root)) {
            if (isFolder(entry) && looksLikeGame(tree, entry.id)) {
                return entry.id;
            }
        }
        return null;
    }

    private boolean looksLikeGame(final Uri tree, final String id) {
        boolean cars = false;
        boolean maps = false;
        for (final Entry entry : children(tree, id)) {
            if (!isFolder(entry)) {
                continue;
            }
            if ("cars".equalsIgnoreCase(entry.name)) {
                cars = true;
            } else if ("maps".equalsIgnoreCase(entry.name)) {
                maps = true;
            }
        }
        return cars && maps;
    }

    private long size(final Uri tree, final String id) {
        long total = 0;
        for (final Entry entry : children(tree, id)) {
            total += isFolder(entry) ? size(tree, entry.id) : entry.size;
        }
        return total;
    }

    private void copy(final Uri tree, final String id, final File dir, final long total, final long[] copied,
            final ProgressDialog progress) throws IOException {
        for (final Entry entry : children(tree, id)) {
            if (cancelled) {
                throw new Cancelled();
            }
            final File target = new File(dir, safe(entry.name));
            if (isFolder(entry)) {
                target.mkdirs();
                copy(tree, entry.id, target, total, copied, progress);
                continue;
            }
            final Uri uri = DocumentsContract.buildDocumentUriUsingTree(tree, entry.id);
            try (InputStream in = getContentResolver().openInputStream(uri);
                    OutputStream out = new FileOutputStream(target)) {
                if (in == null) {
                    throw new IOException("could not read " + entry.name);
                }
                final byte[] buffer = new byte[256 * 1024];
                int n;
                while ((n = in.read(buffer)) > 0) {
                    if (cancelled) {
                        throw new Cancelled();
                    }
                    out.write(buffer, 0, n);
                    copied[0] += n;
                    if (total > 0) {
                        final int perMille = (int) Math.min(1000, copied[0] * 1000 / total);
                        runOnUiThread(() -> {
                            progress.setProgress(perMille);
                            progress.setMessage(String.format(Locale.US, "%.1f of %.1f MB",
                                    copied[0] / 1048576.0, total / 1048576.0));
                        });
                    }
                }
            }
        }
    }

    /** A name a file system can hold: the picker's names are the disc's, which may hold what Linux will not. */
    private static String safe(final String name) {
        final String trimmed = name == null ? "" : name.replace('/', '_').replace('\0', '_');
        return trimmed.isEmpty() ? "unnamed" : trimmed;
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

    private static long freeBytes(final File folder) {
        try {
            return new StatFs(folder.getAbsolutePath()).getAvailableBytes();
        } catch (Exception e) {
            return 0;
        }
    }

    /** Thrown when the player taps Cancel; nothing is kept. */
    private static final class Cancelled extends IOException {
        Cancelled() {
            super("cancelled");
        }
    }

    private String version() {
        try {
            final String version = Native.version();
            return version == null ? "unknown" : version;
        } catch (Throwable e) {
            return "unknown";
        }
    }

    // ---- small widgets -----------------------------------------------------------------------------------------

    /** A screen: the column the widgets go in, and the scrolling layout that shows it. */
    private static final class Screen {
        final LinearLayout outer;
        final LinearLayout column;

        Screen(final LinearLayout outer, final LinearLayout column) {
            this.outer = outer;
            this.column = column;
        }
    }

    private Screen screen() {
        final LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setPadding(48, 32, 48, 32);
        final ScrollView scroll = new ScrollView(this);
        scroll.addView(column);
        final LinearLayout outer = new LinearLayout(this);
        outer.setOrientation(LinearLayout.VERTICAL);
        outer.addView(scroll, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        return new Screen(outer, column);
    }

    private TextView title(final String text) {
        final TextView view = new TextView(this);
        view.setText(text);
        view.setTextSize(32f);
        view.setPadding(0, 0, 0, 16);
        return view;
    }

    private TextView small(final String text) {
        final TextView view = new TextView(this);
        view.setText(text);
        view.setTextSize(16f);
        view.setPadding(0, 8, 0, 16);
        return view;
    }

    private Button button(final String text, final View.OnClickListener click) {
        final Button button = new Button(this);
        button.setText(text);
        button.setAllCaps(false);
        button.setOnClickListener(click);
        final LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        params.gravity = Gravity.START;
        params.setMargins(0, 8, 0, 8);
        button.setLayoutParams(params);
        return button;
    }

    /** A button that says what it does not do yet, rather than pretending. */
    private Button disabled(final String text) {
        final Button button = button(text, null);
        button.setEnabled(false);
        return button;
    }

    private void say(final String title, final String text) {
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(title)
                .setMessage(text)
                .setPositiveButton("OK", null)
                .show();
    }
}
