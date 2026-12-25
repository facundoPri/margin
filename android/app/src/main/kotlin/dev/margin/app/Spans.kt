package dev.margin.app

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.Layout
import android.text.Spanned
import android.text.TextPaint
import android.text.style.LeadingMarginSpan
import android.text.style.LineHeightSpan
import android.text.style.MetricAffectingSpan
import android.text.style.ReplacementSpan
import android.text.style.UpdateLayout
import kotlin.math.roundToInt

/** A span the editor owns; two with equal keys look the same, so they are reused. */
interface Styled {
    val key: Any
}

data class RunStyle(
    val color: Int,
    val size: Float,
    val weight: Int = 400,
    val italic: Boolean = false,
    val mono: Boolean = false,
    val strike: Boolean = false,
    val underline: Boolean = false,
)

/** How a run of characters looks. */
class RunSpan(override val key: RunStyle) : MetricAffectingSpan(), Styled {
    override fun updateMeasureState(paint: TextPaint) {
        paint.textSize = key.size
        paint.typeface = typeface(key.mono, key.weight, key.italic)
    }

    override fun updateDrawState(paint: TextPaint) {
        updateMeasureState(paint)
        paint.color = key.color
        // Never cleared: the keyboard underlines the word it is composing.
        if (key.strike) paint.isStrikeThruText = true
        if (key.underline) paint.isUnderlineText = true
    }

    companion object {
        private val faces = HashMap<Triple<Boolean, Int, Boolean>, Typeface>()

        fun typeface(mono: Boolean, weight: Int, italic: Boolean): Typeface =
            faces.getOrPut(Triple(mono, weight, italic)) {
                Typeface.create(if (mono) Typeface.MONOSPACE else Typeface.SANS_SERIF, weight, italic)
            }
    }
}

/** Hides the characters under it, leaving `key` pixels. */
class GapSpan(override val key: Int) : ReplacementSpan(), Styled {
    override fun getSize(
        paint: Paint, text: CharSequence?, start: Int, end: Int, metrics: Paint.FontMetricsInt?,
    ): Int {
        if (metrics != null) paint.getFontMetricsInt(metrics)
        return key
    }

    override fun draw(
        canvas: Canvas, text: CharSequence?, start: Int, end: Int,
        x: Float, top: Int, y: Int, bottom: Int, paint: Paint,
    ) = Unit
}

/** A paragraph's indent, its row height and the space above and below it, in pixels. */
data class LineSpec(val indent: Int, val row: Int, val above: Int, val below: Int)

class LineSpan(override val key: LineSpec) : LeadingMarginSpan, LineHeightSpan, UpdateLayout, Styled {
    override fun getLeadingMargin(first: Boolean) = key.indent

    override fun drawLeadingMargin(
        canvas: Canvas, paint: Paint, x: Int, dir: Int, top: Int, baseline: Int, bottom: Int,
        text: CharSequence, start: Int, end: Int, first: Boolean, layout: Layout?,
    ) = Unit

    override fun chooseHeight(
        text: CharSequence, start: Int, end: Int, spanStartV: Int, lineHeight: Int,
        metrics: Paint.FontMetricsInt,
    ) {
        val spanned = text as Spanned
        val lead = key.row - (metrics.descent - metrics.ascent)
        metrics.ascent -= (lead / 2f).roundToInt()
        metrics.descent = metrics.ascent + key.row
        if (start <= spanned.getSpanStart(this)) metrics.ascent -= key.above
        if (end >= spanned.getSpanEnd(this)) metrics.descent += key.below
        metrics.top = metrics.ascent
        metrics.bottom = metrics.descent
    }
}
