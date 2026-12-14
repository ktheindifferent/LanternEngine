// SPDX-License-Identifier: Zlib
package org.libsdl.app;

// Host-only stand-in. Run callbacks on demand so destruction and an
// arbitrary number of replacement activities can precede completion.
class SDLActivity {
    static Thread mSDLThread;
    static SDLActivity mSingleton;
    static boolean mSDLMainFinished, mBrokenLibraries;
    static int sent, quit;
    static void nativeSendQuit() { sent++; }
    static void nativeQuit() { quit++; }

    boolean destroyed, finishing, changing;
    int restarts, finishes;
    Runnable queued;
    void runOnUiThread(Runnable work) { queued = work; }
    boolean isChangingConfigurations() { return changing; }
    boolean isDestroyed() { return destroyed; }
    boolean isFinishing() { return finishing; }
    void finish() { finishes++; }
    void recreate() { restarts++; }
}

public final class ActivityHandoffTest {
    private static SDLActivity launch() {
        SDLActivity owner = new SDLActivity();
        assert !ActivityHandoff.defer(owner);
        SDLActivity.mSingleton = owner;
        SDLActivity.mBrokenLibraries = false;
        SDLActivity.mSDLMainFinished = false;
        SDLActivity.mSDLThread = new Thread(() -> {
            if (ActivityHandoff.shouldRun()) runs++;
            ActivityHandoff.completed(owner);
        });
        return owner;
    }

    private static int runs;
    private static void stopWorker() throws InterruptedException {
        SDLActivity.mSDLThread.start();
        SDLActivity.mSDLThread.join();
    }

    public static void main(String[] args) throws Exception {
        if (!ActivityHandoffTest.class.desiredAssertionStatus()) {
            throw new IllegalStateException("Run the test with java -ea");
        }
        SDLActivity first = launch();
        stopWorker();
        first.changing = true;
        ActivityHandoff.shutdown();
        first.destroyed = true;
        SDLActivity second = new SDLActivity();
        SDLActivity third = new SDLActivity();
        assert ActivityHandoff.defer(second);
        assert ActivityHandoff.defer(third);
        ActivityHandoff.discard(second);
        assert SDLActivity.mBrokenLibraries;
        assert SDLActivity.sent == 1 && SDLActivity.quit == 0;
        assert third.restarts == 0;
        first.queued.run();
        assert first.finishes == 0 && second.restarts == 0 && third.restarts == 1;
        assert SDLActivity.quit == 1 && SDLActivity.mSDLThread == null;

        // A configuration change can also race thread startup.
        SDLActivity fourth = launch();
        Thread current = SDLActivity.mSDLThread;
        first.queued.run();
        assert SDLActivity.mSDLThread == current && SDLActivity.quit == 1;
        ActivityHandoff.shutdown();
        SDLActivity closing = new SDLActivity();
        assert ActivityHandoff.defer(closing);
        ActivityHandoff.discard(closing);
        stopWorker();
        fourth.queued.run();
        assert runs == 1 && closing.restarts == 0;
        assert SDLActivity.sent == 2 && SDLActivity.quit == 2;

        SDLActivity last = launch();
        stopWorker();
        last.queued.run();
        last.queued.run();
        assert last.finishes == 1 && SDLActivity.mSDLMainFinished;
        assert SDLActivity.mSDLThread == null && runs == 2;
        ActivityHandoff.shutdown();
        assert SDLActivity.sent == 2 && SDLActivity.quit == 3;
        System.out.println("Activity replacement, discarded start and normal shutdown passed");
    }
}
