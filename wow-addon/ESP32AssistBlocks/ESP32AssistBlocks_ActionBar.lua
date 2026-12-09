-- ESP32AssistBlocks_ActionBar.lua
-- 快捷欄 1~0 純色紅綠燈信號條模組（方案 B：固定於左上角第二排 Y=194）
-- 每個欄位使用純黑底 (0,0,0)；當「有放技能 ＋ 冷卻完成(可忽略GCD) ＋ 能量足夠 ＋ 射程內」時亮起純亮綠 (0,255,0)。
-- 完整支援魔獸 12.x (Midnight 120105) issecretvalue 戰鬥數值安全保護。

local _, NS = ...

-- 預設共用幾何設定（1920x1080 實測不重疊安全區：位於 Details 下方、舊 WA 與聊天室上方）
local DEFAULT_BAR_CFG = {
    enabled = true,
    startX = 24,
    stepX = 28,
    y = 194,
    size = 20,
    ignoreGcd = true,
    row2Enabled = false,
    row2OffsetY = 26,
    tacticalMode = "auto",
    tacticalHpMult = 2.5,
}

-- 對應鍵盤按鍵名稱（第一排 1..10 -> 1..9, 0；第二排戰術格 11..20 -> S1..S9, S0）
local ROW1_SLOTS = 10
local TOTAL_SLOTS = 20
local SLOT_KEY_LABELS = {
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "0",
    "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8", "S9", "S0",
}

-- 連暈起手技清單（施放後啟動 stunGapSec 防秒疊計時鎖，避免腎擊覆蓋偷襲剩餘昏迷）
local STUN_OPENER_SPELLS = {
    [1833] = true, -- 盜賊：偷襲（4 秒昏迷）
}

local slotFrames = {}
local abMoveMode = false
local abPanelRefs = {}

-- 無冷卻 DoT 與盜賊維持技施放後的防連發保護秒數（保留 2~4 秒補招空間）
-- 透過玩家自身 UNIT_SPELLCAST_SUCCEEDED 事件計時，完全相容魔獸 12.x 秘密值限制
local DOT_RECAST_LOCK_SEC = {
    [589]    = 12, -- 牧師：暗言術：痛（持續 16 秒）
    [34914]  = 16, -- 牧師：吸血之觸（持續 21 秒）
    [204197] = 15, -- 牧師（戒律）：淨化邪惡（持續 20 秒）
    [172]    = 10, -- 術士：腐蝕術（持續 14 秒）
    [980]    = 13, -- 術士：痛楚（持續 18 秒）
    [348]    = 13, -- 術士：獻祭（持續 18 秒）
    [8921]   = 12, -- 德魯伊：月火術（持續 16 秒）
    [164812] = 12, -- 德魯伊：月火術（減益 ID）
    [93402]  = 10, -- 德魯伊：日炎術
    [164815] = 10, -- 德魯伊：日炎術（減益 ID）
    -- 盜賊（Rogue）維持型／流血技能內建防連發
    [13877]  = 10, -- 盜賊（暴徒）：劍刃亂舞（持續 12 秒）
    [1943]   = 16, -- 盜賊（刺殺）：割裂（流血終結技）
    [703]    = 12, -- 盜賊（刺殺）：鎖喉（流血集星技）
    [315508] = 25, -- 盜賊（暴徒）：命運之骰（維持型增益）
    [121411] = 10, -- 盜賊（刺殺）：猩紅風暴（群體流血）
}
local dotLockUntil = {}
local lastSpellCastAt = {}
local lastStunCastAt = 0
local slotGlowingSpells = {}
local dotEventFrame = nil

-- 監聽玩家施法成功、切換目標、脫戰與技能高亮事件，管理防連發保護與觸發高亮狀態
local function ensureDotEventFrame()
    if dotEventFrame then return end
    dotEventFrame = CreateFrame("Frame")
    dotEventFrame:RegisterEvent("UNIT_SPELLCAST_SUCCEEDED")
    dotEventFrame:RegisterEvent("PLAYER_TARGET_CHANGED")
    dotEventFrame:RegisterEvent("PLAYER_REGEN_ENABLED")
    dotEventFrame:RegisterEvent("SPELL_ACTIVATION_OVERLAY_GLOW_SHOW")
    dotEventFrame:RegisterEvent("SPELL_ACTIVATION_OVERLAY_GLOW_HIDE")
    dotEventFrame:RegisterEvent("PLAYER_SPECIALIZATION_CHANGED")
    dotEventFrame:RegisterEvent("ACTIVE_TALENT_GROUP_CHANGED")
    dotEventFrame:RegisterEvent("PLAYER_ENTERING_WORLD")
    dotEventFrame:SetScript("OnEvent", function(_, event, arg1, _, arg3)
        local isSecret = NS.IsSecret
        if event == "PLAYER_SPECIALIZATION_CHANGED" or event == "ACTIVE_TALENT_GROUP_CHANGED"
            or event == "PLAYER_ENTERING_WORLD" then
            -- 切換專精：改用該專精的單鍵規則
            if NS.InvalidateSlotRules then NS.InvalidateSlotRules() end
            if NS.ApplyActionBarGeometry then pcall(NS.ApplyActionBarGeometry) end
            return
        end
        if event == "PLAYER_TARGET_CHANGED" or event == "PLAYER_REGEN_ENABLED" then
            dotLockUntil = {}
            lastSpellCastAt = {}
            lastStunCastAt = 0
            return
        end
        if event == "SPELL_ACTIVATION_OVERLAY_GLOW_SHOW" then
            if isSecret and isSecret(arg1) then return end
            if type(arg1) == "number" then slotGlowingSpells[arg1] = true end
            return
        end
        if event == "SPELL_ACTIVATION_OVERLAY_GLOW_HIDE" then
            if isSecret and isSecret(arg1) then return end
            if type(arg1) == "number" then slotGlowingSpells[arg1] = nil end
            return
        end
        if event == "UNIT_SPELLCAST_SUCCEEDED" then
            local unit, castSpellID = arg1, arg3
            if isSecret and (isSecret(unit) or isSecret(castSpellID)) then return end
            if unit ~= "player" or type(castSpellID) ~= "number" then return end
            local now = GetTime()
            lastSpellCastAt[castSpellID] = now
            if STUN_OPENER_SPELLS[castSpellID] then
                lastStunCastAt = now
            end
            local lockSec = DOT_RECAST_LOCK_SEC[castSpellID]
            if lockSec and lockSec > 0 then
                dotLockUntil[castSpellID] = now + lockSec
            end
        end
    end)
end

-- 取得帳號共用快捷欄設定，若缺少則補齊預設值
local getBarConfig

-- 將邏輯槽位（1..10 第一排、11..16 第二排 S1..S6）轉成 WoW 實際 Action Slot ID
-- 第二排優先讀取 DominosActionButton13..18（與本機 Dominos 動作列對齊），無 Dominos 時回退暴雪左下動作列 61..66
local function resolveActionSlot(slotIdx)
    if slotIdx <= ROW1_SLOTS then
        return slotIdx
    end
    local r2 = slotIdx - ROW1_SLOTS
    local domBtn = _G["DominosActionButton" .. (12 + r2)]
    if domBtn then
        if domBtn.GetAttribute then
            local okA, act = pcall(domBtn.GetAttribute, domBtn, "action")
            if okA and type(act) == "number" and act > 0 then
                return act
            end
        end
        if type(domBtn.action) == "number" and domBtn.action > 0 then
            return domBtn.action
        end
        return 12 + r2
    end
    local blizzBtn = _G["MultiBarBottomLeftButton" .. r2]
    if blizzBtn then
        if blizzBtn.GetAttribute then
            local okA, act = pcall(blizzBtn.GetAttribute, blizzBtn, "action")
            if okA and type(act) == "number" and act > 0 then
                return act
            end
        end
        if type(blizzBtn.action) == "number" and blizzBtn.action > 0 then
            return blizzBtn.action
        end
    end
    return 60 + r2
end
NS.ResolveActionSlot = resolveActionSlot

