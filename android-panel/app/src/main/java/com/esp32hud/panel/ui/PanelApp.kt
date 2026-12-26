package com.esp32hud.panel.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.BarChart
import androidx.compose.material.icons.outlined.Dashboard
import androidx.compose.material.icons.outlined.Handyman
import androidx.compose.material.icons.outlined.SportsEsports
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.StopState
import kotlinx.coroutines.delay

enum class Dest(val label: String, val icon: ImageVector) {
    Combat("實戰", Icons.Outlined.SportsEsports),
    Panel("控制台", Icons.Outlined.Dashboard),
    Status("戰況", Icons.Outlined.BarChart),
    Tools("工具", Icons.Outlined.Handyman),
    System("系統", Icons.Outlined.Tune),
}

/** 畫面共用時鐘：倒數、失聯判斷每 250ms 更新 */
@Composable
fun rememberNow(): Long {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) {
        while (true) {
            now = System.currentTimeMillis()
            delay(250)
        }
    }
    return now
}

@Composable
fun PanelApp() {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val stop by PanelRepository.stop.collectAsStateWithLifecycle()
    var dest by rememberSaveable { mutableStateOf(Dest.Combat) }
    val now = rememberNow()

    // 急停確認或失敗的提示 6 秒後回到一般狀態
    LaunchedEffect(stop) {
        if (stop == StopState.CONFIRMED || stop == StopState.FAILED) {
            delay(6_000)
            PanelRepository.setStop(StopState.IDLE)
        }
    }
    BackHandler(enabled = dest != Dest.Combat) { dest = Dest.Combat }

    // 主控台回覆遙控結果：流水號變了就跳出提示（第一次收到的舊訊息不顯示）
    val snackbar = remember { SnackbarHostState() }
    var seenMsgId by remember { mutableStateOf<Int?>(null) }
    LaunchedEffect(state.control.msgId, state.control.known) {
        val c = state.control
        if (!c.known) return@LaunchedEffect
        val seen = seenMsgId
        seenMsgId = c.msgId
        if (seen != null && seen != c.msgId && c.msg.isNotBlank()) {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(c.msg)
        }
    }

    // 主控台背景執行緒的即時回覆（遠端操作、啟動魔獸）
    val remoteMsg by PanelRepository.remoteMsg.collectAsStateWithLifecycle()
    LaunchedEffect(remoteMsg.first) {
        if (remoteMsg.first > 0 && remoteMsg.second.isNotBlank()) {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(remoteMsg.second)
        }
    }

    val status = trackStatus(state, now, stop)
    val title = listOf(state.live.role, state.live.spec).filter { it.isNotBlank() }.joinToString(" · ")

    // 直向與橫向版面共用同一份頁面：轉向時只搬位置、不重建，
    // 否則「遠端」的全螢幕、選到的分頁都會消失（全螢幕一轉橫就被關掉又轉回直向）
    val screen = remember {
        movableContentOf { d: Dest, t: Long, wide: Boolean -> Screen(d, t, wide) }
    }

    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Box(Modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val wide = maxWidth >= 600.dp
            val strip: @Composable (WindowInsetsSides) -> Unit = { sides ->
                FlagStrip(
                    status = status,
                    title = title,
                    stop = stop,
                    onStop = { PanelRepository.emergencyStop() },
                    insetSides = sides,
                )
            }
            if (wide) {
                // 橫向：導覽列佔滿左側全高，旗號列只橫跨右側內容
                Row(Modifier.fillMaxSize()) {
                    NavigationRail(
                        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
                        modifier = Modifier.fillMaxHeight().windowInsetsPadding(
                            WindowInsets.safeDrawing.only(WindowInsetsSides.Start + WindowInsetsSides.Vertical)
                        ),
                    ) {
                        Spacer(Modifier.weight(1f))
                        Dest.entries.forEach { d ->
                            NavigationRailItem(
                                selected = dest == d,
                                onClick = { dest = d },
                                icon = { Icon(d.icon, contentDescription = null) },
                                label = { Text(d.label) },
                            )
                        }
                        Spacer(Modifier.weight(1f))
                    }
                    Column(Modifier.weight(1f)) {
                        strip(WindowInsetsSides.Top + WindowInsetsSides.End)
                        Box(
                            Modifier.weight(1f).windowInsetsPadding(
                                WindowInsets.safeDrawing.only(WindowInsetsSides.End + WindowInsetsSides.Bottom)
                            )
                        ) { screen(dest, now, true) }
                    }
                }
            } else {
                Column(Modifier.fillMaxSize()) {
                    strip(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
                    Box(Modifier.weight(1f)) { screen(dest, now, false) }
                    NavigationBar(containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
                        Dest.entries.forEach { d ->
                            NavigationBarItem(
                                selected = dest == d,
                                onClick = { dest = d },
                                icon = { Icon(d.icon, contentDescription = null) },
                                label = { Text(d.label) },
                            )
                        }
                    }
                }
            }
        }
            SnackbarHost(
                snackbar,
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(bottom = 88.dp),
            )
        }
    }
}

/** 戰況：正在打的這一場，和存下來的戰報 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun StatusTabs(now: Long, wide: Boolean) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    Column(Modifier.fillMaxSize()) {
        PrimaryTabRow(selectedTabIndex = tab, containerColor = MaterialTheme.colorScheme.background) {
            listOf("即時", "戰報").forEachIndexed { i, t -> Tab(selected = tab == i, onClick = { tab = i }, text = { Text(t) }) }
        }
        if (tab == 0) StatusScreen(now, wide) else ReportScreen(wide)
    }
}

@Composable
private fun Screen(dest: Dest, now: Long, wide: Boolean) {
    when (dest) {
        Dest.Combat -> CombatScreen(now, wide)
        Dest.Panel -> PanelScreen(now)
        Dest.Status -> StatusTabs(now, wide)
        Dest.Tools -> ToolsScreen(now)
        Dest.System -> SystemScreen(now)
    }
}
