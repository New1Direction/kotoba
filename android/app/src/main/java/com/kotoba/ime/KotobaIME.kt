package com.kotoba.ime

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.inputmethodservice.InputMethodService
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.ImageButton
import android.widget.TextView

/** Kotlin shell only: UI + audio plumbing. All recognition lives in Rust. */
class KotobaIME : InputMethodService() {
    private lateinit var status: TextView
    private lateinit var mic: ImageButton
    private var active: Dictation? = null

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

        mic.setOnTouchListener { b, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> { b.isPressed = true; startTalking(); true }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> { b.isPressed = false; stopTalking(); true }
                else -> true
            }
        }
        switchKb.setOnClickListener {
            if (!switchToPreviousInputMethod()) picker()
        }
        switchKb.setOnLongClickListener { picker(); true }
        return v
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        if (Engine.loadedModel != Engine.wantedModel(this)) Engine.load(this)
        idle()
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        active?.release()
        active = null
        super.onFinishInputView(finishingInput)
    }

    private fun startTalking() {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            setError(status, "microphone permission needed — opening setup")
            startActivity(Intent(this, SetupActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return
        }
        if (Engine.handle == 0L) {
            status.setTextColor(GREY)
            status.text = if (Engine.loading) "loading model…" else "model not loaded"
            if (!Engine.loading) Engine.load(this) { err -> if (err != null) setError(status, err) }
            return
        }
        mic.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
        status.setTextColor(Color.WHITE)
        status.text = "listening…"
        // decide spacing before any composing text exists
        val before = currentInputConnection?.getTextBeforeCursor(200, 0)?.toString() ?: ""
        val sep = if (before.isEmpty() || before.last().isWhitespace()) "" else " "
        // debug: `adb shell touch <ext files>/debug` makes each capture land in last.wav
        val ext = getExternalFilesDir(null)
        val dbg = ext?.takeIf { java.io.File(it, "debug").exists() }?.let { java.io.File(it, "last.wav") }
        val d = Dictation(
            debugWav = dbg,
            polishContext = if (Engine.polishEnabled(this)) before else null,
            onPartial = { p ->
                if (active != null) {
                    currentInputConnection?.setComposingText(sep + p, 1)
                    status.text = p
                }
            },
            onFinal = { text, stats ->
                currentInputConnection?.commitText(if (text.isEmpty()) "" else sep + text, 1)
                status.setTextColor(GREY)
                status.text = if (text.isEmpty()) "didn't catch that" else stats
            },
            onError = { e ->
                currentInputConnection?.finishComposingText()
                setError(status, e)
            },
        )
        active = d
        d.start()
    }

    private fun stopTalking() {
        val d = active ?: return
        active = null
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
