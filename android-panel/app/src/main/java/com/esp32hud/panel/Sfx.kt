package com.esp32hud.panel

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.asin
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** 會發出音效的事件；聲音都是程式合成，不使用任何遊戲素材 */
enum class SfxEvent(
    val id: String,
    val label: String,
    val desc: String,
    val group: String,
    val defaultOn: Boolean = true,
    /** 遊戲警示種類代碼（與插件、主控台 game_alerts.rs 同步）；0 表示不是遊戲警示 */
    val gameKind: Int = 0,
) {
    COMBAT_START("combat_start", "戰鬥開始", "戰鬥循環啟動", "戰鬥"),
    COMBAT_STOP("combat_stop", "戰鬥停止", "戰鬥循環停止", "戰鬥"),
    AOE_ON("aoe_on", "切到群怪", "目標切成群怪 AoE", "戰鬥"),
    AOE_OFF("aoe_off", "切回單體", "目標切回單體", "戰鬥"),
    COOLDOWN_READY("cd_ready", "技能冷卻好了", "戰鬥中任一追蹤技能轉好（技能多時會很頻繁）", "戰鬥", defaultOn = false),
    FG_PAUSED("fg_paused", "暫停送鍵", "魔獸不在前景，自動暫停送鍵", "戰鬥"),
    REPORT("report", "戰鬥結算", "一場戰鬥結束、戰報送到手機", "戰鬥"),
    NEW_BEST("new_best", "打破 DPS 紀錄", "這場 DPS 是手機紀錄裡最高的", "戰鬥"),
    PARTY_LOW("party_low", "隊友低血量", "隊友血量掉到 35% 以下", "隊伍"),
    PARTY_DEAD("party_dead", "隊友陣亡", "隊友死亡", "隊伍"),
    FISH_START("fish_start", "開始釣魚", "ESP32 開始自動釣魚", "釣魚"),
    CATCH("catch", "上鉤", "偵測到水花、已收竿", "釣魚"),
    FISH_GOAL("fish_goal", "達成釣魚目標", "到達設定的目標竿數或上鉤數", "釣魚"),
    FISH_STOP("fish_stop", "釣魚停止", "自動釣魚停止", "釣魚"),
    PROF_DONE("prof_done", "批量加工完成", "節拍器按完設定的次數", "生活專業"),
    GATHER_DONE("gather_done", "採集完成", "採集讀條結束、上坐騎", "生活專業"),
    IDENTITY("identity", "身分不符", "角色與設定檔不一致，已停止送鍵", "警報"),
    HEARTBEAT("heartbeat", "插件心跳失聯", "遊戲插件沒有回應", "警報"),
    LINK_LOST("link_lost", "主控台失聯", "戰鬥或釣魚中失去和主控台的連線", "警報"),
    GA_READY_CHECK("ga_ready", "準備確認", "隊長發起準備確認", "遊戲警示", gameKind = 1),
    GA_RAID_WARNING("ga_raid_warn", "團隊警告", "團隊警告頻道的訊息", "遊戲警示", gameKind = 2),
    GA_BOSS_EMOTE("ga_boss_emote", "首領動作", "首領表情／大招提示", "遊戲警示", gameKind = 3),
    GA_BOSS_WHISPER("ga_boss_whisper", "首領點名你", "首領技能點名到你", "遊戲警示", gameKind = 4),
    GA_BOSS_MOD("ga_boss_mod", "首領模組警報", "DBM／BigWigs 的警報文字", "遊戲警示", gameKind = 5),
    GA_QUEUE_POP("ga_queue", "佇列找到隊伍", "隨機地城／團隊找到隊伍，要按接受", "遊戲警示", gameKind = 6),
    GA_PVP_QUEUE("ga_pvp", "戰場可進入", "戰場／競技場排到了", "遊戲警示", gameKind = 7),
    GA_WHISPER("ga_whisper", "收到密語", "有人密你（含 Battle.net）", "遊戲警示", gameKind = 8),
    GA_PARTY_INVITE("ga_invite", "組隊邀請", "有人邀請你組隊", "遊戲警示", gameKind = 9),
    GA_DUEL("ga_duel", "決鬥請求", "有人向你提出決鬥", "遊戲警示", gameKind = 10),
    GA_SUMMON("ga_summon", "召喚確認", "有人召喚你，要確認", "遊戲警示", gameKind = 11),
    GA_RESURRECT("ga_rez", "復活請求", "有人要復活你", "遊戲警示", gameKind = 12),
    GA_PLAYER_DEAD("ga_dead", "你死了", "自己的角色死亡", "遊戲警示", gameKind = 13),
    GA_LOSS_OF_CONTROL("ga_cc", "失去控制", "被暈、恐懼、變形等控場", "遊戲警示", gameKind = 14),
    GA_TRADE("ga_trade", "交易請求", "交易視窗打開", "遊戲警示", gameKind = 15),
    GA_ROLE_CHECK("ga_role", "職責確認", "隊伍發起職責確認", "遊戲警示", gameKind = 16),
    GA_GAME_SOUND("ga_sound", "遊戲警告音", "遊戲播了名稱帶警告／警報的音效", "遊戲警示", gameKind = 17),
    GA_BAG_FULL("ga_bag", "背包滿了", "背包已滿撿不到東西", "遊戲警示", gameKind = 18),
    GA_ENCOUNTER_START("ga_enc_start", "首領戰開始", "進入首領戰", "遊戲警示", gameKind = 19),
    GA_ENCOUNTER_WIN("ga_enc_win", "首領擊殺", "首領戰勝利", "遊戲警示", gameKind = 20),
    GA_ENCOUNTER_WIPE("ga_enc_wipe", "首領戰滅團", "首領戰失敗", "遊戲警示", gameKind = 21),
    GA_LOW_HEALTH("ga_low_hp", "血量過低", "自己的血量掉到 30% 以下", "遊戲警示", gameKind = 22),
    LINK_BACK("link_back", "重新連上主控台", "失聯後恢復連線", "連線"),
    ESP_CONNECT("esp_connect", "ESP32 已連線", "主控台連上 ESP32 送鍵主機", "連線"),
    ESP_DISCONNECT("esp_disconnect", "ESP32 中斷", "主控台與 ESP32 的連線中斷", "連線"),
    ESTOP("estop", "緊急停止", "按下緊急停止", "操作"),
    REMOTE_OK("remote_ok", "遙控回覆", "主控台回覆了遙控結果", "操作"),
    TAP("tap", "按鈕回饋", "送出遙控指令時輕點一聲", "操作");

    companion object {
        fun byId(id: String): SfxEvent? = entries.firstOrNull { it.id == id }

        fun forGameKind(kind: Int): SfxEvent? = if (kind <= 0) null else entries.firstOrNull { it.gameKind == kind }

        /** 這些遊戲警示要通知列與強震動（通常要你馬上按東西） */
        val URGENT_GAME = setOf(1, 4, 6, 7, 11, 12, 13, 16, 22)
    }
}

