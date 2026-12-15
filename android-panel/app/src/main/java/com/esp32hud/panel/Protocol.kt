package com.esp32hud.panel

import org.json.JSONArray
import org.json.JSONObject

/**
 * 主控台 → 手機的 JSON 指令解析（與 CYD 副屏同一套協定）。
 * 純函式：輸入舊狀態與一行 JSON，回傳新狀態與副作用。
 */
object Protocol {
    const val PORT = 8889
    private const val LOG_KEEP = 200
    private const val LOOT_KEEP = 30

    data class Result(val state: PanelState, val signals: List<Signal> = emptyList())

    /** 不需配對碼的探測封包 */
    fun isProbe(obj: JSONObject): Boolean =
        obj.optString("cmd") in setOf("ping", "discover_cyd")

    fun parse(line: String): JSONObject? {
        val start = line.indexOf('{')
        if (start < 0) return null
        return try {
            JSONObject(line.substring(start))
        } catch (_: Exception) {
            null
        }
    }

    fun apply(old: PanelState, obj: JSONObject, nowMs: Long): Result {
        val s = old.copy(lastRxMs = nowMs)
        return when (obj.optString("cmd")) {
            "state" -> state(s, obj)
            "tiles" -> Result(s.copy(tiles = tiles(obj.optJSONArray("t"), withId = false)))
            "tiles_all" -> Result(s.copy(tilesAll = tiles(obj.optJSONArray("t"), withId = true)))
            "cd" -> Result(s.copy(cooldowns = cooldowns(obj.optJSONArray("l")), cooldownAtMs = nowMs))
            "party" -> Result(s.copy(partyEnabled = obj.optBoolean("en"), party = party(obj.optJSONArray("p"))))
            "curve" -> Result(
                s.copy(curve = ints(obj.optJSONArray("v")), curveUnit = obj.optString("unit", "APM"))
            )
            "report_full" -> Result(s.copy(latestReport = reportFull(obj, nowMs)))
            "report" -> report(s, obj, nowMs)
            "fish" -> fish(s, obj, nowMs)
            "profiles" -> Result(
                s.copy(profiles = strings(obj.optJSONArray("l")), currentProfile = obj.optString("cur"))
            )
            "nodes" -> Result(
                s.copy(
                    nodes = nodes(obj.optJSONArray("l")),
                    scanHz = obj.optDouble("hz", 0.0),
                    grabMs = obj.optDouble("grab", 0.0),
                )
            )
            "log" -> Result(s.copy(log = (s.log + strings(obj.optJSONArray("l"))).takeLast(LOG_KEEP)))
            "cfg" -> Result(s.copy(longPressStart = obj.optBoolean("lp", s.longPressStart)))
            "ctl" -> control(s, obj)
            "ack" -> Result(s, listOf(Signal.Acked(obj.optInt("seq"))))
            "ping", "discover_cyd" -> Result(s, listOf(Signal.Ping))
            else -> Result(s) // ka / time / gamma / bright … 手機不需要
        }
    }

