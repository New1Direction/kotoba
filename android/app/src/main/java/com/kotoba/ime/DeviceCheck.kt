package com.kotoba.ime

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CancellationException
import kotlin.math.ceil

/** Replay fixed, bundled audio on the existing worker. Never opens a microphone or an editor. */
internal object DeviceCheck {
    private const val BLOCK = 1600
    private const val PERIOD = 100_000_000L
    private val word = Regex("[a-z0-9]+(?:'[a-z0-9]+)*")
    private fun tokens(s: String) = word.findAll(s.lowercase().replace('’', '\'')).map { it.value }.toList()

    internal fun errors(reference: List<String>, actual: List<String>): Int {
        var row = IntArray(actual.size + 1) { it }
        for ((i, a) in reference.withIndex()) {
            val prev = row
            row = IntArray(actual.size + 1)
            row[0] = i + 1
            for ((j, b) in actual.withIndex()) {
                row[j + 1] = minOf(prev[j + 1] + 1, row[j] + 1, prev[j] + if (a == b) 0 else 1)
            }
        }
        return row.last()
    }

    /** Only called for the two checked-in PCM16 fixtures. */
    fun pcm(bytes: ByteArray): FloatArray {
        val b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        require(b.getShort(20).toInt() == 1 && b.getShort(22).toInt() == 1 &&
            b.getInt(24) == 16000 && b.getShort(34).toInt() == 16)
        var pos = 12
        while (pos <= bytes.size - 8) {
            val n = b.getInt(pos + 4)
            require(n in 0..bytes.size - pos - 8)
            if (b.getInt(pos) == 0x61746164) {
                require(n > 0 && n % 2 == 0)
                return FloatArray(n / 2) { b.getShort(pos + 8 + it * 2) / 32768f }
            }
            pos += 8 + n + (n and 1)
        }
        error("Missing audio")
    }

    data class Result(
        val rawErrors: Int, val errors: Int, val words: Int, val worsened: Int,
        val falseSpeech: Boolean, val partials: Int, val delays: List<Long>,
        val pssKiB: Int, val biggestQueue: Int
    ) {
        fun summary(): String {
            val ms = delays.sorted()
            val median = (ms[(ms.size - 1) / 2] + ms[ms.size / 2]) / 2
            return "Word errors out of $words · raw $rawErrors · final $errors\n" +
                "Clips made worse $worsened · silence " + (if (falseSpeech) "failed" else "passed") +
                "\nSimulated release to text · median $median ms · p95 ${ms[ceil(ms.size * .95).toInt() - 1]} ms" +
                "\n${ms.size} speech runs · $partials partials · largest backlog $biggestQueue blocks" +
                (if (pssKiB > 0) "\nHighest sampled app PSS ${pssKiB / 1024} MiB" else "")
        }
    }

    fun run(
        h: Long, asset: (String) -> ByteArray, legacy: Boolean = false,
        rounds: Int = 3, paced: Boolean = true, pss: () -> Int = { 0 },
        cancelled: () -> Boolean = { false }, progress: (Int, Int) -> Unit = { _, _ -> }
    ): Result {
        require(rounds >= 1 && KotobaNative.isStreaming(h))
        fun guard() { if (cancelled()) throw CancellationException() }
        guard()
        val clips = listOf(
            pcm(asset("fox.wav")) to tokens("The quick brown fox jumps over the lazy dog"),
            pcm(asset("report.wav")) to tokens("Please send the report to the team before Friday")
        )
        if (legacy) {
            KotobaNative.polishPrepare(h)
            val start = System.nanoTime()
            while (!KotobaNative.polishReady(h)) {
                guard()
                check(System.nanoTime() - start < 60_000_000_000L)
                Thread.sleep(50)
            }
        }
        val mode = if (legacy) OutputMode.POLISH else OutputMode.FORMAT
        val flags = mode.flags(true, 0, true, true, true)
        var rawErrors = 0
        var finalErrors = 0
        var worsened = 0
        var words = 0
        var partials = 0
        var backlog = 0
        var falseSpeech = false
        var maxPss = pss()
        val delays = mutableListOf<Long>()
        val count = rounds * clips.size + 1
        repeat(count) { i ->
            guard()
            progress(i + 1, count)
            val (audio, reference) = if (i == count - 1) FloatArray(32000) to emptyList() else clips[i % clips.size]
            val blocks = (audio.size + BLOCK - 1) / BLOCK
            check(!KotobaNative.isError(KotobaNative.streamBegin(h)))
            val start = System.nanoTime()
            var sent = 0
            // Match the keyboard's 100 ms blocks. Coalesce captured blocks when behind.
            // Even on cancellation, finish the stream before another utterance can start.
            val raw = try {
                while (sent < blocks && !cancelled()) {
                    val elapsed = System.nanoTime() - start
                    val due = if (paced) minOf(blocks, (elapsed / PERIOD).toInt()) else sent + 1
                    if (due <= sent) {
                        Thread.sleep(maxOf(1L, ((sent + 1) * PERIOD - elapsed) / 1_000_000))
                        continue
                    }
                    backlog = maxOf(backlog, due - sent)
                    val data = audio.copyOfRange(sent * BLOCK, minOf(audio.size, due * BLOCK))
                    val partial = KotobaNative.streamPush(h, data, due < blocks)
                    check(!KotobaNative.isError(partial))
                    if (partial != null) partials++
                    sent = due
                }
                KotobaNative.streamEnd(h)
            } catch (t: Throwable) {
                if (sent < blocks) KotobaNative.streamEnd(h)
                throw t
            }
            guard()
            check(!KotobaNative.isError(raw))
            val final = OutputMode.apply(h, raw, "", flags)
            val delay = (System.nanoTime() - start - if (paced) blocks * PERIOD else 0L) / 1_000_000
            check(!KotobaNative.isError(final) && !final.startsWith(KotobaNative.UNDO))
            if (reference.isEmpty()) {
                falseSpeech = raw.isNotBlank() || final.isNotBlank()
            } else {
                delays.add(delay)
                val before = errors(reference, tokens(raw))
                val after = errors(reference, tokens(final))
                rawErrors += before
                finalErrors += after
                if (after > before) worsened++
                words += reference.size
            }
            maxPss = maxOf(maxPss, pss())
        }
        return Result(rawErrors, finalErrors, words, worsened, falseSpeech, partials, delays, maxPss, backlog)
    }
}
