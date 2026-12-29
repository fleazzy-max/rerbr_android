#!/bin/sh
# The emulator check as one script. The action runs each line of an inline `script:` in its own shell, so a block that
# spans lines — an `if` with its `fi` three lines down — is a syntax error there and killed the job with exit 2.
set -u

apk=apk/app-debug.apk
if [ ! -f "$apk" ]; then
    echo "::error::no APK to install"
    exit 1
fi

# The launcher refuses to start the game without a game folder, and the emulator has none: the last failure was
# "Game files not ready: missing misc.rbz, audio.dat, …" — the job was asking the emulator to run a game whose files
# were never there. These are **stubs**, a few bytes each, made here on the runner: no game data is in the repository
# and none is downloaded. They satisfy the readiness check so the renderer comes up and draws its own test scene.
install=/sdcard/Android/media/dev.rerbr.android/rbr
# The emulator's storage daemon can still be coming up when this runs, and a push then fails with "Operation not
# permitted" — which is how this job failed once after passing. Wait for the media tree, then retry each push.
tries=0
while ! adb shell "test -d /sdcard/Android/media" 2>/dev/null; do
    tries=$((tries + 1))
    [ "$tries" -gt 30 ] && echo "::error title=No media tree::/sdcard/Android/media never appeared" && exit 1
    sleep 2
done
push() {
    tries=0
    while ! adb push "$1" "$2" > /dev/null 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -gt 5 ]; then
            echo "::error title=Push failed::could not put $1 at $2"
            return 1
        fi
        sleep 2
    done
}
adb shell mkdir -p "$install/Cars" "$install/Maps" || exit 1
python3 - <<'STUB'
import zipfile
with zipfile.ZipFile("misc.rbz", "w") as archive:
    archive.writestr("stub.txt", b"stub")
with zipfile.ZipFile("physics.rbz", "w") as archive:
    archive.writestr("Physics/physics.lsp", b"stub")
open("audio.dat", "wb").write(b"stub")
open("Cars.ini", "w").write("[Cars]\n")
open("Tracks.ini", "w").write("[Tracks]\n")
STUB
for file in misc.rbz physics.rbz audio.dat; do
    push "$file" "$install/$file" || exit 1
done
push Cars.ini "$install/Cars/Cars.ini" || exit 1
push Tracks.ini "$install/Maps/Tracks.ini" || exit 1
echo "stub game folder in place"

if ! adb install -r "$apk"; then
    echo "::error::the APK would not install"
    exit 1
fi

adb logcat -c
adb shell am start -W -n dev.rerbr.android/.StartActivity
sleep 5

# The game activity is not exported, so the launcher's Start button is the only way in: tap it where the UI says it is.
point=""
if adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 && adb pull /sdcard/ui.xml ui.xml >/dev/null 2>&1; then
    point=$(tr '>' '\n' < ui.xml | grep 'text="Start game"' \
        | sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | head -1)
fi
echo "start button bounds: $point"

# What a player does to get into the game: the launcher, then Start game. The game activity is not exported, so every
# start after the first has to go through it.
start_game() {
    adb shell am start -W -n dev.rerbr.android/.StartActivity || true
    sleep 4
    if [ -n "$point" ]; then
        set -- $point
        adb shell input tap $((($1 + $3) / 2)) $((($2 + $4) / 2))
    fi
}
grep -q "Game files not ready" ui.xml && echo "::warning title=Stub install rejected::the launcher still says the game files are missing"

if [ -n "$point" ]; then
    # shellcheck disable=SC2086 # the four numbers are the point of the split
    set -- $point
    adb shell input tap $(( ($1 + $3) / 2 )) $(( ($2 + $4) / 2 ))
    echo "tapped Start game"
else
    echo "::warning title=Start game not found::the launcher offered no Start game button, so the game itself was not started"
fi

sleep 25
# A thumb held on the throttle: the touch path is what turns a press into a control, and the app logs the control it
# set. The swipe holds the touch through the screenshot, which is taken while it is down.
adb shell input swipe 496 240 496 240 4000 &
sleep 2
adb logcat -d > logcat.txt
adb exec-out screencap -p > screen.png || true
echo "== our lines"
grep -E "ReRBR|physics:|scene:|stage" logcat.txt | tail -30 || true

# A Rust panic prints `thread '…' panicked at …`; the runtime prints `FATAL EXCEPTION` and its `AndroidRuntime`
# frame. Matching only the app's own crash hook missed both, and the job then said "nothing ran" instead of what
# happened — which is the one thing this job exists to say.
if grep -qE "panicked at|FATAL EXCEPTION|AndroidRuntime: (FATAL|java\.lang|Process: )" logcat.txt; then
    echo "::error title=Crash::the app crashed; the lines are below"
    grep -E -B 2 -A 14 "panicked at|FATAL EXCEPTION|AndroidRuntime" logcat.txt | head -80
    exit 1
fi

if ! grep -qE "scene:|physics:" logcat.txt; then
    echo "::error title=Nothing ran::the game logged neither a scene line nor a physics line"
    echo "== the app's own lines"
    grep -E "ReRBR|dev\.rerbr\.android" logcat.txt | tail -40 || echo "(none)"
    exit 1
fi

echo "no crash, and the game is running"

# The controls are drawn and the touch path reaches them: a held thumb on the throttle box sets the throttle.
if ! grep -q "throttle 1.00" logcat.txt; then
    echo "::error title=No touch::a held thumb on the throttle did not reach the controls"
    grep -E "ReRBR.*touch: " logcat.txt | tail -5 || echo "(none)"
    exit 1
