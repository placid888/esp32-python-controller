package com.esp32hud.panel

import com.esp32hud.panel.ui.moved
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtocolTest {
    private fun apply(s: PanelState, json: String, now: Long = 1_000) =
        Protocol.apply(s, Protocol.parse(json)!!, now)

    @Test
    fun stateParsesKeyHistoryAndFlagsIdentityChange() {
        val r = apply(
            PanelState(),
            """{"k":"123456","cmd":"state","role":"法師","key":"3","run":true,"id_ok":2,"apm":42,"kh":"3 S2 1"}""",
        )
        assertTrue(r.state.live.running)
        assertEquals(listOf("3", "S2", "1"), r.state.live.keyHistory)
        assertEquals(42, r.state.live.apm)
        assertTrue(r.signals.contains(Signal.IdentityMismatch))
        assertEquals(1_000, r.state.lastRxMs)
    }

    @Test
    fun questsParseRowsAndReason() {
        val q = apply(PanelState(), """{"cmd":"quests","why":"","now":7,"l":[[7,"地心之戰","多恩島",false,2,3],[8,"回報","",true,1,1],[0,"壞的","",false,0,0],[7,"重複","",false,0,0]]}""").state.quests!!
        assertEquals(listOf(7L, 8L), q.rows.map { it.id })
        assertEquals(QuestRow(7, "地心之戰", "多恩島", false, 2, 3), q.rows[0])
        assertTrue(q.rows[1].ready && q.now == 7L && q.why.isEmpty())
        assertEquals("https://www.wowhead.com/tw/quest=8", questWebUrl(q.rows[1].id))
        assertEquals("沒設定", apply(PanelState(), """{"cmd":"quests","why":"沒設定"}""").state.quests!!.why)
    }

    @Test
    fun questSearchParsesHits() {
        val f = apply(PanelState(), """{"cmd":"qfound","q":"狼","why":"","n":40,"l":[[7,"野狼","北郡",true],[9,"狼群","",false],[0,"壞的","",false],[7,"重複","",false]]}""").state.questFound!!
        assertEquals("狼" to 40, f.query to f.total)
        assertEquals(listOf(7L, 9L), f.rows.map { it.id })
        assertEquals(setOf(7L), f.mine)
        assertEquals("沒資料", apply(PanelState(), """{"cmd":"qfound","q":"x","why":"沒資料"}""").state.questFound!!.why)
    }

    @Test
    fun questGuideJoinsPieces() {
        fun p(id: Int, i: Int, n: Int, text: String) = """{"cmd":"qpage","id":$id,"t":"野狼","i":$i,"n":$n,"b":[["h","$text"]],"x":[[9,"狼群","下一個","接任務：馬克"],[0,"","",""]],"why":""}"""
        var s = apply(PanelState(), p(7, 2, 2, "後")).state
        assertEquals(false, s.questPage!!.complete)
        s = apply(s, p(7, 1, 2, "前")).state
        assertEquals(listOf("前", "後"), s.questPage!!.blocks.map { it.text })
        assertEquals(true, s.questPage!!.complete)
        assertEquals(listOf(9L), s.questPage!!.next.map { it.id })
        s = apply(s, p(8, 1, 1, "別的")).state
        assertEquals("別的" to 'h', s.questPage!!.blocks.single().let { it.text to it.kind })
        assertEquals("沒有", apply(s, """{"cmd":"qpage","id":8,"i":1,"n":1,"why":"沒有"}""").state.questPage!!.why)
    }

    @Test
    fun tilesAllKeepsIdsAndColors() {
        val r = apply(PanelState(), """{"cmd":"tiles_all","t":[["hb","心跳","正常","g"],["mon","監控","● 監控中","g"]]}""")
        assertEquals("mon", r.state.tilesAll[1].id)
        assertEquals('g', r.state.tilesAll[0].color)
    }

    @Test
    fun reportFullThenReportMergesIntoOneEntry() {
        val full = apply(
            PanelState(),
            """{"cmd":"report_full","dps":12345,"total":500000,"crit":31.5,"spells":[["火球",300000,12],["炎爆",200000,4]]}""",
            now = 5_000,
        )
        val rep = apply(full.state, """{"cmd":"report","m1":"秒傷 12.3K","m2":"總傷 500K"}""", now = 5_300)
        val done = rep.signals.filterIsInstance<Signal.ReportDone>().single().report
        assertTrue(done.full)
        assertEquals(2, done.spells.size)
        assertEquals(listOf("秒傷 12.3K", "總傷 500K"), done.slots)
    }

    @Test
    fun fishCatchSignalsOnlyWhileArmed() {
        var s = apply(PanelState(), """{"cmd":"fish","armed":true,"catches":0,"loot":""}""", now = 100).state
        assertEquals(100, s.fishSinceMs)
        val r = apply(s, """{"cmd":"fish","armed":true,"catches":1,"loot":"大比目魚"}""", now = 200)
        assertTrue(r.signals.contains(Signal.Catch))
        assertEquals(listOf("大比目魚"), r.state.fishLoot)
        // 連續撿到同一種：序號變了就是新的一筆；只是水花更新則不重複記
        val same = apply(r.state, """{"cmd":"fish","armed":true,"catches":2,"loot":"大比目魚","ls":2}""", now = 300).state
        assertEquals(2, same.fishLoot.size)
        // 通知與語音報的是物品名稱
        val named = apply(same, """{"cmd":"fish","armed":true,"catches":3,"loot":"火鰭鯛 x1","ls":3}""", now = 350)
        assertTrue(named.signals.contains(Signal.Loot("火鰭鯛")))
        assertEquals("火鰭鯛 3 個", Protocol.lootText("火鰭鯛 x3"))
        // 剛連上時畫面留著的舊物品不報
        assertTrue(apply(PanelState(), """{"cmd":"fish","armed":true,"loot":"火鰭鯛 x1","ls":3}""", now = 1).signals.isEmpty())
        val splash = apply(same, """{"cmd":"fish","armed":true,"catches":2,"lvl":50,"loot":"大比目魚","ls":2}""", now = 400).state
        assertEquals(2, splash.fishLoot.size)
        s = apply(r.state, """{"cmd":"fish","armed":false,"catches":1}""").state
        assertEquals(0, s.fishSinceMs)
    }

    @Test
    fun probesAndEventsAndPong() {
        assertTrue(Protocol.isProbe(JSONObject("""{"cmd":"discover_cyd"}""")))
        assertFalse(Protocol.isProbe(JSONObject("""{"cmd":"state"}""")))
        val ev = JSONObject(Protocol.event("emergency_stop", null, 7))
        assertEquals("emergency_stop", ev.getString("cyd_event"))
        assertEquals(7, ev.getInt("seq"))
        assertFalse(JSONObject(Protocol.pong("Android X", "1.2.3.4", null)).has("pair"))
        assertEquals("654321", JSONObject(Protocol.pong("Android X", "1.2.3.4", "654321")).getString("pair"))
        assertNotNull(Protocol.parse("garbage {\"cmd\":\"ka\"}"))
    }

    @Test
    fun historyRoundTrip() {
        val r = Report(atMs = 9, dps = 1.5, full = true, slots = listOf("a"), spells = listOf(Spell("火球", 10.0, 2)))
        val back = HistoryStore.decode(HistoryStore.encode(listOf(r)))
        assertEquals(listOf(r), back)
    }

    @Test
    fun controlStatusAndReplies() {
        val ctl = """{"cmd":"ctl","on":true,"udp":true,"conn":2,"host":"192.168.1.50","dry":false,"auto":true,
            "ack":1,"cm":"manual_first_hit","fg":true,"beep":false,"vis":true,"fc":[80,10,5,600,3,7],
            "pr":[true,"0",20,1500,4,20],"ga":[false,"x",2400],"msg":"已連線","mid":3}"""
        val first = Protocol.apply(PanelState(), JSONObject(ctl), 1_000)
        val c = first.state.control
        assertTrue(c.known && c.allowed && c.udpOpen && c.autoUdp && c.fgGuard && c.vision)
        assertEquals(2, c.conn)
        assertEquals("manual_first_hit", c.combatMode)
        assertEquals(FishConfig(80, 10, 5, 600, 3, 7), c.fish)
        assertEquals(4, c.profDone)
        assertEquals("x", c.gatherMount)
        // 第一次收到不提示；流水號變了才提示
        assertTrue(first.signals.isEmpty())
        val next = Protocol.apply(first.state, JSONObject(ctl.replace("\"mid\":3", "\"mid\":4")), 2_000)
        assertEquals(listOf<Signal>(Signal.ControlReply("已連線")), next.signals)
        // 遙控事件格式
        val ev = JSONObject(Protocol.event("rc", "fish_cfg:{\"thr\":80}", 7, "123456"))
        assertEquals("123456", ev.getString("k"))
        assertEquals("rc", ev.getString("cyd_event"))
        assertEquals("fish_cfg:{\"thr\":80}", ev.getString("val"))
        assertEquals(7, ev.getInt("seq"))
    }

    @Test
    fun espWakeHelpers() {
        assertEquals("192.168.1.50", EspWake.hostOf("192.168.1.50:8888"))
        assertEquals("10.0.0.5", EspWake.hostOf(" 10.0.0.5 "))
        assertEquals(null, EspWake.hostOf(""))
        assertEquals(null, EspWake.hostOf("0.0.0.0"))
        assertEquals(null, EspWake.hostOf("esp.local"))
        assertEquals(null, EspWake.hostOf("1.2.3.256"))
        assert(EspWake.describe("""{"status":"ok","action":"wake","via":"remote_wakeup"}""").startsWith("已送出喚醒"))
        assert(EspWake.describe("""{"status":"error","msg":"unknown_action"}""").contains("更新 ESP32 韌體"))
        assert(EspWake.describe("""{"status":"error","action":"wake","msg":"wake_not_allowed"}""").contains("裝置管理員"))
        assert(EspWake.describe(null).startsWith("ESP32 沒有回應"))
    }

    @Test
    fun remoteMessage() {
        val r = Protocol.apply(PanelState(), JSONObject("""{"cmd":"rcmsg","t":"魔獸已開啟"}"""), 0L)
        assertEquals(listOf(Signal.RemoteMsg("魔獸已開啟")), r.signals)
        val empty = Protocol.apply(PanelState(), JSONObject("""{"cmd":"rcmsg","t":""}"""), 0L)
        assertEquals(emptyList<Signal>(), empty.signals)
    }

    @Test
    fun shortKeys() {
        assertEquals("S3", com.esp32hud.panel.ui.shortKey("shift+3"))
        assertEquals("CQ", com.esp32hud.panel.ui.shortKey("ctrl+q"))
        assertEquals("N3", com.esp32hud.panel.ui.shortKey("numpad3"))
        assertEquals("F5", com.esp32hud.panel.ui.shortKey("f5"))
        assertEquals("—", com.esp32hud.panel.ui.shortKey(""))
    }

    @Test
    fun nodeConfig() {
        val raw = """{"cmd":"ncfg","prof":"Kael","cls":"mage","spec":"fire","combat":true,
            "l":[["Skill_1","技能 1",false,true,24,194,0,255,0,25,"1","color"],
                 ["Node_Target","目標",true,false,10,20,255,0,0,30,"","color"]],
            "t":[["heartbeat","心跳監控色塊",5,6]]}"""
        val c = Protocol.apply(PanelState(), JSONObject(raw), 1_000).state.nodeCfg!!
        assertEquals("fire", c.spec)
        assertTrue(c.combatRunning)
        assertEquals(2, c.nodes.size)
        assertEquals("1", c.nodes[0].key)
        assertEquals(255, c.nodes[0].g)
        assertTrue(c.nodes[1].shared && !c.nodes[1].enabled)
        assertEquals(PickTarget("heartbeat", "心跳監控色塊", 5, 6), c.targets.single())
    }

    @Test
    fun gameAlertAndStreamStatus() {
        val r = Protocol.apply(
            PanelState(),
            JSONObject("""{"cmd":"galert","id":77,"kind":6,"label":"佇列找到隊伍","t":"英雄地城"}"""),
            1_000,
        )
        val a = r.signals.single() as Signal.GameAlert
        assertEquals(77L, a.id)
        assertEquals(SfxEvent.GA_QUEUE_POP, SfxEvent.forGameKind(a.kind))
        assertEquals("英雄地城", a.text)
        assertTrue(a.kind in SfxEvent.URGENT_GAME)
        // 每個種類代碼都對到唯一一個音效
        val kinds = SfxEvent.entries.filter { it.gameKind > 0 }.map { it.gameKind }
        assertEquals((1..22).toList(), kinds.sorted())

        val ctl = """{"cmd":"ctl","on":true,"gs":[1,"串流魔獸聲音",2],"mid":1}"""
        val c = Protocol.apply(PanelState(), JSONObject(ctl), 1_000).state.control
        assertEquals(1, c.gsState)
        assertEquals("串流魔獸聲音", c.gsText)
        assertEquals(2, c.gsListeners)
    }

    @Test
    fun analysisCalcAndAudio() {
        val au = """{"cmd":"ctl","on":true,"au":["喇叭 (Realtek)",true,false,true,true,false],"mid":1}"""
        val c = Protocol.apply(PanelState(), JSONObject(au), 1_000).state.control
        assertEquals("喇叭 (Realtek)", c.audioCur)
        assertTrue(c.audioEsp && !c.audioIsEsp && c.audioCanRestore && c.bootAutoAudio && !c.syncGameSound)

        val anal = """{"cmd":"anal","files":["fight_2.jsonl","fight_1.jsonl"],"sel":1,
            "rep":{"name":"fight_1.jsonl","spec":"獵人／野獸控制","dur":62.5,"sent":120,"eff":80,"util":91.2,
            "apm":115.0,"idle":2,"idle_max":2.4,"ack":[118,2],"keys":[["1","殺戮指令",60,50.0]],
            "spam":[["1",12]],"dmg":["總傷 1.2M"],"sug":["少按 1"],"err":""},
            "cat":"dungeon","opt":"分析 3 場","tune":true,"keep":50,"rec":false,
            "wl":{"name":"WoWCombatLog.txt","who":"阿明","dur":30.0,"dps":12000,"total":360000,"crit":25.5,
            "intr":1,"spells":[["殺戮指令",200000,20]],"err":""},"hint":""}"""
        val a = Protocol.apply(PanelState(), JSONObject(anal), 1_000).state.analysis!!
        assertEquals(1, a.selected)
        assertEquals("dungeon", a.category)
        assertTrue(a.hasTuning)
        val r = a.report!!
        assertEquals(118, r.ackOk)
        assertEquals("殺戮指令", r.keys.single().skill)
        assertEquals("1" to 12, r.spam.single())
        assertEquals(Triple("殺戮指令", 200000.0, 20), a.wowLog!!.spells.single())

        val calc = """{"cmd":"calc","ok":true,"spec":"獵人／野獸控制","lv":80,"prio":"1 > 2",
            "scen":"mobile","scens":[["stationary","站樁"],["mobile","高機動"]],"stand":2.5,
            "real_ok":true,"real":false,"rows":[["1","殺戮指令","瞬發","7.5秒",1.5,100,150,""]],
            "normal":["1 殺戮指令"],"elite":["2 狂野怒火"],"desc":"【高機動】","changes":["a"],
            "record":"上次套用","has_record":true,"status":"","vis":false}"""
        val k = Protocol.apply(PanelState(), JSONObject(calc), 1_000).state.calc!!
        assertEquals("mobile", k.scenario)
        assertEquals(2.5, k.standS, 0.001)
        assertEquals("mobile" to "高機動", k.scenarios[1])
        assertEquals(100, k.rows.single().factorPct)
        assertTrue(k.hasRecord && k.realAvailable && !k.useReal)
    }

    @Test
    fun wolDescribe() {
        assertTrue(EspWake.describeWol("""{"status":"ok","action":"wake","via":"wol","mac":"AA:BB:CC:DD:EE:FF"}""").contains("AA:BB:CC:DD:EE:FF"))
        assertTrue(EspWake.describeWol("""{"status":"error","action":"wake","msg":"no_target_mac"}""").contains("自動記住"))
        assertTrue(EspWake.describeWol("""{"status":"error","action":"wake","msg":"eth_no_link"}""").contains("網路線"))
        assertTrue(EspWake.describeWol(null).contains("沒有回應"))
        // S31 也會用 USB 喚醒，兩邊的說明要一致
        assertTrue(EspWake.describeWol("""{"status":"ok","via":"nudge","mac":""}""").contains("醒著"))
        assertTrue(EspWake.describe("""{"status":"ok","via":"wol"}""").contains("網路喚醒"))
    }

    @Test
    fun tacticsPayload() {
        val r = Protocol.apply(
            PanelState(),
            JSONObject(
                """{"cmd":"tac","ok":true,"spec":"獵人 / 射擊","running":true,"sp":["3","1","2"],"bsp":["1"],"aoe":["2"],
                "keys":{"3":"shift+3"},"g":[["lowhp","低血保命",true,"5","保命",true],["hb","心跳監控",false,"","心跳",false]],
                "boost":"條件式插隊：未使用"}"""
            ),
            0,
        )
        val t = r.state.tactics!!
        assertEquals(listOf("3", "1", "2"), t.order)
        assertEquals("shift+3", t.keys["3"])
        assertTrue(t.combatRunning)
        assertEquals(2, t.guards.size)
        assertTrue(t.guards[0].hasKey)
        assertEquals("5", t.guards[0].key)
        assertFalse(t.guards[1].enabled)
        assertEquals(null, Protocol.apply(r.state, JSONObject("""{"cmd":"tac","ok":false}"""), 0).state.tactics)
    }

    @Test
    fun listMove() {
        val l = listOf("1", "2", "3")
        assertEquals(listOf("2", "1", "3"), l.moved(0, 1))
        assertEquals(listOf("1", "3", "2"), l.moved(2, 1))
        assertEquals(l, l.moved(0, -1))
    }

    @Test
    fun partyBoostAndPause() {
        val r = Protocol.apply(
            PanelState(),
            JSONObject(
                """{"cmd":"tac","ok":true,"sp":["1"],"paused":true,
                "party":{"en":true,"strategy":"holy","strategies":[["holy","神聖"]],"slot":2,
                  "keys":[["heal","常規單補","f"]],"pct":[30,60,70],"min":3,"tk":["f1","f2","f3","f4","f5"],"roi_ok":false},
                "boosts":[[true,"3","爆發",100,200,10,20,30,40,"1",true]]}"""
            ),
            0,
        )
        val t = r.state.tactics!!
        assertTrue(t.paused)
        val p = t.party!!
        assertEquals(2, p.slot)
        assertEquals(listOf(30, 60, 70), p.pct)
        assertEquals(Triple("heal", "常規單補", "f"), p.keys[0])
        assertEquals(5, p.targetKeys.size)
        assertFalse(p.roiOk)
        val b = t.boosts[0]
        assertEquals("3", b.skill)
        assertEquals("1", b.before)
        assertEquals(200, b.y)
        assertEquals(40, b.tolerance)
        val live = Protocol.apply(PanelState(), JSONObject("""{"cmd":"state","run":true,"pz":true}"""), 0).state.live
        assertTrue(live.paused)
    }

    @Test
    fun controlParsesFishKeysAndAway() {
        val ctl = """{"cmd":"ctl","on":true,"fc":[60,0,0,600,5,10],"fk":["-","f","8","9","0"],""" +
            """"aw":[true,120,2,"",0],"awk":[8,13],"msg":"","mid":1}"""
        val r = apply(PanelState(), ctl, now = 10_000)
        val c = r.state.control
        assertEquals("f", c.fish.interactKey)
        assertEquals("0", c.fish.trashKey)
        assertTrue(c.away.enabled)
        assertEquals(listOf(8, 13), c.away.kinds)
        assertEquals(120, c.away.remainingS(10_000))
        assertEquals(90, c.away.remainingS(40_000))
        assertEquals(0, c.away.remainingS(500_000))
        assertTrue(r.signals.none { it is Signal.AwayStopped })
    }

    @Test
    fun awayHitIdChangeRaisesSignalOnce() {
        val first = apply(PanelState(), """{"cmd":"ctl","aw":[true,-1,0,"",0],"mid":1}""")
        val hit = Protocol.apply(first.state, Protocol.parse("""{"cmd":"ctl","aw":[true,-1,0,"離開模式：你死了",1],"mid":1}""")!!, 2_000)
        assertEquals(listOf<Signal>(Signal.AwayStopped("離開模式：你死了")), hit.signals.filterIsInstance<Signal.AwayStopped>())
        assertEquals(-1, hit.state.control.away.remainingS(2_000))
        val again = Protocol.apply(hit.state, Protocol.parse("""{"cmd":"ctl","aw":[true,-1,0,"離開模式：你死了",1],"mid":1}""")!!, 3_000)
        assertTrue(again.signals.none { it is Signal.AwayStopped })
    }

    @Test
    fun oldConsoleWithoutAwayKeepsDefaults() {
        val r = apply(PanelState(), """{"cmd":"ctl","fc":[60,0,0,600,5,10],"mid":1}""")
        assertFalse(r.state.control.away.enabled)
        assertEquals(-1, r.state.control.away.remainingS(5_000))
        assertEquals("", r.state.control.fish.castKey)
    }

    @Test
    fun lootStatsParse() {
        val r = apply(PanelState(), """{"cmd":"loot","src":"chat","n":7,"kinds":2,"last":"鮭魚 x2","l":[["鮭魚",5],["鯉魚",2]]}""")
        val l = r.state.loot
        assertNotNull(l)
        assertEquals(7L, l!!.total)
        assertEquals(LootKind("鮭魚", 5), l.items[0])
        assertEquals("chat", l.source)
        assertTrue("舊版主控台沒有送最近釣到的", l.recent.isEmpty())
        val n = apply(PanelState(), """{"cmd":"loot","src":"strip","n":3,"kinds":2,"l":[["鮭魚",2],["珍珠",1]],"q":[1,2],"r":[["珍珠",2,"20:42"],["鮭魚 ×2",-1,"20:41"]]}""").state.loot!!
        assertEquals(Quality.UNCOMMON, n.items[1].quality)
        assertEquals(listOf(LootItem("珍珠", Quality.UNCOMMON, "20:42"), LootItem("鮭魚 ×2", null, "20:41")), n.recent)
    }

    @Test
    fun awayHitMessageThenCtlDoesNotDoubleNotify() {
        val first = apply(PanelState(), """{"cmd":"ctl","aw":[true,600,10,"",0],"mid":1}""")
        val hit = Protocol.apply(first.state, Protocol.parse("""{"cmd":"awayhit","id":1,"t":"定時停止時間到"}""")!!, 2_000)
        assertEquals(1, hit.signals.filterIsInstance<Signal.AwayStopped>().size)
        assertEquals(-1, hit.state.control.away.remainingS(2_000))
        val dup = Protocol.apply(hit.state, Protocol.parse("""{"cmd":"awayhit","id":1,"t":"定時停止時間到"}""")!!, 2_100)
        assertTrue(dup.signals.isEmpty())
        val ctl = Protocol.apply(dup.state, Protocol.parse("""{"cmd":"ctl","aw":[true,-1,0,"定時停止時間到",1],"mid":1}""")!!, 3_000)
        assertTrue(ctl.signals.none { it is Signal.AwayStopped })
        // 延遲到的舊 ctl（流水號 0）不能讓下一筆 ctl 重複提醒
        val stale = Protocol.apply(ctl.state, Protocol.parse("""{"cmd":"ctl","aw":[true,-1,0,"",0],"mid":1}""")!!, 3_100)
        val fresh = Protocol.apply(stale.state, Protocol.parse("""{"cmd":"ctl","aw":[true,-1,0,"定時停止時間到",1],"mid":1}""")!!, 3_200)
        assertTrue(fresh.signals.none { it is Signal.AwayStopped })
    }

    @Test
    fun profileNameRulesMatchConsole() {
        val names = listOf("法師", "盜賊")
        assertEquals(null, com.esp32hud.panel.ui.profileNameError("法師 複本", names, null))
        assertNotNull(com.esp32hud.panel.ui.profileNameError("盜賊", names, null))
        assertNotNull(com.esp32hud.panel.ui.profileNameError(" 法師2", names, null))
        assertNotNull(com.esp32hud.panel.ui.profileNameError("", names, null))
        assertNotNull(com.esp32hud.panel.ui.profileNameError("法師", names, "法師"))
        assertEquals(null, com.esp32hud.panel.ui.profileNameError("冰法", names, "法師"))
    }

    @Test
    fun gameAudioAmplifyClipsAndReportsPeak() {
        val a = shortArrayOf(1000, -2000, 20000, -20000)
        val peak = com.esp32hud.panel.GameAudioPlayer.amplify(a, a.size, 2)
        assertEquals(20000, peak)
        assertEquals(2000.toShort(), a[0])
        assertEquals((-4000).toShort(), a[1])
        assertEquals(32767.toShort(), a[2])
        assertEquals((-32768).toShort(), a[3])
    }

    @Test
    fun gameAudioQueueLengthAndDiag() {
        val ms = com.esp32hud.panel.GameAudioPlayer.queuedMs(listOf(2400 to 24_000, 4800 to 48_000, 10 to 0))
        assertEquals(200, ms)
        val d = com.esp32hud.panel.ui.audioDiag(
            com.esp32hud.panel.GameAudioPlayer.Status(level = 30, rxPercent = 98, queuedMs = 160, playing = true, playedSec = 12, underruns = 3, writeErr = -3)
        )
        assertTrue(d.contains("網路速率 98%"))
        assertTrue(d.contains("播放中（已播 12 秒）"))
        assertTrue(d.contains("斷音 3 次"))
        assertTrue(d.contains("寫入錯誤 -3"))
        assertTrue(!d.contains("丟棄"))
    }

    @Test
    fun videoYuvToArgbAndPresets() {
        val px = com.esp32hud.panel.VideoDecoder.yuvPixel(16, 0, 0)
        assertEquals(0xFF000000.toInt(), px)
        assertEquals(0xFFFFFFFF.toInt(), com.esp32hud.panel.VideoDecoder.yuvPixel(235, 0, 0))
        // 純紅（BT.601 有限範圍 Y=81 U=90 V=240）
        val red = com.esp32hud.panel.VideoDecoder.yuvPixel(81, 90 - 128, 240 - 128)
        assertTrue((red shr 16 and 0xFF) > 245 && (red shr 8 and 0xFF) < 10 && (red and 0xFF) < 10)
        assertEquals("4,12,700", com.esp32hud.panel.GameViewClient.videoArg(1))
        assertEquals("4,20,1500", com.esp32hud.panel.GameViewClient.videoArg(2))
        assertEquals("4,30,2500", com.esp32hud.panel.GameViewClient.videoArg(3))
        assertEquals("4,30,5000,1280", com.esp32hud.panel.GameViewClient.videoArg(4))
        assertEquals("4,30,10000,1920", com.esp32hud.panel.GameViewClient.videoArg(5))
        assertEquals(60, apply(PanelState(), """{"cmd":"ctl","on":true,"ws":60}""").state.control.wowScale)
    }

    @Test
    fun netSpeedTestAnalysis() {
        val t = com.esp32hud.panel.NetSpeedTest
        assertEquals(1302, t.packetsFor(25))
        val sent = intArrayOf(52, 156, 312, 625, 1302)
        // 全部收到：25 Mbps 以上，建議超清
        val all = t.analyze(30, sent, sent.copyOf())
        assertEquals(25, all.okMbps)
        assertEquals(true, all.topReached)
        assertEquals(5, all.suggest)
        assertEquals(4, t.analyze(30, sent, intArrayOf(52, 156, 312, 625, 900)).suggest)
        // 12 Mbps 開始大量掉包
        val mid = t.analyze(40, sent, intArrayOf(52, 155, 300, 400, 500))
        assertEquals(6, mid.okMbps)
        assertEquals(3, mid.suggest)
        // 延遲很高時不建議流暢
        assertEquals(2, t.analyze(300, sent, sent.copyOf()).suggest)
        // 3 Mbps 就掉包
        assertEquals(1, t.analyze(40, sent, intArrayOf(52, 100, 100, 100, 100)).suggest)
        assertEquals(0, t.analyze(40, sent, intArrayOf(10, 0, 0, 0, 0)).suggest)
    }

    @Test
    fun gamepadDpadStickAndButtons() {
        val g = com.esp32hud.panel.Gamepad
        assertEquals(emptySet<Char>(), g.dpadKeys(0.1f, 0.1f))
        assertEquals(setOf('w'), g.dpadKeys(0f, -0.9f))
        assertEquals(setOf('s'), g.dpadKeys(0f, 0.9f))
        assertEquals(setOf('q'), g.dpadKeys(-0.9f, 0f))
        assertEquals(setOf('e'), g.dpadKeys(0.9f, 0f))
        assertEquals(setOf('w', 'e'), g.dpadKeys(0.7f, -0.7f))
        assertEquals(0f, g.stickSpeed(0.05f, 50))
        assertEquals(50f, g.stickSpeed(1f, 50))
        assertEquals(-12.5f, g.stickSpeed(-0.5f, 50))
        assertEquals(emptySet<Char>() to 0f, g.steer(0.1f, 0.05f))
        assertEquals(setOf('w') to 0f, g.steer(0.05f, -0.9f))
        assertEquals(setOf('w') to 0.5f, g.steer(0.5f, -0.8f))
        assertEquals(emptySet<Char>() to -1f, g.steer(-1f, 0f))
        assertEquals(setOf('s') to 0.15f, g.steer(0.3f, 0.9f))
        // 一推就快跑：輕推也是全速、方向不變；中心附近不動
        assertEquals(0f to 0f, g.fullPush(0.1f, 0f))
        assertEquals(0f to -1f, g.fullPush(0f, -0.2f))
        val (rx, ry) = g.fullPush(0.3f, 0.3f)
        assertEquals(0.7071f, rx, 0.001f)
        assertEquals(0.7071f, ry, 0.001f)
        assertEquals(100, g.xpadAxis(g.fullPush(0f, -0.2f).second, up = true))
        assertEquals('_', g.normalizeKey("空白"))
        assertEquals('f', g.normalizeKey("F"))
        assertEquals(null, g.normalizeKey("F1"))
        assertEquals(null, g.normalizeKey("!"))
        assertEquals("7|1fw|1|3|-2", g.encodeState(7, setOf('w', 'f', '1'), true, 3, -2))
        val list = listOf(com.esp32hud.panel.PadButton(9, "採礦", 'f', 0.25f, 0.75f))
        assertEquals(list, g.decodeButtons(g.encodeButtons(list)))
        assertEquals(g.DEFAULT_BUTTONS, g.decodeButtons(""))
        assertEquals(g.DEFAULT_BUTTONS, g.decodeButtons("壞掉的"))
    }

    @Test
    fun fullscreenViewerClamps() {
        assertEquals(1f, com.esp32hud.panel.ui.clampZoom(0.3f))
        assertEquals(6f, com.esp32hud.panel.ui.clampZoom(20f))
        // 1 倍時不能平移；2 倍時最多移半個寬
        assertEquals(0f, com.esp32hud.panel.ui.clampPan(50f, 1f, 1000f))
        assertEquals(500f, com.esp32hud.panel.ui.clampPan(900f, 2f, 1000f))
        assertEquals(-500f, com.esp32hud.panel.ui.clampPan(-900f, 2f, 1000f))
        assertEquals("剛更新", com.esp32hud.panel.ui.ageText(0))
        assertEquals("3 秒前", com.esp32hud.panel.ui.ageText(3))
    }

    @Test
    fun estopShortcutTexts() {
        val e = com.esp32hud.panel.EstopShortcut
        assertEquals(null, e.note(com.esp32hud.panel.StopState.IDLE))
        assertEquals("急停已送達主控台", e.note(com.esp32hud.panel.StopState.CONFIRMED))
        assertEquals("連線服務未啟動", e.tileSubtitle(false, com.esp32hud.panel.StopState.CONFIRMED))
        assertEquals("未送達", e.tileSubtitle(true, com.esp32hud.panel.StopState.FAILED))
        assertEquals("戰術副屏", e.tileSubtitle(true, com.esp32hud.panel.StopState.IDLE))
    }
}
