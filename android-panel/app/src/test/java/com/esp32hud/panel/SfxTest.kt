package com.esp32hud.panel

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SfxTest {
    private val base = PanelState(lastRxMs = 1)

    @Test
    fun everyEventRendersWithoutClipping() {
        for (e in SfxEvent.entries) {
            val pcm = SfxSynth.render(SfxSynth.recipe(e))
            assertTrue("${e.id} too short", pcm.size > SfxSynth.RATE / 100)
            assertTrue("${e.id} too long", pcm.size < SfxSynth.RATE * 3)
            val peak = pcm.maxOf { kotlin.math.abs(it.toInt()) }
            assertTrue("${e.id} silent", peak > 1000)
            assertTrue("${e.id} clipped", peak < 32767)
        }
        val wav = SfxSynth.wav(ShortArray(10))
        assertEquals(64, wav.size)
        assertEquals("RIFF", String(wav, 0, 4))
    }

    @Test
    fun idsAreUniqueAndSafeForPrefs() {
        val ids = SfxEvent.entries.map { it.id }
        assertEquals(ids.size, ids.toSet().size)
        assertTrue(ids.all { id -> id.all { it.isLetterOrDigit() || it == '_' } })
        val m = mapOf("catch" to "catch.mp3", "tap" to "tap.ogg")
        assertEquals(m, PrefsStore.decodeMap(PrefsStore.encodeMap(m)))
        assertEquals(emptyMap<String, String>(), PrefsStore.decodeMap(""))
    }

    @Test
    fun firstPacketIsNotAnEvent() {
        val running = PanelState(lastRxMs = 0).copy(live = LiveState(running = true))
        assertTrue(SfxDiff.events(PanelState(), running.copy(lastRxMs = 5)).isEmpty())
    }

    @Test
    fun combatAoeAndForeground() {
        val on = base.copy(live = LiveState(running = true, aoe = true, foreground = 2))
        assertEquals(
            listOf(SfxEvent.COMBAT_START, SfxEvent.AOE_ON, SfxEvent.FG_PAUSED),
            SfxDiff.events(base, on),
        )
        assertEquals(listOf(SfxEvent.COMBAT_STOP, SfxEvent.AOE_OFF), SfxDiff.events(on, base))
    }

    @Test
    fun cooldownReadyOnlyWhileRunning() {
        val notReady = base.copy(live = LiveState(running = true), cooldowns = listOf(Cooldown("1", false, 10, 80)))
        val ready = notReady.copy(cooldowns = listOf(Cooldown("1", true, 0, 80)))
        assertEquals(listOf(SfxEvent.COOLDOWN_READY), SfxDiff.events(notReady, ready))
        val idle = { s: PanelState -> s.copy(live = LiveState(running = false)) }
        assertTrue(SfxDiff.events(idle(notReady), idle(ready)).isEmpty())
    }

    @Test
    fun partyLowAndDead() {
        val a = base.copy(partyEnabled = true, party = listOf(PartySlot(80, 0), PartySlot(50, 0)))
        val b = a.copy(party = listOf(PartySlot(20, 0), PartySlot(0, 2)))
        assertEquals(listOf(SfxEvent.PARTY_LOW, SfxEvent.PARTY_DEAD), SfxDiff.events(a, b))
        // 已經低血量繼續掉不重複叫
        assertTrue(SfxDiff.events(b, b.copy(party = listOf(PartySlot(10, 0), PartySlot(0, 2)))).isEmpty())
    }

    @Test
    fun fishingGoalProfessionAndEsp() {
        val ctl = Control(known = true, fish = FishConfig(maxCatches = 10), profRunning = true, profDone = 19, profTotal = 20,
            gatherPending = true, conn = 1)
        val a = base.copy(fish = FishState(armed = true, catches = 9), control = ctl)
        val b = a.copy(
            fish = FishState(armed = false, catches = 10),
            control = ctl.copy(profRunning = false, profDone = 20, gatherPending = false, conn = 2),
        )
        assertEquals(
            listOf(SfxEvent.FISH_STOP, SfxEvent.FISH_GOAL, SfxEvent.PROF_DONE, SfxEvent.GATHER_DONE, SfxEvent.ESP_CONNECT),
            SfxDiff.events(a, b),
        )
        // 手動停掉節拍器（沒按完）不算完成
        val stopped = a.copy(control = ctl.copy(profRunning = false, profDone = 5))
        assertFalse(SfxEvent.PROF_DONE in SfxDiff.events(a, stopped))
    }

    @Test
    fun newBestNeedsAnEarlierFight() {
        val r = Report(atMs = 1, dps = 100.0, full = true)
        assertFalse(SfxDiff.isNewBest(emptyList(), r))
        assertTrue(SfxDiff.isNewBest(listOf(r.copy(dps = 90.0)), r))
        assertFalse(SfxDiff.isNewBest(listOf(r.copy(dps = 120.0)), r))
    }

    @Test
    fun defaultsAndOverrides() {
        val p = Prefs(pair = "123456")
        assertTrue(p.sfxEnabled(SfxEvent.CATCH))
        assertFalse(p.sfxEnabled(SfxEvent.COOLDOWN_READY))
        val q = p.copy(sfxOverrides = mapOf("catch" to false, "cd_ready" to true))
        assertFalse(q.sfxEnabled(SfxEvent.CATCH))
        assertTrue(q.sfxEnabled(SfxEvent.COOLDOWN_READY))
    }
}
