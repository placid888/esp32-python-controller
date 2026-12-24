package com.esp32hud.panel

import android.app.Application
import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

/** 排好、可以送出的一頁 */
class ReadyPage(val key: Int, val title: String, val jpeg: ByteArray, val thumb: ImageBitmap)

enum class GuideKind { NONE, IMAGES, TEXT }

data class GuideUi(
    val kind: GuideKind = GuideKind.NONE,
    val images: List<Uri> = emptyList(),
    val text: String = "",
    val fit: GuideFit = GuideFit.AUTO,
    val size: GuideTextSize = GuideTextSize.MEDIUM,
    val pages: List<ReadyPage> = emptyList(),
    val preparing: Boolean = false,
    val prepareError: String = "",
    val board: GuideBoard? = null,
    val boardBusy: Boolean = false,
    val boardError: String = "",
    val badCode: Boolean = false,
    val replace: Boolean = false,
    /** 正在送第幾頁／共幾頁 */
    val sending: Pair<Int, Int>? = null,
    val sendError: String = "",
    val notice: String = "",
) {
    fun cleared() = copy(
        kind = GuideKind.NONE, images = emptyList(), text = "", pages = emptyList(),
        preparing = false, prepareError = "", sendError = "",
    )
}

class GuideViewModel(app: Application) : AndroidViewModel(app) {
    private val _ui = MutableStateFlow(GuideUi())
    val ui: StateFlow<GuideUi> = _ui.asStateFlow()

    private var prepareJob: Job? = null
    private var boardJob: Job? = null
    private var nextKey = 0

    /** 分享進來的內容只收一次，畫面重建時不再重來 */
    var taken = false

    private val prefs get() = PanelRepository.prefs.value
    private val ready get() = prefs.wakerHost.isNotBlank() && PrefsStore.isValidPair(prefs.guideCode)

    init {
        if (prefs.wakerHost.isBlank()) find() else refresh()
    }

    fun setImages(uris: List<Uri>) {
        _ui.update { it.copy(kind = GuideKind.IMAGES, images = uris.take(GuideLayout.MAX_PAGES), text = "") }
        prepare()
    }

    fun setText(text: String) {
        _ui.update { it.copy(kind = GuideKind.TEXT, text = text.take(MAX_TEXT), images = emptyList()) }
        prepare(300)
    }

    fun setFit(fit: GuideFit) {
        _ui.update { it.copy(fit = fit) }
        prepare()
    }

    fun setSize(size: GuideTextSize) {
        _ui.update { it.copy(size = size) }
        prepare()
    }

    fun setReplace(on: Boolean) = _ui.update { it.copy(replace = on) }

    fun removePage(key: Int) = _ui.update { s ->
        val left = s.pages.filter { it.key != key }
        if (left.isEmpty() && !s.preparing) s.cleared() else s.copy(pages = left)
    }

    fun clear() {
        val old = prepareJob
        prepareJob = viewModelScope.launch {
            old?.cancelAndJoin()
            _ui.update { it.cleared() }
        }
    }

    fun noticeShown() = _ui.update { it.copy(notice = "") }

    /** 重新排版。先等上一輪真的停下來再清空，舊的頁才不會混進來 */
    private fun prepare(waitMs: Long = 0) {
        val old = prepareJob
        _ui.update { it.copy(preparing = true, prepareError = "", sendError = "") }
        prepareJob = viewModelScope.launch {
            old?.cancelAndJoin()
            delay(waitMs)
            _ui.update { it.copy(pages = emptyList()) }
            val s = _ui.value
            val error = withContext(Dispatchers.Default) {
                fun add(bmp: Bitmap, title: String) {
                    ensureActive()
                    if (_ui.value.pages.size >= GuideLayout.MAX_PAGES) {
                        throw GuideException("板子最多存 ${GuideLayout.MAX_PAGES} 頁，後面的沒有排進來")
                    }
                    val thumb = Bitmap.createScaledBitmap(bmp, 512, 300, true).asImageBitmap()
                    val page = ReadyPage(nextKey++, GuideLayout.clipTitle(title), GuideRender.encode(bmp), thumb)
                    bmp.recycle()
                    _ui.update { it.copy(pages = it.pages + page) }
                }
                try {
                    layOut(s, ::add)
                    ""
                } catch (e: GuideException) {
                    e.message.orEmpty()
                } catch (_: OutOfMemoryError) {
                    "手機記憶體不夠，請分幾次傳"
                }
            }
            _ui.update { it.copy(preparing = false, prepareError = error) }
        }
    }

