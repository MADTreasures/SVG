package com.madtreasures.vektor.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.madtreasures.vektor.Busy
import com.madtreasures.vektor.MainViewModel
import com.madtreasures.vektor.Preset
import com.madtreasures.vektor.R
import com.madtreasures.vektor.RESOLUTIONS
import com.madtreasures.vektor.Settings
import com.madtreasures.vektor.TraceOutput
import com.madtreasures.vektor.UiMessage
import com.madtreasures.vektor.UiState
import com.madtreasures.vektor.engine.TraceParams
import java.text.NumberFormat
import kotlin.math.roundToInt

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun VektorApp(
    viewModel: MainViewModel,
    onPickImage: () -> Unit,
    onPickFile: () -> Unit,
    onSave: () -> Unit,
    onShare: () -> Unit,
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    val context = LocalContext.current

    LaunchedEffect(state.message) {
        val text = when (val m = state.message) {
            null -> null
            UiMessage.LoadFailed -> context.getString(R.string.error_load)
            UiMessage.OutOfMemory -> context.getString(R.string.error_memory)
            UiMessage.SaveFailed -> context.getString(R.string.error_save)
            UiMessage.Saved -> context.getString(R.string.saved)
            is UiMessage.TraceFailed -> context.getString(R.string.error_trace, m.detail)
        }
        if (text != null) {
            viewModel.consumeMessage()
            snackbar.showSnackbar(text)
        }
    }

    // back leaves the editor before it leaves the app
    BackHandler(enabled = state.hasImage) { viewModel.closeImage() }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        text = if (state.hasImage && state.imageName.isNotEmpty()) state.imageName else stringResource(R.string.app_name),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                actions = {
                    if (state.hasImage) {
                        IconButton(onClick = onPickImage) {
                            Icon(painterResource(R.drawable.ic_image), contentDescription = stringResource(R.string.new_image))
                        }
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
            )
        },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            if (!state.hasImage) {
                EmptyState(onPickImage, onPickFile)
            } else {
                Editor(
                    state = state,
                    onPreset = viewModel::selectPreset,
                    onPreview = viewModel::previewParams,
                    onCommit = viewModel::commitParams,
                    onMaxSide = viewModel::setMaxSide,
                    onSave = onSave,
                    onShare = onShare,
                )
            }
        }
    }
}

