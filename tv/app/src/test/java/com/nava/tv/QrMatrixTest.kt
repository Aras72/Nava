package com.nava.tv

import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Verifies the zxing encoder bundled for the QR code works for our local URL shape. */
class QrMatrixTest {
    @Test
    fun encodesLocalUrlIntoSquareMatrix() {
        val hints = HashMap<EncodeHintType, Any>()
        hints[EncodeHintType.MARGIN] = 1
        hints[EncodeHintType.ERROR_CORRECTION] = ErrorCorrectionLevel.M
        hints[EncodeHintType.CHARACTER_SET] = "UTF-8"
        val content = "http://192.168.1.23:8756/"
        val matrix = QRCodeWriter().encode(content, BarcodeFormat.QR_CODE, 464, 464, hints)
        assertNotNull(matrix)
        assertEquals(matrix.width, matrix.height)
        assertTrue(matrix.width in 200..464)
        var dark = 0
        for (y in 0 until matrix.height) {
            for (x in 0 until matrix.width) {
                if (matrix.get(x, y)) dark++
            }
        }
        val ratio = dark.toDouble() / (matrix.width * matrix.height)
        // a real QR matrix is roughly 40-60% dark modules (never empty / solid)
        assertTrue("dark ratio $ratio", ratio in 0.2..0.8)
    }
}
