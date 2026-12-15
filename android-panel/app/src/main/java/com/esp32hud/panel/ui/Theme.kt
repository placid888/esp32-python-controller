package com.esp32hud.panel.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/**
 * 維修站計時看板：深色碳纖底，旗號色只用在有意義的狀態上。
 * 綠＝施放中、黃＝模擬／注意、紅＝停止／失聯、紫＝個人最佳、藍＝可操作。
 */
@Immutable
object Flag {
    val Green = Color(0xFF2BD46A)
    val Yellow = Color(0xFFFFC400)
    val Red = Color(0xFFFF453A)
    val Purple = Color(0xFFB26BFF)
    val Blue = Color(0xFF4FB3FF)
    val Idle = Color(0xFF2A3140)

    /** 旗號色上的文字色（黃、綠底用深色字，紅、紫、灰底用白字） */
    fun on(bg: Color): Color = when (bg) {
        Green, Yellow, Blue -> Color(0xFF0B0E13)
        else -> Color.White
    }

    /** CYD 資訊格顏色代碼 → 旗號色 */
    fun ofCode(c: Char): Color = when (c) {
        'g' -> Green
        'y' -> Yellow
        'r' -> Red
        'c' -> Blue
        'm' -> Color(0xFF7D8798)
        else -> Color(0xFFE8ECF2)
    }
}

private val Scheme = darkColorScheme(
    primary = Flag.Blue,
    onPrimary = Color(0xFF04121F),
    primaryContainer = Color(0xFF123049),
    onPrimaryContainer = Color(0xFFCFE8FF),
    secondary = Color(0xFF9FB2CC),
    onSecondary = Color(0xFF0B0E13),
    secondaryContainer = Color(0xFF263042),
    onSecondaryContainer = Color(0xFFDCE6F5),
    tertiary = Flag.Purple,
    error = Flag.Red,
    onError = Color.White,
    errorContainer = Color(0xFF4A1512),
    onErrorContainer = Color(0xFFFFDAD6),
    background = Color(0xFF0B0E13),
    onBackground = Color(0xFFE8ECF2),
    surface = Color(0xFF0B0E13),
    onSurface = Color(0xFFE8ECF2),
    surfaceVariant = Color(0xFF1B212B),
    onSurfaceVariant = Color(0xFF9AA4B4),
    surfaceContainerLowest = Color(0xFF080A0E),
    surfaceContainerLow = Color(0xFF10141A),
    surfaceContainer = Color(0xFF141922),
    surfaceContainerHigh = Color(0xFF1A2029),
    surfaceContainerHighest = Color(0xFF212833),
    outline = Color(0xFF39424F),
    outlineVariant = Color(0xFF262D38),
)

/** 計時數字一律等寬，跳動時不晃 */
private val Tabular = "tnum"

private fun t(size: Int, weight: FontWeight, line: Int, track: Double = 0.0) = TextStyle(
    fontSize = size.sp,
    fontWeight = weight,
    lineHeight = line.sp,
    letterSpacing = track.sp,
    fontFeatureSettings = Tabular,
)

private val PanelType = Typography(
    displayLarge = t(88, FontWeight.Black, 92, -2.0),
    displayMedium = t(56, FontWeight.Black, 60, -1.0),
    displaySmall = t(40, FontWeight.Bold, 44, -0.5),
    headlineMedium = t(28, FontWeight.Bold, 34),
    headlineSmall = t(22, FontWeight.Bold, 28),
    titleLarge = t(20, FontWeight.SemiBold, 26),
    titleMedium = t(16, FontWeight.SemiBold, 22),
    titleSmall = t(14, FontWeight.SemiBold, 20),
    bodyLarge = t(16, FontWeight.Normal, 24),
    bodyMedium = t(14, FontWeight.Normal, 20),
    bodySmall = t(12, FontWeight.Normal, 16),
    labelLarge = t(14, FontWeight.SemiBold, 20),
    labelMedium = t(12, FontWeight.SemiBold, 16, 0.3),
    labelSmall = t(11, FontWeight.Medium, 14, 0.4),
)

@Composable
fun PanelTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = Scheme, typography = PanelType, content = content)
}
