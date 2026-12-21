package com.kotoba.ime

/**
 * Picks how dictated text should fit the field, from what the editor says
 * about itself. Plain ints and no Android classes, so it runs on the host
 * (see WritingModeTest). The constants mirror android.text.InputType and
 * android.view.inputmethod.EditorInfo, which are frozen API.
 */
internal object WritingMode {
    // Values match MODE_* in kotoba-core/src/refine.rs.
    /** Leave the text as dictated. */
    const val MINIMAL = 0
    /** Search box, address bar, name or subject field: no final period. */
    const val SEARCH = 1
    /** Chat: no final period. */
    const val CASUAL = 2

    private const val TYPE_MASK_CLASS = 0x0000000f
    private const val TYPE_CLASS_TEXT = 0x00000001
    private const val TYPE_MASK_VARIATION = 0x00000ff0
    private const val VARIATION_URI = 0x10
    private const val VARIATION_EMAIL_ADDRESS = 0x20
    private const val VARIATION_EMAIL_SUBJECT = 0x30
    private const val VARIATION_SHORT_MESSAGE = 0x40
    private const val VARIATION_PERSON_NAME = 0x60
    private const val VARIATION_FILTER = 0xb0
    private const val VARIATION_WEB_EMAIL_ADDRESS = 0xd0
    private const val FLAG_MULTI_LINE = 0x00020000
    private const val FLAG_IME_MULTI_LINE = 0x00040000
    private const val IME_MASK_ACTION = 0x000000ff
    private const val ACTION_GO = 2
    private const val ACTION_SEARCH = 3
    private const val ACTION_SEND = 4

    /** Apps where every message box is chat, whatever the field reports. */
    private val CHAT_APPS = setOf(
        "com.whatsapp", "com.whatsapp.w4b", "org.telegram.messenger", "org.thoughtcrime.securesms",
        "com.discord", "com.facebook.orca", "com.google.android.apps.messaging",
        "com.samsung.android.messaging", "com.Slack", "com.microsoft.teams", "im.vector.app",
        "jp.naver.line.android", "com.viber.voip", "com.tencent.mm",
    )

    private val SHORT_VALUES = setOf(
        VARIATION_URI, VARIATION_FILTER, VARIATION_EMAIL_ADDRESS, VARIATION_WEB_EMAIL_ADDRESS,
        VARIATION_EMAIL_SUBJECT, VARIATION_PERSON_NAME,
    )

    /** All Android text and numeric password variations, ignoring input flags. */
    fun isPassword(type: Int) = when (type and (TYPE_MASK_CLASS or TYPE_MASK_VARIATION)) {
        0x81, 0x91, 0xe1, 0x12 -> true
        else -> false
    }

    /** True if the field takes line breaks (so "new line" may type one). */
    fun multiLine(inputType: Int): Boolean =
        inputType and TYPE_MASK_CLASS == TYPE_CLASS_TEXT &&
            inputType and (FLAG_MULTI_LINE or FLAG_IME_MULTI_LINE) != 0

    fun pick(inputType: Int, imeOptions: Int, pkg: String?): Int {
        if (inputType and TYPE_MASK_CLASS != TYPE_CLASS_TEXT) return MINIMAL
        val variation = inputType and TYPE_MASK_VARIATION
        val action = imeOptions and IME_MASK_ACTION
        if (variation in SHORT_VALUES) return SEARCH
        if (!multiLine(inputType) && (action == ACTION_SEARCH || action == ACTION_GO)) return SEARCH
        if (variation == VARIATION_SHORT_MESSAGE || action == ACTION_SEND || pkg in CHAT_APPS) return CASUAL
        return MINIMAL
    }
}
