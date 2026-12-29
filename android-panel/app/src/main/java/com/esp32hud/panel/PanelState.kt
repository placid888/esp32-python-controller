package com.esp32hud.panel

/** 主控台推送的實戰狀態（對應 `state` 指令） */
data class LiveState(
    val role: String = "",
    val spec: String = "",
    val key: String = "—",
    val skill: String = "",
    val scene: String = "",
    val running: Boolean = false,
    val dryRun: Boolean = false,
    val aoe: Boolean = false,
    /** 0=未啟用 1=正常 3=失聯 */
    val heartbeat: Int = 0,
    /** 0=未啟用 1=吻合 2=不符 */
    val identity: Int = 0,
    /** 0=關閉 1=魔獸在前景 2=已暫停送鍵 */
    val foreground: Int = 0,
    /** 從手機暫停送鍵中（戰鬥循環照跑） */
    val paused: Boolean = false,
    val apm: Int = 0,
    val keyHistory: List<String> = emptyList(),
)

/** 資訊格；color 沿用 CYD 代碼：g 綠 y 黃 r 紅 c 青 m 灰 w 白 */
data class Tile(val id: String, val label: String, val value: String, val color: Char)

data class Cooldown(val label: String, val ready: Boolean, val elapsedDs: Int, val estDs: Int)

/** st：0 正常 1 空位 2 死亡 3 超距 */
data class PartySlot(val hp: Int, val status: Int)

data class Spell(val name: String, val damage: Double, val casts: Int)

/** 一場戰後結算 */
data class Report(
    val atMs: Long,
    val dps: Double = 0.0,
    val total: Double = 0.0,
    val critPct: Double = 0.0,
    val dodge: Int = 0,
    val parry: Int = 0,
    val block: Int = 0,
    val interrupts: Int = 0,
    val misses: Int = 0,
    val spells: List<Spell> = emptyList(),
    /** 主控台設定的 4 格摘要文字 */
    val slots: List<String> = emptyList(),
    /** 是否有完整數值（手機專屬 report_full） */
    val full: Boolean = false,
)

data class FishState(
    val armed: Boolean = false,
    val state: String = "",
    val level: Int = 0,
    val peak: Int = 0,
    val threshold: Int = 1,
    val casts: Int = 0,
    val catches: Int = 0,
    val rate: String = "",
    val loot: String = "",
    /** 主控台累計拾取次數；舊版主控台沒有這欄，為 0 */
    val lootSeq: Int = 0,
)

data class VisionNode(val name: String, val matched: Boolean)

/** 釣魚參數（主控台 fish_config 的可遙控部分） */
data class FishConfig(
    val threshold: Int = 60,
    val maxCasts: Int = 0,
    val maxCatches: Int = 0,
    val lureIntervalS: Int = 600,
    val openEvery: Int = 0,
    val trashEvery: Int = 0,
    /** 按鍵：甩竿、互動、魚餌、開物、清廢（空白＝主控台預設鍵） */
    val castKey: String = "",
    val interactKey: String = "",
    val lureKey: String = "",
    val openKey: String = "",
    val trashKey: String = "",
)

/** 離開模式與定時停止（主控台執行，手機只設定與顯示） */
data class Away(
    val enabled: Boolean = false,
    /** 觸發自動停止的遊戲警示種類 */
    val kinds: List<Int> = emptyList(),
    /** 收到時的定時剩餘秒數，-1 沒計時；手機以 [atMs] 起算自己倒數 */
    val leftS: Int = -1,
    val atMs: Long = 0,
    val timerMin: Int = 0,
    val reason: String = "",
    val hitId: Int = 0,
) {
    fun remainingS(nowMs: Long): Int =
        if (leftS < 0) -1 else (leftS - ((nowMs - atMs) / 1000).toInt()).coerceAtLeast(0)

    companion object {
        /** 可選的觸發警示：種類代碼 → 名稱（與主控台 game_alerts 同步） */
        val CHOICES = listOf(
            8 to "收到密語",
            13 to "你死了",
            14 to "失去控制",
            4 to "首領點名你",
            15 to "交易請求",
            9 to "組隊邀請",
            10 to "決鬥請求",
        )
        val DEFAULT_KINDS = listOf(8, 13, 14)
    }
}

