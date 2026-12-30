package com.nava.app

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException

/**
 * Read-only ContentProvider that exposes the generated `.srt` files in `cacheDir/youtube/` to the
 * Android share sheet (replaces androidx FileProvider — the app has no AndroidX dependency).
 */
class SrtFileProvider : ContentProvider() {

    companion object {
        private const val AUTHORITY_SUFFIX = ".srt"
        private const val MIME_SRT = "application/x-subrip"

        fun authority(context: Context): String = context.packageName + AUTHORITY_SUFFIX

        fun uriFor(context: Context, fileName: String): Uri =
            Uri.parse("content://${authority(context)}/$fileName")
    }

    override fun onCreate(): Boolean = true

    override fun getType(uri: Uri): String = MIME_SRT

    private fun safeName(uri: Uri): String? {
        val name = uri.lastPathSegment ?: return null
        if (!name.endsWith(".srt") || name.contains('/') || name.contains("..")) return null
        return name
    }

    private fun fileFor(ctx: Context, name: String): File = File(YouTubeStore.cacheDir(ctx), name)

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val ctx = context ?: throw FileNotFoundException("No context")
        val name = safeName(uri) ?: throw FileNotFoundException(uri.toString())
        if (!mode.contains("r") || mode.contains("w") || mode.contains("t")) {
            throw SecurityException("Subtitle file is read-only")
        }
        val file = fileFor(ctx, name)
        if (!file.exists()) throw FileNotFoundException(uri.toString())
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?
    ): Cursor? {
        val ctx = context ?: return null
        val name = safeName(uri) ?: return null
        val file = fileFor(ctx, name)
        val cols = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val out = MatrixCursor(cols, 1)
        val row = arrayOfNulls<Any>(cols.size)
        for (i in cols.indices) {
            when (cols[i]) {
                OpenableColumns.DISPLAY_NAME -> row[i] = name
                OpenableColumns.SIZE -> row[i] = if (file.exists()) file.length() else 0L
            }
        }
        out.addRow(row)
        return out
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? {
        throw UnsupportedOperationException("Read-only provider")
    }

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0

    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = 0
}
