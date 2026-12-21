package com.kotoba.ime

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean

/**
 * One hold-to-talk utterance. Capture runs on its own thread; recognition runs
 * on [Engine]'s worker. A two-second queue absorbs short stalls. Sustained
 * overload rejects the utterance rather than committing an incomplete tail.
 *
 * Streaming models get audio pushed every 100 ms and emit partials; batch
 * models get the whole buffer on release.
 */
internal class Dictation(
    private val session: DictationGate.Session,
    /** If non-null, the raw capture is written here as a WAV (debugging). */
    private val debugWav: java.io.File?,
    /** Text before the cursor, for sentence-start casing. */
    private val before: String,
    /** [KotobaNative.refine] flags for the field this utterance goes into. */
    private val refineFlags: Int,
    private val onPartial: (String) -> Unit,
    private val maxSeconds: Int,
    private val onLimit: () -> Unit,
    private val onFinal: (Transcript) -> Unit,
    private val onError: (String) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var stop = false
    @Volatile private var releasedAt = 0L
    private val streaming = session.streaming
    private val handle = session.handle
    private fun current() = Engine.utterances.accepts(session)
    private val failed = AtomicBoolean(false)
    private val batch = ArrayList<FloatArray>()
    private val debugAudio = ArrayList<FloatArray>()
    private val queue = ArrayBlockingQueue<FloatArray>(20)
    private val drainScheduled = AtomicBoolean(false)

    @SuppressLint("MissingPermission") // checked by the IME before start()
    fun start() {
        if (streaming) Engine.run {
            if (!current()) return@run
            val r = KotobaNative.streamBegin(handle)
            if (KotobaNative.isError(r)) fail(r.substring(1))
        }
        Thread({
            try { capture() } catch (_: RuntimeException) { fail("microphone unavailable") }
        }, "kotoba-mic").apply { priority = Thread.MAX_PRIORITY }.start()
    }

    /** Finger lifted. */
    fun release() {
        releasedAt = SystemClock.elapsedRealtime()
        stop = true
    }

    fun cancel() {
        stop = true
        Engine.utterances.end(session)
    }

    private fun fail(message: String) {
        if (failed.compareAndSet(false, true)) {
            stop = true
            post { onError(message) }
        }
    }

    @SuppressLint("MissingPermission")
    private fun capture() {
        if (!current() || failed.get()) return
        val min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT)
        val rec = AudioRecord(
            MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE,
            AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT,
            maxOf(min, CHUNK * 4 * 4),
        )
        if (rec.state != AudioRecord.STATE_INITIALIZED) {
            rec.release()
            fail("microphone unavailable")
            return
        }
        var total = 0
        try {
            rec.startRecording()
            while (!stop && current()) {
                val buf = FloatArray(CHUNK)
                var n = 0
                while (n < CHUNK && !stop) {
                    val r = rec.read(buf, n, CHUNK - n, AudioRecord.READ_BLOCKING)
                    if (r <= 0) { fail("mic read error $r"); return }
                    n += r
                }
                if (n == 0) break
                val chunk = if (n == CHUNK) buf else buf.copyOf(n)
                total += n
                if (debugWav != null) synchronized(debugAudio) { debugAudio.add(chunk) }
                if (streaming) {
                    if (!queue.offer(chunk)) { fail("recognition fell behind, please repeat"); return }
                    if (drainScheduled.compareAndSet(false, true)) Engine.run { drain() }
                } else synchronized(batch) { batch.add(chunk) }
                if (total >= RATE * maxSeconds) {
                    release()
                    post { if (current()) onLimit() }
                }
            }
        } finally {
            try { rec.stop() } finally { rec.release() }
        }
        if (failed.get()) return
        if (!current()) { fail("dictation was interrupted"); return }
        val captured = total
        debugWav?.let { f -> runCatching { writeWav(f, synchronized(debugAudio) { debugAudio.toList() }) } }
        Engine.run { drain(); finish(captured) }
    }

    /**
     * Worker: push everything captured so far in one call. If more audio
     * arrived meanwhile we are behind real time, so skip the partial decode
     * and spend the CPU on encoding instead.
     */
    private fun drain() {
        drainScheduled.set(false)
        if (failed.get()) return
        if (!current()) { fail("dictation was interrupted"); return }
        val parts = ArrayList<FloatArray>()
        while (true) { parts.add(queue.poll() ?: break) }
        if (parts.isEmpty()) return
        val pcm = if (parts.size == 1) parts[0] else FloatArray(parts.sumOf { it.size }).also { out ->
            var o = 0
            for (c in parts) { c.copyInto(out, o); o += c.size }
        }
        val p = KotobaNative.streamPush(handle, pcm, queue.isEmpty() && !stop)
        when {
            p == null -> {}
            KotobaNative.isError(p) -> fail(p.substring(1))
            else -> post { if (current() && !stop) onPartial(p) }
        }
    }

    /** Runs on the worker after the last pushed chunk. */
    private fun finish(captured: Int) {
        if (failed.get()) return
        if (!current()) { fail("dictation was interrupted"); return }
        val text = if (streaming) {
            KotobaNative.streamEnd(handle)
        } else {
            val pcm = synchronized(batch) {
                val out = FloatArray(batch.sumOf { it.size })
                var o = 0
                for (c in batch) { c.copyInto(out, o); o += c.size }
                out
            }
            KotobaNative.transcribe(handle, pcm)
        }
        if (KotobaNative.isError(text)) { fail(text.substring(1)); return }
        val tp = SystemClock.elapsedRealtime()
        // fillers, dictionary, spoken commands, Harper, field mode; raw text if it fails
        val polished = if (text.isNotEmpty()) {
            KotobaNative.refine(handle, text, before, refineFlags).let { if (KotobaNative.isError(it)) text else it }
        } else text
        val polishMs = SystemClock.elapsedRealtime() - tp
        val latency = SystemClock.elapsedRealtime() - releasedAt
        val t = KotobaNative.lastTiming().split(',')
        val stats = "${Engine.loadedModel} audio=${captured * 1000 / RATE}ms " +
            "infer_after_release=${t.getOrNull(3)}ms polish=${polishMs}ms release_to_text=${latency}ms"
        Log.i(Engine.TAG, "LATENCY $stats")
        post {
            if (current() && !failed.get()) onFinal(Transcript.decode(text, polished))
            else onError("dictation was interrupted")
        }
    }

    private fun post(f: () -> Unit) { main.post(f) }

    private fun writeWav(f: java.io.File, parts: List<FloatArray>) {
        val n = parts.sumOf { it.size }
        val b = java.nio.ByteBuffer.allocate(44 + n * 2).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        b.put("RIFF".toByteArray()).putInt(36 + n * 2).put("WAVEfmt ".toByteArray())
            .putInt(16).putShort(1).putShort(1).putInt(RATE).putInt(RATE * 2).putShort(2).putShort(16)
            .put("data".toByteArray()).putInt(n * 2)
        var peak = 0f
        for (p in parts) for (x in p) {
            peak = maxOf(peak, kotlin.math.abs(x))
            b.putShort((x.coerceIn(-1f, 1f) * 32767).toInt().toShort())
        }
        f.writeBytes(b.array())
        Log.i(Engine.TAG, "debug wav ${f.path} ${n * 1000 / RATE}ms peak=$peak")
    }

    companion object {
        const val RATE = 16_000
        const val CHUNK = 1_600 // 100 ms
    }
}
