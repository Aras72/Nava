package com.nava.tv

/**
 * Pure layout math for the search-results grid.
 *
 * IMPORTANT GridView rule (the bug fixed in tv-v1.0.1): a GridView set to
 * `GridView.NO_STRETCH` without an explicit `columnWidth` keeps its internal `mColumnWidth` at 0
 * and measures every card with `EXACTLY 0 px`, so the results exist ("16 results") but are
 * invisible. The grid must therefore use `GridView.STRETCH_COLUMN_WIDTH` (or set columnWidth).
 */
object TvGrid {
    const val MIN_CARD_DP = 210f
    const val MIN_COLUMNS = 2
    const val MAX_COLUMNS = 5
    const val DEFAULT_COLUMNS = 4

    fun columnsForWidth(availablePx: Int, minCardPx: Int): Int {
        if (availablePx <= 0 || minCardPx <= 0) return MIN_COLUMNS
        return (availablePx / minCardPx).coerceIn(MIN_COLUMNS, MAX_COLUMNS)
    }

    fun cardWidthPx(availablePx: Int, columns: Int, spacingPx: Int): Int {
        val c = columns.coerceAtLeast(1)
        return ((availablePx - spacingPx * (c - 1)) / c).coerceAtLeast(1)
    }

    /** 16:9 thumbnail height for a card that contains [cardWidthPx] including [horizontalPadPx] on both sides. */
    fun thumbHeightPx(cardWidthPx: Int, horizontalPadPx: Int): Int {
        val inner = (cardWidthPx - horizontalPadPx * 2).coerceAtLeast(1)
        return (inner * 9 / 16).coerceAtLeast(1)
    }

    /**
     * Vertical distance to smooth-scroll so the selected card is fully inside the padded viewport.
     * Positive scrolls down (content moves up), negative scrolls up; 0 means it is already visible.
     */
    fun revealDistance(cardTop: Int, cardBottom: Int, viewportTop: Int, viewportBottom: Int): Int {
        if (cardBottom <= cardTop || viewportBottom <= viewportTop) return 0
        return when {
            cardTop < viewportTop -> cardTop - viewportTop
            cardBottom > viewportBottom -> cardBottom - viewportBottom
            else -> 0
        }
    }
}
