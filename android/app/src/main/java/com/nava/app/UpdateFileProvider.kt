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
 * Tiny read-only ContentProvider that exposes exactly one file to Android's package installer:
 * cacheDir/updates/Nava-update.apk (the update downloaded by [UpdateChecker]).
 *
 * Written with plain framework classes on purpose — the app carries no AndroidX dependency, so
 * androidx.core.content.FileProvider is not available and this replaces it with ~60 lines.
 */
class UpdateFileProvider : ContentProvider() {

    companion object {
        const val FILE_NAME = "Nava-update.apk"
        const val MIME_APK = "application/vnd.android.package-archive"
        private const val AUTHORITY_SUFFIX = ".updates"

        fun authority(context: Context): String = context.packageName + AUTHORITY_SUFFIX

        fun apkUri(context: Context): Uri = Uri.parse("content://${authority(context)}/$FILE_NAME")

        fun updateDir(context: Context): File = File(context.cacheDir, "updates")

        fun updateFile(context: Context): File = File(updateDir(context), FILE_NAME)
    }

    override fun onCreate(): Boolean = true

    override fun getType(uri: Uri): String = MIME_APK

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val ctx = context ?: throw FileNotFoundException("No context")
        if (uri.lastPathSegment != FILE_NAME) throw FileNotFoundException(uri.toString())
        // Read-only: the package installer never writes back.
        if (!mode.contains("r") || mode.contains("w") || mode.contains("t")) {
            throw SecurityException("Update file is read-only")
        }
        val file = updateFile(ctx)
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
        if (uri.lastPathSegment != FILE_NAME) return null
        val file = updateFile(ctx)
        val cols = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val out = MatrixCursor(cols, 1)
        val row = arrayOfNulls<Any>(cols.size)
        for (i in cols.indices) {
            when (cols[i]) {
                OpenableColumns.DISPLAY_NAME -> row[i] = FILE_NAME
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
