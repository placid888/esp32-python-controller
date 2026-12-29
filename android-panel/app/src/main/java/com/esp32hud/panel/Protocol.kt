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
            "ctl" -> control(s, obj, nowMs)
            "anal" -> Result(s.copy(analysis = analysis(obj)))
            "calc" -> Result(s.copy(calc = calc(obj)))
            "ncfg" -> Result(s.copy(nodeCfg = nodeCfg(obj)))
            "tac" -> Result(s.copy(tactics = if (obj.optBoolean("ok")) tactics(obj) else null))
            "quests" -> Result(s.copy(quests = quests(obj)))
            "qpage" -> Result(s.copy(questPage = questPage(s.questPage, obj)))
            "panel" -> Result(s.copy(panel = PanelPage.parse(obj)))
            "names" -> Result(s.copy(names = SkillNames.parse(obj)))
            "qfound" -> Result(s.copy(questFound = questFound(obj)))
            "loot" -> Result(s.copy(loot = loot(obj)))
            "awayhit" -> awayHit(s, obj)
            "book" -> Result(s, listOf(Signal.Book(obj)))
            "galert" -> {
                val a = Signal.GameAlert(
                    id = obj.optLong("id"),
                    kind = obj.optInt("kind"),
                    label = obj.optString("label", "遊戲警示"),
                    text = obj.optString("t"),
                )
                Result(s, listOf(a))
            }
            "rcmsg" -> Result(s, listOfNotNull(obj.optString("t").takeIf { it.isNotBlank() }?.let { Signal.RemoteMsg(it) }))
            "ack" -> Result(s, listOf(Signal.Acked(obj.optInt("seq"))))
            "ping", "discover_cyd" -> Result(s, listOf(Signal.Ping))
            else -> Result(s) // ka / time / gamma / bright … 手機不需要
        }
    }

    private fun control(s: PanelState, o: JSONObject, nowMs: Long): Result {
        val fc = o.optJSONArray("fc")
        val pr = o.optJSONArray("pr")
        val ga = o.optJSONArray("ga")
        val au = o.optJSONArray("au")
        val gs = o.optJSONArray("gs")
        val fk = o.optJSONArray("fk")
        val aw = o.optJSONArray("aw")
        val awk = o.optJSONArray("awk")
        val away = if (aw != null && aw.length() >= 5) Away(
            enabled = aw.optBoolean(0),
            kinds = awk?.let { a -> (0 until a.length()).map { a.optInt(it) } } ?: Away.DEFAULT_KINDS,
            leftS = aw.optInt(1, -1),
            atMs = nowMs,
            timerMin = aw.optInt(2),
            reason = aw.optString(3),
            hitId = aw.optInt(4),
        ).let { a ->
            // 背景 awayhit 可能比舊的 ctl 先到：流水號不倒退，避免同一次停止提醒兩次
            if (a.hitId < s.control.away.hitId) a.copy(hitId = s.control.away.hitId, reason = s.control.away.reason) else a
        } else s.control.away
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
            wowScale = o.optInt("ws"),
            fish = if (fc != null && fc.length() >= 6) FishConfig(
                threshold = fc.optInt(0),
                maxCasts = fc.optInt(1),
                maxCatches = fc.optInt(2),
                lureIntervalS = fc.optInt(3),
                openEvery = fc.optInt(4),
                trashEvery = fc.optInt(5),
                castKey = fk?.optString(0).orEmpty(),
                interactKey = fk?.optString(1).orEmpty(),
                lureKey = fk?.optString(2).orEmpty(),
                openKey = fk?.optString(3).orEmpty(),
                trashKey = fk?.optString(4).orEmpty(),
            ) else s.control.fish,
            away = away,
            profRunning = pr?.optBoolean(0) ?: false,
            profKey = pr?.optString(1).orEmpty(),
            profCount = pr?.optInt(2) ?: 0,
            profMs = pr?.optInt(3) ?: 0,
            profDone = pr?.optInt(4) ?: 0,
            profTotal = pr?.optInt(5) ?: 0,
            gatherPending = ga?.optBoolean(0) ?: false,
            gatherMount = ga?.optString(1).orEmpty(),
            gatherMs = ga?.optInt(2) ?: 0,
            audioCur = au?.optString(0).orEmpty(),
            audioEsp = au?.optBoolean(1) ?: false,
            audioIsEsp = au?.optBoolean(2) ?: false,
            audioCanRestore = au?.optBoolean(3) ?: false,
            bootAutoAudio = au?.optBoolean(4) ?: false,
            syncGameSound = au?.optBoolean(5) ?: false,
            gsState = gs?.optInt(0) ?: 0,
            gsText = gs?.optString(1).orEmpty(),
            gsListeners = gs?.optInt(2) ?: 0,
            msg = o.optString("msg"),
            msgId = o.optInt("mid"),
        )
        // 流水號變了才算新的回覆；第一次收到不提示舊訊息
        val signals = mutableListOf<Signal>()
        if (s.control.known && c.msgId != s.control.msgId && c.msg.isNotBlank()) {
            signals += Signal.ControlReply(c.msg)
        }
        if (s.control.known && away.hitId != s.control.away.hitId && away.hitId > 0) {
            signals += Signal.AwayStopped(away.reason.ifBlank { "離開模式" })
        }
        return Result(s.copy(control = c), signals)
    }

    /** 主控台背景直接送的自動停止通知（視窗最小化時 ctl 不會更新）；id 與 ctl 的 aw[4] 共用去重 */
    private fun awayHit(s: PanelState, o: JSONObject): Result {
        val id = o.optInt("id")
        if (id <= 0 || id == s.control.away.hitId) return Result(s)
        val reason = o.optString("t").ifBlank { "離開模式" }
        val away = s.control.away.copy(hitId = id, reason = reason, leftS = if (reason.startsWith("定時")) -1 else s.control.away.leftS)
        return Result(s.copy(control = s.control.copy(away = away)), listOf(Signal.AwayStopped(reason)))
    }

    private fun quests(o: JSONObject): Quests = Quests(
        rows = arrays(o.optJSONArray("l")).map {
            QuestRow(it.optLong(0), it.optString(1), it.optString(2), it.optBoolean(3), it.optInt(4), it.optInt(5), Take.of(it.optInt(6, -1)))
        }.filter { it.id > 0 }.distinctBy { it.id },
        now = o.optLong("now"),
        why = o.optString("why"),
    )

    private fun questFound(o: JSONObject): QuestFound {
        val l = arrays(o.optJSONArray("l")).filter { it.optLong(0) > 0 }.distinctBy { it.optLong(0) }
        return QuestFound(
            query = o.optString("q"),
            total = o.optInt("n"),
            rows = l.map { QuestRow(it.optLong(0), it.optString(1), it.optString(2), ready = false, done = 0, total = 0) },
            mine = l.filter { it.optBoolean(3) }.map { it.optLong(0) }.toSet(),
            why = o.optString("why"),
        )
    }

    /** 同一份的各包併在一起；換了任務或包數不同就重來 */
    private fun questPage(old: QuestPage?, o: JSONObject): QuestPage {
        val page = QuestPage(
            id = o.optLong("id"),
            title = o.optString("t"),
            total = o.optInt("n", 1),
            next = arrays(o.optJSONArray("x")).map { QuestNext(it.optLong(0), it.optString(1), it.optString(2), it.optString(3)) }.filter { it.id > 0 }.distinctBy { it.id },
            why = o.optString("why"),
        )
        val blocks = arrays(o.optJSONArray("b")).map { GuideBlock(it.optString(0).firstOrNull() ?: 't', it.optString(1)) }
        val had = old?.takeIf { it.id == page.id && it.total == page.total }?.parts.orEmpty()
        return page.copy(parts = had + (o.optInt("i", 1) to blocks))
    }

    private fun loot(o: JSONObject): LootStats {
        val l = o.optJSONArray("l") ?: JSONArray()
        val r = o.optJSONArray("r") ?: JSONArray()
        return LootStats(
            source = o.optString("src"),
            total = o.optLong("n"),
            kinds = o.optInt("kinds"),
            latest = o.optString("last"),
            items = (0 until l.length()).mapNotNull { i ->
                val a = l.optJSONArray(i) ?: return@mapNotNull null
                LootKind(a.optString(0), a.optInt(1), Quality.at(o.optJSONArray("q"), i))
            },
            recent = (0 until r.length()).mapNotNull { i ->
                val a = r.optJSONArray(i) ?: return@mapNotNull null
                LootItem(a.optString(0), Quality.at(a, 1), a.optString(2))
            },
        )
    }

    private fun analysis(o: JSONObject): Analysis {
        val rep = o.optJSONObject("rep")?.let { r ->
            val ack = r.optJSONArray("ack")
            FightReport(
                name = r.optString("name"),
                spec = r.optString("spec"),
                durationS = r.optDouble("dur", 0.0),
                sent = r.optInt("sent"),
                effective = r.optInt("eff"),
                utilPct = r.optDouble("util", 0.0),
                apm = r.optDouble("apm", 0.0),
                idleGaps = r.optInt("idle"),
                idleMaxS = r.optDouble("idle_max", 0.0),
                ackOk = ack?.optInt(0) ?: 0,
                ackErr = ack?.optInt(1) ?: 0,
                keys = arrays(r.optJSONArray("keys")).map {
                    FightKey(it.optString(0), it.optString(1), it.optInt(2), it.optDouble(3, 0.0))
                },
                spam = arrays(r.optJSONArray("spam")).map { it.optString(0) to it.optInt(1) },
                damage = strings(r.optJSONArray("dmg")),
                suggestions = strings(r.optJSONArray("sug")),
                error = r.optString("err"),
            )
        }
        val wl = o.optJSONObject("wl")?.let { w ->
            WowLog(
                name = w.optString("name"),
                who = w.optString("who"),
                durationS = w.optDouble("dur", 0.0),
                dps = w.optDouble("dps", 0.0),
                total = w.optDouble("total", 0.0),
                critPct = w.optDouble("crit", 0.0),
                interrupts = w.optInt("intr"),
                spells = arrays(w.optJSONArray("spells")).map {
                    Triple(it.optString(0), it.optDouble(1, 0.0), it.optInt(2))
                },
                error = w.optString("err"),
            )
        }
        return Analysis(
            files = strings(o.optJSONArray("files")),
            selected = o.optInt("sel"),
            report = rep,
            category = o.optString("cat", "all"),
            optText = o.optString("opt"),
            hasTuning = o.optBoolean("tune"),
            keepFiles = o.optInt("keep"),
            recording = o.optBoolean("rec"),
            wowLog = wl,
            hint = o.optString("hint"),
        )
    }

    fun tactics(o: JSONObject): Tactics {
        fun strs(name: String) = o.optJSONArray(name)?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList()
        val k = o.optJSONObject("keys")
        return Tactics(
            spec = o.optString("spec"),
            combatRunning = o.optBoolean("running"),
            order = strs("sp"),
            bossOrder = strs("bsp"),
            aoe = strs("aoe"),
            keys = k?.keys()?.asSequence()?.associateWith { k.optString(it) } ?: emptyMap(),
            guards = arrays(o.optJSONArray("g")).map { a ->
                TacGuard(a.optString(0), a.optString(1), a.optBoolean(2), a.optString(3), a.optString(4), a.optBoolean(5))
            },
            boost = o.optString("boost"),
            party = o.optJSONObject("party")?.let { p ->
                val pct = p.optJSONArray("pct")
                TacParty(
                    enabled = p.optBoolean("en"),
                    strategy = p.optString("strategy"),
                    strategies = arrays(p.optJSONArray("strategies")).map { it.optString(0) to it.optString(1) },
                    slot = p.optInt("slot"),
                    keys = arrays(p.optJSONArray("keys")).map { Triple(it.optString(0), it.optString(1), it.optString(2)) },
                    pct = (0 until 3).map { pct?.optInt(it) ?: 0 },
                    minCount = p.optInt("min", 3),
                    targetKeys = p.optJSONArray("tk")?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList(),
                    roiOk = p.optBoolean("roi_ok"),
                )
            },
            boosts = arrays(o.optJSONArray("boosts")).map { a ->
                TacBoost(
                    enabled = a.optBoolean(0),
                    skill = a.optString(1),
                    label = a.optString(2),
                    x = a.optInt(3),
                    y = a.optInt(4),
                    r = a.optInt(5),
                    g = a.optInt(6),
                    b = a.optInt(7),
                    tolerance = a.optInt(8),
                    before = a.optString(9),
                    requireBase = a.optBoolean(10),
                )
            },
            paused = o.optBoolean("paused"),
        )
    }

    fun nodeCfg(o: JSONObject): NodeCfg = NodeCfg(
        profile = o.optString("prof"),
        cls = o.optString("cls"),
        spec = o.optString("spec"),
        nodes = arrays(o.optJSONArray("l")).map { a ->
            NodeItem(
                name = a.optString(0),
                label = a.optString(1),
                shared = a.optBoolean(2),
                enabled = a.optBoolean(3),
                x = a.optInt(4),
                y = a.optInt(5),
                r = a.optInt(6),
                g = a.optInt(7),
                b = a.optInt(8),
                tolerance = a.optInt(9),
                key = a.optString(10),
                mode = a.optString(11),
            )
        },
        targets = arrays(o.optJSONArray("t")).map { a ->
            PickTarget(a.optString(0), a.optString(1), a.optInt(2), a.optInt(3))
        },
        combatRunning = o.optBoolean("combat"),
    )

    private fun calc(o: JSONObject): SkillCalc = SkillCalc(
        ok = o.optBoolean("ok"),
        spec = o.optString("spec"),
        level = o.optInt("lv"),
        priority = o.optString("prio"),
        scenario = o.optString("scen", "stationary"),
        scenarios = arrays(o.optJSONArray("scens")).map { it.optString(0) to it.optString(1) },
        standS = o.optDouble("stand", 2.0),
        realAvailable = o.optBoolean("real_ok"),
        useReal = o.optBoolean("real"),
        rows = arrays(o.optJSONArray("rows")).map {
            CalcRow(
                key = it.optString(0),
                name = it.optString(1),
                kind = it.optString(2),
                cd = it.optString(3),
                weight = it.optDouble(4, 0.0),
                factorPct = it.optInt(5),
                value = it.optDouble(6, 0.0),
                note = it.optString(7),
            )
        },
        normal = strings(o.optJSONArray("normal")),
        elite = strings(o.optJSONArray("elite")),
        desc = o.optString("desc"),
        changes = strings(o.optJSONArray("changes")),
        record = o.optString("record"),
        hasRecord = o.optBoolean("has_record"),
        status = o.optString("status"),
        vision = o.optBoolean("vis"),
    )

    private fun arrays(a: JSONArray?): List<JSONArray> =
        if (a == null) emptyList() else (0 until a.length()).mapNotNull { a.optJSONArray(it) }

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
            paused = o.optBoolean("pz"),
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

    /** 主控台送的是「名稱 x數量」：一件只留名稱，多件寫成「名稱 3 個」 */
    fun lootText(raw: String): String {
        val m = Regex("""^(.*) x(\d+)$""").find(raw.trim()) ?: return raw.trim()
        val (name, qty) = m.destructured
        return if (qty == "1") name else "$name $qty 個"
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
            lootSeq = o.optInt("ls"),
        )
        val since = when {
            f.armed && !s.fish.armed -> nowMs
            !f.armed -> 0L
            else -> s.fishSinceMs
        }
        var loot = s.fishLoot
        val newLoot = f.loot.isNotBlank() && (f.loot != s.fish.loot || f.lootSeq != s.fish.lootSeq)
        if (newLoot) loot = (listOf(f.loot) + loot).take(LOOT_KEEP)
        val signals = buildList {
            if (s.fish.armed && f.catches > s.fish.catches) add(Signal.Catch)
            if (s.fish.armed && newLoot) add(Signal.Loot(lootText(f.loot)))
        }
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