/** 由狀態變化推出要播的音效（純函式，可測試） */
object SfxDiff {
    const val PARTY_LOW_PCT = 35

    fun events(old: PanelState, new: PanelState): List<SfxEvent> {
        // 第一次收到資料只是同步狀態，不算事件
        if (old.lastRxMs == 0L) return emptyList()
        val out = mutableListOf<SfxEvent>()
        val o = old.live
        val n = new.live
        if (!o.running && n.running) out += SfxEvent.COMBAT_START
        if (o.running && !n.running) out += SfxEvent.COMBAT_STOP
        if (!o.aoe && n.aoe) out += SfxEvent.AOE_ON
        if (o.aoe && !n.aoe) out += SfxEvent.AOE_OFF
        if (o.foreground != 2 && n.foreground == 2) out += SfxEvent.FG_PAUSED

        if (n.running && new.cooldowns !== old.cooldowns) {
            val wasReady = old.cooldowns.associate { it.label to it.ready }
            if (new.cooldowns.any { it.ready && wasReady[it.label] == false }) out += SfxEvent.COOLDOWN_READY
        }

        if (new.partyEnabled && old.partyEnabled) {
            for (i in 0 until min(old.party.size, new.party.size)) {
                val a = old.party[i]
                val b = new.party[i]
                if (b.status == 2 && a.status != 2) {
                    out += SfxEvent.PARTY_DEAD
                } else if (b.status == 0 && a.status == 0 && a.hp >= PARTY_LOW_PCT && b.hp in 1 until PARTY_LOW_PCT) {
                    out += SfxEvent.PARTY_LOW
                }
            }
        }

        val of = old.fish
        val nf = new.fish
        if (!of.armed && nf.armed) out += SfxEvent.FISH_START
        if (of.armed && !nf.armed) out += SfxEvent.FISH_STOP
        val goal = new.control.fish
        val hitCatch = goal.maxCatches > 0 && of.catches < goal.maxCatches && nf.catches >= goal.maxCatches
        val hitCast = goal.maxCasts > 0 && of.casts < goal.maxCasts && nf.casts >= goal.maxCasts
        if (hitCatch || hitCast) out += SfxEvent.FISH_GOAL

        val oc = old.control
        val nc = new.control
        if (oc.known && nc.known) {
            if (oc.profRunning && !nc.profRunning && nc.profTotal > 0 && nc.profDone >= nc.profTotal) {
                out += SfxEvent.PROF_DONE
            }
            if (oc.gatherPending && !nc.gatherPending) out += SfxEvent.GATHER_DONE
            if (oc.conn != 2 && nc.conn == 2) out += SfxEvent.ESP_CONNECT
            if (oc.conn == 2 && nc.conn != 2) out += SfxEvent.ESP_DISCONNECT
        }
        return out.distinct()
    }

