package com.nava.app

import android.accessibilityservice.AccessibilityService
import android.os.Bundle
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo

/**
 * Optional Auto-paste helper. When the user enables "Nava auto-paste" in Android's
 * Accessibility settings, dictated / translated text is inserted straight into the
 * currently focused input field. Text is ALWAYS copied to the clipboard first by the
 * caller, so nothing is ever lost even when no field is focused.
 */
class NavaAccessibilityService : AccessibilityService() {

    companion object {
        @Volatile
        var instance: NavaAccessibilityService? = null
            private set
    }

    override fun onServiceConnected() {
        super.onServiceConnected()
        instance = this
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        // No event handling needed: pasteText() runs on demand.
    }

    override fun onInterrupt() {
    }

    override fun onDestroy() {
        if (instance === this) instance = null
        super.onDestroy()
    }

    /**
     * Insert [text] into the focused input field and return true on success.
     *  1. ACTION_PASTE — inserts at the cursor and keeps existing content (clipboard already holds the text).
     *  2. Fallback: ACTION_SET_TEXT — appends to existing text with a space, or sets it when the field is empty.
     */
    fun pasteText(text: String): Boolean {
        if (text.isEmpty()) return false
        val root = try {
            rootInActiveWindow
        } catch (e: Exception) {
            null
        } ?: return false

        val node = try {
            root.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
                ?: root.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY)
                ?: findEditable(root)
        } catch (e: Exception) {
            null
        } ?: return false

        try {
            if (node.isEditable && node.performAction(AccessibilityNodeInfo.ACTION_PASTE)) return true
        } catch (_: Exception) {
        }

        try {
            val existing = node.text?.toString().orEmpty()
            val combined = if (existing.isBlank()) text else existing + " " + text
            val args = Bundle()
            args.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, combined)
            if (node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) return true
        } catch (_: Exception) {
        }

        return false
    }

    private fun findEditable(node: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
        if (node == null) return null
        if (node.isEditable) return node
        val count = node.childCount
        for (i in 0 until count) {
            val child = try {
                node.getChild(i)
            } catch (e: Exception) {
                null
            } ?: continue
            val found = findEditable(child)
            if (found != null) return found
        }
        return null
    }
}
