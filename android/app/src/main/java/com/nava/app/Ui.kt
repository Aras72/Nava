package com.nava.app

import android.content.Context
import android.graphics.Typeface

/** Shared palette and helpers (kept in sync with res/values/colors.xml). */
object Ui {
    const val BG = 0xFF0B0C0E.toInt()
    const val SURFACE = 0xFF14161A.toInt()
    const val SURFACE_2 = 0xFF1B1E24.toInt()
    const val BONE = 0xFFF2ECE1.toInt()
    const val AMBER = 0xFFE2C799.toInt()
    const val SKY = 0xFF7CC4FA.toInt()
    const val MUTED = 0xFF8A909C.toInt()

    @Volatile
    private var vazirmatn: Typeface? = null

    /** Embedded Vazirmatn — used for Persian output text (RTL). */
    fun vazir(ctx: Context): Typeface {
        vazirmatn?.let { return it }
        val tf = try {
            Typeface.createFromAsset(ctx.applicationContext.assets, "fonts/Vazirmatn-Regular.ttf")
        } catch (e: Exception) {
            Typeface.DEFAULT
        }
        vazirmatn = tf
        return tf
    }

    fun hasPersian(s: String): Boolean {
        for (c in s) {
            if (c in '\u0600'..'\u06FF' || c in '\u0750'..'\u077F' || c in '\uFB50'..'\uFDFF' || c in '\uFE70'..'\uFEFF') return true
        }
        return false
    }
}
