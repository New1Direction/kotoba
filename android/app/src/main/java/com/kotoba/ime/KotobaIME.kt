package com.kotoba.ime

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.inputmethodservice.InputMethodService
import android.os.Handler
import android.os.SystemClock
import android.text.SpannableString
import android.text.Spanned
import android.text.TextPaint
import android.text.method.LinkMovementMethod
import android.text.style.ClickableSpan
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.ImageButton
import android.widget.ScrollView
import android.widget.TextView

/** All view state belongs to one input view on the main thread. */
class KotobaIME : InputMethodService() {
    private lateinit var panel: View
    private lateinit var status: TextView
    private lateinit var mic: ImageButton
    private lateinit var transcript: TextView
    private val main by lazy { Handler(mainLooper) }
    private var active: Dictation? = null
    private var composing: InputConnection? = null
    private var recording = false
    private var tap = false
    private var tapSession = false
    private var review = false
    private var deadline = 0L
    private var debugRecording = false
    private var lastCommit: String? = null
    private data class Pending(
        val owner: InputConnection, val result: Transcript, val before: String, val selection: String,
    )
    private var pending: Pending? = null
    private var original = false
    private var trim: ReviewTrim? = null

    override fun onCreate() {
        super.onCreate()
        loadModel()
    }

    private fun loadModel() {
        Engine.load(this) { err ->
            main.post {
                if (::panel.isInitialized && active == null && pending == null) {
                    if (err == null) idle() else message(err, true)
                }
            }
        }
    }