    /** 戰報是否打破手機裡的 DPS 紀錄 */
    fun isNewBest(history: List<Report>, r: Report): Boolean {
        val best = history.filter { it.full && it.dps > 0 }.maxOfOrNull { it.dps } ?: return false
        return r.dps > best
    }
}

/** 簡易合成器：數個聲部混音成 16-bit PCM */
object SfxSynth {
    const val RATE = 44_100

    enum class Wave { SINE, TRI, SQUARE, BELL }

    /** decay：每秒衰減率（0 表示持平） */
    data class Voice(
        val atMs: Int,
        val ms: Int,
        val f0: Double,
        val f1: Double = f0,
        val wave: Wave = Wave.TRI,
        val gain: Double = 1.0,
        val decay: Double = 0.0,
    )

    data class Recipe(val voices: List<Voice>, val level: Double)

    fun render(r: Recipe): ShortArray {
        val endMs = r.voices.maxOf { it.atMs + it.ms } + 20
        val buf = DoubleArray(endMs * RATE / 1000)
        for (v in r.voices) {
            val start = v.atMs * RATE / 1000
            val n = v.ms * RATE / 1000
            val attack = max(1, RATE * 4 / 1000)
            val release = max(1, min(n / 3, RATE * 15 / 1000))
            var phase = 0.0
            for (i in 0 until n) {
                val idx = start + i
                if (idx >= buf.size) break
                val t = i.toDouble() / RATE
                val f = v.f0 + (v.f1 - v.f0) * i / n
                phase += 2 * PI * f / RATE
                val s = when (v.wave) {
                    Wave.SINE -> sin(phase)
                    Wave.TRI -> 2 / PI * asin(sin(phase))
                    Wave.SQUARE -> 0.8 * (sin(phase) + sin(3 * phase) / 3 + sin(5 * phase) / 5 + sin(7 * phase) / 7)
                    Wave.BELL -> sin(phase) + 0.5 * sin(2.76 * phase) * exp(-t * 8) + 0.25 * sin(5.4 * phase) * exp(-t * 14)
                }
                var env = if (v.decay > 0) exp(-v.decay * t) else 1.0
                if (i < attack) env *= i.toDouble() / attack
                if (i > n - release) env *= (n - i).toDouble() / release
                buf[idx] += s * env * v.gain
            }
        }
        val peak = buf.maxOf { abs(it) }.coerceAtLeast(1e-9)
        val scale = 0.9 / peak * r.level * Short.MAX_VALUE
        return ShortArray(buf.size) { (buf[it] * scale).toInt().coerceIn(-32767, 32767).toShort() }
    }

