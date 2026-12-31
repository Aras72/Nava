package com.nava.tv

import android.content.Context
import android.content.SharedPreferences

/** Small settings store for Nava TV (SharedPreferences "nava_tv"). */
object AppPrefs {
    private const val NAME = "nava_tv"
    private const val KEY_TRANSLATE_TO = "translate_to"
    private const val KEY_GEMINI = "gemini_key"
    private const val KEY_PROXY = "proxy_url"
    private const val DEFAULT_TRANSLATE_TO = "fa"

    val SUPPORTED = listOf("fa", "en", "tr")

    fun get(ctx: Context): SharedPreferences =
        ctx.applicationContext.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    fun translateTo(ctx: Context): String {
        val v = get(ctx).getString(KEY_TRANSLATE_TO, DEFAULT_TRANSLATE_TO) ?: DEFAULT_TRANSLATE_TO
        return if (v in SUPPORTED) v else DEFAULT_TRANSLATE_TO
    }

    fun setTranslateTo(ctx: Context, lang: String) {
        val v = lang.trim().lowercase()
        if (v in SUPPORTED) get(ctx).edit().putString(KEY_TRANSLATE_TO, v).apply()
    }

    fun geminiKey(ctx: Context): String =
        get(ctx).getString(KEY_GEMINI, "")?.trim().orEmpty()

    fun setGeminiKey(ctx: Context, key: String) {
        get(ctx).edit().putString(KEY_GEMINI, key.trim()).apply()
    }

    fun proxyUrl(ctx: Context): String =
        get(ctx).getString(KEY_PROXY, "")?.trim().orEmpty()

    fun setProxyUrl(ctx: Context, url: String) {
        get(ctx).edit().putString(KEY_PROXY, url.trim()).apply()
    }

    fun langLabel(code: String): String = when (code.trim().lowercase()) {
        "fa" -> "Persian"
        "en" -> "English"
        "tr" -> "Turkish"
        else -> code.trim().uppercase()
    }

    fun langNative(code: String): String = when (code.trim().lowercase()) {
        "fa" -> "فارسی"
        "en" -> "English"
        "tr" -> "Türkçe"
        else -> code.trim().uppercase()
    }
}
