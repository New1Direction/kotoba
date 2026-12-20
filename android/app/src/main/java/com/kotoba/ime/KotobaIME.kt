package com.kotoba.ime

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.ImageButton
import android.widget.TextView

/** Kotlin shell only: UI + audio plumbing. All recognition lives in Rust. */
class KotobaIME : InputMethodService() {
    private lateinit var status: TextView
    private lateinit var mic: ImageButton
    private var active: Dictation? = null
    private var composing: InputConnection? = null
    private var held = false
    /** Exactly what the last dictation typed, so it can be taken back. */
    private var lastCommit: String? = null

    override fun onCreate() {
        super.onCreate()
        Engine.load(this) { err -> if (err != null) onStatus { setError(it, err) } }
    }

    @SuppressLint("ClickableViewAccessibility", "InflateParams")
    override fun onCreateInputView(): View {
        val v = layoutInflater.inflate(R.layout.ime, null)
        status = v.findViewById(R.id.status)
        mic = v.findViewById(R.id.mic)
        val switchKb = v.findViewById<ImageButton>(R.id.switch_kb)
        val undo = v.findViewById<ImageButton>(R.id.undo)

        mic.setOnTouchListener { b, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> { b.isPressed = true; startTalking(); true }
                MotionEvent.ACTION_UP -> { b.isPressed = false; stopTalking(); true }
                MotionEvent.ACTION_CANCEL -> { b.isPressed = false; discard(); idle(); true }
                else -> true
            }
        }
        switchKb.setOnClickListener {
            if (!switchToPreviousInputMethod()) picker()
        }
        switchKb.setOnLongClickListener { picker(); true }
        undo.setOnClickListener {
            discard()
            val removed = currentInputConnection?.let { undoLast(it) } ?: false
            status.setTextColor(GREY)
            status.text = if (removed) "removed last dictation" else "nothing to undo"
        }
        return v
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        discard()
        super.onStartInputView(info, restarting)
        if (Engine.loadedModel != Engine.wantedModel(this)) Engine.load(this)
        idle()
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        discard()
        super.onFinishInputView(finishingInput)
    }

    override fun onStartInput(info: EditorInfo?, restarting: Boolean) {
        discard()
        super.onStartInput(info, restarting)
    }

    override fun onFinishInput() {
        discard()
        lastCommit = null // the field is gone; never delete text in another one
        super.onFinishInput()
    }

    /**
     * Take back the last dictation, but only if it is still the text right
     * before the cursor. If the user typed, moved or edited since, do nothing.
     */
    private fun undoLast(connection: InputConnection): Boolean {
        val last = lastCommit ?: return false
        lastCommit = null
        val before = connection.getTextBeforeCursor(last.length, 0)?.toString()
        return before == last && connection.deleteSurroundingText(last.length, 0)
    }

    override fun onDestroy() {
        discard()
        super.onDestroy()
    }

    private fun discard() {
        active?.cancel()
        active = null
        held = false
        // Clear only our own composing span and only on its original target.
        val previous = composing
        composing = null
        if (previous != null && previous === currentInputConnection) previous.setComposingText("", 1)
    }

    private fun startTalking() {
        discard()
        val connection = currentInputConnection ?: return
        val info = currentInputEditorInfo ?: return
        val type = info.inputType
        val variation = type and (InputType.TYPE_MASK_CLASS or InputType.TYPE_MASK_VARIATION)
        if (variation == (InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD) ||
            variation == (InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD) ||
            variation == (InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD) ||
            variation == (InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD)) {
            setError(status, "dictation unavailable in password fields")
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            setError(status, "microphone permission needed — opening setup")
            startActivity(Intent(this, SetupActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return
        }
        val session = Engine.utterances.begin()
        if (session == null) {
            status.setTextColor(GREY)
            status.text = if (Engine.loading) "loading model…" else "model not loaded"
            if (!Engine.loading) Engine.load(this) { err -> if (err != null) setError(status, err) }
            return
        }
        mic.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
        status.setTextColor(Color.WHITE)
        // decide spacing before any composing text exists
        val before = connection.getTextBeforeCursor(200, 0)?.toString() ?: ""
        val sep = if (before.isEmpty() || before.last().isWhitespace()) "" else " "
        // debug: `adb shell touch <ext files>/debug` makes each capture land in last.wav
        val ext = getExternalFilesDir(null)
        val dbg = ext?.takeIf { java.io.File(it, "debug").exists() }?.let { java.io.File(it, "last.wav") }
        status.text = if (dbg == null) "listening…" else "debug recording to last.wav…"
        // what the text pass may do in this field
        val commands = Engine.commandsEnabled(this)
        val mode = if (Engine.fieldAware(this)) WritingMode.pick(type, info.imeOptions, info.packageName)
            else WritingMode.MINIMAL
        val flags = (if (Engine.polishEnabled(this)) KotobaNative.POLISH else 0) or
            (if (Engine.fillersEnabled(this)) KotobaNative.FILLERS else 0) or
            (if (commands) KotobaNative.COMMANDS else 0) or
            (if (commands && WritingMode.multiLine(type)) KotobaNative.NEWLINES else 0) or
            (mode shl KotobaNative.MODE_SHIFT)
        lateinit var d: Dictation
        fun accepts() = active === d && connection === currentInputConnection
        d = Dictation(
            session = session,
            debugWav = dbg,
            before = before,
            refineFlags = flags,
            onPartial = { p ->
                if (held && accepts()) {
                    if (connection.setComposingText(sep + p, 1)) composing = connection
                    status.text = if (dbg == null) p else "recording · $p"
                }
            },
            onFinal = { result, stats, heard ->
                if (accepts() && !held) {
                    val hadPreview = composing === connection
                    composing = null
                    discard()
                    // "scratch that" with nothing before it: take back the last dictation
                    val undo = result.startsWith(KotobaNative.UNDO)
                    val text = if (undo) result.substring(1) else result
                    var removed = false
                    if (undo) {
                        if (hadPreview) connection.setComposingText("", 1)
                        removed = undoLast(connection)
                    }
                    if (text.isNotEmpty()) {
                        // a line break needs no space in front of it; after an undo the
                        // text before the cursor changed, so look again
                        val lead = when {
                            text.startsWith("\n") -> ""
                            undo -> connection.getTextBeforeCursor(1, 0)?.toString()
                                .let { if (it.isNullOrEmpty() || it.last().isWhitespace()) "" else " " }
                            else -> sep
                        }
                        connection.commitText(lead + text, 1)
                        lastCommit = lead + text
                    } else if (hadPreview && !undo) connection.setComposingText("", 1)
                    status.setTextColor(GREY)
                    status.text = when {
                        text.isNotEmpty() -> stats
                        removed -> "removed last dictation"
                        undo -> "nothing to undo"
                        heard -> "nothing to type"
                        else -> "didn't catch that"
                    }
                }
            },
            onError = { e ->
                if (accepts()) {
                    discard()
                    setError(status, e)
                }
            },
        )
        held = true
        active = d
        d.start()
    }

    private fun stopTalking() {
        val d = active ?: return
        if (!held) return
        // Keep this exact owner until its final result or replacement.
        held = false
        d.release()
        status.text = "…"
    }

    private fun picker() {
        (getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker()
    }

    private fun idle() {
        if (!::status.isInitialized) return
        status.setTextColor(GREY)
        status.text = when {
            Engine.handle != 0L -> "Hold to talk · ${Engine.loadedModel}"
            Engine.loading -> "loading model…"
            else -> "Hold to talk"
        }
    }

    private fun setError(v: TextView, msg: String) {
        v.setTextColor(RED)
        v.text = msg
    }

    /** Run [f] on the main thread once the view exists. */
    private fun onStatus(f: (TextView) -> Unit) {
        android.os.Handler(mainLooper).post { if (::status.isInitialized) f(status) }
    }

    companion object {
        private val GREY = Color.parseColor("#9CA3AF")
        private val RED = Color.parseColor("#F87171")
    }
}
