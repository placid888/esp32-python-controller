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
import androidx.compose.material3.FilterChip
import androidx.compose.foundation.layout.heightIn
import androidx.compose.runtime.mutableStateOf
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

/** 橫向全螢幕：開啟時鎖橫向並隱藏系統列，關閉後還原 */
@Composable
internal fun LandscapeDialog(onClose: () -> Unit, content: @Composable () -> Unit) {
    val activity = LocalContext.current.findActivity()
    DisposableEffect(activity) {
        val before = activity?.requestedOrientation
        // 固定同一個橫向：不看手機有沒有鎖定方向，手機晃動或翻面也不跟著轉
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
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
        content()
    }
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
    /** 顯示「搖桿」切換：開啟後畫面上疊十字鍵、類比搖桿與自訂按鍵，直接操作魔獸 */
    gamepad: Boolean = false,
) {
    LandscapeDialog(onClose) {
        var padOn by remember { mutableStateOf(false) }
        var editing by remember { mutableStateOf(false) }
        var zoom by remember { mutableFloatStateOf(1f) }
        var panX by remember { mutableFloatStateOf(0f) }
        var panY by remember { mutableFloatStateOf(0f) }
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black)
                .pointerInput(padOn) {
                    // 搖桿模式：畫面不縮放、不平移，觸控都留給搖桿
                    if (padOn) return@pointerInput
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
                    onTap = { x, y -> if (!padOn) onTap(x, y) },
                    modifier = Modifier.graphicsLayer {
                        scaleX = zoom
                        scaleY = zoom
                        translationX = panX
                        translationY = panY
                    },
                )
            }
            if (padOn) {
                GamepadOverlay(editing = editing, onEditDone = { editing = false })
            }
            Row(
                Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (gamepad) {
                    FilterChip(
                        selected = padOn,
                        onClick = {
                            padOn = !padOn
                            editing = false
                            if (padOn) {
                                zoom = 1f
                                panX = 0f
                                panY = 0f
                            }
                        },
                        label = { Text("搖桿", color = Color.White) },
                        modifier = Modifier.padding(end = 4.dp).heightIn(min = 48.dp),
                    )
                    if (padOn && !editing) {
                        TextButton(onClick = { editing = true }) { Text("編輯按鍵", color = Color.White) }
                        FishToggleButton(rememberNow(), Modifier.padding(start = 4.dp).heightIn(min = 48.dp))
                    }
                }
                if (!padOn) Text(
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
            if (actions != null && !padOn) {
                Row(
                    Modifier.align(Alignment.BottomEnd).safeDrawingPadding().padding(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) { actions() }
            }
        }
    }
}
