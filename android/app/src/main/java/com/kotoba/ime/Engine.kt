package com.kotoba.ime

import android.content.Context
import android.util.Log
import java.io.File
import java.util.concurrent.Executors

/**
 * Owns the native recogniser. Every native call runs on one worker thread, so
 * calls are serialised and the model stays loaded between utterances.
 */
object Engine {
    const val TAG = "kotoba"
    // fp32 variants: ORT's armv7 int8 kernels are ~2-5x slower than fp32 here
    const val STREAMING = "moonshine-tiny-streaming-en-f32"
    const val BATCH = "moonshine-tiny-fp32"
    val MODELS = listOf(STREAMING, BATCH)
    /** Measured on the K87CA (4x A53 @1.3 GHz, armv7): see README. */
    fun defaultThreads(model: String) = if (model == STREAMING) 1 else 2
    const val DEFAULT_ACCEL = "cpu"

    private val worker = Executors.newSingleThreadExecutor { r ->
        Thread(r, "kotoba-asr").apply { priority = Thread.MAX_PRIORITY }
    }

    @Volatile var handle = 0L; private set
    @Volatile var loadedModel: String? = null; private set
    @Volatile var streaming = false; private set
    @Volatile var loading = false; private set
    internal val utterances = DictationGate()

    fun run(task: () -> Unit) = worker.execute {
        try { task() } catch (t: Throwable) { Log.e(TAG, "worker task failed", t) }
    }

    fun wantedModel(ctx: Context): String =
        ctx.getSharedPreferences("kotoba", Context.MODE_PRIVATE)
            .getString("model", STREAMING)?.takeIf { it in MODELS } ?: STREAMING

    fun setWantedModel(ctx: Context, name: String) =
        ctx.getSharedPreferences("kotoba", Context.MODE_PRIVATE).edit().putString("model", name).apply()

    /** User override ("threads" pref) or the measured best for [model]. */
    fun threads(ctx: Context, model: String): Int =
        ctx.getSharedPreferences("kotoba", Context.MODE_PRIVATE).getInt("threads", 0)
            .takeIf { it > 0 } ?: defaultThreads(model)

    fun accel(ctx: Context): String =
        ctx.getSharedPreferences("kotoba", Context.MODE_PRIVATE).getString("accel", DEFAULT_ACCEL) ?: DEFAULT_ACCEL

    fun grammarEnabled(ctx: Context) = prefs(ctx).getBoolean("polish", true)
    fun polishEnabled(ctx: Context) = outputMode(ctx) == OutputMode.POLISH && grammarEnabled(ctx)

    internal fun outputMode(ctx: Context) = OutputMode.fromName(prefs(ctx).getString("output_mode", null))
    internal fun setOutputMode(ctx: Context, mode: OutputMode) {
        prefs(ctx).edit().putString("output_mode", mode.name).apply()
        if (polishEnabled(ctx)) run { if (handle != 0L) KotobaNative.polishPrepare(handle) }
    }

    fun setPolishEnabled(ctx: Context, on: Boolean) {
        ctx.getSharedPreferences("kotoba", Context.MODE_PRIVATE).edit().putBoolean("polish", on).apply()
        if (on && polishEnabled(ctx)) run { if (handle != 0L) KotobaNative.polishPrepare(handle) }
    }

    private fun prefs(ctx: Context) = ctx.getSharedPreferences("kotoba", Context.MODE_PRIVATE)

    fun tapEnabled(ctx: Context) = prefs(ctx).getBoolean("tap", false)
    fun setTap(ctx: Context, on: Boolean) = prefs(ctx).edit().putBoolean("tap", on).apply()
    fun reviewEnabled(ctx: Context) = prefs(ctx).getBoolean("review", false)
    fun setReview(ctx: Context, on: Boolean) = prefs(ctx).edit().putBoolean("review", on).apply()

    /** Shared by the keyboard and on-device benchmark. */
    fun refineFlags(ctx: Context, type: Int, ime: Int, pkg: String?): Int {
        val commands = commandsEnabled(ctx)
        val mode = if (fieldAware(ctx)) WritingMode.pick(type, ime, pkg) else WritingMode.MINIMAL
        return outputMode(ctx).flags(
            WritingMode.multiLine(type), mode, commands, grammarEnabled(ctx), fillersEnabled(ctx)
        )
    }

    /** Drop "um" / "uh". */
    fun fillersEnabled(ctx: Context) = prefs(ctx).getBoolean("fillers", true)
    fun setFillersEnabled(ctx: Context, on: Boolean) = prefs(ctx).edit().putBoolean("fillers", on).apply()

    /** "scratch that", "new line", "new paragraph". */
    fun commandsEnabled(ctx: Context) = prefs(ctx).getBoolean("commands", true)
    fun setCommandsEnabled(ctx: Context, on: Boolean) = prefs(ctx).edit().putBoolean("commands", on).apply()

    /** No final period in search boxes and chat apps. */
    fun fieldAware(ctx: Context) = prefs(ctx).getBoolean("field_aware", true)
    fun setFieldAware(ctx: Context, on: Boolean) = prefs(ctx).edit().putBoolean("field_aware", on).apply()

