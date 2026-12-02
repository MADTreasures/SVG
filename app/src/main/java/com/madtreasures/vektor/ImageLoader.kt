package com.madtreasures.vektor

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** An image decoded to the working resolution, ready for the engine. */
class LoadedImage(
    /** Direct buffer, R G B A bytes, premultiplied alpha. */
    val pixels: ByteBuffer,
    val width: Int,
    val height: Int,
    /** Size of the original file in pixels: the SVG keeps this coordinate system. */
    val sourceWidth: Int,
    val sourceHeight: Int,
    /** Raster copy shown in the before/after preview. */
    val previewFile: File,
    val displayName: String,
)

object ImageLoader {

    /**
     * Decodes [uri], scaled down so that its longer side is at most [maxSide].
     * The original size is preserved in the result so the SVG matches the source.
     */
    fun load(context: Context, uri: Uri, maxSide: Int, workDir: File): LoadedImage {
        var srcW = 0
        var srcH = 0
        val source = ImageDecoder.createSource(context.contentResolver, uri)
        val decoded = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            srcW = info.size.width
            srcH = info.size.height
            val scale = min(1f, maxSide.toFloat() / max(srcW, srcH))
            if (scale < 1f) {
                decoder.setTargetSize(
                    max(1, (srcW * scale).roundToInt()),
                    max(1, (srcH * scale).roundToInt()),
                )
            }
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.isMutableRequired = false
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
        }
        val bitmap = if (decoded.config != Bitmap.Config.ARGB_8888) {
            decoded.copy(Bitmap.Config.ARGB_8888, false).also { decoded.recycle() }
        } else {
            decoded
        }
        try {
            val w = bitmap.width
            val h = bitmap.height
            val pixels = ByteBuffer.allocateDirect(w * h * 4).order(ByteOrder.nativeOrder())
            if (bitmap.rowBytes == w * 4) {
                bitmap.copyPixelsToBuffer(pixels)
            } else {
                // unusual stride: go through packed ARGB ints row by row
                val row = IntArray(w)
                for (y in 0 until h) {
                    bitmap.getPixels(row, 0, w, 0, y, w, 1)
                    for (c in row) {
                        val a = c ushr 24
                        // getPixels returns straight alpha; the engine expects premultiplied
                        pixels.put((((c shr 16) and 0xFF) * a / 255).toByte())
                        pixels.put((((c shr 8) and 0xFF) * a / 255).toByte())
                        pixels.put(((c and 0xFF) * a / 255).toByte())
                        pixels.put(a.toByte())
                    }
                }
            }
            pixels.rewind()

            workDir.mkdirs()
            workDir.listFiles { f -> f.name.startsWith("original_") }?.forEach { it.delete() }
            val alpha = bitmap.hasAlpha()
            val preview = File(workDir, "original_${System.currentTimeMillis()}.${if (alpha) "png" else "jpg"}")
            preview.outputStream().buffered().use { out ->
                if (alpha) {
                    bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
                } else {
                    bitmap.compress(Bitmap.CompressFormat.JPEG, 93, out)
                }
            }
            return LoadedImage(pixels, w, h, srcW, srcH, preview, displayName(context, uri))
        } finally {
            bitmap.recycle()
        }
    }

    /** File name without extension, used to name the exported SVG. */
    private fun displayName(context: Context, uri: Uri): String {
        var name: String? = null
        runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) name = c.getString(0)
            }
        }
        val raw = name ?: uri.lastPathSegment ?: "image"
        val base = raw.substringAfterLast('/').substringBeforeLast('.', raw.substringAfterLast('/'))
        val clean = base.replace(Regex("[^\\p{L}\\p{N} ._-]"), "_").trim().take(60)
        return clean.ifEmpty { "image" }
    }
}