/** 釣魚拾取統計（主控台 `loot`） */
data class LootStats(
    /** chat＝遊戲聊天紀錄、strip＝插件即時色塊 */
    val source: String = "",
    val total: Long = 0,
    val kinds: Int = 0,
    val latest: String = "",
    val items: List<LootKind> = emptyList(),
    /** 最近釣到的，新的在前；舊版主控台沒有送 */
    val recent: List<LootItem> = emptyList(),
)

data class LootKind(val name: String, val count: Int, val quality: Quality? = null)

/** [name] 已經寫好數量；[at] 是幾點幾分 */
data class LootItem(val name: String, val quality: Quality?, val at: String)

/** 主控台戰鬥紀錄檔（fight_*.jsonl）的單場分析 */
data class FightKey(val key: String, val skill: String, val count: Int, val pct: Double)

data class FightReport(
    val name: String,
    val spec: String,
    val durationS: Double,
    val sent: Int,
    val effective: Int,
    val utilPct: Double,
    val apm: Double,
    val idleGaps: Int,
    val idleMaxS: Double,
    val ackOk: Int,
    val ackErr: Int,
    val keys: List<FightKey>,
    /** 連點冗餘的鍵：(鍵, 次數) */
    val spam: List<Pair<String, Int>>,
    val damage: List<String>,
    val suggestions: List<String>,
    val error: String,
)

/** 魔獸 WoWCombatLog 最新一場 */
data class WowLog(
    val name: String,
    val who: String,
    val durationS: Double,
    val dps: Double,
    val total: Double,
    val critPct: Double,
    val interrupts: Int,
    /** (技能, 總傷害, 命中) */
    val spells: List<Triple<String, Double, Int>>,
    val error: String,
)

data class Analysis(
    val files: List<String> = emptyList(),
    val selected: Int = 0,
    val report: FightReport? = null,
    /** all / world / dungeon / pvp */
    val category: String = "all",
    val optText: String = "",
    val hasTuning: Boolean = false,
    val keepFiles: Int = 0,
    val recording: Boolean = false,
    val wowLog: WowLog? = null,
    val hint: String = "",
)

/** 技能計算表的一列 */
data class CalcRow(
    val key: String,
    val name: String,
    val kind: String,
    val cd: String,
    val weight: Double,
    val factorPct: Int,
    val value: Double,
    val note: String,
)

data class SkillCalc(
    val ok: Boolean = false,
    val spec: String = "",
    val level: Int = 0,
    val priority: String = "",
    val scenario: String = "stationary",
    /** (id, 名稱) */
    val scenarios: List<Pair<String, String>> = emptyList(),
    val standS: Double = 2.0,
    val realAvailable: Boolean = false,
    val useReal: Boolean = false,
    val rows: List<CalcRow> = emptyList(),
    val normal: List<String> = emptyList(),
    val elite: List<String> = emptyList(),
    val desc: String = "",
    val changes: List<String> = emptyList(),
    val record: String = "",
    val hasRecord: Boolean = false,
    val status: String = "",
    val vision: Boolean = false,
)

/** 主控台遙控狀態（手機專屬 `ctl`） */
data class Control(
    /** 是否收過 ctl：舊版主控台不會送 */
    val known: Boolean = false,
    /** 主控台是否允許手機遙控 */
    val allowed: Boolean = false,
    val udpOpen: Boolean = false,
    /** 0 未連線 1 等待回覆 2 已連線 */
    val conn: Int = 0,
    val host: String = "",
    val dryRun: Boolean = false,
    val autoUdp: Boolean = false,
    /** 最近一次 ESP32 回覆距今秒數，-1 表示沒有 */
    val ackS: Int = -1,
    val combatMode: String = "auto",
    val fgGuard: Boolean = false,
    val aoeBeep: Boolean = true,
    val vision: Boolean = false,
    val fish: FishConfig = FishConfig(),
    val away: Away = Away(),
    val profRunning: Boolean = false,
    val profKey: String = "",
    val profCount: Int = 20,
    val profMs: Int = 1500,
    val profDone: Int = 0,
    val profTotal: Int = 0,
    val gatherPending: Boolean = false,
    val gatherMount: String = "",
    val gatherMs: Int = 0,
    /** Windows 目前預設喇叭名稱 */
    val audioCur: String = "",
    /** 找得到 ESP32 釣魚喇叭 */
    val audioEsp: Boolean = false,
    /** 目前預設就是 ESP32 釣魚喇叭 */
    val audioIsEsp: Boolean = false,
    val audioCanRestore: Boolean = false,
    val bootAutoAudio: Boolean = false,
    val syncGameSound: Boolean = false,
    /** 遊戲聲音串流：0 沒人聽 1 魔獸 2 系統全部 3 錯誤 */
    val gsState: Int = 0,
    val gsText: String = "",
    val gsListeners: Int = 0,
    /** 魔獸實際使用的 3D 解析度百分比，0 表示不知道 */
    val wowScale: Int = 0,
    val msg: String = "",
    val msgId: Int = 0,
)

