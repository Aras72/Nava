package com.nava.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RecordingConfigTest {

    @Test
    fun safetyCapIsGenerousEnoughForLongDictation() {
        // android-v1.2.1 cut recording off at exactly 60 s; the cap must be far beyond that.
        assertTrue(RecordingConfig.MAX_RECORD_MS >= 10 * 60_000L)
        assertEquals(9_600_000, RecordingConfig.maxSamples(16000))
    }

    @Test
    fun silenceLimitsKeepRecordingAliveThroughThinkingPauses() {
        assertTrue(RecordingConfig.SILENCE_STOP_MS >= 4_500L)
        assertTrue(RecordingConfig.INITIAL_SILENCE_MS >= RecordingConfig.SILENCE_STOP_MS)
    }

    @Test
    fun silenceThresholdIsBounded() {
        // Quiet room: small noise floor, threshold above it but low enough for normal speech.
        assertEquals(0.0022f, RecordingConfig.silenceThreshold(0.0005f), 0.00001f)
        // Typical noise floor scales with it.
        assertEquals(0.005f, RecordingConfig.silenceThreshold(0.002f), 0.00001f)
        // Loud room: capped so quiet speech is not classified as silence.
        assertEquals(0.015f, RecordingConfig.silenceThreshold(0.02f), 0.00001f)
        assertTrue(RecordingConfig.silenceThreshold(1f) <= 0.015f)
    }

    @Test
    fun elapsedLabelIsMinutesAndSeconds() {
        assertEquals("0:00", RecordingConfig.formatElapsed(0))
        assertEquals("0:05", RecordingConfig.formatElapsed(5_400))
        assertEquals("1:00", RecordingConfig.formatElapsed(60_000))
        assertEquals("10:00", RecordingConfig.formatElapsed(RecordingConfig.MAX_RECORD_MS))
    }
}