    @SuppressLint("ClickableViewAccessibility", "InflateParams")
    override fun onCreateInputView(): View {
        discard()
        panel = layoutInflater.inflate(R.layout.ime, null)
        status = panel.findViewById(R.id.status)
        mic = panel.findViewById(R.id.mic)
        transcript = panel.findViewById(R.id.transcript)
        // TalkBack's click always works as a start/stop pair, even in hold mode.
        mic.setOnClickListener {
            if (recording) stopTalking() else if (active == null) startTalking(true)
        }
        mic.setOnTouchListener { button, event ->
            if (tap) return@setOnTouchListener false
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    button.isPressed = true
                    if (active == null) startTalking(false)
                }
                MotionEvent.ACTION_UP -> { button.isPressed = false; stopTalking() }
                MotionEvent.ACTION_CANCEL -> { button.isPressed = false; cancel() }
            }
            true
        }
        panel.findViewById<View>(R.id.gesture).setOnClickListener {
            Engine.setTap(this, !tap)
            idle()
        }
        panel.findViewById<View>(R.id.output_mode).setOnClickListener {
            val mode = Engine.outputMode(this).next()
            Engine.setOutputMode(this, mode)
            idle()
            message(when (mode) {
                OutputMode.FORMAT -> "Dictionary, commands and field formatting"
                OutputMode.ORIGINAL -> "Original words · No commands or edits"
                OutputMode.POLISH -> "Review any changes before inserting"
            })
        }
        panel.findViewById<View>(R.id.review).setOnClickListener {
            Engine.setReview(this, !review)
            idle()
        }
        panel.findViewById<View>(R.id.settings).setOnClickListener { openSetup() }
        panel.findViewById<View>(R.id.switch_kb).apply {
            setOnClickListener { cancel(); if (!switchToPreviousInputMethod()) picker() }
            setOnLongClickListener { cancel(); picker(); true }
        }
        panel.findViewById<View>(R.id.undo).setOnClickListener {
            val removed = currentInputConnection?.let { undoLast(it) } ?: false
            message(if (removed) "Removed last dictation" else "Nothing to undo")
        }
        panel.findViewById<View>(R.id.cancel).setOnClickListener { cancel() }
        panel.findViewById<View>(R.id.reject).setOnClickListener { cancel() }
        panel.findViewById<View>(R.id.original).setOnClickListener {
            trim = null
            original = !original
            displayReview()
        }
        panel.findViewById<View>(R.id.trim).setOnClickListener {
            val edit = pending?.result?.choice(original) ?: return@setOnClickListener
            val starting = trim == null
            trim = if (starting) ReviewTrim.create(edit.text) else null
            displayReview()
            if (starting && trim == null) message("Use shorter phrases to trim individual words")
        }
        panel.findViewById<View>(R.id.accept).setOnClickListener {
            val p = pending ?: return@setOnClickListener
            val chosen = p.result.choice(original)
            val edit = trim?.let { chosen.copy(text = it.result()) } ?: chosen
            if (!edit.undo && edit.text.isEmpty()) return@setOnClickListener
            discard()
            idle()
            if (p.owner !== currentInputConnection || context(p.owner) != p.before ||
                p.owner.getSelectedText(0)?.toString().orEmpty() != p.selection) {
                message("Text field changed. Dictate again.", true)
            } else {
                insert(p.owner, edit, p.before, false)
            }
        }
        idle()
        return panel
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        discard()
        super.onStartInputView(info, restarting)
        if (Engine.loadedModel != Engine.wantedModel(this)) loadModel()
        idle()
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        discard()
        super.onFinishInputView(finishingInput)
    }

    override fun onStartInput(info: EditorInfo?, restarting: Boolean) {
        discard()
        lastCommit = null
        super.onStartInput(info, restarting)
    }

    override fun onFinishInput() {
        discard()
        lastCommit = null
        super.onFinishInput()
    }

    override fun onWindowHidden() {
        discard()
        super.onWindowHidden()
    }

    override fun onDestroy() {
        discard()
        main.removeCallbacksAndMessages(null)
        super.onDestroy()
    }

    private fun context(c: InputConnection) = c.getTextBeforeCursor(200, 0)?.toString() ?: ""

    private fun undoLast(c: InputConnection): Boolean {
        val last = lastCommit ?: return false
        lastCommit = null
        if (!c.getSelectedText(0).isNullOrEmpty()) return false
        return c.getTextBeforeCursor(last.length, 0)?.toString() == last &&
            c.deleteSurroundingText(last.length, 0)
    }

    private fun discard() {
        main.removeCallbacks(tick)
        active?.cancel()
        active = null
        recording = false
        pending = null
        trim = null
        original = false
        if (::panel.isInitialized) {
            transcript.movementMethod = null
            transcript.text = ""
            status.text = ""
            mic.isActivated = false
            mic.isPressed = false
        }
        val previous = composing
        composing = null
        if (previous != null && previous === currentInputConnection) previous.setComposingText("", 1)
    }

    private fun cancel() {
        discard()
        idle()
        message("Cancelled")
    }

    private val tick = object : Runnable {
        override fun run() {
            if (!recording) return
            val seconds = (deadline - SystemClock.elapsedRealtime() + 999) / 1000
            if (seconds <= 0) { stopTalking(); return }
            val hint = if (tapSession) "Tap to stop" else "Release to finish"
            val label = if (debugRecording) "Recording to last.wav" else "Listening"
            message("$label · $hint · ${seconds}s")
            main.postDelayed(this, 1000)
        }
    }

    private fun startTalking(handsFree: Boolean) {
        val connection = currentInputConnection ?: return
        val info = currentInputEditorInfo ?: return
        val type = info.inputType
        if (WritingMode.isPassword(type)) {
            message("Dictation unavailable in password fields", true)
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            message("Allow the microphone in setup", true)
            openSetup()
            return
        }
        if (Engine.loadedModel != Engine.wantedModel(this)) {
            message("Preparing speech recognition…")
            if (!Engine.loading) loadModel()
            return
        }
        val session = Engine.utterances.begin()
        if (session == null) {
            message("Preparing speech recognition…")
            if (!Engine.loading) loadModel()
            return
        }
        mic.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
        val before = context(connection)
        // Replacing a selection with composing text would lose it on cancel.
        val selection = connection.getSelectedText(0)?.toString().orEmpty()
        val mode = Engine.outputMode(this)
        val localPreview = review || selection.isNotEmpty() || mode == OutputMode.POLISH
        val dbg = (if (BuildConfig.LOCAL_TOOLS) getExternalFilesDir(null) else null)?.takeIf { java.io.File(it, "debug").exists() }
            ?.let { java.io.File(it, "last.wav") }
        debugRecording = dbg != null
        tapSession = handsFree
        val limit = CaptureLimit.seconds(handsFree)
        lateinit var d: Dictation
        fun accepts() = active === d && connection === currentInputConnection
        d = Dictation(
            session = session,
            debugWav = dbg,
            before = before,
            refineFlags = Engine.refineFlags(this, type, info.imeOptions, info.packageName),
            maxSeconds = limit,
            onLimit = { if (accepts()) stopTalking() },
            onPartial = { p ->
                if (recording && accepts()) {
                    if (localPreview) {
                        transcript.text = p
                        panel.findViewById<ScrollView>(R.id.preview).fullScroll(View.FOCUS_DOWN)
                    } else {
                        val preview = Transcript.Edit(p, false).insertion(before.lastOrNull())
                        if (connection.setComposingText(preview, 1)) composing = connection
                    }
                }
            },
            onFinal = { result ->
                if (accepts() && !recording) {
                    val hadPreview = composing === connection
                    val confirm = result.raw.isNotEmpty() && mode.needsReview(review, selection.isNotEmpty(), result)
                    // A spoken undo always requires approval. Remove its live preview first.
                    if (!confirm) composing = null
                    discard()
                    idle()
                    if (confirm) {
                        pending = Pending(connection, result, before, selection)
                        displayReview()
                    } else {
                        insert(connection, result.choice(false), before, hadPreview)
                        if (result.raw.isEmpty()) message("Didn't catch that. Try again.")
                    }
                }
            },
            onError = { error ->
                if (accepts()) {
                    discard()
                    idle()
                    message(error, true)
                }
            },
        )
        recording = true
        active = d
        mic.isActivated = true
        mic.contentDescription = "Stop dictation"
        show(R.id.options, false)
        show(R.id.undo, false)
        show(R.id.cancel, true)
        show(R.id.preview, localPreview)
        deadline = SystemClock.elapsedRealtime() + limit * 1000L
        tick.run()
        d.start()
    }

    private fun stopTalking() {
        if (!recording) return
        recording = false
        main.removeCallbacks(tick)
        active?.release()
        mic.isActivated = false
        mic.isEnabled = false
        message("Finishing…")
    }

    private fun displayReview() {
        val result = pending?.result ?: return
        val edit = result.choice(original)
        show(R.id.options, false)
        show(R.id.controls, false)
        show(R.id.preview, true)
        show(R.id.actions, true)
        message(if (original) "Original speech" else "Review before inserting")
        transcript.movementMethod = null
        transcript.text = edit.preview()
        val draft = trim
        panel.findViewById<Button>(R.id.trim).apply {
            visibility = if (!edit.undo && ReviewTrim.available(edit.text)) View.VISIBLE else View.GONE
            setText(if (draft == null) R.string.trim else R.string.reset_trim)
        }
        panel.findViewById<ScrollView>(R.id.preview).scrollTo(0, 0)
        panel.findViewById<Button>(R.id.original).apply {
            visibility = if (result.cleaned == result.raw && !result.undo) View.GONE else View.VISIBLE
            text = if (original) "See cleaned" else "See original"
        }
        panel.findViewById<Button>(R.id.accept).apply {
            text = when {
                !edit.undo -> "Insert"
                edit.text.isEmpty() -> "Remove"
                else -> "Replace"
            }
            isEnabled = edit.undo || edit.text.isNotEmpty()
            alpha = if (isEnabled) 1f else 0.45f
        }
        if (draft != null) showTrim(draft)
    }

    // Runs only while the user explicitly edits a completed review.
    private fun showTrim(draft: ReviewTrim) {
        val styled = SpannableString(draft.source)
        draft.ranges.forEachIndexed { i, range ->
            styled.setSpan(object : ClickableSpan() {
                override fun onClick(widget: View) {
                    if (trim !== draft) return
                    draft.toggle(i)
                    showTrim(draft)
                }
                override fun updateDrawState(ds: TextPaint) {
                    ds.isUnderlineText = false
                    ds.isStrikeThruText = draft.omitted(i)
                    ds.color = if (draft.omitted(i)) Color.rgb(252, 165, 165) else Color.WHITE
                }
            }, range.first, range.last + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        transcript.movementMethod = LinkMovementMethod.getInstance()
        transcript.text = styled
        message(getString(R.string.trim_hint, draft.count))
        panel.findViewById<Button>(R.id.accept).apply {
            isEnabled = draft.count < draft.ranges.size
            alpha = if (isEnabled) 1f else 0.45f
        }
    }

    private fun insert(c: InputConnection, edit: Transcript.Edit, before: String, preview: Boolean) {
        if (preview && (edit.undo || edit.text.isEmpty())) c.setComposingText("", 1)
        val removed = edit.undo && undoLast(c)
        if (edit.text.isEmpty()) {
            message(when {
                removed -> "Removed last dictation"
                edit.undo -> "Nothing to undo"
                else -> "Nothing to insert"
            })
            return
        }
        val text = edit.insertion((if (removed) context(c) else before).lastOrNull())
        if (c.commitText(text, 1)) {
            lastCommit = text
            message("Inserted · Tap the arrow to undo")
        } else {
            lastCommit = null
            if (preview) c.setComposingText("", 1)
            message("This field declined the text", true)
        }
    }

    private fun openSetup() {
        startActivity(Intent(this, SetupActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    private fun picker() {
        (getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker()
    }

    private fun show(id: Int, visible: Boolean) {
        panel.findViewById<View>(id).visibility = if (visible) View.VISIBLE else View.GONE
    }

    private fun idle() {
        if (!::panel.isInitialized) return
        tap = Engine.tapEnabled(this)
        review = Engine.reviewEnabled(this)
        show(R.id.options, true)
        show(R.id.controls, true)
        show(R.id.undo, true)
        show(R.id.preview, false)
        show(R.id.actions, false)
        show(R.id.cancel, false)
        panel.findViewById<Button>(R.id.output_mode).apply {
            val mode = Engine.outputMode(this@KotobaIME)
            text = mode.label
            contentDescription = "Output style, ${mode.label}. Switch to ${mode.next().label}"
        }
        panel.findViewById<Button>(R.id.gesture).text = if (tap) "Tap" else "Hold"
        panel.findViewById<Button>(R.id.review).apply {
            text = if (review) "Review on" else "Review off"
            setTextColor(if (review) Color.parseColor("#FBBF24") else Color.WHITE)
        }
        mic.isEnabled = true
        val action = if (tap) "Tap to talk" else "Hold to talk"
        mic.contentDescription = action
        message(if (Engine.loading && Engine.handle == 0L) "Preparing speech recognition…" else action)
    }

    private fun message(text: String, error: Boolean = false) {
        status.setTextColor(if (error) Color.parseColor("#FCA5A5") else Color.parseColor("#CBD5E1"))
        status.text = text
    }
}