    private fun control(s: PanelState, o: JSONObject): Result {
        val fc = o.optJSONArray("fc")
        val pr = o.optJSONArray("pr")
        val ga = o.optJSONArray("ga")
        val c = Control(
            known = true,
            allowed = o.optBoolean("on"),
            udpOpen = o.optBoolean("udp"),
            conn = o.optInt("conn"),
            host = o.optString("host"),
            dryRun = o.optBoolean("dry"),
            autoUdp = o.optBoolean("auto"),
            ackS = o.optInt("ack", -1),
            combatMode = o.optString("cm", "auto"),
            fgGuard = o.optBoolean("fg"),
            aoeBeep = o.optBoolean("beep", true),
            vision = o.optBoolean("vis"),
            fish = if (fc != null && fc.length() >= 6) FishConfig(
                threshold = fc.optInt(0),
                maxCasts = fc.optInt(1),
                maxCatches = fc.optInt(2),
                lureIntervalS = fc.optInt(3),
                openEvery = fc.optInt(4),
                trashEvery = fc.optInt(5),
            ) else s.control.fish,
            profRunning = pr?.optBoolean(0) ?: false,
            profKey = pr?.optString(1).orEmpty(),
            profCount = pr?.optInt(2) ?: 0,
            profMs = pr?.optInt(3) ?: 0,
            profDone = pr?.optInt(4) ?: 0,
            profTotal = pr?.optInt(5) ?: 0,
            gatherPending = ga?.optBoolean(0) ?: false,
            gatherMount = ga?.optString(1).orEmpty(),
            gatherMs = ga?.optInt(2) ?: 0,
            msg = o.optString("msg"),
            msgId = o.optInt("mid"),
        )
        // 流水號變了才算新的回覆；第一次收到不提示舊訊息
        val signals = if (s.control.known && c.msgId != s.control.msgId && c.msg.isNotBlank()) {
            listOf(Signal.ControlReply(c.msg))
        } else {
            emptyList()
        }
        return Result(s.copy(control = c), signals)
    }

    private fun state(s: PanelState, o: JSONObject): Result {
        val live = LiveState(
            role = o.optString("role", s.live.role),
            spec = o.optString("spec"),
            key = o.optString("key", "—").ifEmpty { "—" },
            skill = o.optString("skill"),
            scene = o.optString("scene"),
            running = o.optBoolean("run"),
            dryRun = o.optBoolean("dry"),
            aoe = o.optBoolean("aoe"),
            heartbeat = o.optInt("hb"),
            identity = o.optInt("id_ok"),
            foreground = o.optInt("fg_ok"),
            apm = o.optInt("apm"),
            keyHistory = o.optString("kh").split(' ').filter { it.isNotBlank() },
        )
        val signals = buildList {
            if (live.identity == 2 && s.live.identity != 2) add(Signal.IdentityMismatch)
            if (live.heartbeat == 3 && s.live.heartbeat != 3 && live.running) add(Signal.HeartbeatLost)
        }
        return Result(s.copy(live = live), signals)
    }

    private fun report(s: PanelState, o: JSONObject, nowMs: Long): Result {
        val slots = (1..4).map { o.optString("m$it") }.filter { it.isNotBlank() }
        val pending = s.latestReport
        // report_full 會在 report 之前送達；2 秒內視為同一場
        val merged = if (pending != null && pending.full && nowMs - pending.atMs < 2_000 && pending.slots.isEmpty()) {
            pending.copy(slots = slots)
        } else {
            val spells = (1..4).mapNotNull { i ->
                val n = o.optString("s$i")
                if (n.isBlank()) null else Spell(n, o.optInt("p$i").toDouble(), 0)
            }
            Report(atMs = nowMs, spells = spells, slots = slots, full = false)
        }
        return Result(s.copy(latestReport = merged), listOf(Signal.ReportDone(merged)))
    }

    private fun reportFull(o: JSONObject, nowMs: Long): Report {
        val arr = o.optJSONArray("spells") ?: JSONArray()
        val spells = (0 until arr.length()).mapNotNull { i ->
            val a = arr.optJSONArray(i) ?: return@mapNotNull null
            Spell(a.optString(0), a.optDouble(1, 0.0), a.optInt(2))
        }
        return Report(
            atMs = nowMs,
            dps = o.optDouble("dps", 0.0),
            total = o.optDouble("total", 0.0),
            critPct = o.optDouble("crit", 0.0),
            dodge = o.optInt("dodge"),
            parry = o.optInt("parry"),
            block = o.optInt("block"),
            interrupts = o.optInt("intr"),
            misses = o.optInt("miss"),
            spells = spells,
            full = true,
        )
    }

