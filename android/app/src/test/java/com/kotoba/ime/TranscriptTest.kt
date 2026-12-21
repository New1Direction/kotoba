package com.kotoba.ime

fun main() {
    val undo = Transcript.decode("Scratch that.", "\u0002")
    check(undo.choice(false).undo && undo.choice(false).text.isEmpty())
    check(undo.choice(true) == Transcript.Edit("Scratch that.", false))
    val correction = Transcript.decode("Scratch that. Tuesday.", "\u0002Tuesday.")
    check(correction.choice(false).preview().contains("Replace"))
    check(correction.choice(true).text == "Scratch that. Tuesday.")
    check(!correction.choice(true).undo)
    check(Transcript.decode("Um.", "").choice(false).insertion('a') == "")
    val ordinary = Transcript.Edit("Tom", false)
    check(ordinary.insertion(null) == "Tom")
    check(ordinary.insertion(' ') == "Tom")
    check(ordinary.insertion('(') == "Tom")
    check(ordinary.insertion('a') == " Tom")
    for (mark in listOf(",", ".", "?", "!", ":", ";", "\n", "\n\n", "\n• Milk")) {
        check(Transcript.Edit(mark, false).insertion('x') == mark)
    }
    check(CaptureLimit.seconds(true) == 30 && CaptureLimit.seconds(false) == 60)
    println("Transcript review, undo, spacing and capture limits passed")
}
