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
    adb push "$file" "$install/$file" > /dev/null || exit 1
done
adb push Cars.ini "$install/Cars/Cars.ini" > /dev/null || exit 1
adb push Tracks.ini "$install/Maps/Tracks.ini" > /dev/null || exit 1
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
