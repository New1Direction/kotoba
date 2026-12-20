package com.kotoba.ime

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Setup: mic permission, model copy (assets -> filesDir), enable/select the
 * keyboard, model choice, and a scratch field to dictate into.
 *
 * Benchmark: `adb shell am start -n com.kotoba.ime/.SetupActivity --ez bench true
 * [--es threads 2,3,4] [--es models a,b]` replays every WAV in
 * getExternalFilesDir("bench") in real time and logs `BENCH` lines (tag "kotoba").
 */
class SetupActivity : Activity() {
    private lateinit var permRow: TextView
    private lateinit var modelRow: TextView
    private lateinit var imeRow: TextView
    private lateinit var log: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = (16 * resources.displayMetrics.density).toInt()
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
            setBackgroundColor(Color.parseColor("#111827"))
        }
        fun text(s: String, size: Float = 16f, color: Int = Color.WHITE) = TextView(this).apply {
            text = s; textSize = size; setTextColor(color); setPadding(0, pad / 2, 0, pad / 2)
        }.also { col.addView(it) }
        fun button(s: String, f: () -> Unit) = Button(this).apply {
            text = s; isAllCaps = false; setOnClickListener { f() }
        }.also { col.addView(it) }

        text("Kotoba", 28f, Color.parseColor("#F59E0B"))
        text("Offline voice keyboard. Speech stays on this tablet.", 15f, Color.parseColor("#9CA3AF"))
        permRow = text("")
        button("Grant microphone") { requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 1) }
        modelRow = text("")
        imeRow = text("")
        button("Enable Kotoba in keyboard settings") { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
        button("Switch keyboard…") { (getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker() }

        text("Model", 18f)
        val group = RadioGroup(this)
        Engine.MODELS.forEachIndexed { i, m ->
            group.addView(RadioButton(this).apply {
                id = 100 + i
                text = when (m) {
                    Engine.STREAMING -> "$m (live partials)"
                    else -> "$m (transcribe on release)"
                }
                setTextColor(Color.WHITE)
                isChecked = Engine.wantedModel(this@SetupActivity) == m
            })
        }
        group.setOnCheckedChangeListener { _, id ->
            Engine.setWantedModel(this, Engine.MODELS[id - 100])
            loadModel()
        }
        col.addView(group)

        col.addView(android.widget.CheckBox(this).apply {
            text = "Fix grammar & casing offline (Harper)"
            setTextColor(Color.WHITE)
            isChecked = Engine.polishEnabled(this@SetupActivity)
            setOnCheckedChangeListener { _, on -> Engine.setPolishEnabled(this@SetupActivity, on) }
        })

        fun toggle(label: String, on: Boolean, set: (Boolean) -> Unit) =
            col.addView(android.widget.CheckBox(this).apply {
                text = label
                setTextColor(Color.WHITE)
                isChecked = on
                setOnCheckedChangeListener { _, v -> set(v) }
            })
        toggle("Drop \"um\" and \"uh\"", Engine.fillersEnabled(this)) { Engine.setFillersEnabled(this, it) }
        toggle("Spoken commands: \"new line\", \"new paragraph\", \"scratch that\"",
            Engine.commandsEnabled(this)) { Engine.setCommandsEnabled(this, it) }
        toggle("No final period in search boxes and chat apps",
            Engine.fieldAware(this)) { Engine.setFieldAware(this, it) }

        text("Dictionary", 18f)
        text("One entry per line. \"black well => Blackwell\" replaces words. " +
            "A single line like \"Kotoba\" fixes spelling and capitals.", 13f, Color.parseColor("#9CA3AF"))
        val words = EditText(this).apply {
            setText(Engine.dictionaryText(this@SetupActivity))
            hint = "black well => Blackwell"
            setHintTextColor(Color.GRAY); setTextColor(Color.WHITE)
            typeface = android.graphics.Typeface.MONOSPACE
            // no autocorrect: these are the words a keyboard gets wrong
            inputType = android.text.InputType.TYPE_CLASS_TEXT or
                android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            minLines = 4; gravity = Gravity.TOP
        }
        col.addView(words)
        lateinit var wordsRow: TextView
        button("Save dictionary") {
            Engine.setDictionary(this, words.text.toString()) { n ->
                runOnUiThread {
                    wordsRow.text = when {
                        n < 0 -> "✗ Could not save the dictionary"
                        Engine.handle == 0L -> "✓ Saved. Applies when the model is loaded"
                        else -> "✓ Saved: $n entries in use"
                    }
                }
            }
        }
        wordsRow = text("", 13f, Color.parseColor("#9CA3AF"))

        text("Try it here:", 18f)
        col.addView(EditText(this).apply {
            hint = "Tap here, then hold the mic"
            setHintTextColor(Color.GRAY); setTextColor(Color.WHITE)
            minLines = 4; gravity = Gravity.TOP
        })
        log = text("", 13f, Color.parseColor("#9CA3AF"))
        setContentView(ScrollView(this).apply { addView(col) })

        if (intent.getBooleanExtra("bench", false)) bench() else loadModel()
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }

    override fun onRequestPermissionsResult(code: Int, perms: Array<out String>, res: IntArray) = refresh()

    private fun refresh() {
        val mic = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        permRow.text = if (mic) "✓ Microphone allowed" else "✗ Microphone not allowed"
        val imm = getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager
        val enabled = imm.enabledInputMethodList.any { it.packageName == packageName }
        val current = Settings.Secure.getString(contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD) ?: ""
        imeRow.text = when {
            current.startsWith(packageName) -> "✓ Kotoba is the current keyboard"
            enabled -> "• Kotoba enabled (not current)"
            else -> "✗ Kotoba keyboard not enabled"
        }
    }

    private fun loadModel() {
        modelRow.text = "… preparing ${Engine.wantedModel(this)}"
        Engine.load(this) { err ->
            runOnUiThread {
                modelRow.text = err?.let { "✗ $it" } ?: "✓ Model ready: ${Engine.loadedModel}"
            }
        }
    }

    // ---- on-device benchmark ------------------------------------------------

    private fun bench() {
        val dir = getExternalFilesDir("bench") ?: return
        val wavs = dir.listFiles { f -> f.name.endsWith(".wav") }?.sortedBy { it.name } ?: emptyList()
        val threadList = (intent.getStringExtra("threads") ?: "4").split(',').mapNotNull { it.trim().toIntOrNull() }
        val models = intent.getStringExtra("models")?.split(',') ?: Engine.MODELS
        val accels = (intent.getStringExtra("accels") ?: "cpu").split(',')
        fun line(s: String) { Log.i(Engine.TAG, "BENCH $s"); runOnUiThread { log.append(s + "\n") } }
        if (wavs.isEmpty()) { line("No WAV fixtures to benchmark"); return }
        line("${wavs.size} wavs, models=$models accels=$accels threads=$threadList")
        for (model in models) for (acc in accels) for (n in threadList) {
            Engine.load(this, model, n, acc) { err -> if (err != null) line("$model load error: $err") }
            Engine.run {
                val h = Engine.handle
                if (h == 0L || Engine.loadedModel != model) return@run
                Engine.utterances.setModel(h, Engine.streaming)
                // don't time recognition while Harper is still building
                if (Engine.polishEnabled(this)) {
                    val t = SystemClock.elapsedRealtime()
                    while (!KotobaNative.polishReady(h) && SystemClock.elapsedRealtime() - t < 30_000) SystemClock.sleep(100)
                    line("harper wait ${SystemClock.elapsedRealtime() - t}ms")
                }
                val lat = ArrayList<Long>()
                for (w in wavs) {
                    val pcm = readWav(w)
                    val audioMs = pcm.size * 1000L / Dictation.RATE
                    if (w == wavs.first()) runOnce(h, pcm) // warm-up
                    val r = runOnce(h, pcm)
                    val tp = SystemClock.elapsedRealtime()
                    val polished = KotobaNative.polish(h, r.text, "")
                    val polishMs = SystemClock.elapsedRealtime() - tp
                    lat += r.latencyMs + polishMs
                    line("$model $acc t=$n sample=${lat.size} audio=${audioMs}ms " +
                        "release_to_text=${r.latencyMs}ms polish=${polishMs}ms partials=${r.partials}")
                    // Show the opt-in local fixture result without logging its text.
                    runOnUiThread {
                        log.append("${w.name} text=\"$polished\"" +
                            (if (polished != r.text) " (raw \"${r.text}\")" else "") + "\n")
                    }
                }
                lat.sort()
                line("$model $acc t=$n SUMMARY median=${lat[lat.size / 2]}ms max=${lat.last()}ms")
            }
        }
        Engine.run { line("done") }
        Engine.load(this)
    }

    private class Run(val latencyMs: Long, val partials: Int, val text: String)

    /**
     * Replays [pcm] the way the IME sees it. Streaming: 100 ms chunks arrive on
     * the wall clock; when behind, chunks are coalesced and the partial decode
     * is skipped. Latency = finger-up (end of audio) -> final text.
     * Batch: the whole transcribe() runs after finger-up.
     */
    private fun runOnce(h: Long, pcm: FloatArray): Run {
        val chunkMs = Dictation.CHUNK * 1000L / Dictation.RATE
        if (!Engine.streaming) {
            val t = SystemClock.elapsedRealtime()
            val text = KotobaNative.transcribe(h, pcm)
            return Run(SystemClock.elapsedRealtime() - t, 0, text)
        }
        KotobaNative.streamBegin(h)
        val t0 = SystemClock.elapsedRealtime()
        val nChunks = (pcm.size + Dictation.CHUNK - 1) / Dictation.CHUNK
        var sent = 0
        var partials = 0
        while (sent < nChunks) {
            val now = SystemClock.elapsedRealtime()
            val due = minOf(nChunks, ((now - t0) / chunkMs).toInt() + 1) // chunks captured by now
            if (due <= sent) { SystemClock.sleep(t0 + sent * chunkMs + chunkMs - now); continue }
            val behind = due - sent > 1
            val from = sent * Dictation.CHUNK
            val to = minOf(pcm.size, due * Dictation.CHUNK)
            val p = KotobaNative.streamPush(h, pcm.copyOfRange(from, to), !behind)
            if (p != null && !KotobaNative.isError(p)) partials++
            sent = due
        }
        val release = t0 + nChunks * chunkMs
        val text = KotobaNative.streamEnd(h)
        return Run(SystemClock.elapsedRealtime() - maxOf(release, t0), partials, text)
    }

    /** Minimal PCM16 mono WAV reader (finds the "data" chunk). */
    private fun readWav(f: File): FloatArray {
        val b = ByteBuffer.wrap(f.readBytes()).order(ByteOrder.LITTLE_ENDIAN)
        var p = 12
        while (p + 8 <= b.limit()) {
            val id = String(ByteArray(4) { b.get(p + it) }, Charsets.US_ASCII)
            val len = b.getInt(p + 4)
            if (id == "data") {
                val n = minOf(len, b.limit() - p - 8) / 2
                return FloatArray(n) { b.getShort(p + 8 + it * 2) / 32768f }
            }
            p += 8 + len + (len and 1)
        }
        return FloatArray(0)
    }
}
