// SPDX-License-Identifier: Zlib
package org.libsdl.app;

// SDL 3.4.14 can spend more than a second finishing a GPU frame on Android.
// Keep the native state alive until the worker reports completion. All
// transitions run on the UI thread. A worker only checks whether to start.
final class ActivityHandoff {
    private static volatile Thread closing;
    private static SDLActivity pending;

    private ActivityHandoff() {}

    static boolean defer(SDLActivity activity) {
        if (closing == null) {
            return false;
        }
        // Use SDL's existing inactive lifecycle while Android is displaying
        // a placeholder. Another configuration change can replace it too.
        pending = activity;
        SDLActivity.mBrokenLibraries = true;
        return true;
    }

    static void discard(SDLActivity activity) {
        if (activity == pending) {
            pending = null;
        }
    }

    static void shutdown() {
        Thread worker = SDLActivity.mSDLThread;
        if (worker == null) {
            SDLActivity.nativeQuit();
            return;
        }
        closing = worker;
        SDLActivity.nativeSendQuit();
    }

    static boolean shouldRun() {
        return Thread.currentThread() != closing;
    }

    static void completed(final SDLActivity owner) {
        final Thread worker = Thread.currentThread();
        owner.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                if (worker != SDLActivity.mSDLThread) {
                    return;
                }
                SDLActivity.mSDLThread = null;
                if (worker == closing) {
                    SDLActivity.nativeQuit();
                    closing = null;
                    SDLActivity next = pending;
                    pending = null;
                    if (next != null && !next.isFinishing() && !next.isDestroyed()) {
                        next.recreate();
                    }
                } else if (owner == SDLActivity.mSingleton && !owner.isChangingConfigurations()
                        && !owner.isFinishing() && !owner.isDestroyed()) {
                    SDLActivity.mSDLMainFinished = true;
                    owner.finish();
                }
            }
        });
    }
}