data class PanelState(
    val live: LiveState = LiveState(),
    /** 主控台為 CYD 選的資訊格（手機未自訂時沿用） */
    val tiles: List<Tile> = emptyList(),
    /** 手機專屬：全部資訊格 */
    val tilesAll: List<Tile> = emptyList(),
    val cooldowns: List<Cooldown> = emptyList(),
    val cooldownAtMs: Long = 0,
    val partyEnabled: Boolean = false,
    val party: List<PartySlot> = emptyList(),
    /** 最近 60 秒、每 2 秒一點 */
    val curve: List<Int> = emptyList(),
    val curveUnit: String = "APM",
    val latestReport: Report? = null,
    val fish: FishState = FishState(),
    val fishLoot: List<String> = emptyList(),
    val fishSinceMs: Long = 0,
    /** 主控台的拾取統計；舊版主控台不會送 */
    val loot: LootStats? = null,
    val profiles: List<String> = emptyList(),
    val currentProfile: String = "",
    val nodes: List<VisionNode> = emptyList(),
    val scanHz: Double = 0.0,
    val grabMs: Double = 0.0,
    val log: List<String> = emptyList(),
    val lastRxMs: Long = 0,
    val peer: String = "",
    val longPressStart: Boolean = true,
    val control: Control = Control(),
    /** 主控台戰報分析（手機專屬 `anal`），舊版主控台不會送 */
    val analysis: Analysis? = null,
    /** 主控台技能計算（手機專屬 `calc`） */
    val calc: SkillCalc? = null,
    /** 主控台戰術設定（手機專屬 `tac`） */
    val tactics: Tactics? = null,
    /** 主控台目前角色的全部節點與可抓點項目（手機專屬 `ncfg`） */
    val nodeCfg: NodeCfg? = null,
    /** 任務清單（手機專屬 `quests`，開著任務頁才會要）；舊版主控台不會送 */
    val quests: Quests? = null,
    /** 用名稱找任務的結果（手機專屬 `qfound`） */
    val questFound: QuestFound? = null,
    /** 在手機上看的攻略（手機專屬 `qpage`），只留最近看的那一個 */
    val questPage: QuestPage? = null,
    /** 控制台目前這一頁（手機專屬 `panel`，開著那一頁才會要） */
    val panel: PanelPage? = null,
    /** 技能名稱（手機專屬 `names`）；舊版主控台不會送 */
    val names: SkillNames? = null,
    /** 最近收到的遊戲警示（新的在前） */
    val gameAlerts: List<GameAlertItem> = emptyList(),
) {
    fun linkAlive(nowMs: Long): Boolean = lastRxMs > 0 && nowMs - lastRxMs < LINK_TIMEOUT_MS

    companion object {
        const val LINK_TIMEOUT_MS = 4_000L
    }
}

/** 解析後需要服務層處理的副作用（提醒、ack、歷史） */
sealed interface Signal {
    data class Acked(val seq: Int) : Signal
    data object Catch : Signal

    /** 釣魚中撿到新物品，[item] 已整理成好唸的文字 */
    data class Loot(val item: String) : Signal
    data object IdentityMismatch : Signal
    data object HeartbeatLost : Signal
    data class ReportDone(val report: Report) : Signal
    data object Ping : Signal
    /** 要存在手機裡的練專業資料，見 [BookSync] */
    data class Book(val msg: org.json.JSONObject) : Signal
    /** 主控台回覆了遙控結果 */
    data class ControlReply(val msg: String) : Signal
    /** 主控台背景執行緒的即時回覆（遠端操作、啟動魔獸） */
    data class RemoteMsg(val msg: String) : Signal
    /** 遊戲裡發生的警示（插件 → 主控台 → 手機） */
    data class GameAlert(val id: Long, val kind: Int, val label: String, val text: String) : Signal
    /** 主控台因離開模式或定時停止，自動停止了全部操作 */
    data class AwayStopped(val reason: String) : Signal
}