fi
echo "a held thumb reached the throttle"

# The present mode has to be shown to work without a phone in hand: the first run logs the mode it chose and the modes
# the surface offers, the second asks for immediate and must log that it got it.
# The present mode has to be shown to work without a phone in hand: the first run logs the mode it chose and the modes
# the surface offers, the second asks for immediate and must log that it got it. `ReRBR` is in the pattern because
# "present wait" in the fps line is not the present line.
if ! grep -q "ReRBR.*present: " logcat.txt; then
    echo "::error title=No present line::the app did not log its present mode"
    grep -E "ReRBR" logcat.txt | tail -20 || echo "(none)"
    exit 1
fi
grep -E "ReRBR.*(present: |fps: )" logcat.txt | tail -4 || true

# The settings file is beside the game folder, not inside it: `paths::settings_file` is
# Android/media/dev.rerbr.android/settings.txt, and the game folder is its `rbr`.
printf 'present = immediate\n' > settings.txt
push settings.txt "$(dirname "$install")/settings.txt" || exit 1
adb shell am force-stop dev.rerbr.android
sleep 3
adb logcat -c
start_game
# The emulator is slow and `am start -W` has been seen to take longer than a fixed sleep: poll for the line instead,
# and say what the app did log if it never comes.
taken=no
for _ in $(seq 1 20); do
    sleep 3
    adb logcat -d > logcat-immediate.txt
    if grep -q "ReRBR.*present: " logcat-immediate.txt; then
        taken=yes
        break
    fi
done
if [ "$taken" = no ]; then
    echo "::error title=No second start::the app did not log a present mode after the restart"
    grep -E "ReRBR" logcat-immediate.txt | tail -20 || echo "(none)"
    exit 1
fi
# The setting has to be read and honoured as far as the surface allows: the emulator's surface offers Fifo alone, so
# "Immediate is not offered, using Fifo" is a pass here, and only a missing line is a failure.
if ! grep -qE "ReRBR.*present: (Immediate of|Immediate is not offered)" logcat-immediate.txt; then
    echo "::error title=Immediate not read::present = immediate did not reach the surface layer"
    grep -E "ReRBR.*present: " logcat-immediate.txt | tail -4
    exit 1
fi
echo "present = immediate was read and answered"
grep -E "ReRBR.*present: " logcat-immediate.txt | tail -2

# Import from phone storage. The picker (Picker.java) writes the chosen folder's path into picked_folder.txt in the
# app's own folder; the native side reads it on the next resume, checks it, and remembers it in settings.txt. That is
# what is exercised here, with a folder outside the app's own, in a place a file manager can reach — the same route the
# owner's phone takes, minus the tap on the system chooser, which no test can drive.
# A folder outside the app's own needs the all-files access the picker asks for; on a phone that is a system dialog,
# here it is the appop behind it.
adb shell appops set dev.rerbr.android MANAGE_EXTERNAL_STORAGE allow || true
picked=/sdcard/Games/RBR
adb shell mkdir -p "$picked/Cars" "$picked/Maps"
push Cars.ini "$picked/Cars/Cars.ini" || exit 1
push Tracks.ini "$picked/Maps/Tracks.ini" || exit 1
# `game::check` asks for the two archives as well, and for NGP's physics: one byte each is all it looks for, and the
# point of this run is the folder being taken, not the files being readable.
: > empty.bin
for file in misc.rbz audio.dat physics.rbz; do
    push empty.bin "$picked/$file" || exit 1
done
# `files/` is the app's own folder; it exists once the app has written something there, so it is made first, and the
# path is absolute because `run-as` does not promise a working directory.
adb shell run-as dev.rerbr.android mkdir -p /data/data/dev.rerbr.android/files || exit 1
adb shell "run-as dev.rerbr.android sh -c 'echo $picked > /data/data/dev.rerbr.android/files/picked_folder.txt'" \
    || exit 1
adb shell am force-stop dev.rerbr.android
sleep 3
adb logcat -c
start_game
picked_seen=no
for _ in $(seq 1 20); do
    sleep 3
    adb logcat -d > logcat-picked.txt
    if grep -qE "ReRBR.*game lists: [0-9]+ cars, [0-9]+ stages" logcat-picked.txt; then
        picked_seen=yes
        break
    fi
done
if [ "$picked_seen" = no ]; then
    echo "::error title=No lists after the pick::the game never read a game folder after the folder was chosen"
    grep -E "ReRBR" logcat-picked.txt | tail -20 || echo "(none)"
    exit 1
fi
grep -E "ReRBR.*(picker: |settings: game|game lists: )" logcat-picked.txt | tail -6 || true
if ! grep -q "ReRBR.*picker: $picked" logcat-picked.txt; then
    echo "::error title=Pick not read::picked_folder.txt was not taken as the game folder"
    exit 1
fi
if ! grep -qE "ReRBR.*game lists: [0-9]+ cars, [0-9]+ stages" logcat-picked.txt; then
    echo "::error title=Pick not readable::the folder was named but its lists were not read"
    grep -E "ReRBR.*(game lists|game files)" logcat-picked.txt | tail -4
    exit 1
fi
if ! grep -q "ReRBR.*settings: game = $picked" logcat-picked.txt; then
    echo "::error title=Pick not remembered::the chosen folder did not reach settings.txt"
    exit 1
fi
echo "the chosen folder was read, checked and remembered"
grep -E "ReRBR.*(present: |fps: )" logcat-immediate.txt | tail -6 || true
