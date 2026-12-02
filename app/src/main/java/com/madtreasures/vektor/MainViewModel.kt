package com.madtreasures.vektor

import android.app.ActivityManager
import android.app.Application
import android.net.Uri
import androidx.core.content.FileProvider
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.madtreasures.vektor.engine.ProgressListener
import com.madtreasures.vektor.engine.TraceParams
import com.madtreasures.vektor.engine.TraceStats
import com.madtreasures.vektor.engine.VektorEngine
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

enum class Preset { ILLUSTRATION, PHOTO, LOGO, MAX, CUSTOM }

data class Settings(
    val preset: Preset = Preset.ILLUSTRATION,
    val params: TraceParams = presetParams(Preset.ILLUSTRATION),
    /** Longer side of the image the engine works on. */
    val maxSide: Int = 3500,
)

fun presetParams(preset: Preset): TraceParams = when (preset) {
    Preset.ILLUSTRATION, Preset.CUSTOM -> TraceParams(detail = 0.70f, smoothness = 0.50f, denoise = 0.30f, gradients = true)
    Preset.PHOTO -> TraceParams(detail = 0.80f, smoothness = 0.60f, denoise = 0.55f, gradients = true)
    Preset.LOGO -> TraceParams(detail = 0.45f, smoothness = 0.45f, denoise = 0.15f, gradients = false)
    Preset.MAX -> TraceParams(detail = 0.92f, smoothness = 0.35f, denoise = 0.15f, gradients = true)
}

val RESOLUTIONS = listOf(1500, 2500, 3500, 5000)

/** A finished vectorization, as shown in the preview. */
data class TraceOutput(
    val svgFile: File,
    val previewFile: File,
    /** Size of the SVG coordinate system (= original image size). */
    val width: Int,
    val height: Int,
    /** Size the engine worked at. */
    val workWidth: Int,
    val workHeight: Int,
    val stats: TraceStats,
    val revision: Int,
)

enum class Busy { NONE, LOADING, TRACING }

sealed interface UiMessage {
    data object LoadFailed : UiMessage
    data object OutOfMemory : UiMessage
    data object SaveFailed : UiMessage
    data object Saved : UiMessage
    data class TraceFailed(val detail: String) : UiMessage
}

data class UiState(
    val hasImage: Boolean = false,
    val imageName: String = "",
    val busy: Busy = Busy.NONE,
    val progress: Float = 0f,
    val output: TraceOutput? = null,
    val settings: Settings = Settings(),
    val message: UiMessage? = null,
)

class MainViewModel(app: Application) : AndroidViewModel(app) {

    private val _state = MutableStateFlow(UiState())
    val state: StateFlow<UiState> = _state.asStateFlow()

    private val workDir = File(app.cacheDir, "work")
    private val shareDir = File(app.cacheDir, "share")
    private var image: LoadedImage? = null
    private var imageUri: Uri? = null
    private var loadedMaxSide = 0
    private var job: Job? = null
    private val engineLock = Mutex()
    private var revision = 0

    init {
        // leftovers of a previous session
        workDir.deleteRecursively()
        shareDir.deleteRecursively()
    }

    fun open(uri: Uri) {
        imageUri = uri
        image = null
        _state.update { it.copy(hasImage = true, imageName = "", output = null) }
        run(reload = true)
    }

    fun closeImage() {
        val previous = job
        job = viewModelScope.launch {
            previous?.cancelAndJoin()
            image = null
            imageUri = null
            _state.update { it.copy(hasImage = false, imageName = "", output = null, busy = Busy.NONE) }
        }
    }

    fun selectPreset(preset: Preset) {
        if (preset == Preset.CUSTOM) return
        val keep = _state.value.settings.params
        val params = presetParams(preset).copy(stacked = keep.stacked, gapFiller = keep.gapFiller)
        applySettings(_state.value.settings.copy(preset = preset, params = params))
    }

    /** Called while a slider is dragged: only the displayed value changes. */
    fun previewParams(params: TraceParams) {
        _state.update { it.copy(settings = it.settings.copy(preset = Preset.CUSTOM, params = params)) }
    }

    /** Called when a control settles: re-run the engine. */
    fun commitParams(params: TraceParams) {
        applySettings(_state.value.settings.copy(preset = Preset.CUSTOM, params = params))
    }

    fun setMaxSide(maxSide: Int) {
        if (maxSide == _state.value.settings.maxSide) return
        applySettings(_state.value.settings.copy(maxSide = maxSide), reload = true)
    }

    fun consumeMessage() {
        _state.update { it.copy(message = null) }
    }

