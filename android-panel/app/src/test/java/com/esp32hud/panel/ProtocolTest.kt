package com.esp32hud.panel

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
}