/** 任務清單的一列；done／total 是完成幾個目標，[QuestRow.take] 是升級路線說要不要接 */
data class QuestRow(val id: Long, val title: String, val zone: String, val ready: Boolean, val done: Int, val total: Int, val take: Take? = null)

/** 玩家留言與詳細打法，用瀏覽器開 */
fun questWebUrl(id: Long): String = "https://www.wowhead.com/tw/quest=$id"

/** 遊戲裡身上的任務；[why] 有字表示現在不能送到 S31 的原因，[now] 是 S31 正在顯示的任務 */
data class Quests(val rows: List<QuestRow> = emptyList(), val now: Long = 0, val why: String = "")

/** 搜尋結果；[query] 是主控台回覆的那次搜尋，[total] 是全部找到幾個，[mine] 是已經接的 */
data class QuestFound(val query: String, val total: Int, val rows: List<QuestRow> = emptyList(), val mine: Set<Long> = emptySet(), val why: String = "")

/** 攻略的一段；[kind]：h 小標題、o 還沒做、x 做完了、g 可以交了、y 地點、s 次要、t 一般 */
data class GuideBlock(val kind: Char, val text: String)

/** 交完之後可以接著看的任務；[note] 例如「下一個」「已經接了」，[from] 是找誰接 */
data class QuestNext(val id: Long, val title: String, val note: String, val from: String)

/** 一份攻略，可能分成 [total] 包送來；[why] 有字表示沒有內容的原因 */
data class QuestPage(
    val id: Long,
    val title: String,
    val total: Int,
    val parts: Map<Int, List<GuideBlock>> = emptyMap(),
    val next: List<QuestNext> = emptyList(),
    val why: String = "",
) {
    val complete: Boolean get() = parts.size >= total
    val blocks: List<GuideBlock> get() = parts.toSortedMap().values.flatten()
}

/** 一筆遊戲警示紀錄 */
data class GameAlertItem(val atMs: Long, val kind: Int, val label: String, val text: String)

/** 一個採色節點（技能或職業共用）；key 是 ESP32 要按的鍵 */
data class NodeItem(
    val name: String,
    val label: String,
    val shared: Boolean,
    val enabled: Boolean,
    val x: Int,
    val y: Int,
    val r: Int,
    val g: Int,
    val b: Int,
    val tolerance: Int,
    val key: String,
    val mode: String,
)

/** 設定頁可以從手機抓點的項目（心跳色塊、身分色條…） */
data class PickTarget(val id: String, val label: String, val x: Int, val y: Int)

/** 戰術頁的一個開關；hasKey 表示可以改按鍵 */
data class TacGuard(val id: String, val label: String, val enabled: Boolean, val key: String, val desc: String, val hasKey: Boolean)

/** 主控台戰術設定：技能順序用格子代號 "1".."0" */
data class Tactics(
    val spec: String = "",
    val combatRunning: Boolean = false,
    val order: List<String> = emptyList(),
    val bossOrder: List<String> = emptyList(),
    val aoe: List<String> = emptyList(),
    /** 格子 → ESP32 按鍵 */
    val keys: Map<String, String> = emptyMap(),
    val guards: List<TacGuard> = emptyList(),
    val boost: String = "",
    val party: TacParty? = null,
    val boosts: List<TacBoost> = emptyList(),
    val paused: Boolean = false,
)

/** 小隊補師；keys 是 (代號, 名稱, 按鍵)，pct 是 緊急／常規／群補 血線 */
data class TacParty(
    val enabled: Boolean = false,
    val strategy: String = "",
    val strategies: List<Pair<String, String>> = emptyList(),
    val slot: Int = 0,
    val keys: List<Triple<String, String, String>> = emptyList(),
    val pct: List<Int> = listOf(0, 0, 0),
    val minCount: Int = 3,
    val targetKeys: List<String> = emptyList(),
    val roiOk: Boolean = false,
)

/** 條件式插隊規則：skill／before 用格子代號，before 空白＝排最前面 */
data class TacBoost(
    val enabled: Boolean,
    val skill: String,
    val label: String,
    val x: Int,
    val y: Int,
    val r: Int,
    val g: Int,
    val b: Int,
    val tolerance: Int,
    val before: String,
    val requireBase: Boolean,
)

data class NodeCfg(
    val profile: String = "",
    val cls: String = "",
    val spec: String = "",
    val nodes: List<NodeItem> = emptyList(),
    val targets: List<PickTarget> = emptyList(),
    val combatRunning: Boolean = false,
)