    private fun applySettings(settings: Settings, reload: Boolean = false) {
        _state.update { it.copy(settings = settings) }
        if (imageUri != null) run(reload)
    }

    private fun run(reload: Boolean) {
        val uri = imageUri ?: return
        val previous = job
        job = viewModelScope.launch {
            previous?.cancelAndJoin()
            val settings = _state.value.settings
            try {
                var img = image
                if (img == null || reload || loadedMaxSide != settings.maxSide) {
                    _state.update { it.copy(busy = Busy.LOADING, progress = 0f) }
                    image = null
                    img = withContext(Dispatchers.IO) {
                        ImageLoader.load(getApplication(), uri, settings.maxSide, workDir)
                    }
                    image = img
                    loadedMaxSide = settings.maxSide
                    _state.update { it.copy(imageName = img.displayName) }
                }
                val loaded = img
                // the engine needs roughly 40 bytes per pixel of native memory; refuse
                // politely instead of being killed by the system
                val longSide = maxOf(loaded.width, loaded.height)
                val enlarge = (settings.maxSide.toFloat() / longSide).coerceAtMost(2f).let { if (it >= 1.2f) it else 1f }
                val need = (loaded.width.toLong() * loaded.height * 40L * enlarge * enlarge).toLong()
                if (need > availableMemory() * 0.85) throw OutOfMemoryError("needs $need bytes")
                _state.update { it.copy(busy = Busy.TRACING, progress = 0f) }
                val output = withContext(Dispatchers.Default) {
                    engineLock.withLock {
                        val listener = ProgressListener { f ->
                            _state.update { it.copy(progress = f) }
                            isActive
                        }
                        val result = VektorEngine.vectorize(
                            loaded.pixels, loaded.width, loaded.height,
                            loaded.sourceWidth, loaded.sourceHeight,
                            settings.params, premultiplied = true, listener = listener,
                            upscaleTo = settings.maxSide,
                        ) ?: return@withLock null
                        val rev = ++revision
                        workDir.mkdirs()
                        val file = File(workDir, "result_$rev.svg")
                        file.writeBytes(result.svg)
                        workDir.listFiles { f -> f.name.startsWith("result_") && f != file }?.forEach { it.delete() }
                        TraceOutput(
                            file, loaded.previewFile, loaded.sourceWidth, loaded.sourceHeight,
                            loaded.width, loaded.height, result.stats, rev,
                        )
                    }
                }
                if (output != null && isActive) {
                    _state.update { it.copy(output = output, busy = Busy.NONE, progress = 1f) }
                }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: OutOfMemoryError) {
                image = null
                _state.update { it.copy(busy = Busy.NONE, message = UiMessage.OutOfMemory, hasImage = it.output != null) }
            } catch (e: Exception) {
                val failedLoading = _state.value.busy == Busy.LOADING
                _state.update {
                    it.copy(
                        busy = Busy.NONE,
                        hasImage = it.output != null || !failedLoading,
                        message = if (failedLoading) UiMessage.LoadFailed else UiMessage.TraceFailed(e.message ?: e.javaClass.simpleName),
                    )
                }
                if (failedLoading && _state.value.output == null) imageUri = null
            }
        }
    }

    private fun availableMemory(): Long {
        val am = getApplication<Application>().getSystemService(ActivityManager::class.java) ?: return Long.MAX_VALUE
        val info = ActivityManager.MemoryInfo()
        am.getMemoryInfo(info)
        return info.availMem
    }

    /** Suggested file name for the export. */
    fun exportName(): String = (_state.value.imageName.ifEmpty { "image" }) + ".svg"

    fun saveTo(target: Uri) {
        val output = _state.value.output ?: return
        viewModelScope.launch {
            val ok = withContext(Dispatchers.IO) {
                runCatching {
                    getApplication<Application>().contentResolver.openOutputStream(target, "wt")!!.use { out ->
                        output.svgFile.inputStream().use { it.copyTo(out) }
                    }
                }.isSuccess
            }
            _state.update { it.copy(message = if (ok) UiMessage.Saved else UiMessage.SaveFailed) }
        }
    }

    /** Copies the SVG under its export name and returns a shareable content URI. */
    suspend fun shareUri(): Uri? {
        val output = _state.value.output ?: return null
        return withContext(Dispatchers.IO) {
            runCatching {
                shareDir.deleteRecursively()
                shareDir.mkdirs()
                val file = File(shareDir, exportName())
                output.svgFile.copyTo(file, overwrite = true)
                val app = getApplication<Application>()
                FileProvider.getUriForFile(app, "${app.packageName}.files", file)
            }.getOrNull()
        }
    }
}
