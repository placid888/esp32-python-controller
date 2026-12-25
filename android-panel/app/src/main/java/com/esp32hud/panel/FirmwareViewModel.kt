package com.esp32hud.panel

import android.app.Application
import android.net.Uri
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class FirmwareStep { IDLE, CHECKING, SENDING, WRITING, RESTARTING, VERIFYING }

data class FirmwareUi(
    val board: BoardFirmware? = null,
    val file: FirmwareFile? = null,
    val step: FirmwareStep = FirmwareStep.IDLE,
    val percent: Int = 0,
    val message: String = "",
    val error: Boolean = false,
) {
    val busy get() = step != FirmwareStep.IDLE
}

/** 選檔 → 送出 → 等板子重開並確認。離開這一頁也會繼續，關掉 App 才會停 */
class FirmwareViewModel(app: Application) : AndroidViewModel(app) {
    private val _ui = MutableStateFlow(FirmwareUi())
    val ui = _ui.asStateFlow()

    private val prefs get() = PanelRepository.prefs.value

    fun check() = run("") {
        val b = FirmwareClient.info(prefs.wakerHost, prefs.guideCode)
        _ui.update { it.copy(board = b) }
    }

    fun pick(uri: Uri) = run("") {
        val bytes = withContext(Dispatchers.IO) {
            runCatching {
                getApplication<Application>().contentResolver.openInputStream(uri)!!.use { s ->
                    val out = java.io.ByteArrayOutputStream()
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = s.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        if (out.size() > MAX_FILE) throw FirmwareException("檔案太大，這不是 S31 的韌體")
                    }
                    out.toByteArray()
                }
            }.getOrElse { throw it as? FirmwareException ?: FirmwareException("讀不到這個檔案。在雲端硬碟的話，請先下載到手機") }
        }
        val file = FirmwareClient.inspect(bytes)
        _ui.update { it.copy(file = file) }
        val b = FirmwareClient.info(prefs.wakerHost, prefs.guideCode)
        _ui.update { it.copy(board = b) }
    }

    fun forget() = _ui.update { if (it.busy) it else it.copy(file = null, message = "", error = false) }

    fun start() = run("") {
        val file = _ui.value.file ?: return@run
        val host = prefs.wakerHost
        val code = prefs.guideCode
        // 先問一次：配對碼不對的話，送到一半才被拒絕只會看到斷線
        val old = FirmwareClient.info(host, code)
        _ui.update { it.copy(board = old, step = FirmwareStep.SENDING, percent = 0) }
        if (old.pending) throw FirmwareException(FirmwareClient.describe(409, """{"msg":"verifying"}"""))
        if (old.maxBytes in 1..<file.bytes.size) throw FirmwareException(FirmwareClient.describe(413, ""))
        FirmwareClient.upload(host, code, file.bytes) { f ->
            _ui.update { it.copy(step = if (f < 1f) FirmwareStep.SENDING else FirmwareStep.WRITING, percent = (f * 100).toInt()) }
        }
        _ui.update { it.copy(step = FirmwareStep.RESTARTING) }
        delay(5_000)
        val end = System.nanoTime() + WAIT_NS
        while (System.nanoTime() < end) {
            val now = runCatching { FirmwareClient.info(host, code, 3_000) }.getOrNull()
            if (now != null) {
                _ui.update { it.copy(board = now) }
                if (now.slot == old.slot) throw FirmwareException("更新沒有生效，板子還是用原本的 ${now.version}，功能不受影響。可以再試一次")
                if (!now.pending) {
                    _ui.update { it.copy(file = null, message = "更新完成，S31 現在是 ${now.version}") }
                    return@run
                }
                _ui.update { it.copy(step = FirmwareStep.VERIFYING) }
            }
            delay(2_000)
        }
        throw FirmwareException("等不到 S31 回來。先看它的螢幕有沒有亮，再按「看目前版本」；新版連不上 Wi-Fi 時，板子約 3 分鐘會自己退回原本的版本")
    }

    private fun run(start: String, work: suspend () -> Unit) {
        if (_ui.value.busy) return
        _ui.update { it.copy(step = FirmwareStep.CHECKING, message = start, error = false) }
        viewModelScope.launch {
            try {
                work()
            } catch (e: FirmwareException) {
                _ui.update { it.copy(message = e.message.orEmpty(), error = true) }
            } finally {
                _ui.update { it.copy(step = FirmwareStep.IDLE) }
            }
        }
    }

    private companion object {
        const val MAX_FILE = 8 * 1024 * 1024
        const val WAIT_NS = 240_000_000_000L
    }
}
