package com.kotoba.ime

fun main() {
    check(OutputMode.fromName(null) == OutputMode.FORMAT)
    check(OutputMode.fromName("unsupported") == OutputMode.FORMAT)
    for (mode in OutputMode.entries) check(mode.next().next().next() == mode)
    fun flags(m: OutputMode, multi: Boolean = true) = m.flags(multi, 0, true, true, true)
    check(flags(OutputMode.FORMAT) == 0x1a)
    check(flags(OutputMode.FORMAT, false) == 0x12)
    check(flags(OutputMode.POLISH) == 0x1f)
    check(OutputMode.FORMAT.flags(true, 0, false, true, true) == 0)
    check(OutputMode.POLISH.flags(true, 1, false, false, false) == 0x100)
    check(OutputMode.ORIGINAL.flags(true, 2, true, true, true) == OutputMode.RAW)
    // No native library loaded on the host. This call must bypass JNI.
    val raw = "Um, scratch that. New bullet. 東京"
    check(OutputMode.apply(0L, raw, "ctx", flags(OutputMode.ORIGINAL)) == raw)
    val changed = Transcript.decode(raw, "• 東京")
    for (mode in OutputMode.entries) {
        check(mode.needsReview(true, false, changed))
        check(mode.needsReview(false, true, changed))
    }
    check(OutputMode.POLISH.needsReview(false, false, changed))
    check(!OutputMode.POLISH.needsReview(false, false, Transcript.decode(raw, raw)))
    check(!OutputMode.FORMAT.needsReview(false, false, changed))
    check(OutputMode.FORMAT.needsReview(false, false, Transcript.decode("Scratch that", "\u0002")))
    println("Output profiles, raw bypass and review policy passed")
}
