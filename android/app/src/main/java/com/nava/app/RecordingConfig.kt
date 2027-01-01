package com.nava.app

import java.util.Locale

/**
 * Recording budget and voice-activity rules for the edge-handle microphone loop
 * ([EdgeOverlayService.recordLoop]).
 *
 * Kept in a plain Kotlin object without Android imports so the numbers and helpers are
 * covered by JVM unit tests ([RecordingConfigTest]).
 */
object RecordingConfig {
    const val SAMPLE_RATE = 16000
    const val FRAME_MS = 20
    const val MIN_SPEECH_MS = 250

    /** Silence after speech has started ends the recording (long enough for a thinking pause). */
    const val SILENCE_STOP_MS = 6_000L

    /** No speech at all after tapping the mic ends the recording. */
    const val INITIAL_SILENCE_MS = 8_000L

    /**
     * Safety cap only: 10 minutes. android-v1.2.1 stopped recording at exactly 60 s
     * ([EdgeOverlayService] old MAX_RECORD_MS = 60_000L), so any longer dictation was cut
     * off mid-sentence. Recording now continues until the user taps Mic/Tr again, the
     * speaker pauses, or this generous limit is reached.
     */
    const val MAX_RECORD_MS = 10 * 60_000L

    /** Samples of 16 kHz mono audio that fit in [MAX_RECORD_MS]. */
    fun maxSamples(sampleRate: Int = SAMPLE_RATE): Int =
        sampleRate * (MAX_RECORD_MS / 1000L).toInt()

    /**
     * Adaptive energy threshold for one 20 ms frame. Capped below loud ambient noise so
     * quiet continuous speech is not mistaken for silence and cut off.
     */
    fun silenceThreshold(noise: Float): Float =
        (noise * 2.5f).coerceIn(0.0022f, 0.015f)

    /** "m:ss" label shown next to "Listening…" while recording. */
    fun formatElapsed(elapsedMs: Long): String {
        val totalSec = (elapsedMs.coerceAtLeast(0L) / 1000L).toInt()
        return String.format(Locale.US, "%d:%02d", totalSec / 60, totalSec % 60)
    }
}
