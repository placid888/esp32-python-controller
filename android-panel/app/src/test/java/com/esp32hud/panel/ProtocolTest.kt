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
        assertEquals("192.168.31.118", EspWake.hostOf("192.168.31.118:8888"))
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
}