@Composable
internal fun EmptyState(onPickImage: () -> Unit, onPickFile: () -> Unit) {
    Column(
        modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp, vertical = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box(
            modifier = Modifier.size(112.dp).clip(RoundedCornerShape(28.dp)).background(Color(0xFF1F1B3A)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                painterResource(R.drawable.ic_launcher_foreground),
                contentDescription = null,
                tint = Color.Unspecified,
                modifier = Modifier.size(168.dp),
            )
        }
        Spacer(Modifier.height(28.dp))
        Text(
            stringResource(R.string.empty_title),
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(12.dp))
        Text(
            stringResource(R.string.empty_body),
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier.widthIn(max = 420.dp),
        )
        Spacer(Modifier.height(32.dp))
        Button(onClick = onPickImage, modifier = Modifier.heightIn(min = 56.dp).widthIn(min = 220.dp)) {
            Icon(painterResource(R.drawable.ic_image), contentDescription = null)
            Spacer(Modifier.width(10.dp))
            Text(stringResource(R.string.pick_image), style = MaterialTheme.typography.titleMedium)
        }
        Spacer(Modifier.height(8.dp))
        TextButton(onClick = onPickFile) {
            Icon(painterResource(R.drawable.ic_folder), contentDescription = null, modifier = Modifier.size(18.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.pick_file))
        }
        Spacer(Modifier.height(28.dp))
        Text(
            stringResource(R.string.empty_hint),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier.widthIn(max = 360.dp),
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Editor(
    state: UiState,
    onPreset: (Preset) -> Unit,
    onPreview: (TraceParams) -> Unit,
    onCommit: (TraceParams) -> Unit,
    onMaxSide: (Int) -> Unit,
    onSave: () -> Unit,
    onShare: () -> Unit,
) {
    var mode by rememberSaveable { mutableStateOf(ViewMode.COMPARE) }
    var resetSignal by remember { mutableIntStateOf(0) }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth > maxHeight && maxWidth >= 720.dp
        val panelMaxHeight = maxHeight * 0.5f
        val preview: @Composable (Modifier) -> Unit = { m ->
            Box(m.background(Color(0xFF111318))) {
                PreviewPane(
                    output = state.output,
                    mode = mode,
                    resetSignal = resetSignal,
                    labelOriginal = stringResource(R.string.label_original),
                    labelVector = stringResource(R.string.label_vector),
                    modifier = Modifier.fillMaxSize(),
                )
                if (state.output != null) {
                    Row(
                        Modifier.align(Alignment.TopCenter).padding(top = 10.dp, start = 12.dp, end = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        SingleChoiceSegmentedButtonRow {
                            val modes = listOf(
                                ViewMode.COMPARE to R.string.mode_compare,
                                ViewMode.VECTOR to R.string.mode_vector,
                                ViewMode.ORIGINAL to R.string.mode_original,
                            )
                            modes.forEachIndexed { i, (m2, label) ->
                                SegmentedButton(
                                    selected = mode == m2,
                                    onClick = { mode = m2 },
                                    shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                                    icon = {},
                                    colors = SegmentedButtonDefaults.colors(
                                        inactiveContainerColor = MaterialTheme.colorScheme.surface.copy(alpha = 0.88f),
                                    ),
                                ) { Text(stringResource(label), maxLines = 1) }
                            }
                        }
                        Spacer(Modifier.width(6.dp))
                        Surface(shape = RoundedCornerShape(50), color = MaterialTheme.colorScheme.surface.copy(alpha = 0.88f)) {
                            IconButton(onClick = { resetSignal++ }) {
                                Icon(painterResource(R.drawable.ic_fit), contentDescription = stringResource(R.string.reset_view))
                            }
                        }
                    }
                }
                BusyOverlay(state, Modifier.align(Alignment.BottomCenter))
            }
        }
        val controls: @Composable (Modifier) -> Unit = { m ->
            ControlPanel(state, onPreset, onPreview, onCommit, onMaxSide, onSave, onShare, m)
        }
        if (wide) {
            Row(Modifier.fillMaxSize()) {
                preview(Modifier.weight(1f).fillMaxSize())
                controls(Modifier.width(380.dp).fillMaxSize())
            }
        } else {
            Column(Modifier.fillMaxSize()) {
                preview(Modifier.weight(1f).fillMaxWidth())
                controls(Modifier.fillMaxWidth().heightIn(max = panelMaxHeight))
            }
        }
    }
}

@Composable
private fun BusyOverlay(state: UiState, modifier: Modifier = Modifier) {
    AnimatedVisibility(visible = state.busy != Busy.NONE, modifier = modifier) {
        Column(Modifier.fillMaxWidth()) {
            Surface(
                color = Color.Black.copy(alpha = 0.6f),
                shape = RoundedCornerShape(14.dp),
                modifier = Modifier.align(Alignment.CenterHorizontally).padding(bottom = 10.dp),
            ) {
                Text(
                    text = if (state.busy == Busy.LOADING) {
                        stringResource(R.string.working_loading)
                    } else {
                        stringResource(R.string.working_tracing, (state.progress * 100).roundToInt())
                    },
                    color = Color.White,
                    style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.padding(horizontal = 14.dp, vertical = 7.dp),
                )
            }
            if (state.busy == Busy.LOADING) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
            } else {
                val p by animateFloatAsState(state.progress, label = "progress")
                LinearProgressIndicator(progress = { p }, modifier = Modifier.fillMaxWidth())
            }
        }
    }
}

@Composable
private fun ControlPanel(
    state: UiState,
    onPreset: (Preset) -> Unit,
    onPreview: (TraceParams) -> Unit,
    onCommit: (TraceParams) -> Unit,
    onMaxSide: (Int) -> Unit,
    onSave: () -> Unit,
    onShare: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val settings = state.settings
    val params = settings.params
    var advanced by rememberSaveable { mutableStateOf(false) }
    Surface(modifier = modifier, color = MaterialTheme.colorScheme.surfaceContainer, tonalElevation = 2.dp) {
        Column(Modifier.navigationBarsPadding()) {
            Column(
                Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(top = 10.dp),
            ) {
                StatsLine(state.output, Modifier.padding(horizontal = 16.dp))
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    PresetChip(Preset.ILLUSTRATION, R.string.preset_illustration, settings, onPreset)
                    PresetChip(Preset.PHOTO, R.string.preset_photo, settings, onPreset)
                    PresetChip(Preset.LOGO, R.string.preset_logo, settings, onPreset)
                    PresetChip(Preset.MAX, R.string.preset_max, settings, onPreset)
                    if (settings.preset == Preset.CUSTOM) {
                        FilterChip(selected = true, onClick = {}, label = { Text(stringResource(R.string.preset_custom)) })
                    }
                }
                LabeledSlider(stringResource(R.string.detail), params.detail, { onPreview(params.copy(detail = it)) }) {
                    onCommit(params)
                }
                Row(
                    Modifier.fillMaxWidth().clickable { advanced = !advanced }.padding(horizontal = 16.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(stringResource(R.string.advanced), style = MaterialTheme.typography.labelLarge, modifier = Modifier.weight(1f))
                    Icon(
                        painterResource(R.drawable.ic_expand),
                        contentDescription = null,
                        modifier = Modifier.rotate(if (advanced) 180f else 0f),
                    )
                }
                AnimatedVisibility(advanced) {
                    Column {
                        LabeledSlider(stringResource(R.string.smoothness), params.smoothness, { onPreview(params.copy(smoothness = it)) }) {
                            onCommit(params)
                        }
                        LabeledSlider(stringResource(R.string.denoise), params.denoise, { onPreview(params.copy(denoise = it)) }) {
                            onCommit(params)
                        }
                        SwitchRow(R.string.gradients, R.string.gradients_hint, params.gradients) { onCommit(params.copy(gradients = it)) }
                        SwitchRow(R.string.stacked, R.string.stacked_hint, params.stacked) { onCommit(params.copy(stacked = it)) }
                        SwitchRow(R.string.gap_filler, R.string.gap_filler_hint, params.gapFiller) { onCommit(params.copy(gapFiller = it)) }
                        Text(
                            stringResource(R.string.resolution),
                            style = MaterialTheme.typography.bodyLarge,
                            modifier = Modifier.padding(start = 16.dp, top = 8.dp),
                        )
                        Row(
                            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 4.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            RESOLUTIONS.forEach { r ->
                                FilterChip(
                                    selected = settings.maxSide == r,
                                    onClick = { onMaxSide(r) },
                                    label = { Text(stringResource(R.string.resolution_value, r)) },
                                )
                            }
                        }
                        Spacer(Modifier.height(4.dp))
                    }
                }
            }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                val ready = state.output != null
                Button(onClick = onSave, enabled = ready, modifier = Modifier.weight(1f).heightIn(min = 52.dp)) {
                    Icon(painterResource(R.drawable.ic_save), contentDescription = null, modifier = Modifier.size(20.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.save))
                }
                FilledTonalButton(onClick = onShare, enabled = ready, modifier = Modifier.weight(1f).heightIn(min = 52.dp)) {
                    Icon(painterResource(R.drawable.ic_share), contentDescription = null, modifier = Modifier.size(20.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.share))
                }
            }
        }
    }
}

@Composable
private fun StatsLine(output: TraceOutput?, modifier: Modifier = Modifier) {
    val text = if (output == null) {
        " "
    } else {
        val nf = NumberFormat.getIntegerInstance()
        val size = if (output.stats.bytes >= 1_000_000) {
            String.format(java.util.Locale.getDefault(), "%.1f MB", output.stats.bytes / 1e6)
        } else {
            "${(output.stats.bytes / 1000).coerceAtLeast(1)} kB"
        }
        val secs = String.format(java.util.Locale.getDefault(), "%.1f", output.stats.millis / 1000.0)
        stringResource(R.string.stats, nf.format(output.stats.paths), nf.format(output.stats.nodes), size, secs)
    }
    Text(
        text,
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier,
    )
}

@Composable
private fun PresetChip(preset: Preset, label: Int, settings: Settings, onPreset: (Preset) -> Unit) {
    FilterChip(
        selected = settings.preset == preset,
        onClick = { onPreset(preset) },
        label = { Text(stringResource(label)) },
    )
}

@Composable
private fun LabeledSlider(label: String, value: Float, onChange: (Float) -> Unit, onDone: () -> Unit) {
    Column(Modifier.padding(horizontal = 16.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(
                "${(value * 100).roundToInt()} %",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Slider(value = value, onValueChange = onChange, onValueChangeFinished = onDone, valueRange = 0f..1f)
    }
}

@Composable
private fun SwitchRow(title: Int, hint: Int, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable { onChange(!checked) }.padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(stringResource(title), style = MaterialTheme.typography.bodyLarge)
            Text(stringResource(hint), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Spacer(Modifier.width(12.dp))
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
