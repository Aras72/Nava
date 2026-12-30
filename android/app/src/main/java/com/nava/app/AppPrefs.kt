package com.nava.app

import android.content.Context
import android.content.SharedPreferences

/**
 * Small settings store. Note: live-subtitle state ("live_on") is NEVER persisted —
 * live subtitles are always off on every app launch.
 */
object AppPrefs {
    private const val NAME = "nava"
    private const val KEY_TRANSLATE_TO = "translate_to"
    private const val DEFAULT_TRANSLATE_TO = "fa"

    fun get(ctx: Context): SharedPreferences =
        ctx.applicationContext.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    fun translateTo(ctx: Context): String =
        get(ctx).getString(KEY_TRANSLATE_TO, DEFAULT_TRANSLATE_TO) ?: DEFAULT_TRANSLATE_TO

    fun setTranslateTo(ctx: Context, lang: String) {
        get(ctx).edit().putString(KEY_TRANSLATE_TO, lang).apply()
    }

    /** "fa" / "en" / "tr" as a short uppercase tag. */
    fun langUpper(code: String): String = when (code.trim().lowercase()) {
        "en" -> "EN"
        "tr" -> "TR"
        "fa" -> "FA"
        else -> code.trim().uppercase()
    }
}
