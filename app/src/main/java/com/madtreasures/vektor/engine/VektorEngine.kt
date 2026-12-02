package com.madtreasures.vektor.engine

import java.nio.ByteBuffer

/** Receives progress in 0..1. Return `false` to cancel the running vectorization. */
fun interface ProgressListener {
    fun onProgress(fraction: Float): Boolean
}

/** User-facing tracing options. All sliders are normalized to 0..1. */
data class TraceParams(
    /** 0 = few large shapes, 1 = every detail. */
    val detail: Float = 0.7f,
    /** 0 = follow the pixels closely, 1 = very smooth curves. */
    val smoothness: Float = 0.5f,
    /** Strength of the edge-preserving noise filter applied before tracing. */
    val denoise: Float = 0.3f,
    /** Fill shaded areas with linear gradients instead of flat color steps. */
    val gradients: Boolean = true,
    /** Stack shapes on top of each other instead of cutting holes. */
    val stacked: Boolean = true,
    /** Draw gap-filler strokes underneath, hiding hairline seams between shapes. */
    val gapFiller: Boolean = true,
    /** Turning angle in degrees that is treated as a sharp corner. */
    val cornerDegrees: Float = 55f,
)

data class TraceStats(
    val paths: Int,
    val nodes: Int,
    val gradients: Int,
    val bytes: Int,
    val millis: Int,
)

class TraceResult(val svg: ByteArray, val stats: TraceStats)

/** Thin wrapper around the native Rust engine (`libvektor.so`). */
object VektorEngine {
    init {
        System.loadLibrary("vektor")
    }

    /**
     * Converts an image to SVG.
     *
     * @param pixels direct buffer with `width * height * 4` bytes in R, G, B, A order
     * @param outWidth size of the SVG coordinate system (the original image size)
     * @param premultiplied whether the color channels are premultiplied by alpha
     * @param upscaleTo images whose longer side is smaller are enlarged internally
     *   (at most 2x) for smoother outlines; 0 disables this
     * @return the result, or `null` if [listener] cancelled the run
     */
    fun vectorize(
        pixels: ByteBuffer,
        width: Int,
        height: Int,
        outWidth: Int,
        outHeight: Int,
        params: TraceParams,
        premultiplied: Boolean,
        listener: ProgressListener? = null,
        upscaleTo: Int = 0,
    ): TraceResult? {
        require(pixels.isDirect) { "pixels must be a direct ByteBuffer" }
        require(width > 0 && height > 0) { "invalid size" }
        require(pixels.capacity() >= width.toLong() * height * 4) { "pixel buffer too small" }
        val p = floatArrayOf(
            params.detail,
            params.smoothness,
            params.denoise,
            if (params.gradients) 1f else 0f,
            if (params.stacked) 1f else 0f,
            if (params.gapFiller) 2f else 0f,
            params.cornerDegrees,
            if (premultiplied) 1f else 0f,
            upscaleTo.toFloat(),
        )
        val stats = IntArray(6)
        val svg = nativeVectorize(pixels, width, height, outWidth, outHeight, p, stats, listener) ?: return null
        return TraceResult(svg, TraceStats(stats[0], stats[1], stats[2], stats[3], stats[4]))
    }

    val version: String get() = nativeVersion()

    @JvmStatic
    private external fun nativeVectorize(
        pixels: ByteBuffer,
        width: Int,
        height: Int,
        outWidth: Int,
        outHeight: Int,
        params: FloatArray,
        stats: IntArray,
        listener: ProgressListener?,
    ): ByteArray?

    @JvmStatic
    private external fun nativeVersion(): String
}