    /** 包成 WAV 檔內容（單聲道 16-bit） */
    fun wav(pcm: ShortArray): ByteArray {
        val dataLen = pcm.size * 2
        val out = java.nio.ByteBuffer.allocate(44 + dataLen).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        out.put("RIFF".toByteArray()).putInt(36 + dataLen).put("WAVE".toByteArray())
        out.put("fmt ".toByteArray()).putInt(16).putShort(1).putShort(1)
            .putInt(RATE).putInt(RATE * 2).putShort(2).putShort(16)
        out.put("data".toByteArray()).putInt(dataLen)
        pcm.forEach { out.putShort(it) }
        return out.array()
    }

    private fun tone(at: Int, ms: Int, f: Double, w: Wave = Wave.TRI, g: Double = 1.0, k: Double = 0.0, to: Double = f) =
        Voice(at, ms, f, to, w, g, k)

    private fun bell(at: Int, ms: Int, f: Double, g: Double = 1.0, k: Double = 6.0) = Voice(at, ms, f, f, Wave.BELL, g, k)

    fun recipe(e: SfxEvent): Recipe = when (e) {
        SfxEvent.CATCH -> Recipe(listOf(bell(0, 160, 1319.0, k = 10.0), bell(90, 650, 1760.0, k = 5.0)), 0.9)
        SfxEvent.COMBAT_START -> Recipe(
            listOf(
                tone(0, 180, 140.0, Wave.SINE, 1.2, 8.0, to = 50.0),
                tone(40, 90, 523.0), tone(130, 90, 659.0), tone(220, 260, 784.0, k = 5.0),
            ),
            0.85,
        )
        SfxEvent.COMBAT_STOP -> Recipe(listOf(tone(0, 110, 784.0), tone(110, 110, 659.0), tone(220, 300, 523.0, k = 5.0)), 0.7)
        SfxEvent.AOE_ON -> Recipe(listOf(tone(0, 70, 880.0, Wave.SQUARE, 0.7), tone(100, 110, 1175.0, Wave.SQUARE, 0.7)), 0.6)
        SfxEvent.AOE_OFF -> Recipe(listOf(tone(0, 130, 660.0, Wave.SQUARE, 0.7)), 0.55)
        SfxEvent.COOLDOWN_READY -> Recipe(listOf(bell(0, 300, 2093.0, k = 12.0)), 0.5)
        SfxEvent.FG_PAUSED -> Recipe(listOf(tone(0, 120, 587.0), tone(180, 160, 587.0, k = 4.0)), 0.6)
        SfxEvent.REPORT -> Recipe(
            listOf(bell(0, 500, 523.0, k = 4.0), bell(90, 500, 659.0, k = 4.0), bell(180, 500, 784.0, k = 4.0), bell(270, 900, 1047.0, k = 3.0)),
            0.75,
        )
        SfxEvent.NEW_BEST -> Recipe(
            listOf(
                tone(0, 90, 523.0), tone(90, 90, 659.0), tone(180, 90, 784.0), tone(270, 120, 1047.0),
                bell(400, 1200, 1047.0, k = 2.0), bell(400, 1200, 1319.0, 0.8, 2.0), bell(400, 1200, 1568.0, 0.6, 2.0),
            ),
            0.9,
        )
        SfxEvent.PARTY_LOW -> Recipe(
            listOf(
                tone(0, 110, 90.0, Wave.SINE, 1.3, 10.0), tone(140, 140, 80.0, Wave.SINE, 1.3, 10.0),
                tone(320, 140, 440.0), tone(500, 180, 440.0, k = 4.0),
            ),
            0.85,
        )
        SfxEvent.PARTY_DEAD -> Recipe(listOf(tone(0, 550, 392.0, k = 2.0, to = 196.0), bell(450, 800, 196.0, k = 3.0)), 0.85)
        SfxEvent.FISH_START -> Recipe(
            listOf(tone(0, 70, 300.0, Wave.SINE, k = 6.0, to = 900.0), tone(80, 60, 600.0, Wave.SINE, k = 10.0, to = 1200.0)),
            0.7,
        )
        SfxEvent.FISH_STOP -> Recipe(listOf(tone(0, 160, 900.0, Wave.SINE, k = 5.0, to = 300.0)), 0.6)
        SfxEvent.FISH_GOAL -> Recipe(listOf(bell(0, 400, 1047.0), bell(120, 400, 1319.0), bell(240, 900, 1568.0, k = 3.0)), 0.8)
        SfxEvent.PROF_DONE -> Recipe(
            listOf(
                bell(0, 300, 880.0, k = 10.0), bell(0, 300, 1760.0, 0.4, 14.0),
                bell(260, 700, 880.0, k = 5.0), bell(260, 700, 1760.0, 0.4, 8.0),
            ),
            0.75,
        )
        SfxEvent.GATHER_DONE -> Recipe(listOf(tone(0, 140, 988.0, Wave.SINE, k = 4.0, to = 1976.0), bell(120, 300, 1976.0, 0.5, 10.0)), 0.65)
        SfxEvent.IDENTITY -> Recipe((0 until 6).map { tone(it * 160, 140, if (it % 2 == 0) 880.0 else 660.0, Wave.SQUARE) }, 1.0)
        SfxEvent.HEARTBEAT -> Recipe((0 until 4).map { tone(it * 170, 150, if (it % 2 == 0) 988.0 else 740.0, Wave.SQUARE) }, 0.95)
        SfxEvent.LINK_LOST -> Recipe(
            listOf(tone(0, 380, 880.0, Wave.SQUARE, to = 220.0), tone(450, 380, 880.0, Wave.SQUARE, to = 220.0)),
            0.95,
        )
        SfxEvent.LINK_BACK -> Recipe(listOf(tone(0, 200, 440.0, Wave.SINE, to = 880.0), bell(180, 500, 1319.0)), 0.7)
        SfxEvent.ESP_CONNECT -> Recipe(listOf(tone(0, 110, 660.0), tone(130, 200, 990.0, k = 4.0)), 0.6)
        SfxEvent.ESP_DISCONNECT -> Recipe(listOf(tone(0, 110, 990.0), tone(130, 220, 660.0, k = 4.0)), 0.6)
        SfxEvent.ESTOP -> Recipe(
            (0 until 4).flatMap { listOf(tone(it * 110, 80, 1046.0, Wave.SQUARE), tone(it * 110, 80, 523.0, Wave.SQUARE, 0.5)) },
            1.0,
        )
        SfxEvent.GA_READY_CHECK -> Recipe(listOf(bell(0, 500, 784.0, k = 4.0), bell(160, 500, 988.0, k = 4.0), bell(320, 900, 1175.0, k = 3.0)), 0.9)
        SfxEvent.GA_RAID_WARNING -> Recipe(
            listOf(tone(0, 90, 1175.0, Wave.SQUARE, 0.8), tone(110, 90, 1175.0, Wave.SQUARE, 0.8), bell(230, 600, 1568.0, k = 4.0)),
            0.9,
        )
        SfxEvent.GA_BOSS_EMOTE -> Recipe(listOf(tone(0, 450, 110.0, Wave.SQUARE, 0.9, 3.0, to = 82.0), bell(120, 700, 659.0, k = 4.0)), 0.9)
        SfxEvent.GA_BOSS_WHISPER -> Recipe((0 until 3).map { tone(it * 150, 120, 1319.0, Wave.SQUARE) } + bell(470, 600, 880.0, k = 4.0), 1.0)
        SfxEvent.GA_BOSS_MOD -> Recipe(listOf(tone(0, 130, 988.0, Wave.SQUARE, 0.8), tone(150, 200, 740.0, Wave.SQUARE, 0.8, 4.0)), 0.85)
        SfxEvent.GA_QUEUE_POP -> Recipe(
            listOf(bell(0, 400, 1047.0), bell(120, 400, 1319.0), bell(240, 400, 1568.0), bell(360, 1100, 2093.0, k = 2.5)),
            1.0,
        )
        SfxEvent.GA_PVP_QUEUE -> Recipe(listOf(tone(0, 150, 392.0), tone(160, 150, 523.0), tone(320, 380, 659.0, k = 3.0), bell(320, 900, 1319.0, 0.6, 3.0)), 0.95)
        SfxEvent.GA_WHISPER -> Recipe(listOf(bell(0, 260, 1568.0, k = 9.0), bell(120, 420, 2093.0, 0.8, 7.0)), 0.6)
        SfxEvent.GA_PARTY_INVITE -> Recipe(listOf(tone(0, 120, 659.0, Wave.SINE), tone(130, 220, 880.0, Wave.SINE, k = 4.0)), 0.7)
        SfxEvent.GA_DUEL -> Recipe(listOf(tone(0, 60, 1760.0, Wave.SQUARE, 0.6, 30.0), tone(90, 60, 1760.0, Wave.SQUARE, 0.6, 30.0), tone(180, 300, 220.0, k = 5.0)), 0.75)
        SfxEvent.GA_SUMMON -> Recipe(listOf(tone(0, 600, 330.0, Wave.SINE, 1.0, 1.5, to = 1320.0), bell(500, 700, 1320.0, k = 4.0)), 0.85)
        SfxEvent.GA_RESURRECT -> Recipe(listOf(bell(0, 700, 523.0, k = 3.0), bell(150, 700, 784.0, k = 3.0), bell(300, 1100, 1047.0, k = 2.0)), 0.85)
        SfxEvent.GA_PLAYER_DEAD -> Recipe(listOf(tone(0, 900, 330.0, k = 1.5, to = 110.0), tone(0, 900, 165.0, Wave.SINE, 0.8, 1.5, to = 55.0)), 0.95)
        SfxEvent.GA_LOSS_OF_CONTROL -> Recipe(listOf(tone(0, 250, 600.0, Wave.SQUARE, 0.7, 4.0, to = 300.0), tone(260, 250, 600.0, Wave.SQUARE, 0.7, 4.0, to = 300.0)), 0.8)
        SfxEvent.GA_TRADE -> Recipe(listOf(bell(0, 200, 1319.0, k = 12.0), bell(90, 200, 1568.0, k = 12.0)), 0.55)
        SfxEvent.GA_ROLE_CHECK -> Recipe(listOf(bell(0, 400, 880.0, k = 5.0), bell(180, 700, 1175.0, k = 4.0)), 0.85)
        SfxEvent.GA_GAME_SOUND -> Recipe(listOf(tone(0, 140, 880.0, Wave.SQUARE, 0.7), tone(170, 140, 880.0, Wave.SQUARE, 0.7)), 0.7)
        SfxEvent.GA_BAG_FULL -> Recipe(listOf(tone(0, 120, 220.0, Wave.SQUARE, 0.7), tone(140, 200, 196.0, Wave.SQUARE, 0.7, 4.0)), 0.6)
        SfxEvent.GA_ENCOUNTER_START -> Recipe(
            listOf(tone(0, 300, 98.0, Wave.SINE, 1.3, 4.0, to = 49.0), tone(0, 160, 392.0, Wave.SQUARE, 0.5), tone(180, 400, 523.0, Wave.SQUARE, 0.5, 3.0)),
            0.9,
        )
        SfxEvent.GA_ENCOUNTER_WIN -> Recipe(
            listOf(tone(0, 120, 523.0), tone(120, 120, 659.0), tone(240, 120, 784.0), bell(360, 1300, 1047.0, k = 2.0), bell(360, 1300, 1319.0, 0.7, 2.0)),
            0.9,
        )
        SfxEvent.GA_ENCOUNTER_WIPE -> Recipe(listOf(tone(0, 300, 392.0, k = 2.0), tone(300, 300, 370.0, k = 2.0), tone(600, 800, 349.0, k = 1.5, to = 175.0)), 0.85)
        SfxEvent.GA_LOW_HEALTH -> Recipe(
            listOf(
                tone(0, 110, 70.0, Wave.SINE, 1.4, 10.0), tone(150, 130, 62.0, Wave.SINE, 1.4, 10.0),
                tone(420, 110, 70.0, Wave.SINE, 1.4, 10.0), tone(570, 130, 62.0, Wave.SINE, 1.4, 10.0),
            ),
            1.0,
        )
        SfxEvent.REMOTE_OK -> Recipe(listOf(tone(0, 60, 1568.0, Wave.SINE, k = 30.0)), 0.35)
        SfxEvent.TAP -> Recipe(listOf(tone(0, 22, 1200.0, Wave.SINE, k = 80.0)), 0.25)
    }
}
