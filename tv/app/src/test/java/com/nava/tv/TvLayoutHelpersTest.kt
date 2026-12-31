package com.nava.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TvLayoutHelpersTest {

    @Test
    fun flowLayout_wrapsChipsOntoNewRowsWhenTheyDoNotFit() {
        val rows = FlowLayout.wrapRows(listOf(100, 100, 100), spacing = 10, available = 250)
        assertEquals(listOf(listOf(0, 1), listOf(2)), rows)
    }

    @Test
    fun flowLayout_keepsEverythingOnOneRowWhenItFits() {
        val rows = FlowLayout.wrapRows(listOf(90, 92, 92), spacing = 10, available = 632)
        assertEquals(listOf(listOf(0, 1, 2)), rows)
    }

    @Test
    fun flowLayout_givesOversizedChildItsOwnRow() {
        val rows = FlowLayout.wrapRows(listOf(80, 700, 80), spacing = 10, available = 400)
        assertEquals(listOf(listOf(0), listOf(1), listOf(2)), rows)
    }

    @Test
    fun flowLayout_emptyListProducesNoRows() {
        assertTrue(FlowLayout.wrapRows(emptyList(), 10, 100).isEmpty())
    }

    @Test
    fun tvGrid_columnsForWidthScalesBetweenTwoAndFive() {
        assertEquals(4, TvGrid.columnsForWidth(1856, 420))      // 1080p TV: 1856 px body at 2x density
        assertEquals(3, TvGrid.columnsForWidth(1300, 420))      // narrower landscape window
        assertEquals(TvGrid.MIN_COLUMNS, TvGrid.columnsForWidth(300, 420))
        assertEquals(TvGrid.MAX_COLUMNS, TvGrid.columnsForWidth(5000, 420))
    }

    @Test
    fun tvGrid_cardWidthSplitsSpaceEvenlyMinusSpacing() {
        // 1856 px, 4 columns, 24 px spacing -> (1856 - 72) / 4 = 446
        assertEquals(446, TvGrid.cardWidthPx(1856, 4, 24))
        assertEquals(1, TvGrid.cardWidthPx(10, 4, 100))
    }

    @Test
    fun tvGrid_thumbHeightIsSixteenByNine() {
        // card 446 px with 16 px padding on each side -> inner 414 -> 232
        assertEquals(232, TvGrid.thumbHeightPx(446, 16))
        assertTrue(TvGrid.thumbHeightPx(100, 16) > 0)
    }

    @Test
    fun tvGrid_revealDistanceKeepsSelectedCardInsidePaddedViewport() {
        // Below the padded bottom edge -> scroll down by the overflow.
        assertEquals(36, TvGrid.revealDistance(700, 860, 4, 824))
        // Above the top edge -> scroll up by the deficit (negative).
        assertEquals(-20, TvGrid.revealDistance(-16, 150, 4, 824))
        // Already fully visible with comfortable margin -> no scroll.
        assertEquals(0, TvGrid.revealDistance(40, 300, 4, 824))
        // Degenerate card/viewport sizes -> no scroll.
        assertEquals(0, TvGrid.revealDistance(10, 10, 4, 824))
        assertEquals(0, TvGrid.revealDistance(40, 300, 824, 4))
    }

    @Test
    fun subtitleLanguages_driveEveryLanguagePicker() {
        assertEquals(listOf("fa", "en", "tr"), SubtitleLanguages.CODES)
        assertEquals(SubtitleLanguages.CODES, AppPrefs.SUPPORTED)
        assertEquals(3, SubtitleLanguages.ALL.size)
        assertEquals("فارسی", SubtitleLanguages.nativeLabel("fa"))
        assertEquals("Persian", SubtitleLanguages.englishLabel("fa"))
        assertEquals("Turkish", AppPrefs.langLabel("tr"))
        assertEquals("Türkçe", AppPrefs.langNative("tr"))
        // unknown codes degrade gracefully and stay unsupported
        assertEquals("DE", SubtitleLanguages.nativeLabel("de"))
        assertTrue(!SubtitleLanguages.isSupported("de"))
        assertNotNull(SubtitleLanguages.byCode("EN"))
        assertEquals("en", SubtitleLanguages.byCode("EN")?.code)
    }
}
