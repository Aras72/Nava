package com.nava.tv

import android.content.Context
import android.view.View
import android.view.ViewGroup

/**
 * Minimal wrapping row layout (like a desktop FlowLayout) built on plain framework classes.
 * Children are laid out left-to-right and wrap to a new row when they no longer fit, so the
 * language chips in Settings stay compact and keep adding rows cleanly as more languages arrive.
 */
class FlowLayout(context: Context) : ViewGroup(context) {

    var horizontalSpacing: Int = 0
    var verticalSpacing: Int = 0

    override fun generateDefaultLayoutParams(): LayoutParams =
        MarginLayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT)

    override fun checkLayoutParams(p: LayoutParams?): Boolean = p is MarginLayoutParams

    override fun generateLayoutParams(p: LayoutParams): LayoutParams = MarginLayoutParams(p)

    override fun generateLayoutParams(attrs: android.util.AttributeSet?): LayoutParams =
        MarginLayoutParams(context, attrs)

    private fun visibleChildren(): List<View> {
        val out = ArrayList<View>(childCount)
        for (i in 0 until childCount) {
            val c = getChildAt(i)
            if (c.visibility != GONE) out.add(c)
        }
        return out
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val widthMode = MeasureSpec.getMode(widthMeasureSpec)
        val widthSize = MeasureSpec.getSize(widthMeasureSpec)
        val avail = if (widthMode == MeasureSpec.UNSPECIFIED) Int.MAX_VALUE / 4
        else (widthSize - paddingLeft - paddingRight).coerceAtLeast(1)

        val kids = visibleChildren()
        for (c in kids) {
            val lp = c.layoutParams
            val cw = getChildMeasureSpec(
                MeasureSpec.makeMeasureSpec(avail, MeasureSpec.AT_MOST),
                paddingLeft + paddingRight, lp.width
            )
            val ch = getChildMeasureSpec(heightMeasureSpec, paddingTop + paddingBottom, lp.height)
            c.measure(cw, ch)
        }

        val widths = kids.map { it.measuredWidth }
        val rows = wrapRows(widths, horizontalSpacing, avail)
        var total = 0
        var maxRowWidth = 0
        for (row in rows) {
            if (row.isEmpty()) continue
            var w = 0
            var h = 0
            for (idx in row) {
                w += widths[idx]
                h = maxOf(h, kids[idx].measuredHeight)
            }
            w += horizontalSpacing * (row.size - 1)
            maxRowWidth = maxOf(maxRowWidth, w)
            total += h
        }
        if (rows.size > 1) total += verticalSpacing * (rows.size - 1)

        val measuredW = resolveSize(maxRowWidth + paddingLeft + paddingRight, widthMeasureSpec)
        val measuredH = resolveSize(total + paddingTop + paddingBottom, heightMeasureSpec)
        setMeasuredDimension(measuredW, measuredH)
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val kids = visibleChildren()
        val widths = kids.map { it.measuredWidth }
        val avail = (width - paddingLeft - paddingRight).coerceAtLeast(1)
        val rows = wrapRows(widths, horizontalSpacing, avail)
        var y = paddingTop
        for (row in rows) {
            if (row.isEmpty()) continue
            var x = paddingLeft
            var rowHeight = 0
            for (idx in row) {
                val c = kids[idx]
                val w = c.measuredWidth
                val h = c.measuredHeight
                c.layout(x, y, x + w, y + h)
                x += w + horizontalSpacing
                rowHeight = maxOf(rowHeight, h)
            }
            y += rowHeight + verticalSpacing
        }
    }

    companion object {
        /** Pure width→rows packing used by [onMeasure]/[onLayout] (and unit tests). */
        fun wrapRows(widths: List<Int>, spacing: Int, available: Int): List<List<Int>> {
            val rows = ArrayList<List<Int>>()
            if (widths.isEmpty()) return rows
            var cur = ArrayList<Int>()
            var curWidth = 0
            for (i in widths.indices) {
                val w = widths[i]
                val needed = if (cur.isEmpty()) w else curWidth + spacing + w
                if (cur.isNotEmpty() && needed > available) {
                    rows.add(cur)
                    cur = ArrayList()
                    curWidth = 0
                    cur.add(i)
                    curWidth = w
                } else {
                    cur.add(i)
                    curWidth = needed
                }
            }
            if (cur.isNotEmpty()) rows.add(cur)
            return rows
        }
    }
}
