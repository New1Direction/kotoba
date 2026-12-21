package com.kotoba.ime

// Host-side Kotlin check, like DictationGateTest. No Android classes needed.
fun main() {
    val text = 0x1
    val multi = 0x20000
    val go = 2; val search = 3; val send = 4; val done = 6
    fun pick(type: Int, ime: Int = 0, pkg: String? = "com.example") = WritingMode.pick(type, ime, pkg)

    for (password in listOf(0x81, 0x91, 0xe1, 0x12)) {
        check(WritingMode.isPassword(password))
        check(WritingMode.isPassword(password or 0x80000 or multi))
    }
    for (normal in listOf(text, 0x2, 0x3, 0x11, 0x21, 0xd1)) check(!WritingMode.isPassword(normal))

    // plain note field: untouched
    check(pick(text or multi) == WritingMode.MINIMAL)
    check(pick(text, done) == WritingMode.MINIMAL)
    // address bar (URI + go), search box, filter, name, e-mail address and subject
    check(pick(text or 0x10, go) == WritingMode.SEARCH)
    check(pick(text, search) == WritingMode.SEARCH)
    check(pick(text or 0xb0) == WritingMode.SEARCH)
    check(pick(text or 0x60) == WritingMode.SEARCH)
    check(pick(text or 0x20) == WritingMode.SEARCH)
    check(pick(text or 0xd0) == WritingMode.SEARCH)
    check(pick(text or 0x30) == WritingMode.SEARCH)
    // a multi-line box with a "go" action is a form, not a search
    check(pick(text or multi, go) == WritingMode.MINIMAL)
    // chat: short-message field, send action, or a known chat app
    check(pick(text or 0x40 or multi) == WritingMode.CASUAL)
    check(pick(text or multi, send) == WritingMode.CASUAL)
    check(pick(text or multi, 0, "org.thoughtcrime.securesms") == WritingMode.CASUAL)
    check(pick(text or multi, 0, null) == WritingMode.MINIMAL)
    // a chat app's own search box is still a search box
    check(pick(text, search, "com.whatsapp") == WritingMode.SEARCH)
    // numbers, phone, date: never touched
    check(pick(0x2, search) == WritingMode.MINIMAL)
    check(pick(0x3) == WritingMode.MINIMAL)
    // high flag bits (no-suggestions, cap-sentences, no-enter-action) do not confuse it
    check(pick(text or 0x80000 or 0x4000 or multi, send or 0x40000000) == WritingMode.CASUAL)

    check(WritingMode.multiLine(text or multi))
    check(WritingMode.multiLine(text or 0x40000))
    check(!WritingMode.multiLine(text))
    check(!WritingMode.multiLine(0x2 or multi))
    println("WritingMode field checks passed")
}
