package dev.margin.app

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.SystemClock
import android.text.Editable
import android.text.InputType
import android.text.Layout
import android.text.Selection
import android.text.SpannableStringBuilder
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.ScrollView
import android.widget.Toast
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

/** Which formatting applies at the caret, by command name. */
typealias Formats = Set<String>

/**
 * The note editor: the platform's text field (keyboard, selection, spell
 * checker, accessibility) over the plain markdown, styled by [Styler], with
 * checkboxes, code blocks, images and margin results painted around the text.
 * Offsets are always offsets in the markdown.
 */
@SuppressLint("ViewConstructor", "AppCompatCustomView")
class NoteEditor(context: Context, palette: Palette) : EditText(context) {
    /** The text changed by the user. */
    var onEdited: () -> Unit = {}
    /** The caret, the text or the undo history moved. */
    var onState: () -> Unit = {}
    /** A Ctrl shortcut the editor does not handle; true when taken. */
    var onShortcut: (KeyEvent) -> Boolean = { false }

    // The platform constructor calls back into this class before these are set.
    private var ready = false
    private var internal = false

    var doc = Core.analyze("")
        private set
    private val images = Images(this)
    private var styler = Styler(palette, 1f)
    private var caret = CaretContext()
    /** Lines whose result goes under the text, for lack of room beside it. */
    private var below = emptySet<Int>()

    var palette = palette
        set(value) {
            field = value
            applyLook()
        }

    /** Body size in sp. */
    var bodySize = 16f
        set(value) {
            if (field == value) return
            field = value
            applyLook()
        }

    private val unit get() = styler.unit
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val resultPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { fontFeatureSettings = "tnum" }
    private val path = Path()

    init {
        background = null
        gravity = Gravity.TOP or Gravity.START
        includeFontPadding = false
        isFallbackLineSpacing = false
        breakStrategy = Layout.BREAK_STRATEGY_SIMPLE
        hyphenationFrequency = Layout.HYPHENATION_FREQUENCY_NONE
        isSaveEnabled = false
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
        imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        hint = "Start writing…"
        addTextChangedListener(Watcher())
        ready = true
        applyLook()
    }

