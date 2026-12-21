package com.kotoba.ime

// Host-side Kotlin check. No Android classes, audio or model files required.
fun main() {
    val gate = DictationGate()
    check(gate.begin() == null)
    check(!gate.reserve())
    gate.setModel(8, true)
    check(gate.reserve() && !gate.reserve() && gate.begin() == null)
    gate.release()
    val a = checkNotNull(gate.begin())
    check(!gate.reserve() && gate.accepts(a) && a.streaming)
    val b = checkNotNull(gate.begin())
    check(!gate.accepts(a) && gate.accepts(b))
    gate.end(a) // stale native cleanup after the new capture started
    check(gate.accepts(b))
    gate.setModel(0, false)
    check(!gate.accepts(b) && gate.begin() == null)
    gate.setModel(8, false) // handle address was recycled for a new model
    val c = checkNotNull(gate.begin())
    check(!gate.accepts(b) && gate.accepts(c) && !c.streaming)
    gate.end(c)
    gate.end(c)
    check(!gate.accepts(c))
    println("DictationGate replacement, cancellation and pointer reuse checks passed")
}