    private fun fish(s: PanelState, o: JSONObject, nowMs: Long): Result {
        val f = FishState(
            armed = o.optBoolean("armed"),
            state = o.optString("st"),
            level = o.optInt("lvl"),
            peak = o.optInt("pk"),
            threshold = o.optInt("thr", 1).coerceAtLeast(1),
            casts = o.optInt("casts"),
            catches = o.optInt("catches"),
            rate = o.optString("rate"),
            loot = o.optString("loot"),
        )
        val since = when {
            f.armed && !s.fish.armed -> nowMs
            !f.armed -> 0L
            else -> s.fishSinceMs
        }
        var loot = s.fishLoot
        if (f.loot.isNotBlank() && f.loot != s.fish.loot) loot = (listOf(f.loot) + loot).take(LOOT_KEEP)
        val signals = if (s.fish.armed && f.catches > s.fish.catches) listOf(Signal.Catch) else emptyList()
        return Result(s.copy(fish = f, fishSinceMs = since, fishLoot = loot), signals)
    }

    private fun tiles(arr: JSONArray?, withId: Boolean): List<Tile> {
        if (arr == null) return emptyList()
        return (0 until arr.length()).mapNotNull { i ->
            val a = arr.optJSONArray(i) ?: return@mapNotNull null
            if (withId) {
                Tile(a.optString(0), a.optString(1), a.optString(2), a.optString(3, "w").firstOrNull() ?: 'w')
            } else {
                val label = a.optString(0)
                Tile(label, label, a.optString(1), a.optString(2, "w").firstOrNull() ?: 'w')
            }
        }
    }

    private fun cooldowns(arr: JSONArray?): List<Cooldown> {
        if (arr == null) return emptyList()
        return (0 until arr.length()).mapNotNull { i ->
            val a = arr.optJSONArray(i) ?: return@mapNotNull null
            Cooldown(a.optString(0), a.optBoolean(1), a.optInt(2), a.optInt(3))
        }
    }

    private fun party(arr: JSONArray?): List<PartySlot> {
        if (arr == null) return emptyList()
        return (0 until arr.length()).mapNotNull { i ->
            val a = arr.optJSONArray(i) ?: return@mapNotNull null
            PartySlot(a.optInt(0).coerceIn(0, 100), a.optInt(1))
        }
    }

    private fun nodes(arr: JSONArray?): List<VisionNode> {
        if (arr == null) return emptyList()
        return (0 until arr.length()).mapNotNull { i ->
            val a = arr.optJSONArray(i) ?: return@mapNotNull null
            VisionNode(a.optString(0), a.optBoolean(1))
        }
    }

    private fun ints(arr: JSONArray?): List<Int> =
        if (arr == null) emptyList() else (0 until arr.length()).map { arr.optInt(it) }

    private fun strings(arr: JSONArray?): List<String> =
        if (arr == null) emptyList() else (0 until arr.length()).map { arr.optString(it) }

    /** 手機 → 主控台：觸控事件 */
    /** 手機 → 主控台事件；帶配對碼讓主控台確認是這支手機（遙控指令必須帶） */
    fun event(name: String, value: String?, seq: Int, pair: String = ""): String {
        val o = JSONObject().put("cyd_event", name)
        if (pair.isNotEmpty()) o.put("k", pair)
        if (!value.isNullOrEmpty()) o.put("val", value)
        if (seq > 0) o.put("seq", seq)
        return o.toString()
    }

    /** 回應探測：配對視窗開啟時附上配對碼，讓主控台掃描後自動加入 */
    fun pong(device: String, ip: String, pairIfOpen: String?): String {
        val o = JSONObject()
            .put("cyd_ack", "pong")
            .put("device", device)
            .put("ver", BuildInfo.VERSION)
            .put("ip", ip)
            .put("port", PORT)
        if (pairIfOpen != null) o.put("pair", pairIfOpen)
        return o.toString()
    }
}

object BuildInfo {
    const val VERSION = "1.1"
}
