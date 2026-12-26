-- ESP32AssistBlocks 技能回報（v5.4）
-- 告訴主控台剛才按的技能放出來了沒；沒放出來時是什麼原因（太遠、沒面向、被擋住…）。
-- 畫在身分色塊下方第 6 排（y + 50），格式與身分色塊相同：[0x43 'C'][版本 1][長度][資料][CRC-8]
--   資料：成功次數(1) 最近成功的格(1) 再前一個(1) 失敗次數(1) 失敗的格(1) 原因(1) 正在讀條(1)
-- 格：1..10 是第一排 1~0，11..20 是第二排 S1~S0，0＝不是快捷欄上的技能。次數到 255 後從 0 重算。
-- 只回報事實，不施放技能、不改設定。原因代碼必須與主控台 cast_report.rs 同步。
local _, NS = ...

local CELLS, CELL_W, CELL_H = 56, 4, 8
local Y_OFFSET = 50
local SLOTS = 20
local TOGETHER = 0.15   -- 失敗事件與紅字相隔這麼近，算同一次

local REASONS = {
    [1] = { "ERR_OUT_OF_RANGE", "ERR_SPELL_OUT_OF_RANGE", "SPELL_FAILED_OUT_OF_RANGE", "ERR_BADATTACKPOS" },
    [2] = { "ERR_BADATTACKFACING", "SPELL_FAILED_UNIT_NOT_INFRONT" },
    [3] = { "SPELL_FAILED_LINE_OF_SIGHT", "SPELL_FAILED_VISION_OBSCURED" },
    [4] = { "SPELL_FAILED_MOVING" },
    [5] = { "ERR_GENERIC_NO_TARGET", "ERR_INVALID_ATTACK_TARGET", "SPELL_FAILED_BAD_TARGETS",
        "SPELL_FAILED_BAD_IMPLICIT_TARGETS", "SPELL_FAILED_TARGETS_DEAD" },
    [6] = { "ERR_OUT_OF_ENERGY", "ERR_OUT_OF_RAGE", "ERR_OUT_OF_MANA", "ERR_OUT_OF_FOCUS", "ERR_OUT_OF_RUNES",
        "ERR_OUT_OF_RUNIC_POWER", "ERR_OUT_OF_COMBO_POINTS", "ERR_OUT_OF_HOLY_POWER", "ERR_OUT_OF_CHI",
        "ERR_OUT_OF_SOUL_SHARDS", "ERR_OUT_OF_INSANITY", "ERR_OUT_OF_MAELSTROM", "ERR_OUT_OF_FURY",
        "ERR_OUT_OF_PAIN", "ERR_OUT_OF_ARCANE_CHARGES", "ERR_OUT_OF_ESSENCE", "SPELL_FAILED_NO_POWER" },
    [7] = { "SPELL_FAILED_STUNNED", "SPELL_FAILED_SILENCED", "SPELL_FAILED_PACIFIED", "SPELL_FAILED_FLEEING",
        "SPELL_FAILED_CONFUSED", "SPELL_FAILED_CHARMED", "SPELL_FAILED_ROOTED", "ERR_ATTACK_STUNNED",
        "ERR_ATTACK_FLEEING", "ERR_ATTACK_CONFUSED", "ERR_ATTACK_CHARMED", "ERR_ATTACK_PACIFIED" },
    [8] = { "SPELL_FAILED_NOT_BEHIND" },
    [9] = { "SPELL_FAILED_ONLY_STEALTHED" },
    [10] = { "SPELL_FAILED_TOO_CLOSE" },
    [11] = { "SPELL_FAILED_NOT_MOUNTED", "ERR_ATTACK_MOUNTED" },
}

local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

-- 遊戲文字 → 原因代碼；這個版本沒有的字串直接略過
local byText
local function reasonOf(msg)
    if type(msg) ~= "string" or isSecret(msg) then return nil end
    if not byText then
        byText = {}
        for code = 1, #REASONS do
            for _, name in ipairs(REASONS[code]) do
                local text = _G[name]
                if type(text) == "string" and text ~= "" and not byText[text] then byText[text] = code end
            end
        end
    end
    return byText[msg]
end
NS.CastReasonOf = reasonOf

local function spellName(id)
    if not (C_Spell and C_Spell.GetSpellName) then return nil end
    local ok, name = pcall(C_Spell.GetSpellName, id)
    if ok and not isSecret(name) and type(name) == "string" and name ~= "" then return name end
end

local function slotSpell(slot)
    if not (NS.ResolveActionSlot and GetActionInfo) then return nil end
    local okA, action = pcall(NS.ResolveActionSlot, slot)
    if not okA or type(action) ~= "number" then return nil end
    local ok, kind, id, sub = pcall(GetActionInfo, action)
    if not ok or isSecret(kind) or isSecret(id) then return nil end
    if kind == "macro" and sub ~= "spell" and GetMacroSpell and id then
        ok, id = pcall(GetMacroSpell, id)
        if not ok or isSecret(id) then return nil end
    elseif kind ~= "spell" and kind ~= "macro" then
        return nil
    end
    return type(id) == "number" and id or nil
