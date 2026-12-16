package dev.rerbr.android;

import android.app.NativeActivity;

/**
 * The system's NativeActivity, plus the one thing it cannot do: end the process with the activity.
 *
 * winit keeps one event loop per process and refuses a second one ("EventLoop can't be recreated"), so a process that
 * outlives its activity can never start the app again: that is the A04e's relaunch failure, where every launch after
 * the first logged the error and closed. Ending the process here means every launch starts a new one, and a new event
 * loop. Rotation does not come through here: the manifest handles it with configChanges.
 */
public class RerbrActivity extends NativeActivity {
    @Override
    protected void onDestroy() {
        super.onDestroy();
        System.exit(0);
    }
}
