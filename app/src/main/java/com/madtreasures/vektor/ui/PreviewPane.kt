package com.madtreasures.vektor.ui

import android.annotation.SuppressLint
import android.graphics.Color
import android.net.Uri
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import com.madtreasures.vektor.TraceOutput
import org.json.JSONObject

enum class ViewMode(val js: String) { COMPARE("split"), VECTOR("vector"), ORIGINAL("original") }

/**
 * Zoomable before/after preview. The SVG is rendered by the system WebView, i.e. by
 * the same engine browsers use, so what is shown is exactly what the file looks like.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun PreviewPane(
    output: TraceOutput?,
    mode: ViewMode,
    resetSignal: Int,
    labelOriginal: String,
    labelVector: String,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var pageReady by remember { mutableStateOf(false) }
    val webView = remember {
        WebView(context).apply {
            setBackgroundColor(Color.rgb(0x11, 0x13, 0x18))
            settings.javaScriptEnabled = true
            // the page and the images are local files of this app only
            settings.allowFileAccess = true
            settings.allowContentAccess = false
            settings.builtInZoomControls = false
            settings.setSupportZoom(false)
            settings.loadWithOverviewMode = false
            settings.useWideViewPort = false
            isVerticalScrollBarEnabled = false
            isHorizontalScrollBarEnabled = false
            overScrollMode = WebView.OVER_SCROLL_NEVER
            webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView?, url: String?) {
                    pageReady = true
                }
            }
            loadUrl("file:///android_asset/viewer/index.html")
        }
    }
    DisposableEffect(webView) {
        onDispose { webView.destroy() }
    }

    LaunchedEffect(pageReady, labelOriginal, labelVector) {
        if (pageReady) {
            webView.evaluateJavascript(
                "viewer.setLabels(${JSONObject.quote(labelOriginal)}, ${JSONObject.quote(labelVector)})", null,
            )
        }
    }
    LaunchedEffect(pageReady, output?.revision) {
        if (pageReady && output != null) {
            val arg = JSONObject()
                .put("orig", Uri.fromFile(output.previewFile).toString())
                .put("svg", Uri.fromFile(output.svgFile).toString())
                .put("w", output.width)
                .put("h", output.height)
                .put("pw", output.workWidth)
            webView.evaluateJavascript("viewer.load($arg)", null)
        }
    }
    LaunchedEffect(pageReady, mode) {
        if (pageReady) webView.evaluateJavascript("viewer.setMode('${mode.js}')", null)
    }
    LaunchedEffect(resetSignal) {
        if (pageReady && resetSignal > 0) webView.evaluateJavascript("viewer.reset()", null)
    }

    AndroidView(factory = { webView }, modifier = modifier)
}