-- 快捷欄 1~0（與啟用時的第二排 S1~S6）燈號佔用範圍（實體像素）
function NS.ListActionBarRects()
    local out = {}
    local ab = getBarConfig and getBarConfig()
    if not ab or not ab.enabled then return out end
    local sz = math.max(10, math.min(64, tonumber(ab.size) or 20))
    local startX = tonumber(ab.startX) or 24
    local stepX = tonumber(ab.stepX) or 28
    local barY = tonumber(ab.y) or 194
    for i = 0, ROW1_SLOTS - 1 do
        local cx = startX + i * stepX
        out[#out + 1] = { name = "快捷欄燈號 " .. ((i + 1) % 10), x = cx - sz / 2, y = barY - sz / 2, w = sz, h = sz }
    end
    if ab.row2Enabled then
        local row2Y = barY + (tonumber(ab.row2OffsetY) or 26)
        for i = 1, TOTAL_SLOTS - ROW1_SLOTS do
            local cx = startX + (i - 1) * stepX
            local lbl = SLOT_KEY_LABELS[ROW1_SLOTS + i] or ("S" .. i)
            out[#out + 1] = { name = "第二排戰術燈號 " .. lbl, x = cx - sz / 2, y = row2Y - sz / 2, w = sz, h = sz }
        end
    end
    return out
end

function getBarConfig()
    local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
    if type(db.actionBar) ~= "table" then
        db.actionBar = {}
    end
    local ab = db.actionBar
    if ab.enabled == nil then ab.enabled = DEFAULT_BAR_CFG.enabled end
    ab.startX = tonumber(ab.startX) or DEFAULT_BAR_CFG.startX
    ab.stepX = tonumber(ab.stepX) or DEFAULT_BAR_CFG.stepX
    ab.y = tonumber(ab.y) or DEFAULT_BAR_CFG.y
    ab.size = tonumber(ab.size) or DEFAULT_BAR_CFG.size
    if ab.ignoreGcd == nil then ab.ignoreGcd = DEFAULT_BAR_CFG.ignoreGcd end
    if ab.row2Enabled == nil then ab.row2Enabled = DEFAULT_BAR_CFG.row2Enabled end
    ab.row2OffsetY = tonumber(ab.row2OffsetY) or DEFAULT_BAR_CFG.row2OffsetY
    if ab.tacticalMode ~= "auto" and ab.tacticalMode ~= "dps" and ab.tacticalMode ~= "control" then
        ab.tacticalMode = DEFAULT_BAR_CFG.tacticalMode
    end
    ab.tacticalHpMult = tonumber(ab.tacticalHpMult) or DEFAULT_BAR_CFG.tacticalHpMult
    return ab
end

-- ===== 第二階段：全職業單鍵條件（依專精分開儲存，讀不到的數值可選「不亮燈」或「忽略」） =====

local MANA_PT = 0
-- 各資源中文名稱（遊戲內有本地化字串時優先使用 _G[token]）
local POWER_NAMES = {
    [0] = "法力", [1] = "怒氣", [2] = "集中值", [3] = "能量", [4] = "連擊點", [5] = "符文",
    [6] = "符能", [7] = "靈魂碎片", [8] = "星能", [9] = "聖能", [11] = "漩渦", [12] = "真氣",
    [13] = "瘋狂", [16] = "秘法充能", [17] = "魔怒", [19] = "精華",
}
-- 次要資源：依職業，部分職業只有特定專精才有（踏風真氣、秘法充能）
local SECONDARY_BY_CLASS = { ROGUE = 4, DRUID = 4, PALADIN = 9, WARLOCK = 7, EVOKER = 19, DEATHKNIGHT = 5 }
local SECONDARY_BY_SPEC = { [269] = 12, [62] = 16 }

local cachedSpecID = nil
local ruleCache = {}

local function invalidateRuleCache()
    cachedSpecID = nil
    ruleCache = {}
end
NS.InvalidateSlotRules = invalidateRuleCache

local function currentSpecID()
    if cachedSpecID then return cachedSpecID end
    local id = 0
    if GetSpecialization and GetSpecializationInfo then
        local okIdx, idx = pcall(GetSpecialization)
        if okIdx and type(idx) == "number" then
            local okInfo, sid = pcall(GetSpecializationInfo, idx)
            if okInfo and type(sid) == "number" then id = sid end
        end
    end
    cachedSpecID = id
    return id
end

local function playerClassFile()
    if not UnitClass then return nil end
    local _, cls = UnitClass("player")
    return cls
end

local function powerName(pt, token)
    if token and type(_G[token]) == "string" and _G[token] ~= "" then
        return _G[token]
    end
    return POWER_NAMES[pt] or ("資源" .. tostring(pt))
end

-- 主資源（德魯伊會隨型態改變，所以每次即時讀）
local function primaryPower()
    if not UnitPowerType then return MANA_PT, nil end
    local ok, pt, token = pcall(UnitPowerType, "player")
    if not ok or type(pt) ~= "number" or (NS.IsSecret and NS.IsSecret(pt)) then
        return MANA_PT, nil
    end
    return pt, token
end

local function secondaryPower()
    local sid = currentSpecID()
    if SECONDARY_BY_SPEC[sid] then return SECONDARY_BY_SPEC[sid] end
    return SECONDARY_BY_CLASS[playerClassFile() or ""]
end

-- 讀資源：回傳數字；讀不到（秘密值／錯誤）回傳 nil。法力一律換算成百分比。
local function readPower(pt)
    if pt == nil or not UnitPower then return nil end
    local isSecret = NS.IsSecret
    local ok, cur = pcall(UnitPower, "player", pt)
    if not ok or cur == nil or (isSecret and isSecret(cur)) or type(cur) ~= "number" then
        return nil
    end
    if pt == MANA_PT then
        local okMax, mx = pcall(UnitPowerMax, "player", pt)
        if not okMax or mx == nil or (isSecret and isSecret(mx)) or type(mx) ~= "number" or mx <= 0 then
            return nil
        end
        return math.floor(cur * 100 / mx + 0.5)
    end
    return cur
end

local function clampInt(v, lo, hi, def)
    v = tonumber(v)
    if not v then return def end
    v = math.floor(v)
    if v < lo then return lo end
    if v > hi then return hi end
    return v
end

local VALID_TARGET_MODES = {
    any = true,
    control = true,
    boss = true,
    pvp = true,
    group_ot = true,
    self_lowhp = true,
    self_cc = true,
    self_dispel_magic = true,
    self_dispel_poison = true,
    self_dispel_disease = true,
    self_dispel_curse = true,
    self_dispel_pd = true,
    self_dispel_pc = true,
    self_dispel_pdc = true,
    multi_cc_focus = true,
    multi_cc_auto = true,
}

local DEFAULT_RULE = {
    enabled = true, checkUsable = true, checkRange = true, checkCooldown = true,
    gcdMode = "global", combatOnly = false, requireTarget = false, dotLockSec = -1,
    pwrMin = 0, pwrMax = 0, secMin = 0, secMax = 0, minCharges = 0,
    tgtHpBelow = 0, tgtHpAbove = 0, selfHpBelow = 0, buffId = 0, buffMode = "has", buffStacks = 0,
    requireGlow = false, stealthOnly = false, noMove = false, unknownPolicy = "block",
    targetMode = "any", stunGapSec = 0,
    isCustom = false, source = "default",
}

-- 把儲存的規則轉成完整規則（舊版 minCombo／minEnergy 自動對應到次要／主資源）
local function normalizeRule(saved, source)
    if type(saved) ~= "table" then
        return DEFAULT_RULE
    end
    local secMin = saved.secMin
    if secMin == nil then secMin = saved.minCombo end
    local pwrMin = saved.pwrMin
    if pwrMin == nil then pwrMin = saved.minEnergy end
    local tm = (type(saved.targetMode) == "string" and VALID_TARGET_MODES[saved.targetMode]) and saved.targetMode or "any"
    local stunGap = tonumber(saved.stunGapSec) or 0
    if stunGap < 0 then stunGap = 0 end
    if stunGap > 10 then stunGap = 10 end
    return {
        enabled = (saved.enabled ~= false),
        checkUsable = (saved.checkUsable ~= false),
        checkRange = (saved.checkRange ~= false),
        checkCooldown = (saved.checkCooldown ~= false),
        gcdMode = (saved.gcdMode == "ignore" or saved.gcdMode == "strict") and saved.gcdMode or "global",
        combatOnly = (saved.combatOnly == true),
        requireTarget = (saved.requireTarget == true),
        dotLockSec = tonumber(saved.dotLockSec) or -1,
        pwrMin = clampInt(pwrMin, 0, 1000, 0),
        pwrMax = clampInt(saved.pwrMax, 0, 1000, 0),
        secMin = clampInt(secMin, 0, 10, 0),
        secMax = clampInt(saved.secMax, 0, 10, 0),
        minCharges = clampInt(saved.minCharges, 0, 10, 0),
        tgtHpBelow = clampInt(saved.tgtHpBelow, 0, 100, 0),
        tgtHpAbove = clampInt(saved.tgtHpAbove, 0, 100, 0),
        selfHpBelow = clampInt(saved.selfHpBelow, 0, 95, 0),
        buffId = clampInt(saved.buffId, 0, 99999999, 0),
        buffMode = (saved.buffMode == "missing") and "missing" or "has",
        buffStacks = clampInt(saved.buffStacks, 0, 99, 0),
        requireGlow = (saved.requireGlow == true),
        stealthOnly = (saved.stealthOnly == true),
        noMove = (saved.noMove == true),
        unknownPolicy = (saved.unknownPolicy == "ignore") and "ignore" or "block",
        targetMode = tm,
        stunGapSec = stunGap,
        isCustom = true,
        source = source or "spec",
    }
end

-- 取得儲存的規則：目前專精 → 舊版全帳號共用規則 → 預設。specRules[專精][格] = false 代表「此專精明確用預設」
local function savedRuleFor(ab, slot)
    local sid = currentSpecID()
    local bySpec = (type(ab.specRules) == "table") and ab.specRules[sid] or nil
    if type(bySpec) == "table" then
        local r = bySpec[slot]
        if r == false then return nil, "default" end
        if type(r) == "table" then return r, "spec" end
    end
    local legacy = (type(ab.slotRules) == "table") and ab.slotRules[slot] or nil
    if type(legacy) == "table" then return legacy, "legacy" end
    return nil, "default"
end

-- 取得單一格子的規則（有快取；儲存、還原或切換專精時清除）
local function getSlotRule(ab, slot)
    local sid = currentSpecID()
    local cached = ruleCache[slot]
    if cached and cached.sid == sid then return cached.rule end
    local saved, source = savedRuleFor(ab, slot)
    local rule = normalizeRule(saved, source)
    ruleCache[slot] = { sid = sid, rule = rule }
    return rule
end

local function writeSlotRule(ab, slot, value)
    local sid = currentSpecID()
    if type(ab.specRules) ~= "table" then ab.specRules = {} end
    if type(ab.specRules[sid]) ~= "table" then ab.specRules[sid] = {} end
    ab.specRules[sid][slot] = value
    invalidateRuleCache()
end

-- 安全判斷玩家是否處於潛行或敏銳「暗影之舞 (185422)」期間；讀不到回傳 nil
local function readStealth()
    local isSecret = NS.IsSecret
    local unknown = false
    if IsStealthed then
        local ok, st = pcall(IsStealthed)
        if ok and st ~= nil then
            if isSecret and isSecret(st) then
                unknown = true
            elseif st == true then
                return true
            end
        end
    end
    if C_UnitAuras and C_UnitAuras.GetPlayerAuraBySpellID then
        local ok, aura = pcall(C_UnitAuras.GetPlayerAuraBySpellID, 185422)
        if ok and aura ~= nil then
            if isSecret and isSecret(aura) then return nil end
            return true
        end
    end
    if unknown then return nil end
    return false
end

-- 觸發高亮：事件記錄或 IsSpellOverlayed；讀不到回傳 nil
local function readGlow(spellID)
    if not spellID then return false end
    local isSecret = NS.IsSecret
    if isSecret and isSecret(spellID) then return nil end
    if slotGlowingSpells[spellID] then return true end
    if C_SpellActivationOverlay and C_SpellActivationOverlay.IsSpellOverlayed then
        local ok, glowing = pcall(C_SpellActivationOverlay.IsSpellOverlayed, spellID)
        if ok and glowing ~= nil then
            if isSecret and isSecret(glowing) then return nil end
            return glowing == true
        end
    end
    return false
end

-- 充能層數：沒有充能機制的技能回傳 -1；讀不到回傳 nil
local function readCharges(spellID)
    if not spellID then return -1 end
    local isSecret = NS.IsSecret
    if isSecret and isSecret(spellID) then return nil end
    if not (C_Spell and C_Spell.GetSpellCharges) then return nil end
    local ok, info = pcall(C_Spell.GetSpellCharges, spellID)
    if not ok then return nil end
    if info == nil then return -1 end
    if isSecret and (isSecret(info) or isSecret(info.currentCharges)) then return nil end
    return tonumber(info.currentCharges)
end

-- 目標血量百分比：沒有目標回傳 -1；讀不到回傳 nil
local function readTargetHpPct()
    if not UnitExists or not UnitExists("target") then return -1 end
    local isSecret = NS.IsSecret
    local okHp, hp = pcall(UnitHealth, "target")
    local okMx, mx = pcall(UnitHealthMax, "target")
    if okHp and okMx and type(hp) == "number" and type(mx) == "number"
        and not (isSecret and (isSecret(hp) or isSecret(mx))) and mx > 0 then
        return math.floor(hp * 100 / mx + 0.5)
    end
    if UnitHealthPercent and CurveConstants and CurveConstants.ScaleTo100 then
        local ok, pct = pcall(UnitHealthPercent, "target", false, CurveConstants.ScaleTo100)
        if ok and type(pct) == "number" and not (isSecret and isSecret(pct)) then
            return math.floor(pct + 0.5)
        end
    end
    return nil
end

-- 自身增益層數：沒有這個增益回傳 0；讀不到回傳 nil
local function readBuffStacks(buffId)
    if not buffId or buffId <= 0 then return 0 end
    if not (C_UnitAuras and C_UnitAuras.GetPlayerAuraBySpellID) then return nil end
    local isSecret = NS.IsSecret
    local ok, aura = pcall(C_UnitAuras.GetPlayerAuraBySpellID, buffId)
    if not ok then return nil end
    if aura == nil then return 0 end
    if isSecret and isSecret(aura) then return nil end
    local n = aura.applications
    if n == nil then return 1 end
    if isSecret and isSecret(n) then return nil end
    n = tonumber(n) or 1
    return (n < 1) and 1 or n
end

-- 移動中能不能放這格：沒在移動、或這個技能正在發光（觸發成瞬發）就可以；讀不到移動狀態時不擋
local function readCanCastWhileMoving(spellID)
    local isSecret = NS.IsSecret
    local moving = false
    if GetUnitSpeed then
        local ok, speed = pcall(GetUnitSpeed, "player")
        if ok and type(speed) == "number" and not (isSecret and isSecret(speed)) then
            moving = speed > 0
        else
            return true
        end
    elseif IsPlayerMoving then
        local ok, mv = pcall(IsPlayerMoving)
        if ok and not (isSecret and isSecret(mv)) then moving = (mv == true) else return true end
    end
    if not moving then return true end
    return readGlow(spellID) == true
end

local function inRange(v, lo, hi)
    return (lo <= 0 or v >= lo) and (hi <= 0 or v <= hi)
end

-- 安全檢查玩家自身是否帶有指定類型的可驅散負面效果（Magic / Poison / Disease / Curse）
local DISPEL_MODE_TYPES = {
    self_dispel_magic = { Magic = true },
    self_dispel_poison = { Poison = true },
    self_dispel_disease = { Disease = true },
    self_dispel_curse = { Curse = true },
    self_dispel_pd = { Poison = true, Disease = true },
    self_dispel_pc = { Poison = true, Curse = true },
    self_dispel_pdc = { Poison = true, Disease = true, Curse = true },
}

local function playerHasDispellableDebuff(mode)
    local allow = DISPEL_MODE_TYPES[mode]
    if not allow then return false end
    if UnitIsDeadOrGhost and UnitIsDeadOrGhost("player") then return false end
    if not (C_UnitAuras and C_UnitAuras.GetAuraDataByIndex) then return false end
    local isSecret = NS.IsSecret
    for i = 1, 40 do
        local ok, aura = pcall(C_UnitAuras.GetAuraDataByIndex, "player", i, "HARMFUL")
        if not ok or not aura then break end
        local dname = aura.dispelName
        if dname ~= nil and not (isSecret and isSecret(dname)) and allow[dname] then
            return true
        end
    end
    return false
end

-- 安全檢查玩家是否處於失控／暈眩／恐懼／定身狀態
local CC_LOC_TYPES = {
    STUN = true,
    STUN_MECHANIC = true,
    FEAR = true,
    FEAR_MECHANIC = true,
    CHARM = true,
    CONFUSE = true,
    POSSESS = true,
    ROOT = true,
    DISORIENT = true,
}

local function playerIsLossOfControl()
    if UnitIsDeadOrGhost and UnitIsDeadOrGhost("player") then return false end
    local isSecret = NS.IsSecret
    if HasFullControl then
        local ok, ctrl = pcall(HasFullControl)
        if ok and not (isSecret and isSecret(ctrl)) and ctrl == false then
            return true
        end
    end
    if C_LossOfControl and C_LossOfControl.GetActiveLossOfControlDataCount and C_LossOfControl.GetActiveLossOfControlData then
        local okN, cnt = pcall(C_LossOfControl.GetActiveLossOfControlDataCount)
        if okN and type(cnt) == "number" and cnt > 0 then
            for i = 1, math.min(cnt, 10) do
                local okD, data = pcall(C_LossOfControl.GetActiveLossOfControlData, i)
                if okD and type(data) == "table" then
                    local lt = data.locType
                    if type(lt) == "string" and not (isSecret and isSecret(lt)) and CC_LOC_TYPES[lt] then
                        return true
                    end
                end
            end
        end
    end
    return false
end

-- 安全檢查玩家血量是否低於門檻（預設 45%，戰鬥中觸發）
local function playerIsLowHp(threshold)
    if UnitIsDeadOrGhost and UnitIsDeadOrGhost("player") then return false end
    if UnitAffectingCombat and UnitAffectingCombat("player") ~= true then return false end
    local pctLimit = (type(threshold) == "number" and threshold > 0) and threshold or 45
    local isSecret = NS.IsSecret
    local ok, low = pcall(function()
        local hp, mx = UnitHealth("player"), UnitHealthMax("player")
        if isSecret and (isSecret(hp) or isSecret(mx)) then return false end
        return type(hp) == "number" and type(mx) == "number" and mx > 0 and ((hp * 100 / mx) <= pctLimit)
    end)
    return ok and low == true
end

-- 計算目前交戰中的存活敵人數（供 multi_cc 判斷是否 >= 2 隻怪）
local function countEngagedEnemiesSafe()
    if NS.CountEngagedEnemies then
        local ok, n = pcall(NS.CountEngagedEnemies)
        if ok and type(n) == "number" then return n end
    end
    local count = 0
    local isSecret = NS.IsSecret
    if C_NamePlate and C_NamePlate.GetNamePlates then
        local okP, plates = pcall(C_NamePlate.GetNamePlates)
        if okP and type(plates) == "table" then
            for _, plate in ipairs(plates) do
                local unit = plate and plate.namePlateUnitToken
                if unit and UnitExists and UnitExists(unit) and not (UnitIsDead and UnitIsDead(unit))
                    and (not UnitCanAttack or UnitCanAttack("player", unit)) then
                    local engaged = false
                    if UnitThreatSituation then
                        local okT, th = pcall(UnitThreatSituation, "player", unit)
                        if okT and th ~= nil and not (isSecret and isSecret(th)) then
                            engaged = true
                        end
                    end
                    if not engaged and UnitAffectingCombat then
                        local okC, c = pcall(UnitAffectingCombat, unit)
                        if okC and not (isSecret and isSecret(c)) and c == true then
                            engaged = true
                        end
                    end
                    if engaged then count = count + 1 end
                end
            end
        end
    end
    return count
end

-- 判斷指定單位是否為人型生物（魅惑僅對人型有效；若 12.x 讀不到則保守回傳 true）
local function isHumanoidOrUnknown(unit)
    if not UnitCreatureType then return true end
    local ok, ctype = pcall(UnitCreatureType, unit)
    if not ok or ctype == nil then return true end
    if NS.IsSecret and NS.IsSecret(ctype) then return true end
    if type(ctype) ~= "string" then return true end
    return (ctype == "Humanoid" or ctype == "人型生物")
end

-- 多怪副目標控場判斷（如術士魅魔魅惑）：1 隻怪不觸發，2 隻以上依模式觸發
local function readMultiCcMatch(mode)
    if UnitAffectingCombat and UnitAffectingCombat("player") ~= true then return false end
    if countEngagedEnemiesSafe() < 2 then return false end

    local focusValid = false
    if UnitExists and UnitExists("focus") and not (UnitIsDead and UnitIsDead("focus"))
        and (not UnitCanAttack or UnitCanAttack("player", "focus")) then
        local sameAsTarget = false
        if UnitIsUnit and UnitExists("target") then
            local okU, eq = pcall(UnitIsUnit, "focus", "target")
            if okU and not (NS.IsSecret and NS.IsSecret(eq)) and eq == true then
                sameAsTarget = true
            end
        end
        if not sameAsTarget and isHumanoidOrUnknown("focus") then
            focusValid = true
        end
    end

    if mode == "multi_cc_focus" then
        return focusValid
    end

    -- multi_cc_auto（做法 B / A+B 二合一）：有合法專注目標直接放行；否則檢查交戰中是否有其他非主目標人型敵人
    if focusValid then return true end
    if C_NamePlate and C_NamePlate.GetNamePlates then
        local okP, plates = pcall(C_NamePlate.GetNamePlates)
        if okP and type(plates) == "table" then
            for _, plate in ipairs(plates) do
                local unit = plate and plate.namePlateUnitToken
                if unit and UnitExists and UnitExists(unit) and not (UnitIsDead and UnitIsDead(unit))
                    and (not UnitCanAttack or UnitCanAttack("player", unit)) then
                    local isMain = false
                    if UnitIsUnit and UnitExists("target") then
                        local okU, eq = pcall(UnitIsUnit, unit, "target")
                        if okU and not (NS.IsSecret and NS.IsSecret(eq)) and eq == true then
                            isMain = true
                        end
                    end
                    if not isMain and isHumanoidOrUnknown(unit) then
                        return true
                    end
                end
            end
        end
    end
    return false
end

-- 全職業通用目標／自身情境推斷（敵對玩家／野外精英高血量怪／副本王／組隊 OT／緊急自補／解暈／驅散／多怪控場）
-- 全程以 pcall + NS.IsSecret 保護，完全相容魔獸 12.x 秘密值限制
local function readTargetModeMatch(targetMode, rule)
    if not targetMode or targetMode == "any" then
        return true
    end
    -- 自身緊急生存／解控／驅散：不依賴敵對目標即可判斷
    if targetMode == "self_lowhp" then
        return playerIsLowHp(rule and rule.selfHpBelow or 45)
    end
    if targetMode == "self_cc" then
        return playerIsLossOfControl()
    end
    if DISPEL_MODE_TYPES[targetMode] then
        return playerHasDispellableDebuff(targetMode)
    end
    if targetMode == "multi_cc_focus" or targetMode == "multi_cc_auto" then
        return readMultiCcMatch(targetMode)
    end
    if not UnitExists or not UnitExists("target") then
        return false
    end
    if UnitIsDead and UnitIsDead("target") then
        return false
    end
    if UnitCanAttack and not UnitCanAttack("player", "target") then
        return false
    end

    local ab = getBarConfig()
    local override = ab.tacticalMode or "auto"
    local isSecret = NS.IsSecret

    local inGroup = (IsInGroup and IsInGroup() == true) or (IsInRaid and IsInRaid() == true) or false
    local inInstance = false
    if IsInInstance then
        local okI, inst = pcall(IsInInstance)
        if okI and inst == true then inInstance = true end
    end

    if targetMode == "group_ot" then
        -- 單人刷怪絕不觸發消仇恨（避免消失導致脫戰重置怪血）
        if not inGroup then return false end
        if not UnitThreatSituation then return false end
        local okT, threat = pcall(UnitThreatSituation, "player", "target")
        if not okT or threat == nil or (isSecret and isSecret(threat)) then
            return false
        end
        return threat >= 2
    end

    local isPlayer = false
    if UnitIsPlayer then
        local okP, pl = pcall(UnitIsPlayer, "target")
        if okP and pl == true then isPlayer = true end
    end
    if targetMode == "pvp" then
        return isPlayer
    end

    local cls = nil
    if UnitClassification then
        local okC, c = pcall(UnitClassification, "target")
        if okC and type(c) == "string" then cls = c end
    end
    local lvl = 0
    if UnitLevel then
        local okL, l = pcall(UnitLevel, "target")
        if okL and type(l) == "number" then lvl = l end
    end

    local isBoss = (cls == "worldboss") or (lvl == -1)
    if not isBoss and inInstance and cls == "elite" then
        -- 副本內高血量王判定（若 12.x 加密血量則保守回退 false）
        local okB, big = pcall(function()
            local th, ph = UnitHealthMax("target"), UnitHealthMax("player")
            if isSecret and (isSecret(th) or isSecret(ph)) then return false end
            return type(th) == "number" and type(ph) == "number" and ph > 0 and th >= ph * 8
        end)
        if okB and big then isBoss = true end
    end

    if targetMode == "boss" then
        return isBoss
    end

    if targetMode == "control" then
        if override == "dps" then return false end
        if override == "control" then return true end
        -- 自動判斷：敵對玩家一律進控場；副本內預設不自動控場（避免無效浪費）；野外精英或高血量怪自動進控場
        if isPlayer then return true end
        if inInstance or isBoss then return false end
        if cls == "elite" or cls == "rareelite" then return true end
        local mult = tonumber(ab.tacticalHpMult) or 2.5
        local okH, highHp = pcall(function()
            local th, ph = UnitHealthMax("target"), UnitHealthMax("player")
            if isSecret and (isSecret(th) or isSecret(ph)) then return false end
            return type(th) == "number" and type(ph) == "number" and ph > 0 and th >= ph * mult
        end)
        return okH and highHp == true
    end

    return false
end

local function readStunGapReady(stunGapSec)
    if not stunGapSec or stunGapSec <= 0 then return true end
    if lastStunCastAt <= 0 then return true end
    return (GetTime() - lastStunCastAt) >= stunGapSec
end

function NS.SetTacticalMode(mode)
    local ab = getBarConfig()
    if mode ~= "auto" and mode ~= "dps" and mode ~= "control" then
        return false
    end
    ab.tacticalMode = mode
    return true
end

-- 進階條件清單：active＝這格有沒有設定；read＝讀數值（nil＝讀不到）；test＝數值是否符合
local CONDITIONS = {
    {
        key = "pwr",
        active = function(r) return r.pwrMin > 0 or r.pwrMax > 0 end,
        read = function() return readPower((primaryPower())) end,
        test = function(r, v) return inRange(v, r.pwrMin, r.pwrMax) end,
    },
    {
        key = "sec",
        active = function(r) return r.secMin > 0 or r.secMax > 0 end,
        read = function()
            local pt = secondaryPower()
            if pt == nil then return -1 end
            return readPower(pt)
        end,
        test = function(r, v) return v >= 0 and inRange(v, r.secMin, r.secMax) end,
    },
    {
        key = "charges",
        active = function(r) return r.minCharges > 0 end,
        read = function(_, spellID) return readCharges(spellID) end,
        test = function(r, v) return v >= r.minCharges end,
    },
    {
        key = "tgthp",
        active = function(r) return r.tgtHpBelow > 0 or r.tgtHpAbove > 0 end,
        read = function() return readTargetHpPct() end,
        test = function(r, v) return v >= 0 and inRange(v, r.tgtHpAbove, r.tgtHpBelow) end,
    },
    {
        key = "buff",
        active = function(r) return r.buffId > 0 end,
        read = function(r) return readBuffStacks(r.buffId) end,
        test = function(r, v)
            if r.buffMode == "missing" then return v == 0 end
            if r.buffStacks > 0 then return v >= r.buffStacks end
            return v > 0
        end,
    },
    {
        key = "glow",
        active = function(r) return r.requireGlow end,
        read = function(_, spellID) return readGlow(spellID) end,
        test = function(_, v) return v == true end,
    },
    {
        key = "move",
        active = function(r) return r.noMove end,
        read = function(_, spellID) return readCanCastWhileMoving(spellID) end,
        test = function(_, v) return v == true end,
    },
    {
        key = "stealth",
        active = function(r) return r.stealthOnly end,
        read = function() return readStealth() end,
        test = function(_, v) return v == true end,
    },
    {
        key = "targetMode",
        active = function(r) return r.targetMode ~= nil and r.targetMode ~= "any" end,
        read = function(r) return readTargetModeMatch(r.targetMode, r) end,
        test = function(_, v) return v == true end,
    },
    {
        key = "stunGap",
        active = function(r) return (r.stunGapSec or 0) > 0 end,
        read = function(r) return readStunGapReady(r.stunGapSec) end,
        test = function(_, v) return v == true end,
    },
}

-- 進階條件失敗時的白話中文提示
local COND_FAIL_LABELS = {
    power = "主資源不符",
    secondary = "次資源/連擊點不符",
    charges = "充能不足",
    targetHp = "目標血量不符",
    buff = "增益條件不符",
    glow = "未觸發發光",
    stealth = "非潛行/暗舞",
    move = "移動中（讀條技）",
    targetMode = "目標情境不符",
    stunGap = "連暈防重疊等待中",
}

-- 逐條檢查進階條件（回傳 passed, reason；供除錯浮窗即時顯示阻擋原因）
local function passesConditions(rule, spellID)
    for i = 1, #CONDITIONS do
        local c = CONDITIONS[i]
        if c.active(rule) then
            local ok, v = pcall(c.read, rule, spellID)
            if not ok or v == nil then
                if rule.unknownPolicy ~= "ignore" then
                    return false, (COND_FAIL_LABELS[c.key] or c.key) .. "(秘密值)"
                end
            elseif not c.test(rule, v) then
                return false, COND_FAIL_LABELS[c.key] or c.key
            end
        end
    end
    return true, nil
end

local function formatSlotRuleTag(ab, slot)
    local r = getSlotRule(ab, slot)
    if not r.isCustom then
        return "|cff94a3b8[預設]|r"
    end
    if not r.enabled then
        return "|cfff87171[已停用]|r"
    end
    local tags = {}
    if r.source == "legacy" then table.insert(tags, "舊共用") end
    if r.combatOnly then table.insert(tags, "戰鬥") end
    if r.requireTarget then table.insert(tags, "有目標") end
    if r.pwrMin > 0 then table.insert(tags, "主>=" .. r.pwrMin) end
    if r.pwrMax > 0 then table.insert(tags, "主<=" .. r.pwrMax) end
    if r.secMin > 0 then table.insert(tags, "次>=" .. r.secMin) end
    if r.secMax > 0 then table.insert(tags, "次<=" .. r.secMax) end
    if r.minCharges > 0 then table.insert(tags, "充能>=" .. r.minCharges) end
    if r.tgtHpBelow > 0 then table.insert(tags, "血<=" .. r.tgtHpBelow .. "%") end
    if r.tgtHpAbove > 0 then table.insert(tags, "血>=" .. r.tgtHpAbove .. "%") end
    if r.buffId > 0 then table.insert(tags, (r.buffMode == "missing") and "缺增益" or "有增益") end
    if r.requireGlow then table.insert(tags, "高亮") end
    if r.stealthOnly then table.insert(tags, "潛行") end
    if r.noMove then table.insert(tags, "移動不放") end
    if r.targetMode == "control" then
        table.insert(tags, "精英/PvP控場")
    elseif r.targetMode == "boss" then
        table.insert(tags, "限王")
    elseif r.targetMode == "pvp" then
        table.insert(tags, "PvP")
    elseif r.targetMode == "group_ot" then
        table.insert(tags, "組隊防OT")
    elseif r.targetMode == "self_lowhp" then
        table.insert(tags, "低血自補<=" .. tostring(r.selfHpBelow > 0 and r.selfHpBelow or 45) .. "%")
    elseif r.targetMode == "self_cc" then
        table.insert(tags, "被控解暈")
    elseif r.targetMode == "self_dispel_magic" then
        table.insert(tags, "驅自身魔法")
    elseif r.targetMode == "self_dispel_poison" then
        table.insert(tags, "解毒")
    elseif r.targetMode == "self_dispel_disease" then
        table.insert(tags, "解疾病")
    elseif r.targetMode == "self_dispel_curse" then
        table.insert(tags, "解詛咒")
    elseif r.targetMode == "self_dispel_pd" then
        table.insert(tags, "解毒/疾病")
    elseif r.targetMode == "self_dispel_pc" then
        table.insert(tags, "解毒/詛咒")
    elseif r.targetMode == "self_dispel_pdc" then
        table.insert(tags, "解毒/病/咒")
    elseif r.targetMode == "multi_cc_focus" then
        table.insert(tags, "多怪專注控")
    elseif r.targetMode == "multi_cc_auto" then
        table.insert(tags, "多怪自動控")
    end
    if (r.stunGapSec or 0) > 0 then
        table.insert(tags, "暈隔" .. tostring(r.stunGapSec) .. "秒")
    end
    if not r.checkUsable then table.insert(tags, "免資源") end
    if not r.checkRange then table.insert(tags, "免射程") end
    if not r.checkCooldown then table.insert(tags, "免CD") end
    if r.gcdMode == "strict" then table.insert(tags, "等GCD") end
    if r.gcdMode == "ignore" then table.insert(tags, "略GCD") end
    if r.dotLockSec == 0 then
        table.insert(tags, "不鎖DoT")
    elseif r.dotLockSec > 0 then
        table.insert(tags, "鎖" .. r.dotLockSec .. "秒")
    end
    if r.unknownPolicy == "ignore" then table.insert(tags, "讀不到忽略") end
    if #tags == 0 then
        return "|cff38bdf8[自訂]|r"
    end
    return "|cff38bdf8[" .. table.concat(tags, "/") .. "]|r"
end

-- 判斷快捷欄 slot 對應的可用性（含 #showtooltip 巨集內實際法術資源檢查）
local function checkSlotUsable(slot)
    local isSecret = NS.IsSecret
    local actionType, id = GetActionInfo(slot)

    local isUsable, notEnoughMana
    if actionType == "macro" and id and GetMacroSpell then
        local name = GetMacroInfo(id)
        if name and name:sub(1, 1) == "#" then
            local spellID = GetMacroSpell(id)
            if spellID and C_Spell and C_Spell.IsSpellUsable then
                local ok, u, oom = pcall(C_Spell.IsSpellUsable, spellID)
                if ok then
                    isUsable, notEnoughMana = u, oom
                end
            end
        end
    end

    if isUsable == nil then
        if C_ActionBar and C_ActionBar.IsUsableAction then
            local ok, u, oom = pcall(C_ActionBar.IsUsableAction, slot)
            if ok then isUsable, notEnoughMana = u, oom end
        elseif IsUsableAction then
            local ok, u, oom = pcall(IsUsableAction, slot)
            if ok then isUsable, notEnoughMana = u, oom end
        end
    end

    -- 避免將戰鬥秘密值直接做布林判斷
    if isSecret(isUsable) or isSecret(notEnoughMana) then
        return false, nil
    end

    local spellID = nil
    if actionType == "spell" then
        spellID = id
    elseif actionType == "macro" and id and GetMacroSpell then
        spellID = GetMacroSpell(id)
    end

    return (isUsable == true) and (not notEnoughMana), spellID
end

-- 判斷目標是否在射程內（資訊不明或秘密值一律回傳 false 不亮燈；無射程限制 API 回傳 nil 維持視為在射程內）
local function checkSlotInRange(slot)
    local isSecret = NS.IsSecret
    local ok, ir
    if C_ActionBar and C_ActionBar.IsActionInRange then
        ok, ir = pcall(C_ActionBar.IsActionInRange, slot)
    elseif IsActionInRange then
        ok, ir = pcall(IsActionInRange, slot)
    else
        return false
    end
    if not ok or (isSecret and isSecret(ir)) then
        return false
    end
    if ir == nil then
        return true
    end
    return ir ~= false
end

-- 檢查快捷欄冷卻狀態：回傳 (isReadyBool, fallbackDurationObjectOrNil)
local function checkSlotCooldown(slot, spellID, ignoreGcd)
    local isSecret = NS.IsSecret
    local cd = nil

    if C_ActionBar and C_ActionBar.GetActionCooldown then
        local ok, info = pcall(C_ActionBar.GetActionCooldown, slot)
        if ok and info then cd = info end
    end
    if not cd and spellID and C_Spell and C_Spell.GetSpellCooldown then
        local ok, info = pcall(C_Spell.GetSpellCooldown, spellID)
        if ok and info then cd = info end
    end

    if cd and not isSecret(cd) then
        local onGcd = (ignoreGcd and not isSecret(cd.isOnGCD) and cd.isOnGCD == true)
        if cd.duration ~= nil and not isSecret(cd.duration) then
            local onCd = (cd.duration > 1.5) and not onGcd
            return not onCd, nil
        elseif cd.isActive ~= nil and not isSecret(cd.isActive) then
            local onCd = (cd.isActive == true) and not onGcd
            return not onCd, nil
        end
    end

    -- 若數值為受保護的秘密值，改取 DurationObject 交由原生 Cooldown 框架渲染純黑遮罩
    local durObj = nil
    if C_ActionBar and C_ActionBar.GetActionCooldownDuration then
        local ok, obj = pcall(C_ActionBar.GetActionCooldownDuration, slot, ignoreGcd and true or false)
        if ok and obj then durObj = obj end
    end
    if not durObj and spellID and C_Spell and C_Spell.GetSpellCooldownDuration then
        local ok, obj = pcall(C_Spell.GetSpellCooldownDuration, spellID, ignoreGcd and true or false)
        if ok and obj then durObj = obj end
    end
    if durObj then
        return true, durObj
    end

    -- 無法讀取也不確定是否冷卻時，保守回傳不可施放
    return false, nil
end

-- 評估單一快捷欄格子是否應亮綠燈（回傳 ready, durObj, reason）
local function evaluateSlot(slot, ab)
    local rule = getSlotRule(ab, slot)
    if not rule.enabled then
        return false, nil, "規則停用"
    end

    if rule.combatOnly and UnitAffectingCombat and not UnitAffectingCombat("player") then
        return false, nil, "未進戰鬥"
    end

    if rule.requireTarget and UnitExists and not UnitExists("target") then
        return false, nil, "無目標"
    end

    local actionSlot = resolveActionSlot(slot)
    if not HasAction or not HasAction(actionSlot) then
        return false, nil, "空格"
    end

    local ok, usable, spellID = pcall(checkSlotUsable, actionSlot)
    if not ok then
        return false, nil, "可用性錯誤"
    end
    if rule.checkUsable and not usable then
        return false, nil, "不可用/資源不足"
    end

    -- 進階條件（資源上下限、充能、目標血量、自身增益、觸發高亮、潛行、目標情境、連暈防重疊）
    if rule.isCustom then
        local condOk, condReason = passesConditions(rule, spellID)
        if not condOk then
            return false, nil, condReason or "進階條件不符"
        end
    end

    -- 無冷卻 DoT 或自訂鎖定秒數的防連發保護（-1=自動內建、0=關閉、>0=自訂秒數）
    if spellID and (not NS.IsSecret or not NS.IsSecret(spellID)) then
        if rule.dotLockSec > 0 then
            local castAt = lastSpellCastAt[spellID]
            if castAt and (GetTime() - castAt) < rule.dotLockSec then
                local rem = math.ceil(rule.dotLockSec - (GetTime() - castAt))
                return false, nil, "防連發(" .. rem .. "s)"
            end
        elseif rule.dotLockSec < 0 then
            local lockUntil = dotLockUntil[spellID]
            if lockUntil and GetTime() < lockUntil then
                local rem = math.ceil(lockUntil - GetTime())
                return false, nil, "內建防連發(" .. rem .. "s)"
            end
        end
    end

    if rule.checkRange then
        local rangeOk, inRange = pcall(checkSlotInRange, actionSlot)
        if not rangeOk or not inRange then
            return false, nil, "超出射程"
        end
    end

    if not rule.checkCooldown then
        return true, nil, "就緒"
    end

    local effectiveIgnoreGcd = ab.ignoreGcd
    if rule.gcdMode == "ignore" then
        effectiveIgnoreGcd = true
    elseif rule.gcdMode == "strict" then
        effectiveIgnoreGcd = false
    end

    local cdOk, ready, durObj = pcall(checkSlotCooldown, actionSlot, spellID, effectiveIgnoreGcd)
    if not cdOk then
        return false, nil, "冷卻讀取異常"
    end
    if not ready then
        return false, durObj, "冷卻中"
    end
    return true, durObj, "就緒"
end

-- 單鍵設定視窗用：即時讀出這格所有條件的目前數值（讀不到的顯示紅字）
local function describeLiveValues(slot, buffId)
    local spellID = nil
    if GetActionInfo then
        local okInfo, actionType, id = pcall(GetActionInfo, slot)
        if okInfo then
            if actionType == "spell" then
                spellID = id
            elseif actionType == "macro" and id and GetMacroSpell then
                spellID = GetMacroSpell(id)
            end
        end
    end
    local function fmt(name, v, suffix)
        if v == nil then return name .. " |cfff87171讀不到|r" end
        return name .. " |cff34d399" .. tostring(v) .. (suffix or "") .. "|r"
    end
    local parts = {}
    local pt, token = primaryPower()
    table.insert(parts, fmt(powerName(pt, token), readPower(pt), pt == MANA_PT and "%" or ""))
    local sec = secondaryPower()
    if sec then
        table.insert(parts, fmt(powerName(sec), readPower(sec)))
    end
    local ch = readCharges(spellID)
    table.insert(parts, (ch == -1) and "充能 無" or fmt("充能", ch))
    local hp = readTargetHpPct()
    table.insert(parts, (hp == -1) and "目標血量 沒目標" or fmt("目標血量", hp, "%"))
    if buffId and buffId > 0 then
        table.insert(parts, fmt("增益層數", readBuffStacks(buffId)))
    end
    local glow = readGlow(spellID)
    table.insert(parts, fmt("高亮", glow == nil and nil or (glow and "是" or "否")))
    local st = readStealth()
    table.insert(parts, fmt("潛行", st == nil and nil or (st and "是" or "否")))
    return table.concat(parts, "  ")
end


-- 更新單一格子色塊的螢幕位置與尺寸
function NS.ApplyActionBarGeometry()
    local ab = getBarConfig()
    local physToUi = NS.PhysToUi
    if not physToUi then return end

    local sz = math.max(10, math.min(64, tonumber(ab.size) or 20))
    local bw, bh = physToUi(sz, sz)
    local startX = tonumber(ab.startX) or 24
    local stepX = tonumber(ab.stepX) or 28
    local barY = tonumber(ab.y) or 194
    local row2Y = barY + (tonumber(ab.row2OffsetY) or 26)

    for slot = 1, TOTAL_SLOTS do
        local f = slotFrames[slot]
        local col = (slot <= ROW1_SLOTS) and (slot - 1) or (slot - ROW1_SLOTS - 1)
        local sx = startX + col * stepX
        local sy = (slot <= ROW1_SLOTS) and barY or row2Y
        if f then
            local ux, uy = physToUi(sx, sy)
            f:SetSize(bw, bh)
            f:ClearAllPoints()
            f:SetPoint("CENTER", UIParent, "TOPLEFT", ux, -uy)
        end
        if abPanelRefs.slotCoords and abPanelRefs.slotCoords[slot] then
            local tag = formatSlotRuleTag(ab, slot)
            abPanelRefs.slotCoords[slot]:SetText(string.format("鍵 %s (%d,%d) %s", SLOT_KEY_LABELS[slot], sx, sy, tag))
        end
    end
end

-- 建立 20 顆獨立快捷欄狀態色塊（1..10 第一排 + 11..20 第二排戰術格 S1..S0）
function NS.InitActionBar()
    ensureDotEventFrame()
    if #slotFrames > 0 then
        NS.ApplyActionBarGeometry()
        return
    end

    for slot = 1, TOTAL_SLOTS do
        local f = CreateFrame("Frame", "EAB_ActionSlot_" .. slot, UIParent)
        f:SetFrameStrata("TOOLTIP")
        f:SetClampedToScreen(true)

        -- 永遠不透明的純黑底層，徹底阻隔遊戲場景背景（雪地/天空/水面）干擾
        local bg = f:CreateTexture(nil, "BACKGROUND")
        bg:SetAllPoints(f)
        bg:SetColorTexture(0, 0, 0, 1)

        -- 就緒時顯示的純亮綠燈號 (RGB 0, 255, 0)
        local greenTex = f:CreateTexture(nil, "ARTWORK")
        greenTex:SetAllPoints(f)
        greenTex:SetColorTexture(0, 1, 0, 1)
        greenTex:Hide()
        f.greenTex = greenTex

        -- 若遇到 12.x 秘密值冷卻物件時，用純黑不透明冷卻遮罩覆蓋綠燈
        local cd = CreateFrame("Cooldown", nil, f, "CooldownFrameTemplate")
        cd:SetAllPoints(f)
        cd:SetDrawEdge(false)
        cd:SetDrawBling(false)
        cd:SetHideCountdownNumbers(true)
        cd:SetSwipeTexture("Interface\\Buttons\\WHITE8X8")
        cd:SetSwipeColor(0, 0, 0, 1)
        cd:EnableMouse(false)
        f.cd = cd

        -- 解鎖拖曳時允許拖曳任意一格來整排移動快捷欄燈號（第 1 格為基準點）
        f:SetMovable(true)
        f:RegisterForDrag("LeftButton")
        f:SetScript("OnDragStart", function(self)
            if abMoveMode then self:StartMoving() end
        end)
        f:SetScript("OnDragStop", function(self)
            self:StopMovingOrSizing()
            local cx, cy = self:GetCenter()
            local uh = UIParent:GetHeight()
            local newX, newY = NS.UiToPhys(cx, uh - cy)
            local ab = getBarConfig()
            ab.startX = newX - (slot - 1) * (tonumber(ab.stepX) or 28)
            ab.y = newY
            NS.ApplyActionBarGeometry()
            if abPanelRefs.refresh then abPanelRefs.refresh() end
            print(string.format("|cff38bdf8ESP32AssistBlocks:|r 快捷欄綠燈條已移至起始 (%d, %d)", ab.startX, ab.y))
        end)

        f:EnableMouse(false)
        f:Hide()
        slotFrames[slot] = f
    end

    NS.ApplyActionBarGeometry()
end

local slotLastErrPrintAt = {}

-- 隱藏全部快捷欄綠燈並清除冷卻遮罩（UpdateActionBar 發生例外時呼叫）
function NS.HideAllActionBarSlots()
    for slot = 1, TOTAL_SLOTS do
        local f = slotFrames[slot]
        if f then
            if f.greenTex then f.greenTex:Hide() end
            if f.cd and f.cd.Clear then pcall(f.cd.Clear, f.cd) end
        end
    end
end

-- 每幀輪詢更新快捷欄紅綠燈狀態（第一排 1~0，啟用時含第二排 S1~S6；每格各自 pcall 保護）
function NS.UpdateActionBar(forceGreen)
    local ab = getBarConfig()
    if not ab.enabled then
        for slot = 1, TOTAL_SLOTS do
            local f = slotFrames[slot]
            if f then
                if f.greenTex then f.greenTex:Hide() end
                if f.cd and f.cd.Clear then pcall(f.cd.Clear, f.cd) end
                f:Hide()
            end
        end
        return
    end

    local maxSlot = ab.row2Enabled and TOTAL_SLOTS or ROW1_SLOTS
    if not ab.row2Enabled then
        for slot = ROW1_SLOTS + 1, TOTAL_SLOTS do
            local f = slotFrames[slot]
            if f then
                if f.greenTex then f.greenTex:Hide() end
                if f.cd and f.cd.Clear then pcall(f.cd.Clear, f.cd) end
                f:Hide()
            end
        end
    end

    for slot = 1, maxSlot do
        local f = slotFrames[slot]
        if f then
            local ok, err = pcall(function()
                f:Show()
                if forceGreen then
                    f.greenTex:Show()
                    if f.cd and f.cd.Clear then f.cd:Clear() end
                else
                    local ready, durObj = evaluateSlot(slot, ab)
                    if ready then
                        f.greenTex:Show()
                        if durObj and f.cd and f.cd.SetCooldownFromDurationObject then
                            pcall(f.cd.SetCooldownFromDurationObject, f.cd, durObj)
                        elseif f.cd and f.cd.Clear then
                            f.cd:Clear()
                        end
                    else
                        f.greenTex:Hide()
                        if f.cd and f.cd.Clear then f.cd:Clear() end
                    end
                end
            end)
            if not ok then
                -- 單格發生錯誤：僅熄滅該格並清除冷卻遮罩，其餘格照常更新
                if f.greenTex then f.greenTex:Hide() end
                if f.cd and f.cd.Clear then pcall(f.cd.Clear, f.cd) end
                local now = GetTime()
                local prev = slotLastErrPrintAt[slot] or 0
                if (now - prev) >= 30 then
                    slotLastErrPrintAt[slot] = now
                    print(string.format("|cffff5555ESP32AssistBlocks 錯誤 [slot_%d]:|r %s", slot, tostring(err)))
                end
            end
        end
    end
    if debugHudFrame and debugHudFrame:IsShown() then
        pcall(updateDebugHud, ab)
    end
end

-- ===== 遊戲內即時除錯浮窗（/eab debug）：顯示 1~0 格亮滅與阻擋原因 =====
local debugHudFrame = nil
local debugHudLastRefresh = 0

local function getSlotSpellName(slot)
    if not GetActionInfo then return nil end
    local okInfo, actionType, id = pcall(GetActionInfo, slot)
    if not okInfo or not actionType then return nil end
    if actionType == "spell" and id then
        if C_Spell and C_Spell.GetSpellInfo then
            local okS, info = pcall(C_Spell.GetSpellInfo, id)
            if okS and type(info) == "table" and type(info.name) == "string" then
                return info.name
            end
        end
    elseif actionType == "macro" and id and GetMacroInfo then
        local okM, mname = pcall(GetMacroInfo, id)
        if okM and type(mname) == "string" and mname ~= "" then
            return mname
        end
    end
    return nil
end

local function ensureDebugHud()
    if debugHudFrame then return debugHudFrame end
    local f = CreateFrame("Frame", "ESP32AssistBlocksDebugHUD", UIParent, "BackdropTemplate")
    f:SetSize(270, 225)
    f:SetFrameStrata("HIGH")
    f:SetClampedToScreen(true)
    f:SetMovable(true)
    f:EnableMouse(true)
    f:RegisterForDrag("LeftButton")
    f:SetScript("OnDragStart", function(self) self:StartMoving() end)
    f:SetScript("OnDragStop", function(self)
        self:StopMovingOrSizing()
        local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
        if type(db) == "table" then
            local point, _, relPoint, x, y = self:GetPoint()
            db.debugHud = { shown = self:IsShown(), point = point, relPoint = relPoint, x = x, y = y }
        end
    end)
    if f.SetBackdrop then
        f:SetBackdrop({
            bgFile = "Interface\\Buttons\\WHITE8X8",
            edgeFile = "Interface\\Buttons\\WHITE8X8",
            edgeSize = 1,
        })
        f:SetBackdropColor(0.05, 0.07, 0.11, 0.84)
        f:SetBackdropBorderColor(0.22, 0.74, 0.97, 0.85)
    end

    local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
    local pos = (type(db) == "table" and type(db.debugHud) == "table") and db.debugHud or nil
    if pos and pos.point and pos.x and pos.y then
        f:SetPoint(pos.point, UIParent, pos.relPoint or pos.point, pos.x, pos.y)
    else
        f:SetPoint("TOPRIGHT", UIParent, "TOPRIGHT", -24, -180)
    end

    local header = f:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    header:SetPoint("TOPLEFT", f, "TOPLEFT", 8, -7)
    header:SetText("|cff38bdf8/eab 即時除錯浮窗|r（可拖曳）")

    local closeBtn = CreateFrame("Button", nil, f, "UIPanelCloseButton")
    closeBtn:SetSize(20, 20)
    closeBtn:SetPoint("TOPRIGHT", f, "TOPRIGHT", -2, -2)
    closeBtn:SetScript("OnClick", function()
        f:Hide()
        local cfg = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
        if type(cfg) == "table" then
            cfg.debugHud = cfg.debugHud or {}
            cfg.debugHud.shown = false
        end
    end)

    local body = f:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    body:SetPoint("TOPLEFT", f, "TOPLEFT", 8, -24)
    body:SetPoint("BOTTOMRIGHT", f, "BOTTOMRIGHT", -8, 6)
    body:SetJustifyH("LEFT")
    body:SetJustifyV("TOP")
    body:SetSpacing(2)
    f.body = body

    f:Hide()
    debugHudFrame = f
    return f
end

local function updateDebugHud(ab)
    if not debugHudFrame or not debugHudFrame:IsShown() then return end
    local now = GetTime()
    if (now - debugHudLastRefresh) < 0.15 then return end
    debugHudLastRefresh = now

    local lines = {}
    local sid = currentSpecID()
    local inCombat = (UnitAffectingCombat and UnitAffectingCombat("player")) and "|cfff97316戰鬥中|r" or "|cff94a3b8脫戰|r"
    local st = readStealth()
    local stTxt = (st == true) and "|cffc084fc潛行|r" or ((st == nil) and "|cfff87171秘密值|r" or "顯形")
    local pt, token = primaryPower()
    local pVal = readPower(pt)
    local sec = secondaryPower()
    local sVal = sec and readPower(sec) or nil
    local resTxt = powerName(pt, token) .. ":" .. (pVal ~= nil and tostring(pVal) or "?")
    if sec then
        resTxt = resTxt .. "  " .. powerName(sec) .. ":" .. (sVal ~= nil and tostring(sVal) or "?")
    end
    lines[#lines + 1] = string.format("專精:%d  %s  %s", sid, inCombat, stTxt)
    lines[#lines + 1] = "|cff93c5fd" .. resTxt .. "|r"

    local shownSlots = 0
    for slot = 1, 10 do
        local okEval, ready, _, reason = pcall(evaluateSlot, slot, ab)
        local key = SLOT_KEY_LABELS[slot]
        if okEval then
            if reason ~= "空格" then
                shownSlots = shownSlots + 1
                local sname = getSlotSpellName(slot) or ("格" .. key)
                if ready then
                    lines[#lines + 1] = string.format("|cff22c55e[%s] %s：亮綠燈|r", key, sname)
                else
                    lines[#lines + 1] = string.format("|cff94a3b8[%s] %s：|r|cfffbbf24%s|r", key, sname, tostring(reason or "熄滅"))
                end
            end
        end
    end
    if shownSlots == 0 then
        lines[#lines + 1] = "|cff94a3b8（主快捷列 1~0 目前沒有技能）|r"
    end
    debugHudFrame.body:SetText(table.concat(lines, "\n"))
    debugHudFrame:SetHeight(math.max(100, 34 + #lines * 15))
end

function NS.ToggleDebugHud(forceState)
    local f = ensureDebugHud()
    local show = (forceState ~= nil) and (forceState == true) or (not f:IsShown())
    if show then
        f:Show()
        debugHudLastRefresh = 0
        pcall(updateDebugHud, getBarConfig())
        print("|cff38bdf8ESP32AssistBlocks:|r 已開啟即時除錯浮窗（再打 /eab debug 可關閉）。")
    else
        f:Hide()
        print("|cff38bdf8ESP32AssistBlocks:|r 已關閉即時除錯浮窗。")
    end
    local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
    if type(db) == "table" then
        db.debugHud = db.debugHud or {}
        db.debugHud.shown = show
    end
end

-- ===== 一鍵釣魚純淨音效（/eab fishsound 與熱鍵綁定）：備份並暫停音樂/環境音/對話＋重抓音效裝置 =====
BINDING_HEADER_ESP32ASSISTBLOCKS = "ESP32AssistBlocks"
BINDING_NAME_EAB_TOGGLE_FISHSOUND = "切換釣魚純淨音效 (/eab fishsound)"
BINDING_NAME_EAB_FISHSOUND_ON = "開啟釣魚純淨音效 (ESP32)"
BINDING_NAME_EAB_FISHSOUND_OFF = "恢復原本遊戲音效 (PC)"

local FISH_SOUND_CVARS = {
    "Sound_EnableMusic",
    "Sound_EnableAmbience",
    "Sound_EnableDialog",
    "Sound_EnableErrorSpeech",
    "Sound_EnableSFX",
    "Sound_EnableAllSound",
    "Sound_OutputDriverIndex",
}

local function safeGetCVar(name)
    if C_CVar and C_CVar.GetCVar then
        local ok, v = pcall(C_CVar.GetCVar, name)
        if ok then return v end
    elseif GetCVar then
        local ok, v = pcall(GetCVar, name)
        if ok then return v end
    end
    return nil
end

local function safeSetCVar(name, val)
    if C_CVar and C_CVar.SetCVar then
        pcall(C_CVar.SetCVar, name, tostring(val))
    elseif SetCVar then
        pcall(SetCVar, name, tostring(val))
    end
end

-- 在魔獸音效裝置清單中尋找 ESP32 Fishing Speaker 的索引（若熱插拔尚未更新清單，先重啟一次再找）
local function findEsp32DriverIndex()
    if not Sound_GameSystem_GetNumOutputDrivers or not Sound_GameSystem_GetOutputDriverNameByIndex then
        return nil, nil
    end
    local function scan()
        local okN, n = pcall(Sound_GameSystem_GetNumOutputDrivers)
        if not okN or type(n) ~= "number" then return nil, nil end
        for i = 0, n - 1 do
            local okName, dname = pcall(Sound_GameSystem_GetOutputDriverNameByIndex, i)
            if okName and type(dname) == "string" then
                local low = string.lower(dname)
                if string.find(low, "esp32", 1, true) or string.find(low, "fishing speaker", 1, true) then
                    return i, dname
                end
            end
        end
        return nil, nil
    end
    local idx, dname = scan()
    if idx ~= nil then return idx, dname end
    if Sound_GameSystem_RestartSoundSystem then
        pcall(Sound_GameSystem_RestartSoundSystem)
        return scan()
    end
    return nil, nil
end

function NS.ToggleFishSound(forceState)
    local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
    if type(db) ~= "table" then return end
    local curActive = type(db.fishSoundBackup) == "table" and db.fishSoundBackup.active == true
    local target = (forceState ~= nil) and (forceState == true) or (not curActive)

    if target and not curActive then
        local prev = {}
        for _, cv in ipairs(FISH_SOUND_CVARS) do
            prev[cv] = safeGetCVar(cv)
        end
        db.fishSoundBackup = { active = true, prev = prev }
        safeSetCVar("Sound_EnableAllSound", 1)
        safeSetCVar("Sound_EnableSFX", 1)
        safeSetCVar("Sound_EnableMusic", 0)
        safeSetCVar("Sound_EnableAmbience", 0)
        safeSetCVar("Sound_EnableDialog", 0)
        safeSetCVar("Sound_EnableErrorSpeech", 0)
        local espIdx, espName = findEsp32DriverIndex()
        if espIdx ~= nil then
            safeSetCVar("Sound_OutputDriverIndex", espIdx)
        end
        if Sound_GameSystem_RestartSoundSystem then
            pcall(Sound_GameSystem_RestartSoundSystem)
        end
        if espName then
            print("|cff38bdf8ESP32AssistBlocks:|r 已開啟【釣魚純淨音效】並將魔獸輸出切至：" .. tostring(espName))
        else
            print("|cffffaa00ESP32AssistBlocks:|r 已暫停音樂／環境音／對話，但在魔獸裝置清單找不到 ESP32 喇叭（請確認原生 USB 已插）。")
        end
    elseif (not target) and curActive then
        local prev = db.fishSoundBackup.prev or {}
        for _, cv in ipairs(FISH_SOUND_CVARS) do
            if prev[cv] ~= nil then
                safeSetCVar(cv, prev[cv])
            end
        end
        db.fishSoundBackup = nil
        if Sound_GameSystem_RestartSoundSystem then
            pcall(Sound_GameSystem_RestartSoundSystem)
        end
        print("|cff38bdf8ESP32AssistBlocks:|r 已恢復【原本遊戲音效】（音樂、環境音、對話與輸出裝置已還原）。")
    end
end

function ESP32AssistBlocks_ToggleFishSound()
    if NS.ToggleFishSound then NS.ToggleFishSound() end
end

function ESP32AssistBlocks_SetFishSound(enable)
    if NS.ToggleFishSound then NS.ToggleFishSound(enable == true) end
end

-- 在按鈕「釣魚純淨音效」右鍵或 /eab 綁定預設 CTRL-SHIFT-F10(開) / CTRL-SHIFT-F12(還原) 熱鍵（避開 F11 重載熱鍵）
function NS.BindDefaultFishSoundKey(silent)
    if InCombatLockdown and InCombatLockdown() then
        if not silent then
            print("|cffffaa00ESP32AssistBlocks:|r 戰鬥中無法修改按鍵綁定，請脫戰後再按。")
        end
        return
    end
    if SetBinding and SaveBindings and GetCurrentBindingSet then
        pcall(SetBinding, "CTRL-SHIFT-F10", "EAB_FISHSOUND_ON")
        pcall(SetBinding, "CTRL-SHIFT-F12", "EAB_FISHSOUND_OFF")
        pcall(SaveBindings, GetCurrentBindingSet())
        print("|cff38bdf8ESP32AssistBlocks:|r 已將【Ctrl+Shift+F10 / F12】綁定為釣魚音效開關，壓 ESP32 BOOT 即可自動切換與恢復。")
    end
end

-- 進遊戲後若 CTRL-SHIFT-F10 / F12 尚未被佔用，自動幫忙綁好（免手動右鍵）
local fishBindFrame = CreateFrame("Frame")
fishBindFrame:RegisterEvent("PLAYER_ENTERING_WORLD")
fishBindFrame:SetScript("OnEvent", function(self)
    self:UnregisterEvent("PLAYER_ENTERING_WORLD")
    if not GetBindingKey or not GetBindingAction then return end
    if C_Timer and C_Timer.After then
        C_Timer.After(2, function()
            if InCombatLockdown and InCombatLockdown() then return end
            local okK1, kOn = pcall(GetBindingKey, "EAB_FISHSOUND_ON")
            local okK2, kOff = pcall(GetBindingKey, "EAB_FISHSOUND_OFF")
            local okA1, a1 = pcall(GetBindingAction, "CTRL-SHIFT-F10")
            local okA2, a2 = pcall(GetBindingAction, "CTRL-SHIFT-F12")
            local needOn = okK1 and (not kOn or kOn == "") and okA1 and (not a1 or a1 == "" or a1 == "EAB_TOGGLE_FISHSOUND")
            local needOff = okK2 and (not kOff or kOff == "" or kOff == "CTRL-SHIFT-F11") and okA2 and (not a2 or a2 == "")
            if needOn or needOff then
                NS.BindDefaultFishSoundKey(true)
            end
        end)
    end
end)

-- 切換移動解鎖狀態
function NS.SetActionBarMoveMode(on)
    abMoveMode = on and true or false
    for slot = 1, 10 do
        local f = slotFrames[slot]
        if f then
            f:EnableMouse(abMoveMode)
        end
    end
end

-- 建立 /eab 第三個分頁：快捷欄燈號 (1~0) 與自動聊天紀錄整合設定
function NS.BuildActionBarPanel(parent)
    local panel = CreateFrame("Frame", nil, parent)
    panel:SetPoint("TOPLEFT", parent, "TOPLEFT", 0, -56)
    panel:SetPoint("BOTTOMRIGHT", parent, "BOTTOMRIGHT", 0, 0)
    panel:Hide()

    local title = panel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    title:SetPoint("TOPLEFT", panel, "TOPLEFT", 18, -8)
    title:SetWidth(684)
    title:SetJustifyH("LEFT")
    title:SetText("第二排為快捷欄 1~0 純綠燈 (0,255,0) / 純黑底 (0,0,0)；全職業共用，新角色免重設！")

    local enableCb = CreateFrame("CheckButton", nil, panel, "UICheckButtonTemplate")
    enableCb:SetPoint("TOPLEFT", panel, "TOPLEFT", 18, -44)
    local enableLbl = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
    enableLbl:SetPoint("LEFT", enableCb, "RIGHT", 4, 0)
    enableLbl:SetText("啟用快捷欄 1~0 綠燈條（推薦開啟）")

    local gcdCb = CreateFrame("CheckButton", nil, panel, "UICheckButtonTemplate")
    gcdCb:SetPoint("TOPLEFT", panel, "TOPLEFT", 18, -74)
    local gcdLbl = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
    gcdLbl:SetPoint("LEFT", gcdCb, "RIGHT", 4, 0)
    gcdLbl:SetText("忽略共用冷卻 (GCD <= 1.5s)，防止燈號連打閃爍")

    local chatLogCb = CreateFrame("CheckButton", nil, panel, "UICheckButtonTemplate")
    chatLogCb:SetPoint("TOPLEFT", panel, "TOPLEFT", 18, -104)
    local chatLogLbl = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
    chatLogLbl:SetPoint("LEFT", chatLogCb, "RIGHT", 4, 0)
    chatLogLbl:SetText("自動 /chatlog（釣魚拾取）")

    local combatLogCb = CreateFrame("CheckButton", nil, panel, "UICheckButtonTemplate")
    combatLogCb:SetPoint("TOPLEFT", panel, "TOPLEFT", 250, -104)
    local combatLogLbl = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
    combatLogLbl:SetPoint("LEFT", combatLogCb, "RIGHT", 4, 0)
    combatLogLbl:SetText("自動 /combatlog（完整傷害／怪／PK 紀錄）")

    local function makeNumBox(labelText, x, y, boxX)
        local lbl = panel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
        lbl:SetPoint("TOPLEFT", panel, "TOPLEFT", x, y)
        lbl:SetText(labelText)
        local eb = CreateFrame("EditBox", nil, panel, "InputBoxTemplate")
        eb:SetSize(80, 20)
        eb:SetAutoFocus(false)
        eb:SetPoint("TOPLEFT", panel, "TOPLEFT", boxX, y + 3)
        eb:SetScript("OnEscapePressed", eb.ClearFocus)
        return eb
    end

    local startXBox = makeNumBox("起始 X 座標:", 20, -146, 200)
    local stepXBox  = makeNumBox("方塊間距 (px):", 368, -146, 548)
    local yBox      = makeNumBox("快捷欄燈號 Y 座標:", 20, -178, 200)
    local sizeBox   = makeNumBox("方塊大小 (px):", 368, -178, 548)

    local listTitle = panel:CreateFontString(nil, "OVERLAY", "GameFontNormal")
    listTitle:SetPoint("TOPLEFT", panel, "TOPLEFT", 20, -214)
    listTitle:SetText("Python 對應座標與單鍵規則（點擊任一鍵可開啟該鍵專屬設定視窗）：")

    local slotDialog = nil
    local function openSlotRuleDialog(slot)
        if not slotDialog then
            local dlg = CreateFrame("Frame", "EAB_SlotRuleDialog", UIParent)
            dlg:SetWidth(470)
            dlg:SetPoint("CENTER")
            dlg:SetFrameStrata("DIALOG")
            dlg:SetClampedToScreen(true)
            dlg:EnableMouse(true)
            dlg:SetMovable(true)
            dlg:RegisterForDrag("LeftButton")
            dlg:SetScript("OnDragStart", dlg.StartMoving)
            dlg:SetScript("OnDragStop", dlg.StopMovingOrSizing)

            local bg = dlg:CreateTexture(nil, "BACKGROUND")
            bg:SetAllPoints(dlg)
            bg:SetColorTexture(0.06, 0.08, 0.12, 0.96)
            local border = dlg:CreateTexture(nil, "BORDER")
            border:SetPoint("TOPLEFT", -1, 1)
            border:SetPoint("BOTTOMRIGHT", 1, -1)
            border:SetColorTexture(0.22, 0.74, 0.97, 0.9)
            bg:SetDrawLayer("BACKGROUND", 1)
            border:SetDrawLayer("BACKGROUND", 0)

            dlg.title = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalLarge")
            dlg.title:SetPoint("TOPLEFT", dlg, "TOPLEFT", 18, -14)
            dlg.subtitle = dlg:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
            dlg.subtitle:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -36)

            -- 由上往下排版，y 為目前列的位置
            local y = -54
            local function row(h)
                local cur = y
                y = y - (h or 26)
                return cur
            end

            local function makeChk(label)
                local yy = row(26)
                local cb = CreateFrame("CheckButton", nil, dlg, "UICheckButtonTemplate")
                cb:SetSize(26, 26)
                cb:SetPoint("TOPLEFT", dlg, "TOPLEFT", 16, yy)
                local tx = dlg:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
                tx:SetPoint("LEFT", cb, "RIGHT", 4, 0)
                tx:SetText(label)
                return cb
            end

            local function makeLabel(text, x, yy, font)
                local fs = dlg:CreateFontString(nil, "OVERLAY", font or "GameFontNormalSmall")
                fs:SetPoint("TOPLEFT", dlg, "TOPLEFT", x, yy)
                fs:SetJustifyH("LEFT")
                fs:SetText(text)
                return fs
            end

            local function makeBox(width, x, yy)
                local eb = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
                eb:SetSize(width, 20)
                eb:SetAutoFocus(false)
                eb:SetPoint("TOPLEFT", dlg, "TOPLEFT", x, yy + 4)
                eb:SetScript("OnEscapePressed", eb.ClearFocus)
                eb:SetScript("OnEnterPressed", eb.ClearFocus)
                return eb
            end

            dlg.cbEnabled  = makeChk("啟用此格綠燈（取消勾選＝永遠黑底停用）")
            dlg.cbUsable   = makeChk("檢查技能可用與資源足夠")
            dlg.cbRange    = makeChk("檢查目標在射程內（戰鬥中讀不到時不亮燈）")
            dlg.cbCooldown = makeChk("檢查技能冷卻（CD）")
            dlg.cbCombat   = makeChk("僅在戰鬥中亮燈（適合大招）")
            dlg.cbTarget   = makeChk("僅在有選取目標時亮燈")

            local gcdY = row(20)
            makeLabel("共用冷卻 (GCD) 處理方式：", 20, gcdY)
            local btnY = row(32)
            dlg.gcdBtns = {}
            local gcdModes = {
                { id = "global", text = "跟隨全域" },
                { id = "ignore", text = "強制忽略 GCD" },
                { id = "strict", text = "嚴格等待 GCD" },
            }
            for i, m in ipairs(gcdModes) do
                local b = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
                b:SetSize(120, 24)
                b:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20 + (i - 1) * 128, btnY)
                b:SetText(m.text)
                b:SetScript("OnClick", function()
                    dlg.selectedGcdMode = m.id
                    for _, item in ipairs(dlg.gcdBtns) do
                        if item.id == m.id then
                            item.btn:SetText("|cff34d399[V] " .. item.label .. "|r")
                        else
                            item.btn:SetText(item.label)
                        end
                    end
                end)
                table.insert(dlg.gcdBtns, { id = m.id, label = m.text, btn = b })
            end

            local dotY = row(28)
            makeLabel("防連發鎖定秒數（-1＝自動 DoT，0＝關，1~60）:", 20, dotY)
            dlg.dotBox = makeBox(56, 330, dotY)

            local secY = row(22)
            makeLabel("|cff38bdf8進階條件（全職業通用，0＝不檢查）|r", 20, secY, "GameFontNormal")

            -- 主資源：最少／最多
            local pwrY = row(28)
            dlg.pwrLabel = makeLabel("主資源", 20, pwrY)
            makeLabel(">=", 214, pwrY)
            dlg.pwrMinBox = makeBox(52, 236, pwrY)
            makeLabel("<=", 306, pwrY)
            dlg.pwrMaxBox = makeBox(52, 328, pwrY)

            -- 次要資源（連擊點／聖能／靈魂碎片／真氣／秘法充能／精華／符文）
            local secResY = row(28)
            dlg.secLabel = makeLabel("次要資源", 20, secResY)
            makeLabel(">=", 214, secResY)
            dlg.secMinBox = makeBox(52, 236, secResY)
            makeLabel("<=", 306, secResY)
            dlg.secMaxBox = makeBox(52, 328, secResY)

            local chY = row(28)
            makeLabel("技能充能層數 >=", 20, chY)
            dlg.chargesBox = makeBox(52, 236, chY)

            local hpY = row(28)
            makeLabel("目標血量 %（斬殺線用 <=）", 20, hpY)
            makeLabel("<=", 214, hpY)
            dlg.hpBelowBox = makeBox(52, 236, hpY)
            makeLabel(">=", 306, hpY)
            dlg.hpAboveBox = makeBox(52, 328, hpY)

            local buffY = row(28)
            makeLabel("自身增益（法術 ID 或名稱）", 20, buffY)
            dlg.buffBox = makeBox(110, 196, buffY)
            dlg.buffModeBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            dlg.buffModeBtn:SetSize(64, 22)
            dlg.buffModeBtn:SetPoint("TOPLEFT", dlg, "TOPLEFT", 312, buffY + 3)
            dlg.buffModeBtn:SetScript("OnClick", function()
                dlg.buffMode = (dlg.buffMode == "missing") and "has" or "missing"
                dlg.buffModeBtn:SetText(dlg.buffMode == "missing" and "要沒有" or "要有")
            end)
            makeLabel("層>=", 382, buffY)
            dlg.buffStacksBox = makeBox(36, 414, buffY)

            dlg.cbGlow    = makeChk("僅在觸發高亮時亮燈（技能按鈕發光）")
            dlg.cbStealth = makeChk("僅在潛行／暗影之舞期間亮燈")
            dlg.cbIgnoreUnknown = makeChk("條件讀不到時忽略該條件（不勾＝不亮燈，較安全）")

            local liveY = row(54)
            dlg.live = makeLabel("", 20, liveY, "GameFontHighlightSmall")
            dlg.live:SetWidth(430)
            dlg.live:SetWordWrap(true)

            local applyBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            applyBtn:SetSize(120, 26)
            applyBtn:SetPoint("BOTTOMLEFT", dlg, "BOTTOMLEFT", 18, 16)
            applyBtn:SetText("套用並儲存")

            local resetOneBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            resetOneBtn:SetSize(120, 26)
            resetOneBtn:SetPoint("LEFT", applyBtn, "RIGHT", 10, 0)
            resetOneBtn:SetText("還原此格預設")

            local closeBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            closeBtn:SetSize(90, 26)
            closeBtn:SetPoint("BOTTOMRIGHT", dlg, "BOTTOMRIGHT", -18, 16)
            closeBtn:SetText("關閉")
            closeBtn:SetScript("OnClick", function() dlg:Hide() end)

            dlg:SetHeight(-y + 56)

            -- 增益欄位可填 ID 或名稱；名稱用法術書查 ID
            local function resolveBuff(text)
                text = (text or ""):match("^%s*(.-)%s*$")
                if text == "" or text == "0" then return 0 end
                local n = tonumber(text)
                if n then return math.max(0, math.floor(n)) end
                if C_Spell and C_Spell.GetSpellInfo then
                    local ok, info = pcall(C_Spell.GetSpellInfo, text)
                    if ok and type(info) == "table" and type(info.spellID) == "number" then
                        return info.spellID
                    end
                end
                return nil
            end
            dlg.resolveBuff = resolveBuff

            -- 每 0.5 秒更新一次即時數值（戰鬥中可開著看哪些條件讀得到）
            local liveAcc = 0
            dlg:SetScript("OnUpdate", function(self, elapsed)
                liveAcc = liveAcc + elapsed
                if liveAcc < 0.5 then return end
                liveAcc = 0
                local buffId = resolveBuff(self.buffBox:GetText()) or 0
                local ok, text = pcall(describeLiveValues, self.activeSlot, buffId)
                self.live:SetText("目前數值：" .. (ok and text or ("讀取失敗 " .. tostring(text))))
            end)

            applyBtn:SetScript("OnClick", function()
                local s = dlg.activeSlot
                local ab = getBarConfig()
                local buffId = resolveBuff(dlg.buffBox:GetText())
                if buffId == nil then
                    print("|cffff5555ESP32AssistBlocks:|r 找不到增益「" .. tostring(dlg.buffBox:GetText()) .. "」，請改填法術 ID。")
                    return
                end
                local rawDot = tonumber(dlg.dotBox:GetText())
                local dotVal = -1
                if rawDot ~= nil and rawDot >= 0 then
                    dotVal = math.max(0, math.min(60, math.floor(rawDot)))
                end
                writeSlotRule(ab, s, {
                    enabled = dlg.cbEnabled:GetChecked() and true or false,
                    checkUsable = dlg.cbUsable:GetChecked() and true or false,
                    checkRange = dlg.cbRange:GetChecked() and true or false,
                    checkCooldown = dlg.cbCooldown:GetChecked() and true or false,
                    combatOnly = dlg.cbCombat:GetChecked() and true or false,
                    requireTarget = dlg.cbTarget:GetChecked() and true or false,
                    gcdMode = dlg.selectedGcdMode or "global",
                    dotLockSec = dotVal,
                    pwrMin = clampInt(dlg.pwrMinBox:GetText(), 0, 1000, 0),
                    pwrMax = clampInt(dlg.pwrMaxBox:GetText(), 0, 1000, 0),
                    secMin = clampInt(dlg.secMinBox:GetText(), 0, 10, 0),
                    secMax = clampInt(dlg.secMaxBox:GetText(), 0, 10, 0),
                    minCharges = clampInt(dlg.chargesBox:GetText(), 0, 10, 0),
                    tgtHpBelow = clampInt(dlg.hpBelowBox:GetText(), 0, 100, 0),
                    tgtHpAbove = clampInt(dlg.hpAboveBox:GetText(), 0, 100, 0),
                    buffId = buffId,
                    buffMode = dlg.buffMode or "has",
                    buffStacks = clampInt(dlg.buffStacksBox:GetText(), 0, 99, 0),
                    requireGlow = dlg.cbGlow:GetChecked() and true or false,
                    stealthOnly = dlg.cbStealth:GetChecked() and true or false,
                    unknownPolicy = dlg.cbIgnoreUnknown:GetChecked() and "ignore" or "block",
                })
                if abPanelRefs.refresh then abPanelRefs.refresh() end
                print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已儲存【鍵 %s】自訂規則（只套用目前專精）！", SLOT_KEY_LABELS[s]))
                dlg:Hide()
            end)

            resetOneBtn:SetScript("OnClick", function()
                local s = dlg.activeSlot
                writeSlotRule(getBarConfig(), s, false)
                if abPanelRefs.refresh then abPanelRefs.refresh() end
                print(string.format("|cff38bdf8ESP32AssistBlocks:|r 【鍵 %s】此專精已還原為預設規則。", SLOT_KEY_LABELS[s]))
                dlg:Hide()
            end)

            slotDialog = dlg
        end

        local ab = getBarConfig()
        local rule = getSlotRule(ab, slot)
        local d = slotDialog
        d.activeSlot = slot
        d.title:SetText(string.format("自訂【鍵 %s】綠燈觸發規則", SLOT_KEY_LABELS[slot]))
        local sourceText = (rule.source == "legacy") and "（目前沿用舊版全角色共用設定，儲存後改為此專精專用）"
            or "（規則依專精分開儲存）"
        local specName = ""
        if GetSpecialization and GetSpecializationInfo then
            local okIdx, idx = pcall(GetSpecialization)
            if okIdx and idx then
                local okInfo, _, name = pcall(GetSpecializationInfo, idx)
                if okInfo and type(name) == "string" then specName = name end
            end
        end
        d.subtitle:SetText("專精：" .. (specName ~= "" and specName or "未選") .. sourceText)
        d.cbEnabled:SetChecked(rule.enabled)
        d.cbUsable:SetChecked(rule.checkUsable)
        d.cbRange:SetChecked(rule.checkRange)
        d.cbCooldown:SetChecked(rule.checkCooldown)
        d.cbCombat:SetChecked(rule.combatOnly)
        d.cbTarget:SetChecked(rule.requireTarget)
        d.selectedGcdMode = rule.gcdMode
        for _, item in ipairs(d.gcdBtns) do
            if item.id == rule.gcdMode then
                item.btn:SetText("|cff34d399[V] " .. item.label .. "|r")
            else
                item.btn:SetText(item.label)
            end
        end
        d.dotBox:SetText(tostring(rule.dotLockSec))

        local pt, token = primaryPower()
        d.pwrLabel:SetText("主資源【" .. powerName(pt, token) .. (pt == MANA_PT and " %" or "") .. "】")
        d.pwrMinBox:SetText(tostring(rule.pwrMin))
        d.pwrMaxBox:SetText(tostring(rule.pwrMax))
        local sec = secondaryPower()
        d.secLabel:SetText(sec and ("次要資源【" .. powerName(sec) .. "】") or "次要資源【此專精沒有】")
        d.secMinBox:SetText(tostring(rule.secMin))
        d.secMaxBox:SetText(tostring(rule.secMax))
        d.chargesBox:SetText(tostring(rule.minCharges))
        d.hpBelowBox:SetText(tostring(rule.tgtHpBelow))
        d.hpAboveBox:SetText(tostring(rule.tgtHpAbove))
        d.buffBox:SetText(tostring(rule.buffId))
        d.buffMode = rule.buffMode
        d.buffModeBtn:SetText(rule.buffMode == "missing" and "要沒有" or "要有")
        d.buffStacksBox:SetText(tostring(rule.buffStacks))
        d.cbGlow:SetChecked(rule.requireGlow)
        d.cbStealth:SetChecked(rule.stealthOnly)
        d.cbIgnoreUnknown:SetChecked(rule.unknownPolicy == "ignore")
        d.live:SetText("目前數值：讀取中…")
        d:Show()
        d:Raise()
    end

    abPanelRefs.slotCoords = {}
    for slot = 1, 10 do
        local col = (slot <= 5) and 0 or 1
        local row = (slot <= 5) and (slot - 1) or (slot - 6)
        local btn = CreateFrame("Button", nil, panel)
        btn:SetSize(330, 24)
        btn:SetPoint("TOPLEFT", panel, "TOPLEFT", 20 + col * 342, -236 - row * 28)

        local bg = btn:CreateTexture(nil, "BACKGROUND")
        bg:SetAllPoints(btn)
        bg:SetColorTexture(0.11, 0.14, 0.20, 0.85)
        local hl = btn:CreateTexture(nil, "HIGHLIGHT")
        hl:SetAllPoints(btn)
        hl:SetColorTexture(0.22, 0.74, 0.97, 0.22)

        local txt = btn:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
        txt:SetPoint("LEFT", btn, "LEFT", 8, 0)
        txt:SetJustifyH("LEFT")
        txt:SetText("")

        local gear = btn:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
        gear:SetPoint("RIGHT", btn, "RIGHT", -8, 0)
        gear:SetText("|cff38bdf8[設定]|r")

        btn:SetScript("OnClick", function()
            openSlotRuleDialog(slot)
        end)
        abPanelRefs.slotCoords[slot] = txt
    end

    local note = panel:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
    note:SetPoint("TOPLEFT", panel, "TOPLEFT", 20, -384)
    note:SetWidth(680)
    note:SetJustifyH("LEFT")
    note:SetText("說明：位置預設在畫面左上方安全區（Details 統計下方、戰鬥文字上方），不影響技能點擊與聊天室；若要與第一排同步微調，可直接按各頁「套用並儲存」或解鎖拖曳。")

    local function refreshPanel()
        local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
        local ab = getBarConfig()
        enableCb:SetChecked(ab.enabled and true or false)
        gcdCb:SetChecked(ab.ignoreGcd and true or false)
        chatLogCb:SetChecked(db.autoChatLog ~= false)
        combatLogCb:SetChecked(db.autoCombatLog ~= false)
        startXBox:SetText(tostring(ab.startX))
        stepXBox:SetText(tostring(ab.stepX))
        yBox:SetText(tostring(ab.y))
        sizeBox:SetText(tostring(ab.size))
        NS.ApplyActionBarGeometry()
    end
    abPanelRefs.refresh = refreshPanel

    enableCb:SetScript("OnClick", function(self)
        local ab = getBarConfig()
        ab.enabled = self:GetChecked() and true or false
        NS.UpdateActionBar(abMoveMode)
    end)

    gcdCb:SetScript("OnClick", function(self)
        local ab = getBarConfig()
        ab.ignoreGcd = self:GetChecked() and true or false
    end)

    chatLogCb:SetScript("OnClick", function(self)
        local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
        db.autoChatLog = self:GetChecked() and true or false
        if db.autoChatLog and LoggingChat and not LoggingChat() then
            LoggingChat(true)
        end
    end)

    combatLogCb:SetScript("OnClick", function(self)
        local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
        db.autoCombatLog = self:GetChecked() and true or false
        if LoggingCombat then
            if db.autoCombatLog and not LoggingCombat() then
                if C_CVar and C_CVar.SetCVar then pcall(C_CVar.SetCVar, "advancedCombatLogging", "1") end
                pcall(LoggingCombat, true)
            elseif (not db.autoCombatLog) and LoggingCombat() then
                pcall(LoggingCombat, false)
            end
        end
    end)

    local saveBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    saveBtn:SetSize(140, 26)
    saveBtn:SetPoint("BOTTOMLEFT", panel, "BOTTOMLEFT", 20, 16)
    saveBtn:SetText("套用並儲存")
    saveBtn:SetScript("OnClick", function()
        local ab = getBarConfig()
        ab.startX = math.max(0, math.min(3840, tonumber(startXBox:GetText()) or DEFAULT_BAR_CFG.startX))
        ab.stepX = math.max(10, math.min(120, tonumber(stepXBox:GetText()) or DEFAULT_BAR_CFG.stepX))
        ab.y = math.max(0, math.min(2160, tonumber(yBox:GetText()) or DEFAULT_BAR_CFG.y))
        ab.size = math.max(10, math.min(64, tonumber(sizeBox:GetText()) or DEFAULT_BAR_CFG.size))
        refreshPanel()
        print("|cff38bdf8ESP32AssistBlocks:|r 快捷欄燈號設定已套用並儲存！")
    end)

    local resetBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    resetBtn:SetSize(175, 26)
    resetBtn:SetPoint("LEFT", saveBtn, "RIGHT", 12, 0)
    resetBtn:SetText("還原通用預設座標")
    resetBtn:SetScript("OnClick", function()
        local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
        db.actionBar = {
            enabled = true,
            startX = DEFAULT_BAR_CFG.startX,
            stepX = DEFAULT_BAR_CFG.stepX,
            y = DEFAULT_BAR_CFG.y,
            size = DEFAULT_BAR_CFG.size,
            ignoreGcd = true,
        }
        db.autoChatLog = true
        refreshPanel()
        print("|cff38bdf8ESP32AssistBlocks:|r 已還原快捷欄 1~0 通用預設座標 (24..276, 194)！")
    end)

    -- 快捷套用 Python 送來的 1~0 快捷列與 /eab 色塊規則（等同 /eab barapply）
    local barApplyBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    barApplyBtn:SetSize(168, 26)
    barApplyBtn:SetPoint("LEFT", resetBtn, "RIGHT", 8, 0)
    barApplyBtn:SetText("套用 Python 配置")
    barApplyBtn:SetScript("OnClick", function()
        if NS.ShowPendingBarLayout then
            NS.ShowPendingBarLayout(true)
        else
            print("|cffffaa00ESP32AssistBlocks:|r 尚未載入快捷列套用模組（BarApply）。")
        end
    end)

    -- 切換遊戲內即時除錯浮窗（等同 /eab debug）
    local debugHudBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    debugHudBtn:SetSize(130, 26)
    debugHudBtn:SetPoint("LEFT", barApplyBtn, "RIGHT", 8, 0)
    debugHudBtn:SetText("即時除錯浮窗")
    debugHudBtn:SetScript("OnClick", function()
        if NS.ToggleDebugHud then NS.ToggleDebugHud() end
    end)

    -- 切換釣魚純淨音效＋重抓音效裝置（左鍵切換；右鍵綁定 F10 供 BOOT 鍵連動）
    local fishSoundBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    fishSoundBtn:SetSize(135, 26)
    fishSoundBtn:SetPoint("LEFT", debugHudBtn, "RIGHT", 8, 0)
    fishSoundBtn:SetText("釣魚純淨音效")
    fishSoundBtn:RegisterForClicks("LeftButtonUp", "RightButtonUp")
    fishSoundBtn:SetScript("OnClick", function(_, btn)
        if btn == "RightButton" then
            if NS.BindDefaultFishSoundKey then NS.BindDefaultFishSoundKey() end
        else
            if NS.ToggleFishSound then NS.ToggleFishSound() end
        end
    end)
    fishSoundBtn:SetScript("OnEnter", function(self)
        if GameTooltip then
            GameTooltip:SetOwner(self, "ANCHOR_TOP")
            GameTooltip:AddLine("釣魚純淨音效 (/eab fishsound)", 0.22, 0.74, 0.97)
            GameTooltip:AddLine("左鍵：開啟/還原（暫停音樂、環境音、對話並重抓音效裝置）", 1, 1, 1, true)
            GameTooltip:AddLine("右鍵：一鍵綁定 F10 熱鍵（供 ESP32 BOOT 鍵自動連動）", 0.98, 0.75, 0.14, true)
            GameTooltip:Show()
        end
    end)
    fishSoundBtn:SetScript("OnLeave", function() if GameTooltip then GameTooltip:Hide() end end)

    panel:SetScript("OnShow", refreshPanel)
    refreshPanel()
    return panel
end

-- ===== 秘密值檢測 /eab probe：分別統計戰鬥外／戰鬥中每種數值讀不讀得到，結果存進 ESP32AssistBlocksDB.secretProbe =====
local PROBE_CATS = {
    { key = "power",       label = "主資源數值" },
    { key = "powerMax",    label = "主資源上限" },
    { key = "secondary",   label = "次要資源" },
    { key = "usable",      label = "快捷欄可用／資源足夠" },
    { key = "cooldown",    label = "快捷欄冷卻數值" },
    { key = "range",       label = "射程" },
    { key = "charges",     label = "技能充能層數" },
    { key = "glow",        label = "觸發高亮" },
    { key = "targetHp",    label = "目標血量" },
    { key = "targetHpPct", label = "目標血量%（UnitHealthPercent）" },
    { key = "auraList",    label = "自身增益清單" },
    { key = "auraById",    label = "依 ID 查自身增益" },
    { key = "stealth",     label = "潛行狀態" },
    { key = "plateThreat", label = "敵方名條仇恨（自動群怪）" },
    { key = "plateCombat", label = "敵方名條戰鬥中（自動群怪）" },
    { key = "dmgCurrent",  label = "傷害統計：本場總傷害（自動調校）" },
    { key = "dmgOverall",  label = "傷害統計：累計總傷害（自動調校）" },
    { key = "dmgDuration", label = "傷害統計：本場戰鬥秒數（自動調校）" },
}
local probe = nil

local function probeMark(cat, state)
    local bucket = probe.inCombatNow and "combat" or "idle"
    local t = probe.results[cat][bucket]
    t[state] = (t[state] or 0) + 1
end

-- 判斷一個值：秘密值→secret，nil→none，其他→ok
local function probeClassify(v)
    if v == nil then return "none" end
    if NS.IsSecret and NS.IsSecret(v) then return "secret" end
    return "ok"
end

local function probeSample()
    local isSecret = NS.IsSecret or function() return false end
    probe.inCombatNow = (UnitAffectingCombat and UnitAffectingCombat("player") == true) or false
    probe.samples = probe.samples + 1

    local pt = primaryPower()
    local okP, cur = pcall(UnitPower, "player", pt)
    probeMark("power", okP and probeClassify(cur) or "error")
    local okM, mx = pcall(UnitPowerMax, "player", pt)
    probeMark("powerMax", okM and probeClassify(mx) or "error")
    local sec = secondaryPower()
    if sec then
        local okS, sv = pcall(UnitPower, "player", sec)
        probeMark("secondary", okS and probeClassify(sv) or "error")
    end

    for slot = 1, 10 do
        if HasAction and HasAction(slot) then
            if C_ActionBar and C_ActionBar.IsUsableAction then
                local ok, u = pcall(C_ActionBar.IsUsableAction, slot)
                probeMark("usable", ok and probeClassify(u) or "error")
            end
            if C_ActionBar and C_ActionBar.GetActionCooldown then
                local ok, info = pcall(C_ActionBar.GetActionCooldown, slot)
                if ok and info ~= nil and not isSecret(info) then
                    probeMark("cooldown", probeClassify(info.duration))
                else
                    probeMark("cooldown", ok and probeClassify(info) or "error")
                end
            end
            if C_ActionBar and C_ActionBar.IsActionInRange then
                local ok, ir = pcall(C_ActionBar.IsActionInRange, slot)
                probeMark("range", ok and probeClassify(ir) or "error")
            end
            local okA, actionType, id = pcall(GetActionInfo, slot)
            local spellID = nil
            if okA and actionType == "spell" then
                spellID = id
            elseif okA and actionType == "macro" and id and GetMacroSpell then
                spellID = GetMacroSpell(id)
            end
            if spellID and not isSecret(spellID) then
                if C_Spell and C_Spell.GetSpellCharges then
                    local ok, info = pcall(C_Spell.GetSpellCharges, spellID)
                    if ok and info ~= nil and not isSecret(info) then
                        probeMark("charges", probeClassify(info.currentCharges))
                    elseif ok and info ~= nil then
                        probeMark("charges", "secret")
                    end
                end
                if C_SpellActivationOverlay and C_SpellActivationOverlay.IsSpellOverlayed then
                    local ok, g = pcall(C_SpellActivationOverlay.IsSpellOverlayed, spellID)
                    probeMark("glow", ok and probeClassify(g) or "error")
                end
            end
        end
    end

    if UnitExists and UnitExists("target") then
        local ok, hp = pcall(UnitHealth, "target")
        probeMark("targetHp", ok and probeClassify(hp) or "error")
        if UnitHealthPercent and CurveConstants and CurveConstants.ScaleTo100 then
            local okP2, pct = pcall(UnitHealthPercent, "target", false, CurveConstants.ScaleTo100)
            probeMark("targetHpPct", okP2 and probeClassify(pct) or "error")
        end
    end

    if C_UnitAuras and C_UnitAuras.GetAuraDataByIndex then
        for i = 1, 40 do
            local ok, aura = pcall(C_UnitAuras.GetAuraDataByIndex, "player", i, "HELPFUL")
            if not ok or aura == nil then break end
            if isSecret(aura) or isSecret(aura.spellId) then
                probeMark("auraList", "secret")
            else
                probeMark("auraList", "ok")
                if not probe.inCombatNow and type(aura.spellId) == "number" and not probe.knownAuraIds[aura.spellId] then
                    probe.knownAuraIds[aura.spellId] = true
                    table.insert(probe.knownAuraList, aura.spellId)
                end
            end
        end
    end
    if C_UnitAuras and C_UnitAuras.GetPlayerAuraBySpellID then
        for i = 1, math.min(5, #probe.knownAuraList) do
            local ok, aura = pcall(C_UnitAuras.GetPlayerAuraBySpellID, probe.knownAuraList[i])
            probeMark("auraById", ok and probeClassify(aura) or "error")
        end
    end

    if IsStealthed then
        local ok, st = pcall(IsStealthed)
        probeMark("stealth", ok and probeClassify(st) or "error")
    end

    -- 自動群怪靠敵方名條：分別檢查仇恨與戰鬥狀態在戰鬥中讀不讀得到（需開啟敵方名條）
    if C_NamePlate and C_NamePlate.GetNamePlates then
        local okP, plates = pcall(C_NamePlate.GetNamePlates, false)
        if okP and type(plates) == "table" then
            for _, plate in ipairs(plates) do
                local unit = plate.namePlateUnitToken or (plate.UnitFrame and plate.UnitFrame.unit)
                if unit then
                    local okA, att = pcall(UnitCanAttack, "player", unit)
                    if okA and not isSecret(att) and att then
                        local okT, th = pcall(UnitThreatSituation, "player", unit)
                        probeMark("plateThreat", okT and (isSecret(th) and "secret" or "ok") or "error")
                        local okC, ic = pcall(UnitAffectingCombat, unit)
                        probeMark("plateCombat", okC and probeClassify(ic) or "error")
                    end
                end
            end
        end
    end

    -- 自動調校靠遊戲內建傷害統計（C_DamageMeter）：官方標註「戰鬥中是秘密值」，這裡確認脫戰後讀不讀得到
    if C_DamageMeter and Enum and Enum.DamageMeterSessionType and Enum.DamageMeterType then
        local guid = UnitGUID and UnitGUID("player")
        local function total(sessionType)
            if not C_DamageMeter.GetCombatSessionSourceFromType then return false, nil end
            local ok, src = pcall(C_DamageMeter.GetCombatSessionSourceFromType, sessionType, Enum.DamageMeterType.DamageDone, guid)
            if not ok then return false, nil end
            if src == nil or isSecret(src) then return true, src end
            return true, src.totalAmount
        end
        local okC, cur = total(Enum.DamageMeterSessionType.Current)
        probeMark("dmgCurrent", okC and probeClassify(cur) or "error")
        local okO, ovr = total(Enum.DamageMeterSessionType.Overall)
        probeMark("dmgOverall", okO and probeClassify(ovr) or "error")
        if C_DamageMeter.GetSessionDurationSeconds then
            local okD, dur = pcall(C_DamageMeter.GetSessionDurationSeconds, Enum.DamageMeterSessionType.Current)
            probeMark("dmgDuration", okD and probeClassify(dur) or "error")
        end
        if not probe.inCombatNow and okC and type(cur) == "number" and not isSecret(cur) then
            probe.lastDamage = cur   -- 脫戰後讀到的數字留著，結果裡一併顯示
        end
    end
end

local function probeVerdict(t)
    local ok, secret, none = t.ok or 0, (t.secret or 0) + (t.error or 0), t.none or 0
    if ok == 0 and secret == 0 then
        return (none > 0) and "|cff94a3b8沒有資料|r" or "|cff94a3b8沒取樣到|r", "nodata"
    end
    if secret == 0 then return "|cff34d399讀得到|r", "readable" end
    if ok == 0 then return "|cfff87171讀不到（秘密值）|r", "secret" end
    return "|cfffbbf24部分讀得到|r", "partial"
end

function NS.StopSecretProbe(silent)
    if not probe then return end
    if probe.ticker then probe.ticker:Cancel() end
    local summary = {}
    if not silent then
        print("|cff38bdf8ESP32AssistBlocks 秘密值檢測結果|r（取樣 " .. probe.samples .. " 次）：")
    end
    for _, c in ipairs(PROBE_CATS) do
        local r = probe.results[c.key]
        local idleText, idleCode = probeVerdict(r.idle)
        local combatText, combatCode = probeVerdict(r.combat)
        summary[c.key] = { label = c.label, idle = idleCode, combat = combatCode, idleCounts = r.idle, combatCounts = r.combat }
        if not silent then
            print(string.format("  %s：戰鬥外 %s／戰鬥中 %s", c.label, idleText, combatText))
        end
    end
    local db = NS.GetAccountConfig and NS.GetAccountConfig() or ESP32AssistBlocksDB
    local build = GetBuildInfo and select(4, GetBuildInfo()) or 0
    db.secretProbe = {
        time = date and date("%Y-%m-%d %H:%M:%S") or "",
        class = playerClassFile(),
        specID = currentSpecID(),
        build = build,
        samples = probe.samples,
        combatSamples = probe.combatSamples,
        results = summary,
        lastDamage = probe.lastDamage,
    }
    if not silent and probe.lastDamage then
        print(string.format("  脫戰後讀到的本場總傷害：%d（可對照遊戲內建傷害統計確認是否正確）", probe.lastDamage))
    end
    if not silent then
        print("|cff38bdf8ESP32AssistBlocks:|r 結果已記錄，輸入 /reload 後會寫進設定檔（Python 端可讀取）。")
    end
    probe = nil
end

function NS.StartSecretProbe(seconds)
    if probe then NS.StopSecretProbe(true) end
    seconds = math.max(10, math.min(600, tonumber(seconds) or 90))
    probe = { samples = 0, combatSamples = 0, results = {}, knownAuraIds = {}, knownAuraList = {} }
    for _, c in ipairs(PROBE_CATS) do
        probe.results[c.key] = { idle = {}, combat = {} }
    end
    local endAt = GetTime() + seconds
    probe.ticker = C_Timer.NewTicker(0.25, function()
        if not probe then return end
        local ok, err = pcall(probeSample)
        if not ok then
            print("|cffff5555ESP32AssistBlocks 檢測錯誤:|r " .. tostring(err))
        end
        if probe and probe.inCombatNow then probe.combatSamples = probe.combatSamples + 1 end
        if probe and GetTime() >= endAt then NS.StopSecretProbe(false) end
    end)
    print(string.format("|cff38bdf8ESP32AssistBlocks:|r 開始秘密值檢測 %d 秒：請先在戰鬥外站幾秒（身上有增益更好），再選木樁打到結束；提早結束輸入 /eab probe stop", seconds))
end

-- 供離線測試使用（遊戲內不會用到）
NS._ab = {
    normalizeRule = normalizeRule,
    getSlotRule = getSlotRule,
    writeSlotRule = writeSlotRule,
    passesConditions = passesConditions,
    evaluateSlot = evaluateSlot,
    formatSlotRuleTag = formatSlotRuleTag,
    describeLiveValues = describeLiveValues,
    probeSample = function() return probeSample() end,
    getProbe = function() return probe end,
}
