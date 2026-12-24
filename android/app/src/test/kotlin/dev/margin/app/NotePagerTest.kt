package dev.margin.app

import android.app.Activity
import android.os.SystemClock
import android.view.MotionEvent
import android.view.MotionEvent.PointerCoords
import android.view.MotionEvent.PointerProperties
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper

/** Swipes flip notes only when they are meant to. Positions are fractions of the width. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w400dp-h800dp")
class NotePagerTest {
    private lateinit var pager: NotePager
    private val steps = ArrayList<Int>()
    private var zoomed = false

    @Before
    fun open() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val editor = NoteEditor(activity, Core.themes().first())
        editor.load("one\ntwo\nthree", null)
        pager = NotePager(activity, editor)
        pager.titleAt = { "Next note" }
        pager.onStep = { steps.add(it) }
        pager.onZoom = { zoomed = true }
        activity.setContentView(pager)
        ShadowLooper.idleMainLooper()
        assertTrue(pager.width > 0)
    }

    private fun send(start: Long, step: Int, action: Int, points: List<Pair<Float, Float>>) {
        val properties = Array(points.size) { PointerProperties().apply { id = it } }
        val coords = Array(points.size) {
            PointerCoords().apply { x = points[it].first * pager.width; y = points[it].second * pager.width }
        }
        val event = MotionEvent.obtain(
            start, start + step * 10L, action, points.size, properties, coords, 0, 0, 1f, 1f, 0, 0, 0, 0,
        )
        pager.dispatchTouchEvent(event)
        event.recycle()
    }

    /** Drags each finger from one place to another, through `via` when given. */
    private fun drag(vararg fingers: Pair<Pair<Float, Float>, Pair<Float, Float>>, via: Float? = null) {
        val start = SystemClock.uptimeMillis()
        val from = fingers.map { it.first }
        send(start, 0, MotionEvent.ACTION_DOWN, from.take(1))
        val second = 1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT
        if (fingers.size == 2) send(start, 0, MotionEvent.ACTION_POINTER_DOWN or second, from)
        var step = 0
        fun move(a: List<Pair<Float, Float>>, b: List<Pair<Float, Float>>) {
            for (i in 1..20) {
                val t = i / 20f
                send(start, ++step, MotionEvent.ACTION_MOVE, a.zip(b) { p, q ->
                    Pair(p.first + (q.first - p.first) * t, p.second + (q.second - p.second) * t)
                })
            }
        }
        val to = fingers.map { it.second }
        if (via != null) {
            val turn = from.map { Pair(via, it.second) }
            move(from, turn)
            move(turn, to)
        } else {
            move(from, to)
        }
        if (fingers.size == 2) send(start, step, MotionEvent.ACTION_POINTER_UP or second, to)
        send(start, step, MotionEvent.ACTION_UP, to.take(1))
        ShadowLooper.idleMainLooper()
    }

    @Test
    fun `a long level swipe flips in both directions`() {
        drag((0.9f to 0.5f) to (0.2f to 0.52f))
        drag((0.1f to 0.5f) to (0.8f to 0.5f))
        assertEquals(listOf(1, -1), steps)
    }

    @Test
    fun `short, slanted, edge and taken back swipes do nothing`() {
        drag((0.8f to 0.5f) to (0.5f to 0.5f))
        drag((0.9f to 0.3f) to (0.2f to 0.8f))
        drag((0.01f to 0.5f) to (0.9f to 0.5f))
        drag((0.9f to 0.5f) to (0.8f to 0.5f), via = 0.2f)
        assertEquals(emptyList<Int>(), steps)
        assertEquals(0f, pager.scroll.translationX)
    }

    @Test
    fun `one finger does not flip a note with a selection`() {
        pager.editor.requestFocus()
        pager.editor.setSelection(0, 3)
        drag((0.9f to 0.5f) to (0.2f to 0.5f))
        assertEquals(emptyList<Int>(), steps)
    }

    @Test
    fun `two fingers flip while editing, and a pinch only zooms`() {
        pager.editor.requestFocus()
        pager.editor.setSelection(0, 3)
        drag((0.7f to 0.4f) to (0.3f to 0.4f), (0.8f to 0.7f) to (0.4f to 0.7f))
        assertEquals(listOf(1), steps)
        assertEquals(false, zoomed)
        drag((0.45f to 0.5f) to (0.1f to 0.5f), (0.55f to 0.5f) to (0.9f to 0.5f))
        assertEquals(listOf(1), steps)
        assertEquals(true, zoomed)
    }
}
