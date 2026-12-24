package dev.margin.app

import android.graphics.Color
import android.text.Spannable
import android.text.Spanned
import kotlin.math.roundToInt

/** What the caret reveals: the markers of its line, its code block's fences, its code span's ticks. */
data class CaretContext(
    val rawLine: Int = -1,
    val openCode: Int = -1,
    val spanLine: Int = -1,
    val openSpan: Int = -1,
)

/**
 * Lays a [Doc] out as spans, with the desktop editor's metrics
 * (`crates/margin/src/theme.rs` and `editor/layout.rs`), in points at a
 * 15 pt body that [unit] turns into pixels.
 */
class Styler(val palette: Palette, val unit: Float) {
    fun px(points: Float) = (points * unit).roundToInt()

    private fun size(line: Line) = unit * when (line.kind) {
        "heading" -> when (line.value) { 1L -> 22f; 2L -> 19f; 3L -> 17f; else -> 15f }
        "code", "fence" -> CODE_SIZE
        else -> BODY
    }

    private fun gap(previous: Line, next: Line): Float {
        if (previous.kind == "blank" || next.kind == "blank") return 0f
        val before = if (next.isList) 4f else 0f
        return when {
            previous.kind == "heading" -> maxOf(6f, before)
            previous.isList -> 4f + before
            previous.isCode && !next.isCode -> CODE_MARGIN
            next.kind == "fence" && !previous.isCode -> CODE_MARGIN
            else -> before
        }
    }

    /** x of the marker column of a list line, and of its text. */
    fun markerX(line: Line) = line.level * 22f * unit
    fun textX(line: Line): Float {
        val digits = if (line.kind == "ordered") line.marker.end - line.marker.start - 1 else 0
        return markerX(line) + maxOf(22.5f, digits * 8.5f + 6f) * unit
    }

    /** `below`: pixels kept under a line for a result that does not fit beside its text. */
    fun spec(doc: Doc, index: Int, caret: CaretContext, below: Int, imageHeight: Int): LineSpec {
        val line = doc.lines[index]
        val above = if (index == 0) 0f else gap(doc.lines[index - 1], line)
        val row = when {
            line.kind == "blank" && index < doc.lines.size - 1 -> 16.5f
            line.kind == "heading" -> size(line) / unit * 1.4f
            line.kind == "fence" && doc.codeAt(index)?.close == index ->
                if (caret.openCode == doc.codeAt(index)?.open) CODE_ROW else 10f
            line.kind == "fence" -> CODE_ROW + 8f
            line.kind == "code" -> CODE_ROW
            else -> BODY * 1.35f
        }
        val indent = when {
            line.isList -> textX(line).roundToInt()
            line.isCode || line.kind == "quote" -> px(12f)
            else -> 0
        }
        return LineSpec(indent, if (imageHeight > 0) imageHeight + px(8f) else px(row), px(above), below)
    }

    private class Layer(val start: Int, val end: Int, val apply: (RunStyle) -> RunStyle)

    /** The spans of line `index`: (start, end, span key). */
    fun runs(doc: Doc, index: Int, caret: CaretContext, isImage: Boolean, out: (Int, Int, Any) -> Unit) {
        val line = doc.lines[index]
        if (line.start == line.end) return
        if (isImage) return out(line.start, line.end, 1)
        val p = palette
        val raw = caret.rawLine == index
        val layers = ArrayList<Layer>()
        val gaps = ArrayList<Triple<Int, Int, Int>>()
        var base = RunStyle(p.text, size(line))
        val inOpenCode = line.isCode && doc.codeAt(index)?.open == caret.openCode
        when (line.kind) {
            "heading" -> base = base.copy(weight = 600)
            "quote" -> base = base.copy(color = p.textDim)
            "code" -> base = base.copy(mono = true, color = p.codeText)
            "fence" -> base = base.copy(mono = true, color = if (inOpenCode) p.marker else Color.TRANSPARENT)
            "rule" -> base = base.copy(color = if (raw) p.marker else Color.TRANSPARENT)
        }
        if (line.isList || (line.kind == "heading" && !raw)) {
            gaps += Triple(line.start, line.content.start, 0)
        } else if (!line.isCode && line.kind != "rule") {
            layers += Layer(line.marker.start, line.marker.end) { it.copy(color = p.marker) }
        }
        for (dim in line.dim) layers += Layer(dim.start, dim.end) { it.copy(color = p.textDim) }
        if (!line.isCode) line.spans.forEachIndexed { i, span ->
            layers += Layer(span.range.start, span.range.end) {
                when (span.style) {
                    "b" -> it.copy(weight = 700)
                    "i" -> it.copy(italic = true)
                    "bi" -> it.copy(weight = 700, italic = true)
                    "s" -> it.copy(strike = true)
                    "c" -> it.copy(mono = true, color = p.codeText, size = it.size * 0.9f)
                    else -> it.copy(color = p.accent, underline = true)
                }
            }
            val hidden = span.style == "c" && !(index == caret.spanLine && i == caret.openSpan)
            for (marker in span.markers) {
                if (hidden) gaps += Triple(marker.start, marker.end, px(4f))
                else layers += Layer(marker.start, marker.end) { it.copy(color = p.marker, underline = false) }
            }
        }

        val cuts = sortedSetOf(line.start, line.end)
        for (layer in layers) { cuts += layer.start; cuts += layer.end }
        for (gap in gaps) { cuts += gap.first; cuts += gap.second }
        val plain = RunStyle(p.text, BODY * unit)
        var start = line.start
        var style: RunStyle? = null
        fun flush(end: Int) {
            style?.let { if (it != plain && start < end) out(start, end, it) }
        }
        for ((from, to) in cuts.zipWithNext()) {
            val gap = gaps.any { it.first <= from && to <= it.second }
            var next: RunStyle? = null
            if (!gap) {
                next = base
                for (layer in layers) if (layer.start <= from && to <= layer.end) next = layer.apply(next!!)
                if (line.kind == "task" && line.value == 1L) next = next!!.copy(color = fade(next.color))
            }
            if (next != style) {
                flush(from)
                start = from
                style = next
            }
        }
        flush(line.end)
        for ((from, to, width) in gaps) if (from < to) out(from, to, width)
    }

    companion object {
        const val BODY = 15f
        const val CODE_SIZE = 13.5f
        const val CODE_ROW = CODE_SIZE * 1.5f
        const val CODE_MARGIN = 6f
        const val DONE = 0.55f

        /** A done task's opacity. */
        fun fade(color: Int) = Color.argb(
            (Color.alpha(color) * DONE).roundToInt(), Color.red(color), Color.green(color), Color.blue(color),
        )

        /** Replaces the editor's spans on `text` with `wanted`, keeping those that did not change. */
        fun apply(text: Spannable, wanted: List<Triple<Int, Int, Any>>) {
            val missing = LinkedHashSet(wanted)
            for (span in text.getSpans(0, text.length, Styled::class.java)) {
                val place = Triple(text.getSpanStart(span), text.getSpanEnd(span), span.key)
                if (!missing.remove(place)) text.removeSpan(span)
            }
            for ((start, end, key) in missing) {
                val span: Any = when (key) {
                    is LineSpec -> LineSpan(key)
                    is RunStyle -> RunSpan(key)
                    else -> GapSpan(key as Int)
                }
                text.setSpan(span, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
    }
}
