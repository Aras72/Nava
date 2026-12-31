package com.nava.tv

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.TextView

/** Shared palette and helpers — dark matte charcoal + silver/mint glass, matching Nava. */
object Ui {
    const val BG = 0xFF0B0C0E.toInt()
    const val BG_2 = 0xFF12151A.toInt()
    const val SURFACE = 0xFF14161A.toInt()
    const val SURFACE_2 = 0xFF1B1E24.toInt()
    const val STROKE = 0xFF262B33.toInt()
    const val BONE = 0xFFF2ECE1.toInt()
    const val SILVER = 0xFFC9D1DC.toInt()
    const val MINT = 0xFF9FE3C2.toInt()
    const val MINT_SOFT = 0xFFCFF5E3.toInt()
    const val MINT_DARK = 0xFF08120E.toInt()
    const val AMBER = 0xFFE2C799.toInt()
    const val SKY = 0xFF7CC4FA.toInt()
    const val MUTED = 0xFF8A909C.toInt()
    const val DIM = 0xCC050607.toInt()

    @Volatile private var vazirRegular: Typeface? = null
    @Volatile private var vazirMedium: Typeface? = null
    @Volatile private var vazirSemi: Typeface? = null

    fun typeface(ctx: Context, weight: Int = 0): Typeface {
        return try {
            when (weight) {
                2 -> {
                    vazirSemi?.let { return it }
                    Typeface.createFromAsset(ctx.applicationContext.assets, "fonts/Vazirmatn-SemiBold.ttf")
                        .also { vazirSemi = it }
                }
                1 -> {
                    vazirMedium?.let { return it }
                    Typeface.createFromAsset(ctx.applicationContext.assets, "fonts/Vazirmatn-Medium.ttf")
                        .also { vazirMedium = it }
                }
                else -> {
                    vazirRegular?.let { return it }
                    Typeface.createFromAsset(ctx.applicationContext.assets, "fonts/Vazirmatn-Regular.ttf")
                        .also { vazirRegular = it }
                }
            }
        } catch (_: Throwable) {
            when (weight) {
                2 -> Typeface.create("sans-serif", Typeface.BOLD)
                1 -> Typeface.create("sans-serif-medium", Typeface.NORMAL)
                else -> Typeface.create("sans-serif", Typeface.NORMAL)
            }
        }
    }

    fun sansMedium(): Typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)

    fun hasPersian(s: String): Boolean {
        for (c in s) {
            if (c in '\u0600'..'\u06FF' || c in '\u0750'..'\u077F' || c in '\uFB50'..'\uFDFF' || c in '\uFE70'..'\uFEFF') return true
        }
        return false
    }

    fun isRtlText(s: String): Boolean = hasPersian(s) || s.any { it in '\u0590'..'\u08FF' }

    fun dp(ctx: Context, v: Float): Int = (v * ctx.resources.displayMetrics.density + 0.5f).toInt()

    fun dpf(ctx: Context, v: Float): Float = v * ctx.resources.displayMetrics.density

    fun rounded(fill: Int, stroke: Int, radiusDp: Float, ctx: Context, strokeDp: Float = 1f): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dpf(ctx, radiusDp)
            setColor(fill)
            if (strokeDp > 0f) setStroke(dp(ctx, strokeDp).coerceAtLeast(1), stroke)
        }

    fun verticalGradient(top: Int, bottom: Int, radiusDp: Float, ctx: Context): GradientDrawable =
        GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(top, bottom)).apply {
            cornerRadius = dpf(ctx, radiusDp)
        }

    fun tv(ctx: Context, text: CharSequence, sizeSp: Float, color: Int, weight: Int = 0): TextView =
        TextView(ctx).apply {
            this.text = text
            setTextColor(color)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp)
            typeface = typeface(ctx, weight)
            includeFontPadding = false
            gravity = Gravity.CENTER_VERTICAL
        }

    /** Stops a parent from cutting off a focused child's highlight. */
    fun noClip(v: android.view.ViewGroup) {
        v.clipChildren = false
        v.clipToPadding = false
    }

    /**
     * Applies the standard TV focus treatment: a crisp highlight (brighter fill + mint rim) with NO
     * scale transform, so a focused control can never spill outside its frame or be clipped by a
     * tight parent (the tv-v1.0.1 focus-clipping fix).
     */
    fun focusable(
        v: View,
        ctx: Context,
        normal: android.graphics.drawable.Drawable,
        focused: android.graphics.drawable.Drawable
    ) {
        v.background = normal
        v.isFocusable = true
        v.isClickable = true
        v.setOnFocusChangeListener { view, has -> view.background = if (has) focused else normal }
    }

    fun styleButton(v: TextView, ctx: Context, primary: Boolean) {
        val normal: android.graphics.drawable.Drawable
        val focused: android.graphics.drawable.Drawable
        if (primary) {
            normal = rounded(MINT, MINT, 14f, ctx)
            focused = rounded(MINT_SOFT, 0xFFFFFFFF.toInt(), 14f, ctx, strokeDp = 2f)
            v.setTextColor(MINT_DARK)
        } else {
            normal = rounded(SURFACE_2, STROKE, 14f, ctx)
            focused = rounded(0xFF242A33.toInt(), MINT, 14f, ctx, strokeDp = 2f)
            v.setTextColor(BONE)
        }
        v.gravity = Gravity.CENTER
        v.isSingleLine = true
        v.minimumHeight = dp(ctx, 40f)
        focusable(v, ctx, normal, focused)
    }

    fun pad(ctx: Context, v: View, l: Float, t: Float, r: Float, b: Float) {
        v.setPadding(dp(ctx, l), dp(ctx, t), dp(ctx, r), dp(ctx, b))
    }
}
