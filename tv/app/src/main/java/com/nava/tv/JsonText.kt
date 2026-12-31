package com.nava.tv

/** Tiny helpers for pulling a balanced JSON object out of an HTML/JS document. */
object JsonText {
    /**
     * Finds `marker` (for example `ytInitialData` or `ytInitialPlayerResponse`) followed by an
     * assignment (`=` or `:`) and a JSON object, and returns the balanced `{...}` slice.
     */
    fun extractObjectAfter(text: String, marker: String): String? {
        var from = 0
        while (true) {
            val pos = text.indexOf(marker, from)
            if (pos < 0) return null
            val afterStart = pos + marker.length
            var brace = -1
            var i = afterStart
            val limit = minOf(text.length, afterStart + 64)
            while (i < limit) {
                val ch = text[i]
                if (ch == '{') {
                    brace = i
                    break
                }
                if (ch != ':' && ch != '=' && ch != ' ' && ch != '\n' && ch != '\r' && ch != '\t' && ch != '"') break
                i++
            }
            if (brace >= 0) {
                val end = findMatchingBrace(text, brace)
                if (end > brace) return text.substring(brace, end + 1)
            }
            from = afterStart
        }
    }

    /** Index of the `}` matching the `{` at [start], respecting JSON string escapes; -1 if none. */
    fun findMatchingBrace(s: String, start: Int): Int {
        if (start >= s.length || s[start] != '{') return -1
        var depth = 0
        var inStr = false
        var esc = false
        var i = start
        while (i < s.length) {
            val c = s[i]
            if (inStr) {
                if (esc) esc = false
                else if (c == '\\') esc = true
                else if (c == '"') inStr = false
            } else {
                when (c) {
                    '"' -> inStr = true
                    '{' -> depth++
                    '}' -> {
                        depth--
                        if (depth == 0) return i
                    }
                }
            }
            i++
        }
        return -1
    }
}
