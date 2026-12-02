package com.madtreasures.vektor

import com.madtreasures.vektor.engine.ProgressListener
import com.madtreasures.vektor.engine.TraceParams
import com.madtreasures.vektor.engine.VektorEngine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Exercises the JNI bridge against the engine built for the host JVM
 * (see the `cargoHostBuild` Gradle task).
 */
class VektorEngineTest {

    /** A red disc on a white background with a blue bar: three flat shapes. */
    private fun testImage(w: Int, h: Int): ByteBuffer {
        val buf = ByteBuffer.allocateDirect(w * h * 4).order(ByteOrder.nativeOrder())
        for (y in 0 until h) {
            for (x in 0 until w) {
                val dx = x - w * 0.4
                val dy = y - h * 0.45
                val inDisc = dx * dx + dy * dy < (w * 0.22) * (w * 0.22)
                val inBar = y > h * 0.8
                val (r, g, b) = when {
                    inDisc -> Triple(220, 40, 40)
                    inBar -> Triple(30, 60, 200)
                    else -> Triple(255, 255, 255)
                }
                buf.put(r.toByte()).put(g.toByte()).put(b.toByte()).put(255.toByte())
            }
        }
        buf.rewind()
        return buf
    }

    @Test
    fun reportsVersion() {
        assertTrue(VektorEngine.version.matches(Regex("\\d+\\.\\d+\\.\\d+")))
    }

    @Test
    fun vectorizesSimpleShapes() {
        val (w, h) = 320 to 240
        var lastProgress = 0f
        val result = VektorEngine.vectorize(
            testImage(w, h), w, h, w * 2, h * 2, TraceParams(), premultiplied = true,
            listener = ProgressListener { f -> lastProgress = f; true },
        )
        assertNotNull(result)
        val svg = String(result!!.svg, Charsets.UTF_8)
        assertTrue(svg.startsWith("<svg xmlns=\"http://www.w3.org/2000/svg\""))
        // the SVG keeps the coordinate system of the original image
        assertTrue(svg.contains("viewBox=\"0 0 ${w * 2} ${h * 2}\""))
        assertTrue(svg.trimEnd().endsWith("</svg>"))
        assertEquals(3, result.stats.paths)
        assertEquals(svg.toByteArray().size, result.stats.bytes)
        assertTrue(result.stats.nodes in 6..60)
        assertEquals(1f, lastProgress, 0f)
        // the disc is drawn with curves, the bar with straight lines
        assertTrue(svg.contains("fill=\"#dc2828\""))
        assertTrue(svg.contains("fill=\"#1e3cc8\""))
    }

    @Test
    fun cancelsWhenListenerSaysSo() {
        val (w, h) = 320 to 240
        val result = VektorEngine.vectorize(
            testImage(w, h), w, h, w, h, TraceParams(), premultiplied = true,
            listener = ProgressListener { false },
        )
        assertNull(result)
    }

    @Test
    fun enlargesSmallImagesButKeepsTheirCoordinates() {
        val (w, h) = 320 to 240
        val result = VektorEngine.vectorize(
            testImage(w, h), w, h, w, h, TraceParams(), premultiplied = true, upscaleTo = 3500,
        )
        assertNotNull(result)
        val svg = String(result!!.svg, Charsets.UTF_8)
        assertTrue(svg.contains("viewBox=\"0 0 $w $h\""))
        assertEquals(3, result.stats.paths)
    }

    @Test(expected = IllegalArgumentException::class)
    fun rejectsHeapBuffers() {
        VektorEngine.vectorize(ByteBuffer.allocate(16), 2, 2, 2, 2, TraceParams(), premultiplied = true)
    }
}
