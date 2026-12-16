package com.esp32hud.panel.ui

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.esp32hud.panel.ViewFrame

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** 全螢幕縮放的範圍：1 倍（整張）到 6 倍 */
internal fun clampZoom(z: Float): Float = z.coerceIn(1f, 6f)

/** 平移不超出畫面：放大 z 倍時，內容最多能往一邊移 (z-1)/2 個寬／高 */
internal fun clampPan(pan: Float, zoom: Float, extent: Float): Float {
    val max = (zoom - 1f) * extent / 2f
    return pan.coerceIn(-max, max)
}

/**
 * 橫向全螢幕看遊戲畫面：雙指縮放、單指拖曳、點一下選位置（與小畫面相同的回呼）。
 * 開啟時鎖橫向並隱藏系統列，關閉後還原。
 */
@Composable
internal fun GameViewerDialog(
    frame: ViewFrame?,
    marks: List<Mark>,
    status: String,
    onTap: (Int, Int) -> Unit,
    onClose: () -> Unit,
    actions: (@Composable () -> Unit)? = null,
) {
    val activity = LocalContext.current.findActivity()
    DisposableEffect(activity) {
        val before = activity?.requestedOrientation
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        onDispose {
            if (before != null) activity.requestedOrientation = before
        }
    }
    Dialog(
        onDismissRequest = onClose,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val view = LocalView.current
        DisposableEffect(view) {
            val window = (view.parent as? DialogWindowProvider)?.window
            if (window != null) {
                WindowCompat.getInsetsController(window, view).apply {
                    systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    hide(WindowInsetsCompat.Type.systemBars())
                }
            }
            onDispose { }
        }
        var zoom by remember { mutableFloatStateOf(1f) }
        var panX by remember { mutableFloatStateOf(0f) }
        var panY by remember { mutableFloatStateOf(0f) }
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black)
                .pointerInput(Unit) {
                    detectTransformGestures { _, pan, gz, _ ->
                        zoom = clampZoom(zoom * gz)
                        panX = clampPan(panX + pan.x, zoom, size.width.toFloat())
                        panY = clampPan(panY + pan.y, zoom, size.height.toFloat())
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            if (frame == null) {
                Text("等待主控台傳來畫面…", color = Color.White)
            } else {
                FrameImage(
                    frame = frame,
                    filter = if (zoom > 2f) FilterQuality.None else FilterQuality.Low,
                    marks = marks,
                    onTap = onTap,
                    modifier = Modifier.graphicsLayer {
                        scaleX = zoom
                        scaleY = zoom
                        translationX = panX
                        translationY = panY
                    },
                )
            }
            Row(
                Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    status,
                    color = Color.White,
                    modifier = Modifier
                        .background(Color.Black.copy(alpha = 0.55f), RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                )
                if (zoom > 1f) {
                    TextButton(onClick = { zoom = 1f; panX = 0f; panY = 0f }) { Text("還原大小", color = Color.White) }
                }
                FilledTonalIconButton(onClick = onClose, modifier = Modifier.padding(start = 4.dp)) {
                    Icon(Icons.Outlined.Close, contentDescription = "關閉全螢幕")
                }
            }
            if (actions != null) {
                Row(
                    Modifier.align(Alignment.BottomEnd).safeDrawingPadding().padding(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) { actions() }
            }
        }
    }
}
