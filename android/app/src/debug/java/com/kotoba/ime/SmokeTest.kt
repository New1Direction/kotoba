package com.kotoba.ime

import android.Manifest
import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Debug
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Self-instrument the debug APK on a fresh emulator. No mic permission or network. */
class SmokeTest : Instrumentation() {
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        start()
    }

    override fun onStart() {
        val result = Bundle()
        try {
            val app = targetContext
            check(app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_DENIED)
            check(Engine.outputMode(app) == OutputMode.FORMAT)
            val intent = Intent(app, SetupActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            val setup = startActivitySync(intent)
            waitForIdleSync()
            runOnMainSync {
                val view = setup.layoutInflater.inflate(R.layout.ime, null)
                check(view.findViewById<android.view.View>(R.id.mic) != null)
                check(view.findViewById<android.view.View>(R.id.output_mode) != null)
            }
            val done = CountDownLatch(1)
            var outcome: Result<DeviceCheck.Result>? = null
            Engine.run {
                outcome = runCatching {
                    check(Engine.streaming && Engine.loadedThreads == 1 && Engine.loadedAccel == "cpu")
                    check(Engine.utterances.reserve())
                    try {
                        check(!KotobaNative.polishReady(Engine.handle))
                        DeviceCheck.run(Engine.handle, { app.assets.open(it).use { f -> f.readBytes() } },
                            rounds = 1, pss = { Debug.getPss().toInt() })
                    } finally {
                        Engine.utterances.release()
                    }
                }
                done.countDown()
            }
            check(done.await(150, TimeUnit.SECONDS))
            val metrics = checkNotNull(outcome).getOrThrow()
            result.putString("metrics", metrics.summary())
            check(metrics.words == 18 && metrics.errors == 0 && metrics.rawErrors == 0)
            check(!metrics.falseSpeech && metrics.partials > 0)
            runOnMainSync { setup.finish() }
            result.putString("result", "KOTOBA_PASS")
            finish(Activity.RESULT_OK, result)
        } catch (e: Throwable) {
            result.putString("failure", android.util.Log.getStackTraceString(e))
            finish(Activity.RESULT_CANCELED, result)
        }
    }
}