    private fun applyLook() {
        val sp = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 1f, resources.displayMetrics)
        styler = Styler(palette, bodySize * sp / Styler.BODY)
        setTextSize(TypedValue.COMPLEX_UNIT_PX, Styler.BODY * unit)
        typeface = RunSpan.typeface(mono = false, weight = 400, italic = false)
        setTextColor(palette.text)
        setHintTextColor(palette.placeholder)
        highlightColor = palette.selection
        setTextCursorDrawable(Caret())
        for (handle in listOf(textSelectHandle, textSelectHandleLeft, textSelectHandleRight)) {
            handle?.mutate()?.setTint(palette.accent)
        }
        val side = styler.px(22f)
        setPadding(side, styler.px(10f), side, styler.px(96f))
        restyle()
    }

    // ---- Notes ---------------------------------------------------------------------

    /** What a note keeps while another one is open. */
    class Memory(val anchor: Int, val head: Int, val undo: ArrayDeque<EditState>, val redo: ArrayDeque<EditState>)

    fun remember() = Memory(selectionStart, selectionEnd, undo, redo)

    fun load(text: String, memory: Memory?) {
        undo = memory?.undo ?: ArrayDeque()
        redo = memory?.redo ?: ArrayDeque()
        lastEdit = null
        doc = Core.analyze(text)
        caret = CaretContext()
        below = emptySet()
        val styled = SpannableStringBuilder(text)
        Styler.apply(styled, spans())
        quietly {
            setText(styled, BufferType.EDITABLE)
            val length = text.length
            setSelection((memory?.anchor ?: length).coerceIn(0, length), (memory?.head ?: length).coerceIn(0, length))
        }
        caretMoved()
        onState()
    }

    private inline fun quietly(block: () -> Unit) {
        val before = internal
        internal = true
        try {
            block()
        } finally {
            internal = before
        }
    }

    private var windowFocused: (() -> Unit)? = null

    /** Runs `action` once the window can show a keyboard: a starting app has no focus yet. */
    fun whenWindowFocused(action: () -> Unit) {
        if (hasWindowFocus()) post(action) else windowFocused = action
    }

    override fun onWindowFocusChanged(focused: Boolean) {
        super.onWindowFocusChanged(focused)
        if (focused) windowFocused?.let { post(it) }
        windowFocused = null
    }

    // ---- Styling -------------------------------------------------------------------

    private val contentWidth get() = width - compoundPaddingLeft - compoundPaddingRight

    private fun imageSize(line: Line) =
        line.image?.let { images.size(it, line.imageWidth * unit, contentWidth, 22f * Styler.BODY * unit) }

    private fun spans(): List<Triple<Int, Int, Any>> {
        val out = ArrayList<Triple<Int, Int, Any>>()
        val resultRow = styler.px(Styler.BODY * 1.35f)
        doc.lines.forEachIndexed { i, line ->
            val image = imageSize(line)
            // A paragraph's span covers its line break too.
            val end = minOf(line.end + 1, doc.length)
            if (line.start < end) {
                val spec = styler.spec(doc, i, caret, if (i in below) resultRow else 0, image?.second ?: 0)
                out += Triple(line.start, end, spec)
            }
            styler.runs(doc, i, caret, image != null) { from, to, key -> out += Triple(from, to, key) }
        }
        return out
    }

    /** Applies the spans of [doc], then again when a result had to move under its text. */
    private fun restyle() {
        val text = text ?: return
        if (doc.length != text.length) return
        quietly {
            beginBatchEdit()
            Styler.apply(text, spans())
            endBatchEdit()
        }
        fitResults()
        invalidate()
    }

    private fun fitResults() {
        val layout = layout ?: return
        val text = text ?: return
        if (contentWidth <= 0 || layout.text.length != doc.length) return
        setResultPaint()
        val crowded = doc.lines.indices.filterTo(HashSet()) { i ->
            val line = doc.lines[i]
            line.result != null &&
                layout.getLineRight(layout.getLineForOffset(line.end)) + 16f * unit +
                resultPaint.measureText(line.result) > contentWidth
        }
        if (crowded != below) {
            below = crowded
            quietly { Styler.apply(text, spans()) }
        }
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        // Images and results depend on the width; spans cannot change during layout.
        if (width != oldWidth) post { restyle() }
    }

    /** The calculator's rates changed. */
    fun recalculate() {
        doc = Core.analyze(text.toString())
        restyle()
    }

    /** An image finished loading, or appeared on disk. */
    fun imagesChanged() = restyle()

    override fun onFocusChanged(focused: Boolean, direction: Int, previous: Rect?) {
        super.onFocusChanged(focused, direction, previous)
        if (ready) caretMoved()
    }

    override fun onSelectionChanged(start: Int, end: Int) {
        super.onSelectionChanged(start, end)
        if (ready && !internal && doc.length == length()) caretMoved()
    }

    private var lastCaret = 0

    private fun caretMoved() {
        val head = selectionEnd.coerceAtLeast(0)
        val index = doc.lineAt(head)
        val line = doc.lines[index]
        // List markers are drawn, not typed: the caret skips them.
        if (selectionStart == head && line.isList && head < line.content.start) {
            val leaving = !touching && lastCaret == line.content.start && index > 0
            val to = if (leaving) line.start - 1 else line.content.start
            post { if (selectionStart == head && selectionEnd == head && to <= length()) setSelection(to) }
        }
        lastCaret = head
        var next = CaretContext()
        if (isFocused) {
            val span = line.spans.indexOfFirst { it.style == "c" && head in it.range.start..it.range.end }
            next = CaretContext(
                rawLine = if (line.kind == "heading" || line.kind == "rule") index else -1,
                openCode = doc.codeAt(index)?.open ?: -1,
                spanLine = if (span >= 0) index else -1,
                openSpan = span,
            )
        }
        if (next != caret) {
            caret = next
            restyle()
        }
        onState()
    }

    fun formats(): Formats {
        val head = selectionEnd.coerceIn(0, doc.length)
        val line = doc.lines[doc.lineAt(head)]
        val out = HashSet<String>()
        when (line.kind) {
            "heading" -> out += "heading${line.value}"
            "code", "fence" -> out += "codeblock"
            "bullet", "ordered", "task", "quote" -> out += line.kind
        }
        for (span in line.spans) if (head > span.range.start && head < span.range.end) {
            when (span.style) {
                "b" -> out += "bold"
                "i" -> out += "italic"
                "bi" -> out += listOf("bold", "italic")
                "s" -> out += "strike"
                "c" -> out += "code"
                "l" -> out += "link"
            }
        }
        return out
    }

    // ---- Editing -------------------------------------------------------------------

    private var undo = ArrayDeque<EditState>()
    private var redo = ArrayDeque<EditState>()
    /** The kind, end and time of the last typed edit: the next one may join its undo step. */
    private var lastEdit: Triple<String, Int, Long>? = null

    val canUndo get() = undo.isNotEmpty()
    val canRedo get() = redo.isNotEmpty()

    private fun state() = EditState(text.toString(), selectionStart.coerceAtLeast(0), selectionEnd.coerceAtLeast(0))

    private fun record(before: EditState) {
        undo.addLast(before)
        if (undo.size > 200) undo.removeFirst()
        redo.clear()
    }

    fun undo() = step(undo, redo)
    fun redo() = step(redo, undo)

    private fun step(from: ArrayDeque<EditState>, to: ArrayDeque<EditState>) {
        val state = from.removeLastOrNull() ?: return
        to.addLast(state())
        lastEdit = null
        show(state)
    }

    /** Runs a core editing command on the selection, as one undo step. */
    fun command(name: String, arg: Any? = null) {
        val before = state()
        edit(before, Core.command(before.text, before.anchor, before.head, name, arg))
    }

    private fun edit(before: EditState, after: EditState) {
        if (after.text != before.text) {
            record(before)
            lastEdit = null
        }
        show(after)
    }

    /** Makes the text and selection those of `state`, touching only what differs. */
    private fun show(state: EditState) {
        val editable = text ?: return
        val old = editable.toString()
        val new = state.text
        val changed = old != new
        quietly {
            if (changed) {
                var start = old.commonPrefixWith(new).length
                var tail = old.substring(start).commonSuffixWith(new.substring(start)).length
                if (start > 0 && old[start - 1].isHighSurrogate()) start--
                if (tail > 0 && old[old.length - tail].isLowSurrogate()) tail--
                clearComposingText()
                editable.replace(start, old.length - tail, new, start, new.length - tail)
                doc = Core.analyze(new)
            }
            Selection.setSelection(editable, state.anchor.coerceIn(0, new.length), state.head.coerceIn(0, new.length))
        }
        if (changed) {
            restyle()
            onEdited()
        }
        caretMoved()
    }

    /** What typing in the field did, and the list behavior it stands for. */
    private inner class Watcher : TextWatcher {
        private var before = EditState("", 0, 0)
        private var start = 0
        private var removed = 0
        private var added = 0

        override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) {
            if (ready && !internal) before = state()
        }

        override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) {
            if (internal) return
            this.start = start
            removed = before
            added = count
        }

        override fun afterTextChanged(s: Editable) {
            if (!ready || internal) return
            val old = before.text
            val gone = old.substring(start, start + removed)
            val typed = s.substring(start, start + added)

            val replacement = when {
                typed == gone + "\n" -> {
                    val at = start + removed
                    Core.command(old, at, at, "newline")
                }
                typed.isEmpty() && removed == 1 -> backspace(old, start)
                else -> null
            }
            if (replacement != null) {
                record(before)
                lastEdit = null
                // A plain Enter is already in the field.
                if (replacement.text == s.toString()) typedText(replacement.text) else show(replacement)
                return
            }

            val kind = if (added > removed) "insert" else "delete"
            val now = SystemClock.uptimeMillis()
            val joins = lastEdit?.let { (k, at, time) ->
                k == kind && now - time < 1000 && abs(at - (start + removed)) <= 1 + removed
            } ?: false
            if (!joins) record(before)
            lastEdit = Triple(kind, start + added, now)
            typedText(s.toString())
        }

        private fun typedText(text: String) {
            doc = Core.analyze(text)
            restyle()
            caretMoved()
            onEdited()
        }

        /** Deleting back into a drawn marker outdents or removes it; into an image, removes the image. */
        private fun backspace(old: String, at: Int): EditState? {
            if (doc.length != old.length) return null
            val index = doc.lineAt(at)
            val line = doc.lines[index]
            if (line.isList && at + 1 == line.content.start) {
                if (line.level > 0) return Core.command(old, at + 1, at + 1, "outdent")
                return EditState(old.removeRange(line.start, line.content.start), line.start, line.start)
            }
            if (line.image != null && imageSize(line) != null) {
                val end = minOf(line.end + 1, old.length)
                return EditState(old.removeRange(line.start, end), line.start, line.start)
            }
            return null
        }
    }

    override fun onTextContextMenuItem(id: Int): Boolean = when (id) {
        android.R.id.paste -> super.onTextContextMenuItem(android.R.id.pasteAsPlainText)
        android.R.id.undo -> true.also { undo() }
        android.R.id.redo -> true.also { redo() }
        else -> super.onTextContextMenuItem(id)
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        if (code == KeyEvent.KEYCODE_TAB && !event.isCtrlPressed) {
            command(if (event.isShiftPressed) "outdent" else "indent")
            return true
        }
        return super.onKeyDown(code, event)
    }

    /** The desktop shortcuts, with Ctrl for ⌘. */
    override fun onKeyShortcut(code: Int, event: KeyEvent): Boolean {
        if (event.isCtrlPressed) {
            val shift = event.isShiftPressed
            val command = when {
                event.isAltPressed -> when (code) {
                    KeyEvent.KEYCODE_1 -> "heading1"
                    KeyEvent.KEYCODE_2 -> "heading2"
                    KeyEvent.KEYCODE_3 -> "heading3"
                    KeyEvent.KEYCODE_0 -> "body"
                    KeyEvent.KEYCODE_C -> "codeblock"
                    else -> null
                }
                shift -> when (code) {
                    KeyEvent.KEYCODE_X -> "strike"
                    KeyEvent.KEYCODE_7 -> "ordered"
                    KeyEvent.KEYCODE_8 -> "bullet"
                    KeyEvent.KEYCODE_9 -> "task"
                    KeyEvent.KEYCODE_PERIOD -> "quote"
                    else -> null
                }
                else -> when (code) {
                    KeyEvent.KEYCODE_B -> "bold"
                    KeyEvent.KEYCODE_I -> "italic"
                    KeyEvent.KEYCODE_E -> "code"
                    KeyEvent.KEYCODE_L -> "link"
                    KeyEvent.KEYCODE_ENTER -> "toggle"
                    else -> null
                }
            }
            if (command != null) return true.also { command(command) }
            if (code == KeyEvent.KEYCODE_Z) return true.also { if (shift) redo() else undo() }
            if (onShortcut(event)) return true
        }
        return super.onKeyShortcut(code, event)
    }

    // ---- Painting ------------------------------------------------------------------

    private var copiedLine = -1

    private fun setResultPaint() {
        resultPaint.textSize = Styler.BODY * unit
        resultPaint.typeface = RunSpan.typeface(mono = false, weight = 400, italic = false)
        resultPaint.color = palette.result
        resultPaint.textAlign = Paint.Align.LEFT
    }

    /** Top of line `i`'s first row of text, under the space above it. */
    private fun Layout.textTop(i: Int): Float {
        val above = if (i == 0) 0 else styler.spec(doc, i, caret, 0, 0).above
        return getLineTop(getLineForOffset(doc.lines[i].start)) + above.toFloat()
    }

    private fun Layout.bottomOf(i: Int) = getLineBottom(getLineForOffset(doc.lines[i].end)).toFloat()

    override fun onDraw(canvas: Canvas) {
        val layout = layout
        if (!ready || layout == null || layout.text.length != doc.length || doc.length == 0) {
            return super.onDraw(canvas)
        }
        val clip = canvas.clipBounds
        val left = compoundPaddingLeft.toFloat()
        val top = extendedPaddingTop.toFloat()
        val first = doc.lineAt(layout.getLineStart(layout.getLineForVertical((clip.top - top).toInt())))
        val last = doc.lineAt(layout.getLineStart(layout.getLineForVertical((clip.bottom - top).toInt())))

        canvas.save()
        canvas.translate(left, top)
        drawBehind(canvas, layout, first..last)
        canvas.restore()
        super.onDraw(canvas)
        canvas.save()
        canvas.translate(left, top)
        for (i in first..last) drawAround(canvas, layout, i)
        drag?.let { drawDrag(canvas, layout, it) }
        canvas.restore()
    }

    private fun drawBehind(canvas: Canvas, layout: Layout, visible: IntRange) {
        val width = contentWidth.toFloat()
        for (block in doc.code) {
            val end = block.last(doc.lines.size)
            if (block.open > visible.last || end < visible.first) continue
            val rect = RectF(0f, layout.textTop(block.open), width, layout.bottomOf(end))
            fill(palette.codeBg)
            canvas.drawRoundRect(rect, 8f * unit, 8f * unit, paint)
            stroke(palette.codeBorder, maxOf(1f, unit * 0.75f))
            canvas.drawRoundRect(rect, 8f * unit, 8f * unit, paint)
        }
        fill(palette.inlineCodeBg)
        for (i in visible) {
            val line = doc.lines[i]
            if (line.isCode) continue
            for (span in line.spans) if (span.style == "c") {
                val from = layout.getLineForOffset(span.range.start)
                val to = layout.getLineForOffset(span.range.end)
                for (row in from..to) {
                    val x0 = if (row == from) layout.getPrimaryHorizontal(span.range.start) else layout.getLineLeft(row)
                    val x1 = if (row == to) layout.getPrimaryHorizontal(span.range.end) else layout.getLineRight(row)
                    val base = layout.getLineBaseline(row)
                    canvas.drawRoundRect(x0, base - 14f * unit, x1, base + 4.5f * unit, 4f * unit, 4f * unit, paint)
                }
            }
        }
    }

    private fun drawAround(canvas: Canvas, layout: Layout, i: Int) {
        val line = doc.lines[i]
        val row = layout.getLineForOffset(line.start)
        val baseline = layout.getLineBaseline(row).toFloat()
        val column = styler.markerX(line)
        when (line.kind) {
            "bullet" -> {
                fill(palette.bullet)
                canvas.drawCircle(column + 7f * unit, baseline - 15f * 0.3f * unit, 2.5f * unit, paint)
            }
            "ordered" -> {
                setResultPaint()
                resultPaint.color = palette.textDim
                val label = text!!.substring(line.marker.start, line.marker.end).trim()
                val x = styler.textX(line) - 8.5f * unit - resultPaint.measureText(label)
                canvas.drawText(label, maxOf(x, column), baseline, resultPaint)
            }
            "task" -> drawCheckbox(canvas, column, baseline, line.value == 1L)
            "quote" -> {
                fill(palette.border)
                val bottom = layout.bottomOf(i)
                canvas.drawRoundRect(0f, layout.textTop(i), 3f * unit, bottom, 1.5f * unit, 1.5f * unit, paint)
            }
            "rule" -> if (caret.rawLine != i) {
                stroke(palette.border, unit)
                val y = (layout.getLineTop(row) + layout.getLineBottom(row)) / 2f
                canvas.drawLine(0f, y, contentWidth.toFloat(), y, paint)
            }
            "fence" -> doc.codeAt(i)?.let { if (it.open == i) drawCodeHeader(canvas, baseline, line, i) }
        }
        val image = imageSize(line)
        if (image != null) {
            val y = layout.textTop(i) + 4f * unit
            images.draw(canvas, line.image!!, RectF(0f, y, image.first.toFloat(), y + image.second), 6f * unit)
        }
        if (line.result != null) {
            val rect = resultBounds(layout, i) ?: return
            if (copiedLine == i) {
                fill(palette.accentWash)
                canvas.drawRoundRect(rect, 6f * unit, 6f * unit, paint)
            }
            setResultPaint()
            canvas.drawText(line.result, rect.left + 6f * unit, resultBaseline(layout, i), resultPaint)
        }
    }

    private fun drawCheckbox(canvas: Canvas, x: Float, baseline: Float, checked: Boolean) {
        val side = 14f * unit
        val y = baseline - 15f * 0.711f * unit / 2 - side / 2
        val radius = 4.5f * unit
        if (!checked) {
            val inset = 0.75f * unit
            stroke(palette.checkboxStroke, 1.5f * unit)
            canvas.drawRoundRect(
                x + inset, y + inset, x + side - inset, y + side - inset, radius - inset, radius - inset, paint,
            )
            return
        }
        fill(Styler.fade(palette.checkbox))
        canvas.drawRoundRect(x, y, x + side, y + side, radius, radius, paint)
        stroke(palette.checkMark, 1.75f * unit)
        path.rewind()
        path.moveTo(x + 3.8f * unit, y + 7.3f * unit)
        path.lineTo(x + 6.1f * unit, y + 9.6f * unit)
        path.lineTo(x + 10.3f * unit, y + 4.6f * unit)
        canvas.drawPath(path, paint)
    }

    private fun drawCodeHeader(canvas: Canvas, baseline: Float, line: Line, i: Int) {
        setResultPaint()
        resultPaint.textSize = 11.5f * unit
        resultPaint.color = if (copiedLine == i) palette.accent else palette.textDim
        val copy = if (copiedLine == i) "Copied" else "Copy"
        canvas.drawText(copy, contentWidth - 12f * unit - resultPaint.measureText(copy), baseline, resultPaint)
        if (caret.openCode != i && line.language != null) {
            resultPaint.color = palette.textDim
            canvas.drawText(line.language, 12f * unit, baseline, resultPaint)
        }
    }

    private fun resultBaseline(layout: Layout, i: Int): Float {
        val row = layout.getLineForOffset(doc.lines[i].end)
        val extra = if (i in below) styler.px(Styler.BODY * 1.35f) else 0
        return (layout.getLineBaseline(row) + extra).toFloat()
    }

    /** The result's box, 6 pt wider than its text on each side. */
    private fun resultBounds(layout: Layout, i: Int): RectF? {
        val result = doc.lines[i].result ?: return null
        setResultPaint()
        val right = contentWidth + 6f * unit
        val base = resultBaseline(layout, i)
        return RectF(right - resultPaint.measureText(result) - 12f * unit, base - 16f * unit, right, base + 6f * unit)
    }

    private fun fill(color: Int) {
        paint.style = Paint.Style.FILL
        paint.color = color
    }

    private fun stroke(color: Int, width: Float) {
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = width
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeJoin = Paint.Join.ROUND
        paint.color = color
    }

    /** The accent caret, as tall as its row of text without the space around the line. */
    private inner class Caret : Drawable() {
        private val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = palette.accent }

        override fun draw(canvas: Canvas) {
            val box = RectF(bounds)
            val layout = layout
            if (layout != null && doc.length == length() && doc.length > 0) {
                val head = selectionEnd.coerceIn(0, doc.length)
                val i = doc.lineAt(head)
                val row = layout.getLineForOffset(head)
                val spec = styler.spec(doc, i, caret, if (i in below) styler.px(Styler.BODY * 1.35f) else 0, 0)
                if (row == layout.getLineForOffset(doc.lines[i].start)) box.top += spec.above
                if (row == layout.getLineForOffset(doc.lines[i].end)) box.bottom -= spec.below
            }
            canvas.drawRoundRect(box, box.width() / 2, box.width() / 2, ink)
        }

        override fun getIntrinsicWidth() = styler.px(2f).coerceAtLeast(2)
        override fun setAlpha(alpha: Int) { ink.alpha = alpha }
        override fun setColorFilter(filter: ColorFilter?) { ink.colorFilter = filter }
        @Deprecated("Deprecated in Java")
        override fun getOpacity() = PixelFormat.TRANSLUCENT
    }

    // ---- Touch ---------------------------------------------------------------------

    /** Something painted that a touch can press. */
    private sealed interface Target {
        val line: Int
        data class Marker(override val line: Int) : Target
        data class Result(override val line: Int) : Target
        data class CopyCode(override val line: Int) : Target
    }

    /** A list item on its way to `drop` (the core's answer; null where it cannot land). */
    private class Drag(val line: Int, var drop: JSONObject? = null)

    private var touching = false
    private var pressed: Target? = null
    private var drag: Drag? = null
    /** A list item is being moved. */
    val isDragging get() = drag != null
    private var downX = 0f
    private var downY = 0f
    private val slop = ViewConfiguration.get(context).scaledTouchSlop

    private fun targetAt(x: Float, y: Float): Target? {
        val layout = layout ?: return null
        if (doc.length != length() || doc.length == 0) return null
        val cx = x - compoundPaddingLeft
        val cy = y - extendedPaddingTop
        if (cy < 0 || cy > layout.height) return null
        val i = doc.lineAt(layout.getLineStart(layout.getLineForVertical(cy.toInt())))
        val line = doc.lines[i]
        resultBounds(layout, i)?.let {
            it.inset(-6f * unit, -4f * unit)
            if (it.contains(cx, cy)) return Target.Result(i)
        }
        if (line.kind == "fence" && doc.codeAt(i)?.open == i && cx > contentWidth - 64f * unit) return Target.CopyCode(i)
        if (line.isList && cx > styler.markerX(line) - 22f * unit && cx < styler.textX(line) - 2f * unit) {
            return Target.Marker(i)
        }
        return null
    }

    private val startDrag = Runnable {
        val target = pressed as? Target.Marker ?: return@Runnable
        drag = Drag(target.line)
        parent?.requestDisallowInterceptTouchEvent(true)
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        invalidate()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        // The caret lands on ACTION_UP, inside `super`.
        touching = event.actionMasked != MotionEvent.ACTION_CANCEL
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            downX = event.x
            downY = event.y
            pressed = targetAt(event.x, event.y)
            if (pressed is Target.Marker) postDelayed(startDrag, ViewConfiguration.getLongPressTimeout().toLong())
        }
        val target = pressed ?: return super.onTouchEvent(event).also {
            if (event.actionMasked == MotionEvent.ACTION_UP) touching = false
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                val moving = drag
                if (moving != null) dragTo(moving, event.x, event.y)
                else if (abs(event.x - downX) > slop || abs(event.y - downY) > slop) removeCallbacks(startDrag)
            }
            MotionEvent.ACTION_UP -> {
                removeCallbacks(startDrag)
                val moving = drag
                if (moving != null) drop(moving)
                else if (abs(event.x - downX) <= slop && abs(event.y - downY) <= slop) press(target)
                release()
            }
            MotionEvent.ACTION_CANCEL -> {
                removeCallbacks(startDrag)
                release()
            }
        }
        return true
    }

    private fun release() {
        touching = false
        pressed = null
        drag = null
        invalidate()
    }

    private fun press(target: Target) {
        val line = doc.lines.getOrNull(target.line) ?: return
        when (target) {
            is Target.Marker -> if (line.kind == "task") {
                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                command("toggle", target.line)
            } else {
                requestFocus()
                setSelection(line.content.start)
            }
            is Target.Result -> copy(line.copy ?: return, target.line)
            is Target.CopyCode -> {
                val block = doc.codeAt(target.line) ?: return
                val lines = doc.lines.subList(block.open + 1, block.close ?: doc.lines.size)
                if (lines.isNotEmpty()) copy(text!!.substring(lines.first().start, lines.last().end), target.line)
            }
        }
    }

    private fun copy(value: String, line: Int) {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Margin", value))
        // Android 13 and later show what was copied themselves.
        if (Build.VERSION.SDK_INT < 33) Toast.makeText(context, "Copied $value", Toast.LENGTH_SHORT).show()
        performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        copiedLine = line
        invalidate()
        postDelayed({ if (copiedLine == line) { copiedLine = -1; invalidate() } }, 900)
    }

    private fun dragTo(drag: Drag, x: Float, y: Float) {
        val layout = layout ?: return
        val cy = y - extendedPaddingTop
        var target = doc.lines.size
        var fraction = 0.5f
        var past = false
        if (cy < layout.height) {
            target = doc.lineAt(layout.getLineStart(layout.getLineForVertical(cy.toInt().coerceAtLeast(0))))
            val top = layout.textTop(target)
            fraction = ((cy - top) / (layout.bottomOf(target) - top)).coerceIn(0f, 1f)
            past = x - compoundPaddingLeft > styler.textX(doc.lines[target]) + 22f * unit
        }
        drag.drop = Core.call(
            "drop", "text" to text.toString(), "dragged" to drag.line, "target" to target,
            "fraction" to fraction.toDouble(), "past" to past,
        ) as JSONObject?
        scrollNear(y)
        invalidate()
    }

    /** Scrolls the note while an item is held near the top or bottom edge. */
    private fun scrollNear(y: Float) {
        val scroll = parent as? ScrollView ?: return
        val edge = 64f * unit
        val seen = y - scroll.scrollY
        val step = (10f * unit).roundToInt()
        if (seen < edge) scroll.scrollBy(0, -step) else if (seen > scroll.height - edge) scroll.scrollBy(0, step)
    }

    private fun drop(drag: Drag) {
        val drop = drag.drop ?: return
        val before = state()
        val after = Core.call(
            "move", "text" to before.text, "anchor" to before.anchor, "head" to before.head,
            "dragged" to drag.line, "nest" to drop.getBoolean("nest"), "line" to drop.getInt("line"),
            "indent" to drop.getInt("indent"),
        ) as JSONObject
        performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        edit(before, EditState(after))
    }

    private fun drawDrag(canvas: Canvas, layout: Layout, drag: Drag) {
        val width = contentWidth.toFloat()
        val dragged = doc.lines.getOrNull(drag.line) ?: return
        fill(palette.accentWash)
        canvas.drawRoundRect(
            styler.markerX(dragged) - 6f * unit, layout.textTop(drag.line), width, layout.bottomOf(drag.line),
            6f * unit, 6f * unit, paint,
        )
        val drop = drag.drop ?: return
        val before = drop.getInt("before")
        val y = if (before < doc.lines.size) layout.textTop(before) - 4f * unit else layout.bottomOf(doc.lines.size - 1)
        val x = drop.getInt("indent") / 2 * 22f * unit
        stroke(palette.accent, 2f * unit)
        canvas.drawLine(x, y, width, y, paint)
    }
}
