package com.madtreasures.vektor

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import com.github.takahirom.roborazzi.captureRoboImage
import com.madtreasures.vektor.engine.TraceStats
import com.madtreasures.vektor.ui.Editor
import com.madtreasures.vektor.ui.EmptyState
import com.madtreasures.vektor.ui.VektorTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * Renders the screens on the JVM and writes PNGs to build/screens, so the layout
 * can be reviewed without a device. (The WebView preview itself stays blank here.)
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "de-w412dp-h915dp-xxhdpi")
class ScreenshotTest {

    @get:Rule
    val rule = createComposeRule()

    private fun sampleState(busy: Busy = Busy.NONE) = UiState(
        hasImage = true,
        imageName = "animora_morgenrot",
        busy = busy,
        progress = 0.42f,
        output = TraceOutput(
            svgFile = File("result.svg"),
            previewFile = File("original.jpg"),
            width = 5000, height = 5000, workWidth = 2500, workHeight = 2500,
            stats = TraceStats(paths = 8035, nodes = 97714, gradients = 5110, bytes = 3_700_000, millis = 1360),
            revision = 1,
        ),
    )

    @Test
    fun emptyState() {
        rule.setContent { VektorTheme { Surface(Modifier.fillMaxSize()) { EmptyState({}, {}) } } }
        rule.onRoot().captureRoboImage("build/screens/empty.png")
    }

    @Test
    fun editor() {
        rule.setContent {
            VektorTheme { Surface(Modifier.fillMaxSize()) { Editor(sampleState(), {}, {}, {}, {}, {}, {}) } }
        }
        rule.onRoot().captureRoboImage("build/screens/editor.png")
    }

    @Test
    fun editorAdvancedWhileTracing() {
        rule.setContent {
            VektorTheme { Surface(Modifier.fillMaxSize()) { Editor(sampleState(Busy.TRACING), {}, {}, {}, {}, {}, {}) } }
        }
        rule.onNodeWithText("Erweitert").performClick()
        rule.waitForIdle()
        rule.onRoot().captureRoboImage("build/screens/editor_advanced.png")
    }
}
