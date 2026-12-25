package dev.margin.app

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.ViewConfiguration
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.abs
import kotlin.math.hypot

/**
 * The open note: scrolls it, slides to the previous or next one on a
 * horizontal swipe and zooms the text on a pinch.
 *
 * A swipe is deliberate: two fingers at any time, or one finger while the
 * keyboard is closed (with it open, a drag moves the caret). It has to be
 * long and level, speed does not count, and a label names the note it leads
 * to, lit with a tick once letting go would open it. Going back cancels.
 */
@SuppressLint("ViewConstructor", "ClickableViewAccessibility")
class NotePager(context: Context, val editor: NoteEditor) : FrameLayout(context) {
    /** Opens the note `step` (-1 or 1) away; false at either end. */
    var onStep: (Int) -> Boolean = { false }
    /** The title of the note `step` away; null at either end. */
    var titleAt: (Int) -> String? = { null }
    var onZoom: (Float) -> Unit = {}

    val scroll = ScrollView(context).apply {
        isFillViewport = true
        isVerticalScrollBarEnabled = false
        // Text fades out at both edges, and the caret is kept clear of them.
        isVerticalFadingEdgeEnabled = true
        setFadingEdgeLength(dp(56f).toInt())
        overScrollMode = OVER_SCROLL_IF_CONTENT_SCROLLS
        addView(editor, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    private val label = TextView(context).apply {
        textSize = 14f
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        setPadding(dp(16f).toInt(), dp(10f).toInt(), dp(16f).toInt(), dp(10f).toInt())
        alpha = 0f
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    /** What the fingers down are doing. */
    private enum class Gesture {
        /** One finger that may still become a swipe. */
        Maybe,
        /** Two fingers that may become a swipe or a pinch. */
        Pair,
        Swipe,
        Pinch,
        /** Something else: scrolling, selecting, moving the caret. */
        Other,
    }

    private var gesture = Gesture.Other
    private var fingers = 1
    private var downX = 0f
    private var downY = 0f
    private var downSpan = 0f
    private var distance = 0f
    /** The swipe is long enough: letting go opens the next note. */
    private var armed = false
    private val slop = ViewConfiguration.get(context).scaledTouchSlop

    private val pinch = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScale(detector: ScaleGestureDetector): Boolean {
            if (gesture == Gesture.Pinch) onZoom(detector.scaleFactor)
            return true
        }
    })

    init {
        // Takes the focus when the keyboard closes, so no caret stays in the note.
        isFocusableInTouchMode = true
        descendantFocusability = FOCUS_AFTER_DESCENDANTS
        addView(scroll, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        addView(label, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
    }

    private fun dp(value: Float) = value * resources.displayMetrics.density

    private val keyboardOpen
        get() = ViewCompat.getRootWindowInsets(this)?.isVisible(WindowInsetsCompat.Type.ime()) == true

    // ---- Recognizing -------------------------------------------------------------------

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            // The screen's edges belong to Android's back gesture.
            val atEdge = event.x < dp(24f) || event.x > width - dp(24f)
            val free = !keyboardOpen && !editor.hasSelection() && !atEdge
            gesture = if (free) Gesture.Maybe else Gesture.Other
            fingers = 1
            downX = event.x
            downY = event.y
        }
        return super.dispatchTouchEvent(event)
    }

    /** The text field claims horizontal drags for its caret; a possible swipe goes first. */
    override fun requestDisallowInterceptTouchEvent(disallow: Boolean) {
        if (disallow && gesture == Gesture.Maybe && !editor.isDragging && !editor.hasSelection()) return
        super.requestDisallowInterceptTouchEvent(disallow)
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> pinch.onTouchEvent(event)
            MotionEvent.ACTION_POINTER_DOWN -> {
                startPair(event)
                pinch.onTouchEvent(event)
                return true
            }
            MotionEvent.ACTION_MOVE -> if (gesture == Gesture.Maybe) {
                val dx = abs(event.x - downX)
                val dy = abs(event.y - downY)
                val held = event.eventTime - event.downTime > ViewConfiguration.getLongPressTimeout()
                if (dy > slop || held || editor.isDragging) {
                    gesture = Gesture.Other
                } else if (dx > 1.5f * slop && dx > 2 * dy) {
                    startSwipe(event.x)
                }
            }
        }
        return gesture == Gesture.Swipe
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        pinch.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_POINTER_DOWN ->
                if (gesture == Gesture.Swipe || event.pointerCount > 2) cancel() else startPair(event)
            MotionEvent.ACTION_MOVE -> {
                if (gesture == Gesture.Pair && event.pointerCount == 2) decidePair(event)
                if (gesture == Gesture.Swipe && event.pointerCount == fingers) follow(middle(event) - downX)
            }
            // Lifting the first of two fingers lets go.
            MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_UP -> {
                if (gesture == Gesture.Swipe) release()
                gesture = Gesture.Other
            }
            MotionEvent.ACTION_CANCEL -> cancel()
        }
        return true
    }

    private fun middle(event: MotionEvent) =
        if (event.pointerCount > 1) (event.getX(0) + event.getX(1)) / 2 else event.x

    private fun span(event: MotionEvent) = hypot(event.getX(0) - event.getX(1), event.getY(0) - event.getY(1))

    private fun startPair(event: MotionEvent) {
        gesture = Gesture.Pair
        fingers = 2
        downX = middle(event)
        downY = (event.getY(0) + event.getY(1)) / 2
        downSpan = span(event)
    }

    private fun decidePair(event: MotionEvent) {
        val dx = abs(middle(event) - downX)
        val dy = abs((event.getY(0) + event.getY(1)) / 2 - downY)
        val spread = abs(span(event) - downSpan)
        if (dx > 1.5f * slop && dx > 1.5f * dy && dx > 1.5f * spread) startSwipe(middle(event))
        else if (spread > 2 * slop) gesture = Gesture.Pinch
    }

    // ---- Swiping -----------------------------------------------------------------------

    private fun startSwipe(x: Float) {
        gesture = Gesture.Swipe
        downX = x
        distance = 0f
        armed = false
        scroll.animate().cancel()
        label.animate().cancel()
    }

    /** How far a swipe has to go; two fingers are deliberate enough for less. */
    private val reach get() = width * if (fingers == 2) 0.14f else 0.24f

    private fun follow(dx: Float) {
        distance = dx
        val step = if (dx < 0) 1 else -1
        val title = titleAt(step)
        // At either end the note barely gives.
        scroll.translationX = dx * if (title == null) 0.12f else 0.55f
        val ready = title != null && abs(dx) >= reach
        if (ready != armed) {
            armed = ready
            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        }
        if (title == null) {
            label.alpha = 0f
            return
        }
        showLabel(step, title)
        label.alpha = (abs(dx) / reach).coerceIn(0f, 1f)
    }

    private fun showLabel(step: Int, title: String) {
        val palette = editor.palette
        label.text = if (step > 0) "$title  →" else "←  $title"
        label.setTextColor(if (armed) palette.surface else palette.text)
        label.background = GradientDrawable().apply {
            cornerRadius = dp(20f)
            // The popover color without its transparency.
            setColor(if (armed) palette.accent else palette.popover or (0xff shl 24))
            setStroke(dp(1f).toInt(), palette.popoverBorder)
        }
        label.maxWidth = (width * 0.7f).toInt()
        val side = if (step > 0) Gravity.RIGHT else Gravity.LEFT
        val params = label.layoutParams as LayoutParams
        if (params.gravity != side or Gravity.CENTER_VERTICAL) {
            params.gravity = side or Gravity.CENTER_VERTICAL
            params.setMargins(dp(14f).toInt(), 0, dp(14f).toInt(), 0)
            label.layoutParams = params
        }
    }

    private fun release() {
        if (armed) slide(if (distance < 0) 1 else -1) else settle()
        armed = false
    }

    private fun cancel() {
        if (gesture == Gesture.Swipe) settle()
        gesture = Gesture.Other
        armed = false
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        // The keyboard opened: keep the line being written above it.
        if (height < oldHeight && editor.isFocused) post { editor.bringPointIntoView(editor.selectionEnd) }
    }

    private fun settle() {
        scroll.animate().translationX(0f).alpha(1f).setDuration(SLIDE_MS).setInterpolator(ease).start()
        label.animate().alpha(0f).setDuration(SLIDE_MS).start()
    }

    /** Slides this note out, opens the one `step` away and slides it in. */
    fun slide(step: Int) {
        label.animate().alpha(0f).setDuration(SLIDE_MS).start()
        scroll.animate().translationX(-step * width * 0.4f).alpha(0f).setDuration(SLIDE_MS / 2).setInterpolator(ease)
            .withEndAction {
                if (onStep(step)) scroll.translationX = step * width * 0.4f
                settle()
            }.start()
    }

    private companion object {
        const val SLIDE_MS = 180L
        val ease = DecelerateInterpolator()
    }
}
