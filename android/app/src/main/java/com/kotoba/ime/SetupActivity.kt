package com.kotoba.ime

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.text.InputType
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
    private lateinit var runCheck: Button
    private lateinit var baseline: android.widget.CheckBox
    private var checkToken: java.util.concurrent.atomic.AtomicBoolean? = null
    private var lastReport = ""
    private lateinit var grant: Button
    private lateinit var enable: Button
    private lateinit var choose: Button
    private lateinit var retry: Button
    private var blocked = false
    private lateinit var words: EditText
    private lateinit var wordsRow: TextView
    private companion object {
        const val OPEN_WORDS = 10
        const val SAVE_WORDS = 11
    }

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

        val accent = Color.parseColor("#FBBF24")
        val muted = Color.parseColor("#CBD5E1")
        text(getString(R.string.app_name), 30f, accent)
        text("English dictation · Offline · v${BuildConfig.VERSION_NAME}", 15f, muted)
        text("Speech stays on this device. The app you dictate into receives the text.", 15f, muted)
        modelRow = text("Preparing speech recognition…")
        retry = button("Retry speech setup") { loadModel() }
        retry.visibility = View.GONE
        permRow = text("")
        grant = button("Allow microphone") {
            if (blocked) {
                startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
            } else requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 1)
        }
        imeRow = text("")
        enable = button("Enable in Android settings") { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
        choose = button("Choose voice keyboard") {
            (getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker()
        }
        text("Try it here", 20f, accent)
        text("Hold the mic or switch to Tap mode. Turn on Review to compare the original and cleaned text before inserting.", 15f, muted)
        col.addView(EditText(this).apply {
            hint = "Tap here, then use the mic"
            setHintTextColor(muted)
            setTextColor(Color.WHITE)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            minLines = 3
            gravity = Gravity.TOP
            isSaveEnabled = false
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
        })
        text("Output style", 20f, accent)
        text("Tap the style on the keyboard to switch. Format applies your dictionary and commands. Original keeps the recognizer’s words, including commands. Polish offers changes for review and uses more memory.", 15f, muted)
        text("Voice commands", 20f, accent)
        text("Pause on each side of a command. Try “New bullet. Buy milk. New bullet. Call Sam.”", 15f, muted)
        text("Say “insert” followed by comma, period, question mark, exclamation mark, colon or semicolon. Say “scratch that” to take back the last sentence.", 15f, muted)
        text("Recognition", 20f, accent)
        val group = RadioGroup(this)
        Engine.MODELS.forEachIndexed { i, m ->
            group.addView(RadioButton(this).apply {
                id = 100 + i
                text = when (m) {
                    Engine.STREAMING -> "Live preview while speaking"
                    else -> "Transcribe after I finish"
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

        text("Polish options", 18f)
        col.addView(android.widget.CheckBox(this).apply {
            setText(R.string.grammar)
            setTextColor(Color.WHITE)
            isChecked = Engine.grammarEnabled(this@SetupActivity)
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
        text("Format and Polish", 18f)
        toggle("Spoken commands, punctuation and lists",
            Engine.commandsEnabled(this)) { Engine.setCommandsEnabled(this, it) }
        toggle("No final period in search boxes and chat apps",
            Engine.fieldAware(this)) { Engine.setFieldAware(this, it) }

        text("Personal dictionary", 20f, accent)
        text("One entry per line. \"black well => Blackwell\" replaces words. " +
            "A single line like \"Kotoba\" fixes spelling and capitals.", 13f, Color.parseColor("#9CA3AF"))
        words = EditText(this).apply {
            setText(Engine.dictionaryText(this@SetupActivity))
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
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
        button("Save dictionary") {
            val value = words.text.toString()
            try {
                WordList.validate(value)
            } catch (e: IllegalArgumentException) {
                wordsRow.text = e.message
                return@button
            }
            Engine.setDictionary(this, value) { n ->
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

        text("Import previews a local text file before saving. Export copies your saved words as plain text to the location you choose.", 14f, muted)
        button("Import dictionary…") { chooseFile(OPEN_WORDS) }
        button("Export saved dictionary…") {
            if (Engine.dictionaryText(this).isBlank()) wordsRow.text = "Save some words first."
            else chooseFile(SAVE_WORDS)
        }
        text("Privacy", 20f, accent)
        text("No internet permission. Reviews are temporary. The dictionary stays in private app storage. To switch back, tap the keyboard icon beside the mic.", 15f, muted)
        button("Open Android keyboard settings") { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
        text("Tablet check", 20f, accent)
        text("Plays two bundled English samples internally three times each, then silence. No mic or saved words. Leave this screen open for about a minute. Dictation pauses during the check.", 14f, muted)
        baseline = android.widget.CheckBox(this).apply {
            text = "Compare with beta 1 cleanup (loads grammar until the app exits)"
            setTextColor(Color.WHITE)
        }
        col.addView(baseline)
        runCheck = button("Run tablet check") {
            if (checkToken == null) tabletCheck(baseline.isChecked)
            else checkToken?.set(true)
        }
        log = text("", 14f, muted).apply { setTextIsSelectable(true) }
        setContentView(ScrollView(this).apply { addView(col) })

        if (BuildConfig.LOCAL_TOOLS && intent.getBooleanExtra("bench", false)) bench() else loadModel()
    }

    private fun chooseFile(request: Int) {
        val open = request == OPEN_WORDS
        val action = if (open) Intent.ACTION_OPEN_DOCUMENT else Intent.ACTION_CREATE_DOCUMENT
        try {
            startActivityForResult(Intent(action).apply {
                type = "text/plain"
                addCategory(Intent.CATEGORY_OPENABLE)
                putExtra(Intent.EXTRA_LOCAL_ONLY, true)
                if (!open) putExtra(Intent.EXTRA_TITLE, "kotoba-dictionary.txt")
            }, request)
        } catch (_: android.content.ActivityNotFoundException) {
            wordsRow.text = "No document picker available on this device."
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (resultCode != RESULT_OK || requestCode !in setOf(OPEN_WORDS, SAVE_WORDS)) return
        val uri = data?.data ?: return
        if (uri.scheme != "content") return
        val resolver = applicationContext.contentResolver
        if (requestCode == OPEN_WORDS) {
            Thread({
                val result = runCatching { checkNotNull(resolver.openInputStream(uri)).use(WordList::read) }
                runOnUiThread {
                    if (isFinishing || isDestroyed) return@runOnUiThread
                    val imported = result.getOrElse {
                        wordsRow.text = if (it is IllegalArgumentException) it.message
                            else "Could not open dictionary. Choose a UTF-8 text file."
                        return@runOnUiThread
                    }
                    AlertDialog.Builder(this)
                        .setTitle("Import dictionary?")
                        .setMessage("Replace the editor contents with this file? Your saved words stay unchanged until you tap Save dictionary.")
                        .setNegativeButton("Cancel", null)
                        .setPositiveButton("Preview") { _, _ ->
                            words.setText(imported)
                            wordsRow.text = "Preview only. Check your words and tap Save dictionary."
                        }.show()
                }
            }, "kotoba-import").start()
        } else {
            val app = applicationContext
            Thread({
                val saved = runCatching {
                    val value = Engine.dictionaryText(app)
                    check(value.isNotBlank())
                    checkNotNull(resolver.openOutputStream(uri, "wt")).use { it.write(value.toByteArray()) }
                }.isSuccess
                runOnUiThread {
                    if (!isFinishing && !isDestroyed) wordsRow.text =
                        if (saved) "Saved dictionary exported." else "Could not export the dictionary."
                }
            }, "kotoba-export").start()
        }
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && ::grant.isInitialized) refresh()
    }

    override fun onRequestPermissionsResult(code: Int, perms: Array<out String>, res: IntArray) {
        super.onRequestPermissionsResult(code, perms, res)
        if (code == 1 && res.firstOrNull() == PackageManager.PERMISSION_DENIED) {
            blocked = !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)
        }
        refresh()
    }

    private fun refresh() {
        val mic = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        if (mic) blocked = false
        grant.visibility = if (mic) View.GONE else View.VISIBLE
        grant.text = if (blocked) "Allow microphone in app settings" else "Allow microphone"
        permRow.text = if (mic) "✓ Microphone allowed" else "1   Allow microphone access to dictate"
        val imm = getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager
        val enabled = imm.enabledInputMethodList.any { it.packageName == packageName }
        val current = Settings.Secure.getString(contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD) ?: ""
        val selected = current.substringBefore('/') == packageName
        val name = getString(R.string.ime_name)
        enable.visibility = if (!enabled && mic) View.VISIBLE else View.GONE
        choose.visibility = if (enabled && !selected && mic) View.VISIBLE else View.GONE
        imeRow.visibility = if (mic) View.VISIBLE else View.GONE
        imeRow.text = when {
            selected -> "✓ $name is the current keyboard"
            enabled -> "3   Choose $name from the keyboard list"
            else -> "2   Turn on $name in Android settings"
        }
    }

    private fun loadModel() {
        retry.visibility = View.GONE
        modelRow.setText(R.string.preparing)
        Engine.load(this) { err ->
            runOnUiThread {
                retry.visibility = if (err == null) View.GONE else View.VISIBLE
                modelRow.text = err ?: "✓ Offline speech recognition ready"
            }
        }
    }

    override fun onStop() {
        checkToken?.set(true)
        super.onStop()
    }

    private fun tabletCheck(legacy: Boolean) {
        val token = java.util.concurrent.atomic.AtomicBoolean()
        checkToken = token
        runCheck.text = "Cancel check"
        baseline.isEnabled = false
        log.text = "Checking the speech engine…"
        val app = applicationContext
        Engine.run {
            var report = "Select the streaming model and wait for it to load first."
            var complete = false
            try {
                if (Engine.streaming && Engine.handle != 0L && !token.get()) {
                    report = "Finish dictating and try again."
                    if (Engine.utterances.reserve()) {
                        try {
                            val h = Engine.handle
                            val saved = Engine.dictionaryText(app)
                            val wasWarm = KotobaNative.polishReady(h)
                            val result = try {
                                check(KotobaNative.setDictionary(h, "") == 0)
                                DeviceCheck.run(h, { name -> app.assets.open(name).use { it.readBytes() } },
                                    legacy, pss = { android.os.Debug.getPss().toInt() }, cancelled = token::get
                                ) { i, n ->
                                    runOnUiThread { if (!token.get()) log.text = "Checking clip $i of $n…" }
                                }
                            } finally {
                                check(KotobaNative.setDictionary(h, saved) >= 0)
                            }
                            val profile = if (legacy) "Beta 1 cleanup" else "Format"
                            val bits = if (android.os.Process.is64Bit()) 64 else 32
                            report = "$profile · ${BuildConfig.VERSION_NAME} · ${android.os.Build.MODEL}\n" +
                                "Android ${android.os.Build.VERSION.RELEASE} · $bits-bit · ${Engine.loadedAccel} × ${Engine.loadedThreads}\n" +
                                "Grammar ready at start · $wasWarm\n" + result.summary()
                            complete = true
                        } finally {
                            Engine.utterances.release()
                        }
                    }
                }
            } catch (_: java.util.concurrent.CancellationException) {
                token.set(true)
            } catch (_: Exception) {
                report = "Check failed. Retry speech setup and run the check again."
            } finally {
                val message = if (token.get()) "Check cancelled." else report
                runOnUiThread {
                    if (!isDestroyed) {
                        log.text = listOf(message, lastReport).filter { it.isNotEmpty() }.joinToString("\n\n")
                        if (complete && !token.get()) lastReport = message
                        checkToken = null
                        runCheck.text = "Run tablet check"
                        baseline.isEnabled = true
                    }
                }
            }
        }
    }

    // ---- on-device benchmark ------------------------------------------------

    private fun bench() {
        val dir = getExternalFilesDir("bench") ?: return
        val wavs = dir.listFiles { f -> f.name.endsWith(".wav") }?.sortedBy { it.name } ?: emptyList()
        val threadList = intent.getStringExtra("threads")?.split(',')?.mapNotNull { it.trim().toIntOrNull() }
            ?.filter { it in 1..8 }?.distinct()
        val models = intent.getStringExtra("models")?.split(',')?.intersect(Engine.MODELS.toSet()) ?: Engine.MODELS
        val accels = (intent.getStringExtra("accels") ?: "cpu").split(',').filter { it in setOf("cpu", "xnnpack") }.distinct()
        val flags = Engine.refineFlags(this, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE, 0, packageName)
        fun line(s: String) { Log.i(Engine.TAG, "BENCH $s"); runOnUiThread { log.append(s + "\n") } }
        if (wavs.isEmpty()) { line("No WAV fixtures to benchmark"); return }
        line("${wavs.size} wavs, models=$models accels=$accels threads=$threadList")
        for (model in models) for (acc in accels) for (n in threadList ?: listOf(Engine.defaultThreads(model))) {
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
                    if (KotobaNative.isError(r.text)) {
                        line("Recognition failed on sample ${lat.size + 1}")
                        return@run
                    }
                    val polished = if (r.text.isEmpty()) "" else OutputMode.apply(h, r.text, "", flags)
                    if (KotobaNative.isError(polished)) {
                        line("Cleanup failed on sample ${lat.size + 1}")
                        return@run
                    }
                    val polishMs = SystemClock.elapsedRealtime() - tp
                    lat += r.latencyMs + polishMs
                    line("$model $acc t=$n sample=${lat.size} audio=${audioMs}ms " +
                        "release_to_text=${lat.last()}ms polish=${polishMs}ms partials=${r.partials}")
                    // Show the opt-in local fixture result without logging its text.
                    runOnUiThread {
                        log.append("${w.name} text=\"$polished\"" +
                            (if (polished != r.text) " (raw \"${r.text}\")" else "") + "\n")
                    }
                }
                lat.sort()
                val median = (lat[(lat.size - 1) / 2] + lat[lat.size / 2]) / 2.0
                val p95 = lat[(95 * lat.size - 1) / 100]
                line("$model $acc t=$n SUMMARY count=${lat.size} median=${median}ms p95=${p95}ms max=${lat.last()}ms")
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
        val begin = KotobaNative.streamBegin(h)
        if (KotobaNative.isError(begin)) return Run(0, 0, begin)
        val t0 = SystemClock.elapsedRealtime()
        val nChunks = (pcm.size + Dictation.CHUNK - 1) / Dictation.CHUNK
        var sent = 0
        var partials = 0
        while (sent < nChunks) {
            val now = SystemClock.elapsedRealtime()
            val due = minOf(nChunks, ((now - t0) / chunkMs).toInt()) // chunks captured by now
            if (due <= sent) { SystemClock.sleep(t0 + sent * chunkMs + chunkMs - now); continue }
            val behind = due - sent > 1
            val from = sent * Dictation.CHUNK
            val to = minOf(pcm.size, due * Dictation.CHUNK)
            val p = KotobaNative.streamPush(h, pcm.copyOfRange(from, to), !behind)
            if (p != null && KotobaNative.isError(p)) return Run(0, 0, p)
            if (p != null) partials++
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
