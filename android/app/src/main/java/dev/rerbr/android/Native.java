package dev.rerbr.android;

/**
 * The native library, and the two questions the start screen asks it.
 *
 * The start screen runs before any window, GPU or event loop exists, so it cannot use anything the game activity sets
 * up. These are plain functions: the folder is checked, the answer is a string.
 */
public final class Native {
    static {
        System.loadLibrary("rbr_android");
    }

    private Native() {}

    /** `ok` or `missing`, the detail, and the folder, one per line. */
    public static native String checkGame(String folder);

    /** The version the app was built as. */
    public static native String version();
}