    /** The personal word list. Private app storage: it can hold names. */
    private fun dictionaryFile(ctx: Context) = File(ctx.filesDir, "dictionary.txt")

    fun dictionaryText(ctx: Context): String =
        runCatching { dictionaryFile(ctx).takeIf { it.exists() }?.readText() }.getOrNull() ?: ""

    /** Save the word list and hand it to the loaded model. [done] gets the entry count, or -1. */
    fun setDictionary(ctx: Context, text: String, done: ((Int) -> Unit)? = null) {
        val app = ctx.applicationContext
        run {
            val saved = runCatching {
                val target = dictionaryFile(app)
                val temp = File(app.filesDir, "dictionary.tmp")
                temp.writeText(text)
                check(temp.renameTo(target))
            }.isSuccess
            val n = when {
                !saved -> -1
                handle == 0L -> 0
                else -> KotobaNative.setDictionary(handle, text)
            }
            done?.invoke(n)
        }
    }

    fun modelsDir(ctx: Context) = File(ctx.filesDir, "models")

    /**
     * Extract only the requested model plus the shared VAD. The alternate
     * model stays in the APK until the user selects it.
     * Returns the number of bytes copied (0 when already up to date).
     */
    private fun ensureModels(ctx: Context, model: String): Long {
        val root = modelsDir(ctx)
        val stamp = File(root, ".$model.version")
        val info = ctx.packageManager.getPackageInfo(ctx.packageName, 0)
        val version = "${info.longVersionCode}-${info.lastUpdateTime}"
        if (stamp.exists() && stamp.readText() == version) return 0
        var copied = 0L
        fun copy(path: String) {
            val children = ctx.assets.list(path) ?: emptyArray()
            if (children.isEmpty()) {
                val out = File(ctx.filesDir, path)
                out.parentFile?.mkdirs()
                val temp = File(out.parentFile, ".${out.name}.part")
                try {
                    ctx.assets.open(path).use { input ->
                        temp.outputStream().use { copied += input.copyTo(it, 1 shl 20) }
                    }
                    if (!temp.renameTo(out)) throw java.io.IOException("Could not install $path")
                } finally {
                    temp.delete()
                }
            } else children.forEach { copy("$path/$it") }
        }
        copy("models/$model")
        copy("models/silero_vad_v4.onnx")
        // drop model dirs from older builds that are no longer shipped
        val shipped = ctx.assets.list("models")?.toSet() ?: emptySet()
        root.listFiles()?.filter { it.isDirectory && it.name !in shipped }?.forEach {
            Log.i(TAG, "removing stale model ${it.name}")
            it.deleteRecursively()
        }
        stamp.writeText(version)
        Log.i(TAG, "copied ${copied / 1_000_000} MB of models")
        return copied
    }

    /** Load (or switch to) the wanted model on the worker. [done] gets null or an error. */
    @Volatile var loadedThreads = 0; private set
    @Volatile var loadedAccel = ""; private set

    fun load(
        ctx: Context,
        model: String? = null,
        threads: Int = 0,
        accel: String? = null,
        done: ((String?) -> Unit)? = null,
    ) {
        val app = ctx.applicationContext
        run {
            val want = model ?: wantedModel(app)
            val nThreads = if (threads > 0) threads else threads(app, want)
            val acc = accel ?: accel(app)
            if (handle != 0L && loadedModel == want && loadedThreads == nThreads && loadedAccel == acc) {
                done?.invoke(null); return@run
            }
            loading = true
            try {
                ensureModels(app, want)
                utterances.setModel(0L, false)
                if (handle != 0L) { KotobaNative.free(handle); handle = 0L; loadedModel = null }
                val ortLib = File(app.applicationInfo.nativeLibraryDir, "libonnxruntime.so").path
                val t0 = System.nanoTime()
                val h = KotobaNative.init(
                    File(modelsDir(app), want).path,
                    File(modelsDir(app), "silero_vad_v4.onnx").path,
                    ortLib,
                    nThreads,
                    acc,
                )
                if (h == 0L) {
                    // A retry re-extracts this model if local files were lost or damaged.
                    File(modelsDir(app), ".$want.version").delete()
                    done?.invoke(KotobaNative.lastError())
                } else {
                    handle = h
                    loadedModel = want
                    loadedThreads = nThreads
                    loadedAccel = acc
                    streaming = KotobaNative.isStreaming(h)
                    utterances.setModel(h, streaming)
                    if (polishEnabled(app)) KotobaNative.polishPrepare(h)
                    // the word list lives in the native handle: every new handle needs it
                    dictionaryText(app).takeIf { it.isNotBlank() }?.let { KotobaNative.setDictionary(h, it) }
                    Log.i(TAG, "loaded $want (streaming=$streaming, $acc x$nThreads) in ${(System.nanoTime() - t0) / 1_000_000} ms")
                    done?.invoke(null)
                }
            } catch (e: java.io.IOException) {
                Log.w(TAG, "Could not prepare bundled models", e)
                done?.invoke("Check available storage, then retry setup.")
            } catch (e: LinkageError) {
                Log.w(TAG, "Could not load native engine", e)
                done?.invoke("Speech engine unavailable. Reinstall the matching APK.")
            } finally {
                loading = false
            }
        }
    }
}
