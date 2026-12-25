package dev.margin.app

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper

/** Types into the editor through the connection a keyboard uses. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class NoteEditorTest {
    private lateinit var editor: NoteEditor
    private lateinit var keyboard: InputConnection

    @Before
    fun open() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        editor = NoteEditor(activity, Core.themes().first())
        activity.setContentView(NotePager(activity, editor))
        editor.requestFocus()
        load("")
        keyboard = editor.onCreateInputConnection(EditorInfo())!!
    }

    private val text get() = editor.text.toString()

    /** `|` marks the caret. */
    private fun load(marked: String) {
        editor.load(marked.replace("|", ""), null)
        if ('|' in marked) editor.setSelection(marked.indexOf('|'))
        ShadowLooper.idleMainLooper()
    }

    private fun shown() = text.substring(0, editor.selectionStart) + "|" + text.substring(editor.selectionStart)

    private fun type(value: String) {
        for (char in value) keyboard.commitText(char.toString(), 1)
        ShadowLooper.idleMainLooper()
    }

    private fun backspace() {
        keyboard.deleteSurroundingText(1, 0)
        ShadowLooper.idleMainLooper()
    }

    @Test
    fun `a typed calculation gets its result`() {
        type("20% of 50")
        assertEquals("10", editor.doc.lines[0].result)
        type("\nbuy 2 eggs")
        assertNull(editor.doc.lines[1].result)
    }

    @Test
    fun `enter continues a task list and ends it on an empty item`() {
        load("- [x] Tea|")
        type("\n")
        assertEquals("- [x] Tea\n- [ ] |", shown())
        type("Milk\n")
        assertEquals("- [x] Tea\n- [ ] Milk\n- [ ] |", shown())
        type("\n")
        assertEquals("- [x] Tea\n- [ ] Milk\n|", shown())
    }

    @Test
    fun `enter that arrives with the composed word continues the list too`() {
        load("- a|")
        keyboard.setComposingRegion(2, 3)
        keyboard.commitText("a\n", 1)
        assertEquals("- a\n- |", shown())
    }

    @Test
    fun `backspace at the start of an item removes its drawn marker`() {
        load("- a\n  - [ ] |b")
        backspace()
        assertEquals("- a\n- [ ] |b", shown())
        backspace()
        assertEquals("- a\n|b", shown())
        backspace()
        assertEquals("- a|b", shown())
    }

    @Test
    fun `the caret never rests inside a drawn marker`() {
        load("one\n- [ ] two|")
        editor.setSelection(6)
        ShadowLooper.idleMainLooper()
        assertEquals("one\n- [ ] |two", shown())
        editor.setSelection(9)
        ShadowLooper.idleMainLooper()
        assertEquals("moving left leaves the line", "one|\n- [ ] two", shown())
    }

    @Test
    fun `undo and redo step over typing and commands`() {
        type("milk")
        editor.command("bold")
        assertEquals("**milk**", text)
        editor.undo()
        assertEquals("milk", text)
        editor.undo()
        assertEquals("", text)
        assertFalse(editor.canUndo)
        editor.redo()
        editor.redo()
        assertEquals("**milk**", text)
        assertFalse(editor.canRedo)
        type("!")
        assertTrue(editor.canUndo)
    }

    @Test
    fun `formats follow the caret`() {
        load("## a **b|c** d")
        assertEquals(setOf("heading2", "bold"), editor.formats())
    }

    @Test
    fun `spans cover the text and are kept while it does not change`() {
        load("# T\n- [x] a `b` **c**\n```rust\nlet x;\n```\n---\n> q\nRent: 12 // c|")
        val spans = editor.text.getSpans(0, text.length, Styled::class.java).toSet()
        assertEquals(editor.doc.lines.size, spans.count { it is LineSpan })
        type("0")
        val kept = editor.text.getSpans(0, text.length, Styled::class.java).filter { it in spans }
        assertTrue("typing in the last line keeps the others", kept.size >= spans.size - 5)
    }

    @Test
    fun `every kind of line draws, at any width`() {
        load("# T\n- [x] a `b`\n- b\n1. c\n```rust\nlet x;\n```\n---\n> q\n\n![](x.png)\nRent: 1200 * 3 // 🧮\n|")
        for (width in listOf(1080, 200)) {
            val exactly = View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY)
            editor.measure(exactly, View.MeasureSpec.UNSPECIFIED)
            editor.layout(0, 0, width, editor.measuredHeight)
            ShadowLooper.idleMainLooper()
            editor.draw(Canvas(Bitmap.createBitmap(width, editor.measuredHeight, Bitmap.Config.ARGB_8888)))
        }
    }
}
