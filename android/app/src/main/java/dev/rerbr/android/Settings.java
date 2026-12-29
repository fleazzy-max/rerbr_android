package dev.rerbr.android;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/**
 * `settings.txt`, read and written the way the native side reads it: one `key = value` per line, everything else kept.
 *
 * The file is the contract between these screens and the game: a value written here is what the game applies at its
 * next start, and a value the game wrote is what these screens show. Nothing is kept in Android preferences, so the
 * file a player edits by hand is the whole truth.
 */
final class Settings {
    private Settings() {}

    static List<String> read(final File file) {
        final List<String> lines = new ArrayList<>();
        if (!file.isFile()) {
            return lines;
        }
        try {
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
        } catch (IOException e) {
            // An unreadable file is treated as empty: the defaults stand, and the next write replaces it.
        }
        return lines;
    }

    static String get(final File file, final String key, final String fallback) {
        for (final String line : read(file)) {
            final int equals = line.indexOf('=');
            if (equals > 0 && line.substring(0, equals).trim().equalsIgnoreCase(key)) {
                return line.substring(equals + 1).trim();
            }
        }
        return fallback;
    }

    static float number(final File file, final String key, final float fallback) {
        try {
            return Float.parseFloat(get(file, key, Float.toString(fallback)));
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    /** Whether `key` is explicitly off: `0`, `false`, `no` or `off`. A key that is not there is not off. */
    static boolean off(final File file, final String key) {
        final String value = get(file, key, "");
        return value.equalsIgnoreCase("off") || value.equals("0") || value.equalsIgnoreCase("false")
                || value.equalsIgnoreCase("no");
    }

    static void set(final File file, final String key, final String value) {
        set(file, java.util.Collections.singletonMap(key, value));
    }

    /** Writes every pair in one pass, so a screen that changes several values cannot leave the file half updated. */
    static void set(final File file, final Map<String, String> values) {
        final List<String> lines = read(file);
        if (lines.isEmpty()) {
            lines.add("# ReRBR settings. Uncomment a line, edit it, then restart the app.");
        }
        for (final Map.Entry<String, String> entry : values.entrySet()) {
            final String wanted = entry.getKey() + " = " + entry.getValue();
            boolean replaced = false;
            for (int i = 0; i < lines.size(); i++) {
                final int equals = lines.get(i).indexOf('=');
                if (equals > 0 && lines.get(i).substring(0, equals).trim().equalsIgnoreCase(entry.getKey())) {
                    lines.set(i, wanted);
                    replaced = true;
                    break;
                }
            }
            if (!replaced) {
                lines.add(wanted);
            }
        }
        final StringBuilder text = new StringBuilder();
        for (final String line : lines) {
            text.append(line).append('\n');
        }
        try (OutputStream out = new FileOutputStream(file)) {
            out.write(text.toString().getBytes("UTF-8"));
        } catch (IOException e) {
            // A file that cannot be written leaves the game on its defaults; the screen says so when it reads back.
        }
    }

    /** Removes `key`'s line, so the game's own default stands again. */
    static void remove(final File file, final String key) {
        final List<String> lines = read(file);
        final StringBuilder text = new StringBuilder();
        boolean removed = false;
        for (final String line : lines) {
            final int equals = line.indexOf('=');
            if (equals > 0 && line.substring(0, equals).trim().equalsIgnoreCase(key)) {
                removed = true;
                continue;
            }
            text.append(line).append('\n');
        }
        if (!removed) {
            return;
        }
        try (OutputStream out = new FileOutputStream(file)) {
            out.write(text.toString().getBytes("UTF-8"));
        } catch (IOException e) {
            // Nothing else to do: the old value stands.
        }
    }
}