    private fun layOut(s: GuideUi, add: (Bitmap, String) -> Unit) {
        val text = s.text.trim()
        if (s.kind == GuideKind.TEXT && text.isNotEmpty()) {
            val head = text.lineSequence().first().take(24)
            GuideRender.text(text, s.size) { b, i, n -> add(b, if (n > 1) "${i + 1}/$n $head" else head) }
        }
        val at = LocalDateTime.now().format(DateTimeFormatter.ofPattern("MM/dd HH:mm"))
        s.images.forEachIndexed { k, uri ->
            val name = if (s.images.size > 1) "圖片 ${k + 1}" else "圖片"
            GuideRender.image(getApplication<Application>().contentResolver, uri, s.fit) { b, i, n ->
                add(b, "$at $name" + if (n > 1) "（${i + 1}/$n）" else "")
            }
        }
    }

    fun saveBoard(host: String, code: String) {
        PanelRepository.updatePrefs { it.copy(wakerHost = host, guideCode = code) }
        refresh()
    }

    /** 廣播找板子；找到就記住位址 */
    fun find() {
        boardJob?.cancel()
        boardJob = viewModelScope.launch {
            _ui.update { it.copy(boardBusy = true, boardError = "", badCode = false) }
            val ip = GuideClient.find()
            if (ip != null) PanelRepository.updatePrefs { it.copy(wakerHost = ip) }
            _ui.update {
                it.copy(boardBusy = false, boardError = if (ip == null) "找不到板子：請確認它有電、和手機在同一個 Wi-Fi，或直接輸入 IP" else "")
            }
            if (ip != null) load()
        }
    }

    fun refresh() = onBoard { }

    fun delete(id: Long?) = onBoard { GuideClient.delete(prefs.wakerHost, prefs.guideCode, id) }

    private fun onBoard(work: suspend () -> Unit) {
        boardJob?.cancel()
        boardJob = viewModelScope.launch { load(work) }
    }

    /** 做完一件事後重新讀清單 */
    private suspend fun load(work: suspend () -> Unit = { }) {
        if (!ready) return
        _ui.update { it.copy(boardBusy = true, boardError = "", badCode = false) }
        try {
            work()
            val b = GuideClient.list(prefs.wakerHost, prefs.guideCode)
            _ui.update { it.copy(board = b, boardBusy = false) }
        } catch (e: GuideException) {
            _ui.update { it.copy(board = null, boardBusy = false, boardError = e.message.orEmpty(), badCode = e.badCode) }
        }
    }

    fun send() {
        val s = _ui.value
        if (s.sending != null || s.preparing || s.pages.isEmpty() || !ready) return
        boardJob?.cancel()
        val host = prefs.wakerHost
        val code = prefs.guideCode
        val total = s.pages.size
        _ui.update { it.copy(sending = 1 to total, sendError = "", boardBusy = false) }
        viewModelScope.launch {
            try {
                // 先確認配對碼和空位：檔案送到一半才被拒絕，只會看到斷線
                val board = GuideClient.list(host, code)
                val room = if (s.replace) board.max else board.free
                if (total > room) {
                    throw GuideException("板子只剩 $room 頁空位，這次要 $total 頁：請刪掉幾頁，或勾選換掉原有的")
                }
                if (s.replace && board.pages.isNotEmpty()) GuideClient.delete(host, code, null)
                s.pages.forEachIndexed { i, p ->
                    _ui.update { it.copy(sending = i + 1 to total) }
                    GuideClient.upload(host, code, p.title, p.jpeg, show = i == 0)
                    // 送成功的就拿掉；中途失敗時再按一次只會送剩下的
                    _ui.update { it.copy(pages = it.pages - p, replace = false) }
                }
                val where = when (GuideClient.inGameMode(host)) {
                    true -> "板子正在顯示"
                    false -> "板子切到遊戲模式就會顯示"
                    null -> "在板子的遊戲模式可以看"
                }
                _ui.update { it.cleared().copy(sending = null, notice = "已傳 $total 頁，$where") }
            } catch (e: GuideException) {
                val sent = total - _ui.value.pages.size
                val head = if (sent > 0) "已傳 $sent 頁，剩下的沒傳成功。" else ""
                _ui.update { it.copy(sending = null, sendError = head + e.message) }
            }
            load()
        }
    }

    private companion object {
        const val MAX_TEXT = 60_000
    }
}
