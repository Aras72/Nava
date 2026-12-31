package com.nava.tv

/**
 * Single source of truth for the subtitle target languages offered by Nava TV.
 *
 * The header pills, the Settings language chips, the phone QR page and the saved preference are
 * all driven from [ALL] — adding a language later only needs one new entry here (plus its online
 * translation support in [OnlineTranslator]).
 */
data class SubtitleLanguage(
    val code: String,
    val nativeLabel: String,
    val englishLabel: String
)

object SubtitleLanguages {
    val ALL: List<SubtitleLanguage> = listOf(
        SubtitleLanguage("fa", "فارسی", "Persian"),
        SubtitleLanguage("en", "English", "English"),
        SubtitleLanguage("tr", "Türkçe", "Turkish")
    )

    val CODES: List<String> = ALL.map { it.code }

    fun byCode(code: String?): SubtitleLanguage? {
        val c = code?.trim()?.lowercase().orEmpty()
        if (c.isEmpty()) return null
        return ALL.firstOrNull { it.code == c }
    }

    fun nativeLabel(code: String): String = byCode(code)?.nativeLabel ?: code.trim().uppercase()

    fun englishLabel(code: String): String = byCode(code)?.englishLabel ?: code.trim().uppercase()

    fun isSupported(code: String?): Boolean = byCode(code) != null
}