end
NS.CastSlotSpell = slotSpell

-- 施放的技能在哪一格。天賦會把技能換成別的編號，編號對不上再比名稱
local function slotOf(spellID)
    if isSecret(spellID) or type(spellID) ~= "number" then return 0 end
    local name, byName = spellName(spellID), 0
    for slot = 1, SLOTS do
        local id = slotSpell(slot)
        if id == spellID then return slot end
        if id and name and byName == 0 and spellName(id) == name then byName = slot end
    end
    return byName
end
NS.CastSlotOf = slotOf

-- ============================================================ 畫色條
local strip, cells = nil, {}
local okN, ok1, ok2, failN, failSlot, reason, busy = 0, 0, 0, 0, 0, 0, 0
local pending = false

function NS.CastBuildCells(...)
    return NS.StripFrameToCells(0x43, { ... })
end

local function draw()
    pending = false
    if not (NS.PhysToUi and NS.StripFrameToCells and NS.IdentityStripCfg) then return end
    local c = NS.IdentityStripCfg()
    if c.enabled == false then
        if strip then strip:Hide() end
        return
    end
    if not strip then
        strip = CreateFrame("Frame", "EAB_CastStrip", UIParent)
        strip:SetFrameStrata("TOOLTIP")
        strip:EnableMouse(false)
        for i = 1, CELLS do cells[i] = strip:CreateTexture(nil, "OVERLAY") end
    end
    local physToUi = NS.PhysToUi
    local w, h = physToUi(CELLS * CELL_W, CELL_H)
    local ux, uy = physToUi(c.x, c.y + Y_OFFSET - CELL_H / 2)
    strip:SetSize(w, h)
    strip:ClearAllPoints()
    strip:SetPoint("TOPLEFT", UIParent, "TOPLEFT", ux, -uy)
    local cw, ch = physToUi(CELL_W, CELL_H)
    local data = NS.CastBuildCells(okN, ok1, ok2, failN, failSlot, reason, busy)
    for i = 1, CELLS do
        local cx = physToUi((i - 1) * CELL_W, 0)
        cells[i]:ClearAllPoints()
        cells[i]:SetPoint("TOPLEFT", strip, "TOPLEFT", cx, 0)
        cells[i]:SetSize(cw, ch)
        cells[i]:SetColorTexture(data[i][1] / 3, data[i][2] / 3, data[i][3] / 3, 1)
    end
    strip:Show()
end

-- 同一瞬間的幾件事（失敗事件與紅字）合成一次畫，主控台才不會讀到一半
local function redraw()
    if pending then return end
    if C_Timer and C_Timer.After then
        pending = true
        C_Timer.After(0, draw)
    else
        draw()
    end
end

-- ============================================================ 遊戲事件
local triedSlot, triedAt, redAt = 0, -9, -9

local function good(spellID)
    local slot = slotOf(spellID)
    if slot == 0 then return end   -- 觸發效果、坐騎、物品等不是按出來的
    okN, ok2, ok1 = (okN + 1) % 256, ok1, slot
    redraw()
end

local function casting(on, spellID)
    if busy ~= on then
        busy = on
        redraw()
    end
    if spellID then good(spellID) end
end
local function done() casting(0) end

local handlers = {
    UNIT_SPELLCAST_SUCCEEDED = function(_, _, spellID) good(spellID) end,
    -- 要讀條的技能，開始讀就算有放出來
    UNIT_SPELLCAST_START = function(_, _, spellID) casting(1, spellID) end,
    UNIT_SPELLCAST_CHANNEL_START = function(_, _, spellID) casting(1, spellID) end,
    UNIT_SPELLCAST_EMPOWER_START = function(_, _, spellID) casting(1, spellID) end,
    UNIT_SPELLCAST_STOP = done,
    UNIT_SPELLCAST_CHANNEL_STOP = done,
    UNIT_SPELLCAST_EMPOWER_STOP = done,
    UNIT_SPELLCAST_FAILED = function(_, _, spellID)
        triedSlot, triedAt = slotOf(spellID), GetTime()
        if triedAt - redAt < TOGETHER and failSlot == 0 then
            failSlot = triedSlot
            redraw()
        end
    end,
    UI_ERROR_MESSAGE = function(_, msg)
        local code = reasonOf(msg)
        if not code then return end   -- 「技能還沒準備好」這類不算
        redAt = GetTime()
        failN, reason = (failN + 1) % 256, code
        failSlot = (redAt - triedAt < TOGETHER) and triedSlot or 0
        redraw()
    end,
    PLAYER_ENTERING_WORLD = function() busy = 0; redraw() end,
    UI_SCALE_CHANGED = redraw,
    DISPLAY_SIZE_CHANGED = redraw,
}

NS.CastStripLayout = function() if strip then redraw() end end

local ev = CreateFrame("Frame")
for name in pairs(handlers) do
    if name:find("^UNIT_") then
        pcall(ev.RegisterUnitEvent, ev, name, "player")
    else
        pcall(ev.RegisterEvent, ev, name)
    end
end
ev:SetScript("OnEvent", function(_, event, ...)
    local h = handlers[event]
    if h then pcall(h, ...) end
end)
