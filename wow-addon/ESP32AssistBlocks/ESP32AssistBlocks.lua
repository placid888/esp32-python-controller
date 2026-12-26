-- ESP32AssistBlocks v4.0
-- 整合全 13 職業狀態色塊 + 快捷欄 1~0 純綠燈/純黑底信號條 + 100 個拖放巨集庫 + 登入自動開啟 /chatlog (/eab)
-- 完整支援魔獸 12.x (Midnight 120105) issecretvalue 保護，無任何受保護自動施法動作。

local ADDON_NAME, NS = ...
local _, PLAYER_CLASS = UnitClass("player")

-- 各職業能量與次要資源 Enum ID
local PT_MANA        = Enum.PowerType.Mana         -- 0
local PT_RAGE        = Enum.PowerType.Rage         -- 1
local PT_FOCUS       = Enum.PowerType.Focus        -- 2
local PT_ENERGY      = Enum.PowerType.Energy       -- 3
local PT_COMBO       = Enum.PowerType.ComboPoints  -- 4
local PT_RUNIC       = Enum.PowerType.RunicPower   -- 6
local PT_SOULSHARDS  = Enum.PowerType.SoulShards   -- 7
local PT_HOLYPOWER   = Enum.PowerType.HolyPower    -- 9
local PT_CHI         = Enum.PowerType.Chi          -- 12
local PT_ARCANE      = Enum.PowerType.ArcaneCharges-- 16
local PT_FURY        = Enum.PowerType.Fury         -- 17
local PT_ESSENCE     = Enum.PowerType.Essence      -- 19

-- 全 13 職業預設偵測法術與門檻
local CLASS_PRESETS = {
    MAGE        = { label = "法師",     proc1 = 30455,  proc2 = 44614,  cd1 = 11426,  mark = 0,      selfBuff = 11426,  interrupt = 2139,   interruptCd = 24, markOn = false, powerType = PT_ARCANE,     resThr = 4,  execPct = 30 },
    HUNTER      = { label = "獵人",     proc1 = 217200, proc2 = 53351,  cd1 = 19574,  mark = 257284, selfBuff = 0,      interrupt = 147362, interruptCd = 24, markOn = true,  powerType = PT_FOCUS,      resThr = 80, execPct = 20 },
    WARRIOR     = { label = "戰士",     proc1 = 163201, proc2 = 7384,   cd1 = 1719,   mark = 0,      selfBuff = 6673,   interrupt = 6552,   interruptCd = 15, markOn = false, powerType = PT_RAGE,       resThr = 80, execPct = 20, snare = 1715, snareHpPct = 30, snareDuration = 12, snareOn = true },
    PALADIN     = { label = "聖騎士",   proc1 = 85256,  proc2 = 24275,  cd1 = 31884,  mark = 0,      selfBuff = 465,    interrupt = 96231,  interruptCd = 15, markOn = false, powerType = PT_HOLYPOWER,  resThr = 3,  execPct = 20 },
    ROGUE       = { label = "盜賊",     proc1 = 196819, proc2 = 315496, cd1 = 13750,  mark = 0,      selfBuff = 315496, interrupt = 1766,   interruptCd = 15, markOn = false, powerType = PT_COMBO,      resThr = 5,  execPct = 20 },
    WARLOCK     = { label = "術士",     proc1 = 116858, proc2 = 105174, cd1 = 104773, mark = 172,    selfBuff = 0,      interrupt = 19647,  interruptCd = 24, markOn = false, powerType = PT_SOULSHARDS, resThr = 3,  execPct = 20 },
    DRUID       = { label = "德魯伊",   proc1 = 78674,  proc2 = 22568,  cd1 = 22812,  mark = 164812, selfBuff = 1126,   interrupt = 106839, interruptCd = 15, markOn = false, powerType = PT_COMBO,      resThr = 5,  execPct = 20 },
    PRIEST      = { label = "牧師",     proc1 = 8092,   proc2 = 32379,  cd1 = 17,     mark = 589,    selfBuff = 21562,  interrupt = 15487,  interruptCd = 45, markOn = false, powerType = PT_MANA,       resThr = 80, execPct = 20 },
    SHAMAN      = { label = "薩滿",     proc1 = 51505,  proc2 = 8042,   cd1 = 108271, mark = 188389, selfBuff = 192106, interrupt = 57994,  interruptCd = 12, markOn = false, powerType = PT_MANA,       resThr = 80, execPct = 20 },
    DEATHKNIGHT = { label = "死亡騎士", proc1 = 49184,  proc2 = 49020,  cd1 = 48792,  mark = 55095,  selfBuff = 195181, interrupt = 47528,  interruptCd = 15, markOn = false, powerType = PT_RUNIC,      resThr = 75, execPct = 35 },
    MONK        = { label = "武僧",     proc1 = 107428, proc2 = 100784, cd1 = 115203, mark = 0,      selfBuff = 0,      interrupt = 116705, interruptCd = 15, markOn = false, powerType = PT_CHI,        resThr = 4,  execPct = 20 },
    DEMONHUNTER = { label = "惡魔獵人", proc1 = 162794, proc2 = 188499, cd1 = 198589, mark = 0,      selfBuff = 0,      interrupt = 183752, interruptCd = 15, markOn = false, powerType = PT_FURY,       resThr = 80, execPct = 20 },
    EVOKER      = { label = "喚能師",   proc1 = 356995, proc2 = 357211, cd1 = 363916, mark = 0,      selfBuff = 364342, interrupt = 351338, interruptCd = 20, markOn = false, powerType = PT_ESSENCE,    resThr = 3,  execPct = 20 },
}

-- 第一排 13 個全職業共用狀態/觸發色塊（固定 20x20、Y=166、X=24 起每隔 28px，避開 Details 與名條）
local DEFAULT_BLOCKS = {
    { key = "combat",    name = "進戰狀態 (Combat)",      x = 24,  y = 166, r = 1.0, g = 0.0,  b = 0.0,  defaultOn = true  }, -- Python Node_Combat
    { key = "mark",      name = "目標印記/DoT (Mark)",    x = 52,  y = 166, r = 0.0, g = 1.0,  b = 0.0,  defaultOn = false }, -- Python Node_Mark
    { key = "target",    name = "敵對目標 (Target)",      x = 80,  y = 166, r = 1.0, g = 1.0,  b = 1.0,  defaultOn = true  }, -- Python Node_Target
    { key = "proc1",     name = "核心觸發 1 (Proc 1)",    x = 108, y = 166, r = 1.0, g = 1.0,  b = 0.0,  defaultOn = true  }, -- 觸發黃
    { key = "interrupt", name = "自動斷法 (Interrupt)",   x = 136, y = 166, r = 1.0, g = 0.5,  b = 0.0,  defaultOn = true  }, -- 斷法橘
    { key = "proc2",     name = "核心觸發 2 (Proc 2)",    x = 164, y = 166, r = 0.0, g = 1.0,  b = 1.0,  defaultOn = false }, -- 觸發青
    { key = "boss",      name = "高血量/王 (Boss)",       x = 192, y = 166, r = 1.0, g = 0.0,  b = 1.0,  defaultOn = false }, -- Python boss_priority
    { key = "cd1",       name = "冷卻就緒技 (CD Ready)",  x = 220, y = 166, r = 0.0, g = 0.5,  b = 1.0,  defaultOn = false }, -- 自訂冷卻技
    { key = "lowhp",     name = "自身低血量 (Low HP)",    x = 248, y = 166, r = 1.0, g = 0.0,  b = 0.5,  defaultOn = false }, -- 保命血線
    { key = "resource",  name = "滿能/連擊點 (Resource)", x = 276, y = 166, r = 0.5, g = 1.0,  b = 0.0,  defaultOn = false }, -- 資源滿點
    { key = "execute",   name = "目標斬殺線 (Execute)",   x = 304, y = 166, r = 1.0, g = 0.25, b = 0.25, defaultOn = false }, -- 斬殺線
    { key = "selfbuff",  name = "缺自身護盾/Buff (Buff)", x = 332, y = 166, r = 1.0, g = 0.78, b = 0.0,  defaultOn = false }, -- 缺自身護盾
    { key = "snare",     name = "防逃跑/緩速 (Snare)",    x = 360, y = 166, r = 0.0, g = 0.0,  b = 1.0,  defaultOn = false }, -- 防逃跑斷筋純藍
    { key = "heartbeat", name = "心跳閃爍 (Heartbeat)",   x = 392, y = 166, r = 1.0, g = 1.0,  b = 1.0,  defaultOn = true, fixedSize = 24 }, -- 24x24 白/橘交替心跳
}

local DEFAULT_BLOCK_SIZE = 20

-- 執行期間狀態（12.x secret-safe）
local moveMode = false
local testUntil = 0
local testErrorUntil = 0
local heartbeatToggle = false
local lastErrPrintAt = {}
local glowingSpells = {}
local targetCasting = false
local targetUninterruptible = false
local castStartTime = 0
local interruptReadyAt = 0
local targetFleeing = false
local targetFleeTime = 0
local snareAppliedUntil = 0

local blockFrames = {}
local uiFrame = nil
local uiRefs = {}
local dbClass = nil

-- 檢查數值是否為魔獸 12.x 受限制秘密值
local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end
NS.IsSecret = isSecret

-- 實體螢幕像素座標 <-> WoW UI 座標換算
local function physToUi(px, py)
    local sw, sh = GetPhysicalScreenSize()
    local uw, uh = UIParent:GetWidth(), UIParent:GetHeight()
    return px * (uw / sw), py * (uh / sh)
end
NS.PhysToUi = physToUi

local function uiToPhys(ux, uy)
    local sw, sh = GetPhysicalScreenSize()
    local uw, uh = UIParent:GetWidth(), UIParent:GetHeight()
    return math.floor(ux * (sw / uw) + 0.5), math.floor(uy * (sh / uh) + 0.5)
end
NS.UiToPhys = uiToPhys

-- 供子模組存取帳號層級設定
function NS.GetAccountConfig()
    if type(ESP32AssistBlocksDB) ~= "table" then ESP32AssistBlocksDB = {} end
    return ESP32AssistBlocksDB
end

local function getClassPreset()
    return CLASS_PRESETS[PLAYER_CLASS] or {
        label = PLAYER_CLASS or "通用", proc1 = 0, proc2 = 0, cd1 = 0, mark = 0,
        selfBuff = 0, interrupt = 0, interruptCd = 24, markOn = false,
        powerType = PT_MANA, resThr = 80, execPct = 20,
        snare = 0, snareHpPct = 30, snareDuration = 12, snareOn = false,
    }
end

-- 初始化與資料庫版本升級（v4.1：新增第 13 顆防逃跑緩速色塊與雙保險參數）
local function ensureDB()
    if type(ESP32AssistBlocksDB) ~= "table" then ESP32AssistBlocksDB = {} end
    if type(ESP32AssistBlocksDB.classes) ~= "table" then ESP32AssistBlocksDB.classes = {} end

    -- 帳號層級預設：快捷欄 1~0 綠燈條 (Y=194) 與自動聊天紀錄
    if type(ESP32AssistBlocksDB.actionBar) ~= "table" then
        ESP32AssistBlocksDB.actionBar = {}
    end
    local ab = ESP32AssistBlocksDB.actionBar
    if ab.enabled == nil then ab.enabled = true end
    ab.startX = tonumber(ab.startX) or 24
    ab.stepX = tonumber(ab.stepX) or 28
    ab.y = tonumber(ab.y) or 194
    ab.size = tonumber(ab.size) or DEFAULT_BLOCK_SIZE
    if ab.ignoreGcd == nil then ab.ignoreGcd = true end
    if ESP32AssistBlocksDB.autoChatLog == nil then ESP32AssistBlocksDB.autoChatLog = true end

    local preset = getClassPreset()
    if type(ESP32AssistBlocksDB.classes[PLAYER_CLASS]) ~= "table" then
        ESP32AssistBlocksDB.classes[PLAYER_CLASS] = {
            proc1Spell = preset.proc1,
            proc2Spell = preset.proc2,
            cd1Spell = preset.cd1,
            markSpell = preset.mark,
            selfBuffSpell = preset.selfBuff,
            lowHpPct = 50,
            resThreshold = preset.resThr,
            execPct = preset.execPct,
            interruptSpell = preset.interrupt,
            interruptCd = preset.interruptCd,
            interruptDelayMs = 350,
            snareSpell = preset.snare or 0,
            snareHpPct = preset.snareHpPct or 30,
            snareDuration = preset.snareDuration or 12,
            blockSize = DEFAULT_BLOCK_SIZE,
            blocks = {},
        }
    end
    local c = ESP32AssistBlocksDB.classes[PLAYER_CLASS]
    c.proc1Spell = tonumber(c.proc1Spell) or preset.proc1
    c.proc2Spell = tonumber(c.proc2Spell) or preset.proc2
    c.cd1Spell = tonumber(c.cd1Spell) or preset.cd1
    c.markSpell = tonumber(c.markSpell) or preset.mark
    c.selfBuffSpell = tonumber(c.selfBuffSpell) or preset.selfBuff
    c.lowHpPct = tonumber(c.lowHpPct) or 50
    c.resThreshold = tonumber(c.resThreshold) or preset.resThr
    c.execPct = tonumber(c.execPct) or preset.execPct
    c.interruptSpell = tonumber(c.interruptSpell) or preset.interrupt
    c.interruptCd = tonumber(c.interruptCd) or preset.interruptCd
    c.interruptDelayMs = tonumber(c.interruptDelayMs) or 350
    c.snareSpell = tonumber(c.snareSpell) or (preset.snare or 0)
    c.snareHpPct = tonumber(c.snareHpPct) or (preset.snareHpPct or 30)
    c.snareDuration = tonumber(c.snareDuration) or (preset.snareDuration or 12)
    c.blockSize = tonumber(c.blockSize) or DEFAULT_BLOCK_SIZE
    if type(c.blocks) ~= "table" then c.blocks = {} end
    for _, def in ipairs(DEFAULT_BLOCKS) do
        if type(c.blocks[def.key]) ~= "table" then
            local on = def.defaultOn
            if def.key == "mark" then
                on = preset.markOn and true or false
            elseif def.key == "snare" then
                on = preset.snareOn and true or false
            end
            c.blocks[def.key] = { enabled = on, x = def.x, y = def.y }
        end
    end

    -- Schema v40 升級：遍歷並重設所有已存職業的座標至無遮擋安全區 (24..360, 166) 與尺寸 20px
    if (ESP32AssistBlocksDB.schemaVer or 0) < 40 then
        for clsKey, clsTbl in pairs(ESP32AssistBlocksDB.classes) do
            if type(clsTbl) == "table" then
                clsTbl.blockSize = DEFAULT_BLOCK_SIZE
                if type(clsTbl.blocks) ~= "table" then clsTbl.blocks = {} end
                local clsPreset = CLASS_PRESETS[clsKey]
                for _, def in ipairs(DEFAULT_BLOCKS) do
                    if type(clsTbl.blocks[def.key]) ~= "table" then
                        local on = def.defaultOn
                        if def.key == "mark" and clsPreset then
                            on = clsPreset.markOn and true or false
                        elseif def.key == "snare" and clsPreset then
                            on = clsPreset.snareOn and true or false
                        end
                        clsTbl.blocks[def.key] = { enabled = on, x = def.x, y = def.y }
                    else
                        clsTbl.blocks[def.key].x = def.x
                        clsTbl.blocks[def.key].y = def.y
                    end
                end
                clsTbl.blocks.combat.enabled = true
                clsTbl.blocks.target.enabled = true
                if clsPreset and clsPreset.markOn then
                    clsTbl.blocks.mark.enabled = true
                end
            end
        end
        ab.startX = 24
        ab.stepX = 28
        ab.y = 194
        ab.size = DEFAULT_BLOCK_SIZE
        ESP32AssistBlocksDB.schemaVer = 40
    end

    -- Schema v41 升級：為既有角色資料補齊防逃跑緩速色塊 (360, 166) 與預設法術，戰士自動啟用斷筋
    if (ESP32AssistBlocksDB.schemaVer or 0) < 41 then
        for clsKey, clsTbl in pairs(ESP32AssistBlocksDB.classes) do
            if type(clsTbl) == "table" then
                local clsPreset = CLASS_PRESETS[clsKey]
                clsTbl.snareSpell = tonumber(clsTbl.snareSpell) or (clsPreset and clsPreset.snare or 0)
                clsTbl.snareHpPct = tonumber(clsTbl.snareHpPct) or (clsPreset and clsPreset.snareHpPct or 30)
                clsTbl.snareDuration = tonumber(clsTbl.snareDuration) or (clsPreset and clsPreset.snareDuration or 12)
                if type(clsTbl.blocks) ~= "table" then clsTbl.blocks = {} end
                if type(clsTbl.blocks.snare) ~= "table" then
                    local snareOn = (clsPreset and clsPreset.snareOn) and true or false
                    clsTbl.blocks.snare = { enabled = snareOn, x = 360, y = 166 }
                elseif clsKey == "WARRIOR" then
                    clsTbl.blocks.snare.enabled = true
                    clsTbl.blocks.snare.x = 360
                    clsTbl.blocks.snare.y = 166
                end
            end
        end
        ESP32AssistBlocksDB.schemaVer = 41
    end

    dbClass = c
end

local function applyBlockGeometry(key)
    local f = blockFrames[key]
    if not f or not dbClass then return end
    local cfg = dbClass.blocks[key]
    local sz = (key == "heartbeat") and 24 or (dbClass.blockSize or DEFAULT_BLOCK_SIZE)
    local bw, bh = physToUi(sz, sz)
    local ux, uy = physToUi(cfg.x, cfg.y)
    f:SetSize(bw, bh)
    f:ClearAllPoints()
    f:SetPoint("CENTER", UIParent, "TOPLEFT", ux, -uy)
    if uiRefs.coordLabels and uiRefs.coordLabels[key] then
        uiRefs.coordLabels[key]:SetText(string.format("(%d, %d)", cfg.x, cfg.y))
    end
end

local function createBlocks()
    for _, def in ipairs(DEFAULT_BLOCKS) do
        local f = CreateFrame("Frame", "EAB_Block_" .. def.key, UIParent)
        f:SetFrameStrata("TOOLTIP")
        f:SetClampedToScreen(true)
        f:SetClipsChildren(true)

        local tex = f:CreateTexture(nil, "OVERLAY")
        tex:SetAllPoints(f)
        tex:SetColorTexture(def.r, def.g, def.b, 1)
        f.tex = tex

        -- WoW 12.1 (Midnight) 原生 StatusBar 秘密值血量遮罩（專用於低血量色塊，戰鬥中不受 Secret Value 限制）
        if def.key == "lowhp" then
            local mask = CreateFrame("StatusBar", nil, f)
            mask:SetFrameLevel(f:GetFrameLevel() + 2)
            mask:SetStatusBarTexture("Interface\\Buttons\\WHITE8X8")
            mask:SetStatusBarColor(0, 0, 0, 1)
            mask:SetMinMaxValues(0, 1)
            mask:SetValue(1)
            mask:EnableMouse(false)
            mask:Hide()
            f.hpMask = mask
        end

        f:SetMovable(true)
        f:RegisterForDrag("LeftButton")
        f:SetScript("OnDragStart", function(self)
            if moveMode then self:StartMoving() end
        end)
        f:SetScript("OnDragStop", function(self)
            self:StopMovingOrSizing()
            local cx, cy = self:GetCenter()
            local uh = UIParent:GetHeight()
            local newX, newY = uiToPhys(cx, uh - cy)
            dbClass.blocks[def.key].x = newX
            dbClass.blocks[def.key].y = newY
            applyBlockGeometry(def.key)
            print(string.format("|cff38bdf8ESP32AssistBlocks:|r %s 新座標 = (%d, %d)", def.name, newX, newY))
        end)
        f:EnableMouse(false)
        f:Hide()
        blockFrames[def.key] = f
        applyBlockGeometry(def.key)
    end
end

local function isSpellProcced(spellID)
    if not spellID or spellID <= 0 then return false end
    if glowingSpells[spellID] then return true end
    if C_SpellActivationOverlay and C_SpellActivationOverlay.IsSpellOverlayed then
        local ok, val = pcall(C_SpellActivationOverlay.IsSpellOverlayed, spellID)
        if ok and not isSecret(val) and val then return true end
    end
    return false
end

local function isSpellReady(spellID)
    if not spellID or spellID <= 0 then return false end
    if C_Spell and C_Spell.GetSpellCooldown then
        local ok, cd = pcall(C_Spell.GetSpellCooldown, spellID)
        if ok and cd and not isSecret(cd) and not isSecret(cd.duration) and cd.duration then
            return cd.duration <= 1.5
        end
    end
    return false
end

local function hasTargetDebuff(spellID)
    if not spellID or spellID <= 0 then return false end
    if not UnitExists("target") or UnitIsDead("target") then return false end
    if C_UnitAuras and C_UnitAuras.GetAuraDataByIndex then
        for i = 1, 40 do
            local ok, aura = pcall(C_UnitAuras.GetAuraDataByIndex, "target", i, "HARMFUL")
            if not ok or not aura then break end
            if not isSecret(aura.spellId) and aura.spellId == spellID then
                return true
            end
        end
    end
    return false
end

local function isMissingSelfBuff(spellID)
    if not spellID or spellID <= 0 then return false end
    if UnitIsDeadOrGhost("player") then return false end
    if C_UnitAuras and C_UnitAuras.GetPlayerAuraBySpellID then
        local ok, aura = pcall(C_UnitAuras.GetPlayerAuraBySpellID, spellID)
        if ok and not isSecret(aura) then
            return aura == nil
        end
    end
    return false
end

local function isLowHp()
    local pct = dbClass.lowHpPct or 50
    local ok, low = pcall(function()
        local hp, maxHp = UnitHealth("player"), UnitHealthMax("player")
        if isSecret(hp) or isSecret(maxHp) or maxHp <= 0 then return false end
        return (hp / maxHp) * 100 <= pct
    end)
    return ok and low
end

local function isTargetExecute()
    if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then
        return false
    end
    local pct = dbClass.execPct or 20
    local ok, hit = pcall(function()
        local hp, maxHp = UnitHealth("target"), UnitHealthMax("target")
        if isSecret(hp) or isSecret(maxHp) or maxHp <= 0 then return false end
        return (hp / maxHp) * 100 <= pct
    end)
    return ok and hit
end

local function isResourceFull()
    local preset = getClassPreset()
    local pt = preset.powerType
    local thr = dbClass.resThreshold or preset.resThr or 80
    local ok, hit = pcall(function()
        local cur = UnitPower("player", pt)
        local mx  = UnitPowerMax("player", pt)
        if isSecret(cur) or isSecret(mx) or mx <= 0 then return false end
        if mx <= 10 then
            return cur >= thr
        end
        return (cur / mx) * 100 >= thr
    end)
    return ok and hit
end

local function isInterruptReady()
    local spellID = dbClass.interruptSpell or 0
    if spellID <= 0 then return false end
    if GetTime() < interruptReadyAt then return false end
    if C_Spell and C_Spell.GetSpellCooldown then
        local ok, cd = pcall(C_Spell.GetSpellCooldown, spellID)
        if ok and cd and not isSecret(cd) and not isSecret(cd.duration) and cd.duration then
            if cd.duration > 1.5 then return false end
        end
    end
    return true
end

-- 判斷目標是否為可逃跑的人型生物（排除世界首領，避免受秘密值影響）
local function isHumanoidTarget()
    if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then
        return false
    end
    local cls = UnitClassification("target")
    if cls == "worldboss" then return false end
    local ok, ctype = pcall(UnitCreatureType, "target")
    if not ok or isSecret(ctype) or type(ctype) ~= "string" then
        return false
    end
    return ctype == "人型生物" or ctype == "Humanoid"
end

-- 方案 2（低血線預防性緩速）：進戰且目標為人型生物，血量降至設定百分比以下時觸發
local function isTargetSnareHp()
    if UnitAffectingCombat("player") ~= true then return false end
    if not isHumanoidTarget() then return false end
    local pct = (dbClass and dbClass.snareHpPct) or 30
    local ok, hit = pcall(function()
        local hp, maxHp = UnitHealth("target"), UnitHealthMax("target")
        if isSecret(hp) or isSecret(maxHp) or maxHp <= 0 then return false end
        local curPct = (hp / maxHp) * 100
        return curPct > 0 and curPct <= pct
    end)
    return ok and hit
end

-- 檢查緩速技能是否實際可施放（避免怒氣不足、超出近戰 5 碼或已上過緩速時重複亮燈卡招）
local function isSnareCastable(spellID)
    if not spellID or spellID <= 0 then return false end
    -- 若剛對當前目標施放過且尚在鎖定期間，或目標身上已有該減益，則不再亮燈
    if GetTime() < snareAppliedUntil then return false end
    if hasTargetDebuff(spellID) then return false end
    -- 檢查怒氣與法術可用狀態，怒氣不足時立刻熄燈以免卡住主要輸出循環
    if C_Spell and C_Spell.IsSpellUsable then
        local ok, usable, oom = pcall(C_Spell.IsSpellUsable, spellID)
        if ok then
            if isSecret(usable) or isSecret(oom) then return false end
            if not usable or oom then return false end
        end
    end
    -- 檢查是否位於近戰射程內，超出射程則熄燈避免卡住衝鋒
    if C_Spell and C_Spell.IsSpellInRange then
        local ok, inRange = pcall(C_Spell.IsSpellInRange, spellID, "target")
        if ok and not isSecret(inRange) and (inRange == false or inRange == 0) then
            return false
        end
    end
    return isSpellReady(spellID)
end

local function getSpellDisplayName(spellID)
    if not spellID or spellID <= 0 then return nil end
    if C_Spell and C_Spell.GetSpellName then
        local ok, name = pcall(C_Spell.GetSpellName, spellID)
        if ok and type(name) == "string" and name ~= "" then return name end
    end
    if GetSpellInfo then
        local ok, name = pcall(GetSpellInfo, spellID)
        if ok and type(name) == "string" and name ~= "" then return name end
    end
    return nil
end

local function isUnitHpBelow(unit, pct)
    if not UnitExists(unit) or UnitIsDeadOrGhost(unit) then return false end
    local ok, res = pcall(function()
        local cur, mx = UnitHealth(unit), UnitHealthMax(unit)
        if isSecret(cur) or isSecret(mx) or not mx or mx <= 0 then return false end
        return (cur / mx) * 100.0 <= pct
    end)
    return ok and res
end

local function isUnitHpAbove(unit, pct)
    if not UnitExists(unit) or UnitIsDeadOrGhost(unit) then return false end
    local ok, res = pcall(function()
        local cur, mx = UnitHealth(unit), UnitHealthMax(unit)
        if isSecret(cur) or isSecret(mx) or not mx or mx <= 0 then return false end
        return (cur / mx) * 100.0 >= pct
    end)
    return ok and res
end

local function isPlayerManaBelow(pct)
    local ok, res = pcall(function()
        local cur, mx = UnitPower("player", PT_MANA), UnitPowerMax("player", PT_MANA)
        if isSecret(cur) or isSecret(mx) or not mx or mx <= 0 then return false end
        return (cur / mx) * 100.0 <= pct
    end)
    return ok and res
end

local function isTrinketReady(invSlot)
    local ok, res = pcall(function()
        local itemID = GetInventoryItemID("player", invSlot)
        if not itemID then return false end
        local start, duration, enable
        if C_Container and C_Container.GetItemCooldown then
            start, duration, enable = C_Container.GetItemCooldown(itemID)
        elseif GetInventoryItemCooldown then
            start, duration, enable = GetInventoryItemCooldown("player", invSlot)
        end
        if isSecret(start) or isSecret(duration) then return false end
        return (enable ~= 0) and (not duration or duration <= 1.5)
    end)
    return ok and res
end

local function getSpellChargesCount(spellID)
    if not spellID or spellID <= 0 then return 0 end
    local ok, cnt = pcall(function()
        if C_Spell and C_Spell.GetSpellCharges then
            local info = C_Spell.GetSpellCharges(spellID)
            if info and not isSecret(info) and not isSecret(info.currentCharges) then
                return tonumber(info.currentCharges) or 0
            end
        end
        return 0
    end)
    return (ok and cnt) or 0
end

local function getSelfBuffStacks(spellID)
    if not spellID or spellID <= 0 then return 0 end
    local ok, cnt = pcall(function()
        if C_UnitAuras and C_UnitAuras.GetPlayerAuraBySpellID then
            local aura = C_UnitAuras.GetPlayerAuraBySpellID(spellID)
            if aura and not isSecret(aura) then
                local apps = aura.applications
                if isSecret(apps) then return 1 end
                return math.max(1, tonumber(apps) or 1)
            end
        end
        return 0
    end)
    return (ok and cnt) or 0
end

local function isSpellUsableNow(spellID)
    if not spellID or spellID <= 0 then return false end
    local ok, res = pcall(function()
        if C_Spell and C_Spell.IsSpellUsable then
            local u, oom = C_Spell.IsSpellUsable(spellID)
            if isSecret(u) or isSecret(oom) then return false end
            if not u or oom then return false end
        end
        if C_Spell and C_Spell.IsSpellInRange and UnitExists("target") then
            local ir = C_Spell.IsSpellInRange(spellID, "target")
            if not isSecret(ir) and ir == false then return false end
        end
        return isSpellReady(spellID)
    end)
    return ok and res
end

local function targetHasHelpfulAura(wantDispelType, wantSpellID)
    if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then
        return false
    end
    local ok, found = pcall(function()
        if C_UnitAuras and C_UnitAuras.GetAuraDataByIndex then
            for i = 1, 40 do
                local aura = C_UnitAuras.GetAuraDataByIndex("target", i, "HELPFUL")
                if not aura then break end
                if not isSecret(aura) then
                    if wantSpellID and wantSpellID > 0 then
                        if not isSecret(aura.spellId) and aura.spellId == wantSpellID then
                            return true
                        end
                    elseif wantDispelType then
                        if not isSecret(aura.dispelName) and aura.dispelName == wantDispelType then
                            return true
                        end
                    end
                end
            end
        end
        return false
    end)
    return ok and found
end

local function isAnyPartyLowHp(pct)
    if not IsInGroup or not IsInGroup() then return false end
    local num = GetNumSubgroupMembers and GetNumSubgroupMembers() or 0
    for i = 1, math.min(4, num) do
        if isUnitHpBelow("party" .. i, pct) then
            return true
        end
    end
    return false
end

-- 附近交戰中的敵人數（自動群怪用）：看畫面上的敵方名條，只算活著、可攻擊而且已經交戰的。
-- 交戰判定先看仇恨表（UnitThreatSituation：我在牠的仇恨表上），讀不到再看牠是否在戰鬥中；
-- 12.x 戰鬥中兩者都是秘密值時保守算進去（名條在畫面附近多半就是正在打的怪），unknown 另外回報給 /eab probe。
local function countEngagedEnemies()
    if not C_NamePlate or not C_NamePlate.GetNamePlates then return 0, 0 end
    local okP, plates = pcall(C_NamePlate.GetNamePlates, false)
    if not okP or type(plates) ~= "table" then return 0, 0 end
    local n, unknown = 0, 0
    for _, plate in ipairs(plates) do
        local unit = plate.namePlateUnitToken or (plate.UnitFrame and plate.UnitFrame.unit)
        if unit and UnitExists(unit) then
            local okA, attackable = pcall(UnitCanAttack, "player", unit)
            local okD, dead = pcall(UnitIsDead, unit)
            local alive = not (okD and not isSecret(dead) and dead)
            if okA and not isSecret(attackable) and attackable and alive then
                local okT, threat = pcall(UnitThreatSituation, "player", unit)
                if okT and not isSecret(threat) then
                    if threat ~= nil then n = n + 1 end
                else
                    local okC, inCombat = pcall(UnitAffectingCombat, unit)
                    if okC and not isSecret(inCombat) then
                        if inCombat then n = n + 1 end
                    else
                        n = n + 1
                        unknown = unknown + 1
                    end
                end
            end
        end
    end
    return n, unknown
end
NS.CountEngagedEnemies = countEngagedEnemies

local function evalCondition(key, cfg)
    local cSpell = cfg and tonumber(cfg.spellId) or nil
    local cPct = cfg and tonumber(cfg.pct) or nil
    local cExtra = cfg and tonumber(cfg.extraVal) or nil

    if key == "combat" then
        return UnitAffectingCombat("player") == true
    elseif key == "target" then
        return UnitExists("target") and not UnitIsDead("target") and UnitCanAttack("player", "target")
    elseif key == "friendly_target" then
        return UnitExists("target") and not UnitIsDead("target") and UnitIsFriend("player", "target")
    elseif key == "mark" then
        return hasTargetDebuff(cSpell or dbClass.markSpell)
    elseif key == "missing_dot" then
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then return false end
        local sid = cSpell or dbClass.markSpell
        if not sid or sid <= 0 then return false end
        return not hasTargetDebuff(sid)
    elseif key == "lowhp" then
        return cPct and isUnitHpBelow("player", cPct) or isLowHp()
    elseif key == "lowmana" then
        return isPlayerManaBelow(cPct or 35)
    elseif key == "cd1" then
        return isSpellReady(cSpell or dbClass.cd1Spell)
    elseif key == "spell_usable" then
        return isSpellUsableNow(cSpell or dbClass.cd1Spell)
    elseif key == "spell_charges" then
        return getSpellChargesCount(cSpell or dbClass.proc1Spell) >= (cExtra or 2)
    elseif key == "trinket1" then
        return isTrinketReady(13)
    elseif key == "trinket2" then
        return isTrinketReady(14)
    elseif key == "proc1" then
        return isSpellProcced(cSpell or dbClass.proc1Spell)
    elseif key == "proc2" then
        return isSpellProcced(cSpell or dbClass.proc2Spell)
    elseif key == "resource" then
        if cPct then
            local ok, res = pcall(function()
                local p = getClassPreset()
                local cur, mx = UnitPower("player", p.powerType), UnitPowerMax("player", p.powerType)
                if isSecret(cur) or isSecret(mx) or not mx or mx <= 0 then return false end
                if mx <= 20 then return cur >= cPct end
                return (cur / mx) * 100.0 >= cPct
            end)
            return ok and res
        end
        return isResourceFull()
    elseif key == "execute" then
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then return false end
        return cPct and isUnitHpBelow("target", cPct) or isTargetExecute()
    elseif key == "target_highhp" then
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then return false end
        return isUnitHpAbove("target", cPct or 80)
    elseif key == "selfbuff" then
        return isMissingSelfBuff(cSpell or dbClass.selfBuffSpell)
    elseif key == "has_buff" then
        return getSelfBuffStacks(cSpell or dbClass.selfBuffSpell) >= 1
    elseif key == "buff_stacks" then
        return getSelfBuffStacks(cSpell or dbClass.selfBuffSpell) >= (cExtra or 3)
    elseif key == "target_casting" then
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then return false end
        local ok, casting = pcall(function()
            return (UnitCastingInfo("target") ~= nil) or (UnitChannelInfo("target") ~= nil)
        end)
        return ok and casting
    elseif key == "target_aggro" then
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then return false end
        local ok, aggro = pcall(function()
            return UnitIsUnit("targettarget", "player") == true
        end)
        return ok and aggro
    elseif key == "casting" then
        local ok, casting = pcall(function()
            return (UnitCastingInfo("player") ~= nil) or (UnitChannelInfo("player") ~= nil)
        end)
        return ok and casting
    elseif key == "moving" then
        local ok, spd = pcall(GetUnitSpeed, "player")
        return ok and (not isSecret(spd)) and (tonumber(spd) or 0) > 0
    elseif key == "stealthed" then
        return IsStealthed and (IsStealthed() == true) or false
    elseif key == "mounted" then
        return IsMounted and (IsMounted() == true) or false
    elseif key == "no_pet" then
        return (not UnitExists("pet")) or (UnitIsDead("pet") == true)
    elseif key == "party_lowhp" then
        return isAnyPartyLowHp(cPct or 70)
    elseif key == "in_group" then
        return (IsInGroup and IsInGroup() == true) or (IsInRaid and IsInRaid() == true) or false
    elseif key == "in_instance" then
        local ok, inInst = pcall(IsInInstance)
        return ok and (inInst == true)
    elseif key == "enemy_count" then
        return countEngagedEnemies() >= (cPct or 3)
    elseif key == "target_magic_buff" then
        return targetHasHelpfulAura("Magic", nil)
    elseif key == "target_enrage" then
        return targetHasHelpfulAura("Enrage", nil)
    elseif key == "target_buff" then
        return targetHasHelpfulAura(nil, cSpell or 0)
    elseif key == "interrupt" then
        if not targetCasting or targetUninterruptible then return false end
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then
            targetCasting = false
            return false
        end
        local elapsed = GetTime() - castStartTime
        if elapsed > 8.0 then
            targetCasting = false
            return false
        end
        local delayMs = cExtra or dbClass.interruptDelayMs or 350
        if elapsed < (delayMs / 1000.0) then
            return false
        end
        return cSpell and isSpellReady(cSpell) or isInterruptReady()
    elseif key == "snare" then
        -- 方案 1 + 2 雙保險防逃跑：抓到逃跑表情或人型怪低血線時，確認可施放即亮純藍燈
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then
            targetFleeing = false
            return false
        end
        if targetFleeing and (GetTime() - targetFleeTime > 8.0) then
            targetFleeing = false
        end
        local hpOk = cExtra and isUnitHpBelow("target", cExtra) or isTargetSnareHp()
        if not (targetFleeing or hpOk) then
            return false
        end
        return isSnareCastable(cSpell or dbClass.snareSpell)
    elseif key == "boss" then
        if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then
            return false
        end
        local c = UnitClassification("target")
        if c == "worldboss" or c == "elite" or c == "rareelite" then return true end
        local ok, big = pcall(function()
            local th, ph = UnitHealthMax("target"), UnitHealthMax("player")
            if isSecret(th) or isSecret(ph) then return false end
            return ph > 0 and th >= ph * 3
        end)
        return ok and big
    end
    return false
end

-- 目前畫面上其他色塊佔用的範圍（實體像素），給身分色塊檢查是否重疊
function NS.ListOccupiedRects()
    local out = {}
    if not dbClass then return out end
    for _, def in ipairs(DEFAULT_BLOCKS) do
        local cfg = dbClass.blocks[def.key]
        if cfg and (cfg.enabled or def.key == "heartbeat") then
            local sz = (def.key == "heartbeat") and 24 or (dbClass.blockSize or DEFAULT_BLOCK_SIZE)
            out[#out + 1] = { name = def.name, x = cfg.x - sz / 2, y = cfg.y - sz / 2, w = sz, h = sz }
        end
    end
    if NS.ListActionBarRects then
        for _, r in ipairs(NS.ListActionBarRects()) do out[#out + 1] = r end
    end
    return out
end

local function setMoveMode(on)
    moveMode = on
    for _, def in ipairs(DEFAULT_BLOCKS) do
        local f = blockFrames[def.key]
        if f then
            f:EnableMouse(on)
            if on and dbClass.blocks[def.key].enabled then
                f:Show()
            elseif not on then
                f:Hide()
            end
        end
    end
    if NS.SetActionBarMoveMode then
        NS.SetActionBarMoveMode(on)
    end
    -- 身分／拾取色塊也一起解鎖，一個按鈕就能移動全部方塊
    if NS.SetIdentityStripUnlocked then
        NS.SetIdentityStripUnlocked(on)
    end
    if uiRefs.moveBtn then
        uiRefs.moveBtn:SetText(on and "鎖定方塊 (恢復自動)" or "解鎖拖曳 / 常亮測試")
    end
end

-- 完整 36 種安全偵測條件（相容魔獸 12.x issecretvalue 保護，含目標可驅散魔法／激怒）
local LOGIC_ORDER = {
    "combat", "target", "friendly_target",
    "boss", "target_casting", "interrupt",
    "target_aggro", "mark", "missing_dot",
    "proc1", "proc2", "cd1",
    "spell_usable", "spell_charges", "trinket1",
    "trinket2", "selfbuff", "has_buff",
    "buff_stacks", "lowhp", "lowmana",
    "resource", "execute", "target_highhp",
    "snare", "casting", "moving",
    "stealthed", "mounted", "no_pet",
    "party_lowhp", "in_group", "in_instance",
    "target_magic_buff", "target_enrage", "target_buff",
    "enemy_count",
}

local BLOCK_LOGIC_META = {
    combat          = { label = "進戰狀態",     paramKind = "none",  hint = "自己進入戰鬥時亮燈（自動偵測）" },
    target          = { label = "敵對目標",     paramKind = "none",  hint = "選中活著的敵對目標時亮燈（自動偵測）" },
    friendly_target = { label = "友方目標",     paramKind = "none",  hint = "選中友方隊友／自己時亮燈（補師用）" },
    boss            = { label = "高血量/王",    paramKind = "none",  hint = "目標為首領／菁英／高血量時亮燈（自動偵測）" },
    target_casting  = { label = "目標施法中",   paramKind = "none",  hint = "敵人正在讀條或引導任何法術時亮燈" },
    interrupt       = { label = "自動斷法",     paramKind = "spell", field = "interruptSpell", paramLabel = "斷法技能 法術ID:", extraField = "interruptDelayMs", extraLabel = "斷法延遲(ms):", extraDefault = 350 },
    target_aggro    = { label = "怪正看我(OT)", paramKind = "none",  hint = "目前敵對目標正以你為攻擊目標時亮燈" },
    mark            = { label = "目標有DoT",    paramKind = "spell", field = "markSpell",      paramLabel = "目標減益/印記 法術ID:" },
    missing_dot     = { label = "目標缺DoT",    paramKind = "spell", field = "markSpell",      paramLabel = "需補上的 DoT 法術ID:" },
    proc1           = { label = "核心觸發 1",   paramKind = "spell", field = "proc1Spell",     paramLabel = "觸發技能 1 法術ID:" },
    proc2           = { label = "核心觸發 2",   paramKind = "spell", field = "proc2Spell",     paramLabel = "觸發技能 2 法術ID:" },
    cd1             = { label = "冷卻就緒技",   paramKind = "spell", field = "cd1Spell",       paramLabel = "冷卻技能 法術ID:" },
    spell_usable    = { label = "法術可施放",   paramKind = "spell", field = "cd1Spell",       paramLabel = "檢查可用/射程 法術ID:" },
    spell_charges   = { label = "充能>=N層",    paramKind = "spell", field = "proc1Spell",     paramLabel = "充能技能 法術ID:", extraLabel = "觸發層數(N):", extraDefault = 2 },
    trinket1        = { label = "飾品1就緒",    paramKind = "none",  hint = "裝備欄 13（上方飾品）冷卻完成時亮燈" },
    trinket2        = { label = "飾品2就緒",    paramKind = "none",  hint = "裝備欄 14（下方飾品）冷卻完成時亮燈" },
    selfbuff        = { label = "缺自身Buff",   paramKind = "spell", field = "selfBuffSpell",  paramLabel = "缺少的自身Buff 法術ID:" },
    has_buff        = { label = "有自身Buff",   paramKind = "spell", field = "selfBuffSpell",  paramLabel = "擁有的自身Buff 法術ID:" },
    buff_stacks     = { label = "Buff>=N層",    paramKind = "spell", field = "selfBuffSpell",  paramLabel = "疊層 Buff 法術ID:", extraLabel = "觸發層數(N):", extraDefault = 3 },
    lowhp           = { label = "自身低血量",   paramKind = "pct",   field = "lowHpPct",       paramLabel = "自身血量低於(%):", defaultPct = 50 },
    lowmana         = { label = "自身低法力",   paramKind = "pct",   paramLabel = "自身法力低於(%):", defaultPct = 35 },
    resource        = { label = "滿能/連擊點",  paramKind = "pct",   field = "resThreshold",   paramLabel = "資源門檻(點數或%):", defaultPct = 80 },
    execute         = { label = "目標斬殺線",   paramKind = "pct",   field = "execPct",        paramLabel = "目標血量低於(%):", defaultPct = 20 },
    target_highhp   = { label = "目標高血量",   paramKind = "pct",   paramLabel = "目標血量高於(%):", defaultPct = 80 },
    snare           = { label = "防逃跑/緩速",  paramKind = "spell", field = "snareSpell",     paramLabel = "緩速技能 法術ID:", extraField = "snareHpPct", extraLabel = "防逃跑血線(%):", extraDefault = 30 },
    casting         = { label = "自身施法中",   paramKind = "none",  hint = "自己正在讀條或引導法術時亮燈" },
    moving          = { label = "角色移動中",   paramKind = "none",  hint = "角色正在移動跑位時亮燈" },
    stealthed       = { label = "潛行/隱身中",  paramKind = "none",  hint = "處於潛行或隱身狀態時亮燈" },
    mounted         = { label = "騎乘坐騎中",   paramKind = "none",  hint = "騎乘坐騎時亮燈" },
    no_pet          = { label = "無寵物/死寵",  paramKind = "none",  hint = "沒有召喚寵物或寵物陣亡時亮燈" },
    party_lowhp     = { label = "隊友低血量",   paramKind = "pct",   paramLabel = "小隊隊友血量低於(%):", defaultPct = 70 },
    in_group        = { label = "隊伍/團隊中",  paramKind = "none",  hint = "目前處於 5 人隊伍或團隊中時亮燈" },
    in_instance     = { label = "在副本內",     paramKind = "none",  hint = "目前處於地城／團本等副本內時亮燈" },
    target_magic_buff = { label = "目標可驅散魔法", paramKind = "none", hint = "敵對目標有可驅散魔法增益時亮燈（牧師驅散／法師偷取／薩滿淨化／獵人寧神）" },
    target_enrage   = { label = "目標激怒狀態",  paramKind = "none",  hint = "敵對目標處於激怒狀態時亮燈（德魯伊安撫／獵人寧神／盜賊毒刃）" },
    target_buff     = { label = "目標有指定增益", paramKind = "spell", paramLabel = "敵對目標增益 法術ID:" },
    enemy_count     = { label = "附近敵人數",   paramKind = "pct",   paramLabel = "交戰敵人至少(隻):", defaultPct = 3, unit = "隻",
                        hint = "畫面上已交戰的敵方名條達到隻數時亮燈（Python 自動群怪用，需開啟敵方名條）" },
}

local function formatBlockDisplayTitle(idx, def, cfg)
    if cfg.customName and cfg.customName ~= "" then
        return string.format("#%d %s", idx, cfg.customName)
    end
    local logicKey = (cfg.logicKey and cfg.logicKey ~= "") and cfg.logicKey or def.key
    local meta = BLOCK_LOGIC_META[logicKey]
    local modeLabel = meta and meta.label or (def.name:gsub(" %([^%)]+%)", ""))
    if meta and meta.paramKind == "spell" then
        local sid = tonumber(cfg.spellId) or (meta.field and tonumber(dbClass[meta.field])) or 0
        local spName = getSpellDisplayName(sid)
        if spName then
            return string.format("#%d %s:%s", idx, modeLabel, spName)
        end
    elseif meta and meta.paramKind == "pct" then
        local pct = tonumber(cfg.pct) or (meta.field and tonumber(dbClass[meta.field])) or meta.defaultPct or 0
        if pct > 0 then
            if meta.unit then
                return string.format("#%d %s≥%d%s", idx, modeLabel, pct, meta.unit)
            end
            return string.format("#%d %s(%d%%)", idx, modeLabel, pct)
        end
    end
    return string.format("#%d %s", idx, modeLabel)
end

-- 刷新 /eab 管理介面欄位數值
local function refreshUIFields()
    if not uiFrame or not dbClass then return end
    for idx, def in ipairs(DEFAULT_BLOCKS) do
        local cfg = dbClass.blocks[def.key]
        if uiRefs.checks[def.key] then uiRefs.checks[def.key]:SetChecked(cfg.enabled) end
        if uiRefs.nameLabels and uiRefs.nameLabels[def.key] then
            uiRefs.nameLabels[def.key]:SetText(formatBlockDisplayTitle(idx, def, cfg))
        end
        if uiRefs.coordLabels[def.key] then
            uiRefs.coordLabels[def.key]:SetText(string.format("(%d,%d)", cfg.x, cfg.y))
        end
    end
    if uiRefs.sizeBox then
        uiRefs.sizeBox:SetText(tostring(dbClass.blockSize or DEFAULT_BLOCK_SIZE))
    end
end

local function buildUI()
    if uiFrame then return uiFrame end
    local preset = getClassPreset()

    local f = CreateFrame("Frame", "ESP32AssistBlocksUI", UIParent, "BasicFrameTemplateWithInset")
    f:SetSize(720, 670)
    f:SetPoint("CENTER")
    f:SetMovable(true)
    f:EnableMouse(true)
    f:RegisterForDrag("LeftButton")
    f:SetScript("OnDragStart", f.StartMoving)
    f:SetScript("OnDragStop", f.StopMovingOrSizing)
    f:SetFrameStrata("DIALOG")
    f:Hide()

    f.TitleBg:SetHeight(30)
    f.title = f:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
    f.title:SetPoint("CENTER", f.TitleBg, "CENTER", 0, 0)
    f.title:SetText("ESP32 全職業整合色塊與巨集助手 v4.4 (/eab)  [" .. preset.label .. "]")

    -- 頂部 6 分頁列：[1] 色塊設定 | [2] 常用巨集庫 | [3] 快捷欄燈號 (1~0) | [4] 介面整理 | [5] 身分／拾取 | [6] Python 按鍵
    local blocksPanel = CreateFrame("Frame", nil, f)
    blocksPanel:SetPoint("TOPLEFT", f, "TOPLEFT", 0, -56)
    blocksPanel:SetPoint("BOTTOMRIGHT", f, "BOTTOMRIGHT", 0, 0)

    local macroPanel = NS and NS.BuildMacroPanel and NS.BuildMacroPanel(f) or nil
    local barPanel = NS and NS.BuildActionBarPanel and NS.BuildActionBarPanel(f) or nil
    local layoutPanel = NS and NS.BuildLayoutSyncPanel and NS.BuildLayoutSyncPanel(
        f, function() return dbClass end, DEFAULT_BLOCKS, applyBlockGeometry, refreshUIFields
    ) or nil
    local identityPanel = NS and NS.BuildIdentityPanel and NS.BuildIdentityPanel(f) or nil
    local bindingsPanel = NS and NS.BuildBindingsPanel and NS.BuildBindingsPanel(f) or nil

    local tabBlocksBtn = CreateFrame("Button", nil, f, "GameMenuButtonTemplate")
    tabBlocksBtn:SetSize(108, 24)
    tabBlocksBtn:SetPoint("TOPLEFT", f, "TOPLEFT", 16, -32)
    tabBlocksBtn:SetText("色塊設定 (13)")

    local tabMacroBtn = CreateFrame("Button", nil, f, "GameMenuButtonTemplate")
    tabMacroBtn:SetSize(108, 24)
    tabMacroBtn:SetPoint("LEFT", tabBlocksBtn, "RIGHT", 6, 0)
    tabMacroBtn:SetText("常用巨集庫")

    local tabBarBtn = CreateFrame("Button", nil, f, "GameMenuButtonTemplate")
    tabBarBtn:SetSize(108, 24)
    tabBarBtn:SetPoint("LEFT", tabMacroBtn, "RIGHT", 6, 0)
    tabBarBtn:SetText("快捷欄燈號")

    local tabLayoutBtn = CreateFrame("Button", nil, f, "GameMenuButtonTemplate")
    tabLayoutBtn:SetSize(108, 24)
    tabLayoutBtn:SetPoint("LEFT", tabBarBtn, "RIGHT", 6, 0)
    tabLayoutBtn:SetText("介面整理")

    local tabIdentityBtn = CreateFrame("Button", nil, f, "GameMenuButtonTemplate")
    tabIdentityBtn:SetSize(108, 24)
    tabIdentityBtn:SetPoint("LEFT", tabLayoutBtn, "RIGHT", 6, 0)
    tabIdentityBtn:SetText("身分／拾取")

    local tabBindBtn = CreateFrame("Button", nil, f, "GameMenuButtonTemplate")
    tabBindBtn:SetSize(108, 24)
    tabBindBtn:SetPoint("LEFT", tabIdentityBtn, "RIGHT", 6, 0)
    tabBindBtn:SetText("Python 按鍵")

    local function selectTab(which)
        blocksPanel:Hide()
        if macroPanel then macroPanel:Hide() end
        if barPanel then barPanel:Hide() end
        if layoutPanel then layoutPanel:Hide() end
        if identityPanel then identityPanel:Hide() end
        if bindingsPanel then bindingsPanel:Hide() end
        tabIdentityBtn:Enable()
        tabBindBtn:Enable()
        tabBlocksBtn:Enable()
        tabMacroBtn:Enable()
        tabBarBtn:Enable()
        tabLayoutBtn:Enable()

        if which == "macro" and macroPanel then
            macroPanel:Show()
            tabMacroBtn:Disable()
        elseif which == "actionbar" and barPanel then
            barPanel:Show()
            tabBarBtn:Disable()
        elseif which == "layout" and layoutPanel then
            layoutPanel:Show()
            tabLayoutBtn:Disable()
        elseif which == "identity" and identityPanel then
            identityPanel:Show()
            tabIdentityBtn:Disable()
        elseif which == "bindings" and bindingsPanel then
            bindingsPanel:Show()
            tabBindBtn:Disable()
        else
            blocksPanel:Show()
            tabBlocksBtn:Disable()
        end
    end
    tabBlocksBtn:SetScript("OnClick", function() selectTab("blocks") end)
    tabMacroBtn:SetScript("OnClick", function() selectTab("macro") end)
    tabBarBtn:SetScript("OnClick", function() selectTab("actionbar") end)
    tabLayoutBtn:SetScript("OnClick", function() selectTab("layout") end)
    tabIdentityBtn:SetScript("OnClick", function() selectTab("identity") end)
    tabBindBtn:SetScript("OnClick", function() selectTab("bindings") end)
    f.SelectTab = selectTab

    local sub = blocksPanel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    sub:SetPoint("TOPLEFT", blocksPanel, "TOPLEFT", 18, -8)
    sub:SetWidth(684)
    sub:SetJustifyH("LEFT")
    sub:SetText("Y=166 共 13 顆狀態燈（點擊任一格可自訂 33 種偵測條件、法術與座標）")

    uiRefs.checks = {}
    uiRefs.nameLabels = {}
    uiRefs.coordLabels = {}

    local blockDialog = nil
    local function openBlockConfigDialog(idx, def)
        if not blockDialog then
            local dlg = CreateFrame("Frame", "EAB_BlockRuleDialog", UIParent)
            dlg:SetSize(520, 585)
            dlg:SetPoint("CENTER")
            dlg:SetFrameStrata("DIALOG")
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

            dlg.cbEnabled = CreateFrame("CheckButton", nil, dlg, "UICheckButtonTemplate")
            dlg.cbEnabled:SetPoint("TOPLEFT", dlg, "TOPLEFT", 16, -40)
            local enLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
            enLbl:SetPoint("LEFT", dlg.cbEnabled, "RIGHT", 4, 0)
            enLbl:SetText("啟用此色塊（取消勾選＝停用不顯示）")

            local nameLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            nameLbl:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -76)
            nameLbl:SetText("自訂名稱 (留空=自動顯示技能)：")
            dlg.nameBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.nameBox:SetSize(210, 20)
            dlg.nameBox:SetAutoFocus(false)
            dlg.nameBox:SetPoint("TOPLEFT", dlg, "TOPLEFT", 268, -73)
            dlg.nameBox:SetScript("OnEscapePressed", dlg.nameBox.ClearFocus)

            local posLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            posLbl:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -104)
            posLbl:SetText("螢幕座標 X / Y：")
            dlg.xBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.xBox:SetSize(72, 20)
            dlg.xBox:SetAutoFocus(false)
            dlg.xBox:SetPoint("TOPLEFT", dlg, "TOPLEFT", 165, -101)
            dlg.xBox:SetScript("OnEscapePressed", dlg.xBox.ClearFocus)
            dlg.yBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.yBox:SetSize(72, 20)
            dlg.yBox:SetAutoFocus(false)
            dlg.yBox:SetPoint("TOPLEFT", dlg, "TOPLEFT", 252, -101)
            dlg.yBox:SetScript("OnEscapePressed", dlg.yBox.ClearFocus)

            local modeLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            modeLbl:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -132)
            modeLbl:SetText("選擇此格偵測條件（共 33 種）：")

            dlg.logicBtns = {}
            local function updateSpellPreview()
                local meta = BLOCK_LOGIC_META[dlg.selectedLogic or ""]
                if meta and meta.paramKind == "spell" then
                    local sid = tonumber(dlg.paramBox:GetText()) or 0
                    local spName = getSpellDisplayName(sid)
                    dlg.spellPreview:SetText(spName and ("|cff34d399=> " .. spName .. "|r") or "|cff94a3b8(請輸入法術ID)|r")
                else
                    dlg.spellPreview:SetText("")
                end
            end

            local function updateLogicSelection(selectedKey)
                dlg.selectedLogic = selectedKey
                for _, item in ipairs(dlg.logicBtns) do
                    if item.key == selectedKey then
                        item.btn:SetText("|cff34d399[V] " .. item.label .. "|r")
                    else
                        item.btn:SetText(item.label)
                    end
                end
                local cfg = dlg.activeDef and dbClass.blocks[dlg.activeDef.key] or {}
                local meta = BLOCK_LOGIC_META[selectedKey] or { paramKind = "none", hint = "" }
                if meta.paramKind == "none" then
                    dlg.paramLbl:SetText(meta.hint or "")
                    dlg.paramLbl:SetWidth(470)
                    dlg.paramBox:Hide()
                    dlg.spellPreview:SetText("")
                    dlg.extraLbl:SetText("")
                    dlg.extraBox:Hide()
                else
                    dlg.paramLbl:SetWidth(215)
                    dlg.paramLbl:SetText(meta.paramLabel or "數值:")
                    local curVal = 0
                    if meta.paramKind == "spell" then
                        curVal = tonumber(cfg.spellId) or (meta.field and tonumber(dbClass[meta.field])) or 0
                    else
                        curVal = tonumber(cfg.pct) or (meta.field and tonumber(dbClass[meta.field])) or meta.defaultPct or 0
                    end
                    dlg.paramBox:SetText(tostring(curVal))
                    dlg.paramBox:Show()
                    updateSpellPreview()
                    if meta.extraLabel then
                        local exVal = tonumber(cfg.extraVal) or (meta.extraField and tonumber(dbClass[meta.extraField])) or meta.extraDefault or 0
                        dlg.extraLbl:SetText(meta.extraLabel)
                        dlg.extraBox:SetText(tostring(exVal))
                        dlg.extraLbl:Show()
                        dlg.extraBox:Show()
                    else
                        dlg.extraLbl:SetText("")
                        dlg.extraBox:Hide()
                    end
                end
            end
            dlg.updateLogicSelection = updateLogicSelection

            for i, logicKey in ipairs(LOGIC_ORDER) do
                local c = (i - 1) % 3
                local r = math.floor((i - 1) / 3)
                local meta = BLOCK_LOGIC_META[logicKey]
                local label = meta and meta.label or logicKey
                local b = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
                b:SetSize(156, 20)
                b:SetPoint("TOPLEFT", dlg, "TOPLEFT", 18 + c * 162, -152 - r * 22)
                b:SetText(label)
                b:SetScript("OnClick", function()
                    updateLogicSelection(logicKey)
                end)
                table.insert(dlg.logicBtns, { key = logicKey, label = label, btn = b })
            end

            dlg.paramLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            dlg.paramLbl:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -426)
            dlg.paramLbl:SetWidth(215)
            dlg.paramLbl:SetJustifyH("LEFT")
            dlg.paramBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.paramBox:SetSize(84, 20)
            dlg.paramBox:SetAutoFocus(false)
            dlg.paramBox:SetPoint("TOPLEFT", dlg, "TOPLEFT", 242, -423)
            dlg.paramBox:SetScript("OnEscapePressed", dlg.paramBox.ClearFocus)
            dlg.paramBox:SetScript("OnTextChanged", updateSpellPreview)

            dlg.spellPreview = dlg:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
            dlg.spellPreview:SetPoint("LEFT", dlg.paramBox, "RIGHT", 10, 0)
            dlg.spellPreview:SetWidth(160)
            dlg.spellPreview:SetJustifyH("LEFT")

            dlg.extraLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            dlg.extraLbl:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -456)
            dlg.extraLbl:SetWidth(215)
            dlg.extraLbl:SetJustifyH("LEFT")
            dlg.extraBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.extraBox:SetSize(84, 20)
            dlg.extraBox:SetAutoFocus(false)
            dlg.extraBox:SetPoint("TOPLEFT", dlg, "TOPLEFT", 242, -453)
            dlg.extraBox:SetScript("OnEscapePressed", dlg.extraBox.ClearFocus)

            local note = dlg:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
            note:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -490)
            note:SetWidth(480)
            note:SetJustifyH("LEFT")
            note:SetText("提示：每格參數皆獨立儲存，不會互相覆蓋；留空自訂名稱即自動顯示實際技能名。")

            local applyBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            applyBtn:SetSize(124, 26)
            applyBtn:SetPoint("BOTTOMLEFT", dlg, "BOTTOMLEFT", 18, 16)
            applyBtn:SetText("套用並儲存")
            applyBtn:SetScript("OnClick", function()
                local targetDef = dlg.activeDef
                local cfg = dbClass.blocks[targetDef.key]
                cfg.enabled = dlg.cbEnabled:GetChecked() and true or false
                local cname = (dlg.nameBox:GetText() or ""):gsub("^%s+", ""):gsub("%s+$", "")
                cfg.customName = (cname ~= "") and cname or nil
                cfg.x = math.max(0, math.min(3840, tonumber(dlg.xBox:GetText()) or targetDef.x))
                cfg.y = math.max(0, math.min(2160, tonumber(dlg.yBox:GetText()) or targetDef.y))
                local chosen = dlg.selectedLogic or targetDef.key
                cfg.logicKey = (chosen ~= targetDef.key) and chosen or nil

                local meta = BLOCK_LOGIC_META[chosen]
                if meta and meta.paramKind == "spell" then
                    local val = math.max(0, math.floor(tonumber(dlg.paramBox:GetText()) or 0))
                    cfg.spellId = val
                    if chosen == targetDef.key and meta.field then dbClass[meta.field] = val end
                elseif meta and meta.paramKind == "pct" then
                    local val = math.max(1, math.min(100, tonumber(dlg.paramBox:GetText()) or (meta.defaultPct or 50)))
                    cfg.pct = val
                    if chosen == targetDef.key and meta.field then dbClass[meta.field] = val end
                end
                if meta and meta.extraLabel then
                    local exVal = math.max(0, math.floor(tonumber(dlg.extraBox:GetText()) or (meta.extraDefault or 0)))
                    cfg.extraVal = exVal
                    if chosen == targetDef.key and meta.extraField then dbClass[meta.extraField] = exVal end
                end

                applyBlockGeometry(targetDef.key)
                refreshUIFields()
                print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已儲存色塊 #%d 設定！", dlg.activeIdx))
                dlg:Hide()
            end)

            local resetOneBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            resetOneBtn:SetSize(124, 26)
            resetOneBtn:SetPoint("LEFT", applyBtn, "RIGHT", 10, 0)
            resetOneBtn:SetText("還原此格預設")
            resetOneBtn:SetScript("OnClick", function()
                local targetDef = dlg.activeDef
                local cfg = dbClass.blocks[targetDef.key]
                cfg.x = targetDef.x
                cfg.y = targetDef.y
                cfg.customName = nil
                cfg.logicKey = nil
                cfg.spellId = nil
                cfg.pct = nil
                cfg.extraVal = nil
                applyBlockGeometry(targetDef.key)
                refreshUIFields()
                print(string.format("|cff38bdf8ESP32AssistBlocks:|r 色塊 #%d 已還原為預設。", dlg.activeIdx))
                dlg:Hide()
            end)

            local closeBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            closeBtn:SetSize(96, 26)
            closeBtn:SetPoint("BOTTOMRIGHT", dlg, "BOTTOMRIGHT", -18, 16)
            closeBtn:SetText("關閉")
            closeBtn:SetScript("OnClick", function() dlg:Hide() end)

            blockDialog = dlg
        end

        local cfg = dbClass.blocks[def.key]
        blockDialog.activeIdx = idx
        blockDialog.activeDef = def
        blockDialog.title:SetText(string.format("設定色塊 #%d（33 種完整偵測模式）", idx))
        blockDialog.cbEnabled:SetChecked(cfg.enabled and true or false)
        blockDialog.nameBox:SetText(cfg.customName or "")
        blockDialog.xBox:SetText(tostring(cfg.x or def.x))
        blockDialog.yBox:SetText(tostring(cfg.y or def.y))
        blockDialog.updateLogicSelection((cfg.logicKey and cfg.logicKey ~= "") and cfg.logicKey or def.key)
        blockDialog:Show()
        blockDialog:Raise()
    end

    for idx, def in ipairs(DEFAULT_BLOCKS) do
        local col = (idx <= 7) and 0 or 1
        local row = (idx <= 7) and (idx - 1) or (idx - 8)
        local xBase = 18 + col * 346
        local yPos = -32 - row * 34

        local card = CreateFrame("Button", nil, blocksPanel)
        card:SetSize(336, 30)
        card:SetPoint("TOPLEFT", blocksPanel, "TOPLEFT", xBase, yPos)
        local cbg = card:CreateTexture(nil, "BACKGROUND")
        cbg:SetAllPoints(card)
        cbg:SetColorTexture(0.11, 0.14, 0.20, 0.85)
        local chl = card:CreateTexture(nil, "HIGHLIGHT")
        chl:SetAllPoints(card)
        chl:SetColorTexture(0.22, 0.74, 0.97, 0.20)

        local cb = CreateFrame("CheckButton", nil, card, "UICheckButtonTemplate")
        cb:SetSize(24, 24)
        cb:SetPoint("LEFT", card, "LEFT", 4, 0)
        cb:SetScript("OnClick", function(self)
            dbClass.blocks[def.key].enabled = self:GetChecked() and true or false
            if moveMode then
                if dbClass.blocks[def.key].enabled then blockFrames[def.key]:Show() else blockFrames[def.key]:Hide() end
            end
        end)
        uiRefs.checks[def.key] = cb

        local swatch = card:CreateTexture(nil, "OVERLAY")
        swatch:SetSize(13, 13)
        swatch:SetPoint("LEFT", cb, "RIGHT", 4, 0)
        swatch:SetColorTexture(def.r, def.g, def.b, 1)

        local lbl = card:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
        lbl:SetPoint("LEFT", swatch, "RIGHT", 6, 0)
        lbl:SetWidth(156)
        lbl:SetJustifyH("LEFT")
        lbl:SetWordWrap(false)
        lbl:SetText(string.format("#%d", idx))
        uiRefs.nameLabels[def.key] = lbl

        local coord = card:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
        coord:SetPoint("RIGHT", card, "RIGHT", -52, 0)
        coord:SetWidth(68)
        coord:SetJustifyH("RIGHT")
        coord:SetText("(0,0)")
        uiRefs.coordLabels[def.key] = coord

        local gear = card:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
        gear:SetPoint("RIGHT", card, "RIGHT", -6, 0)
        gear:SetText("|cff38bdf8[設定]|r")

        card:SetScript("OnClick", function()
            openBlockConfigDialog(idx, def)
        end)
    end

    local sizeLbl = blocksPanel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    sizeLbl:SetPoint("TOPLEFT", blocksPanel, "TOPLEFT", 20, -296)
    sizeLbl:SetText("全部色塊大小 (px)：")
    uiRefs.sizeBox = CreateFrame("EditBox", nil, blocksPanel, "InputBoxTemplate")
    uiRefs.sizeBox:SetSize(74, 20)
    uiRefs.sizeBox:SetAutoFocus(false)
    uiRefs.sizeBox:SetPoint("LEFT", sizeLbl, "RIGHT", 10, 0)
    uiRefs.sizeBox:SetScript("OnEscapePressed", uiRefs.sizeBox.ClearFocus)

    -- 遊戲只在重新載入／登出時才把設定寫進存檔，Python 讀的是存檔：改完色塊位置或判斷邏輯後按這顆
    local rlBtn = CreateFrame("Button", nil, blocksPanel, "GameMenuButtonTemplate")
    rlBtn:SetSize(240, 24)
    rlBtn:SetPoint("LEFT", uiRefs.sizeBox, "RIGHT", 24, 0)
    rlBtn:SetText("存檔並重新載入（Python 才讀得到）")
    rlBtn:SetScript("OnClick", function()
        if NS.RequestReloadForPython then
            NS.RequestReloadForPython("要重新載入介面嗎？\n\n色塊位置、判斷邏輯等 /eab 設定會寫進存檔，Python 下次開始監控時就會讀到。")
        else
            ReloadUI()
        end
    end)

    local tip = blocksPanel:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
    tip:SetPoint("TOPLEFT", blocksPanel, "TOPLEFT", 20, -330)
    tip:SetWidth(680)
    tip:SetJustifyH("LEFT")
    tip:SetText("說明：點擊上方任一張色塊卡即可自行修改名稱、座標、偵測模式與法術 ID／門檻。既有設定皆完整保留。")

    local saveBtn = CreateFrame("Button", nil, blocksPanel, "GameMenuButtonTemplate")
    saveBtn:SetSize(130, 26)
    saveBtn:SetPoint("BOTTOMLEFT", blocksPanel, "BOTTOMLEFT", 20, 16)
    saveBtn:SetText("套用並儲存")
    saveBtn:SetScript("OnClick", function()
        dbClass.blockSize = math.max(12, math.min(64, tonumber(uiRefs.sizeBox:GetText()) or DEFAULT_BLOCK_SIZE))
        for _, def in ipairs(DEFAULT_BLOCKS) do applyBlockGeometry(def.key) end
        refreshUIFields()
        print("|cff38bdf8ESP32AssistBlocks:|r 設定已套用並儲存！")
    end)

    local moveBtn = CreateFrame("Button", nil, blocksPanel, "GameMenuButtonTemplate")
    moveBtn:SetSize(200, 26)
    moveBtn:SetPoint("LEFT", saveBtn, "RIGHT", 12, 0)
    moveBtn:SetText("解鎖拖曳 / 常亮測試")
    moveBtn:SetScript("OnClick", function()
        setMoveMode(not moveMode)
    end)
    uiRefs.moveBtn = moveBtn

    local resetBtn = CreateFrame("Button", nil, blocksPanel, "GameMenuButtonTemplate")
    resetBtn:SetSize(175, 26)
    resetBtn:SetPoint("LEFT", moveBtn, "RIGHT", 12, 0)
    resetBtn:SetText("還原本職業預設")
    resetBtn:SetScript("OnClick", function()
        local p = getClassPreset()
        dbClass.proc1Spell = p.proc1
        dbClass.proc2Spell = p.proc2
        dbClass.cd1Spell = p.cd1
        dbClass.markSpell = p.mark
        dbClass.selfBuffSpell = p.selfBuff
        dbClass.resThreshold = p.resThr
        dbClass.execPct = p.execPct
        dbClass.lowHpPct = 50
        dbClass.interruptSpell = p.interrupt
        dbClass.interruptCd = p.interruptCd
        dbClass.interruptDelayMs = 350
        dbClass.snareSpell = p.snare or 0
        dbClass.snareHpPct = p.snareHpPct or 30
        dbClass.snareDuration = p.snareDuration or 12
        dbClass.blockSize = DEFAULT_BLOCK_SIZE
        for _, def in ipairs(DEFAULT_BLOCKS) do
            dbClass.blocks[def.key].x = def.x
            dbClass.blocks[def.key].y = def.y
            dbClass.blocks[def.key].customName = nil
            dbClass.blocks[def.key].logicKey = nil
            dbClass.blocks[def.key].spellId = nil
            dbClass.blocks[def.key].pct = nil
            dbClass.blocks[def.key].extraVal = nil
            applyBlockGeometry(def.key)
        end
        refreshUIFields()
        print("|cff38bdf8ESP32AssistBlocks:|r 已還原 " .. p.label .. " 預設法術與安全區座標！")
    end)

    selectTab("blocks")
    uiFrame = f
    refreshUIFields()
    return f
end

-- 畫面大小或介面縮放變了（換螢幕、關掉螢幕只剩副屏、視窗化），UI 座標和實體像素的比例就不同，
-- 全部色塊都要重排，不然主控台會到舊的位置去找而抓不到。事件有時會漏，所以每秒對一次。
local function screenKey()
    local sw, sh = GetPhysicalScreenSize()
    return string.format("%d,%d,%.2f,%.2f", sw or 0, sh or 0, UIParent:GetWidth() or 0, UIParent:GetHeight() or 0)
end

function NS.RelayoutAll()
    if dbClass then
        for _, def in ipairs(DEFAULT_BLOCKS) do applyBlockGeometry(def.key) end
    end
    if NS.ApplyActionBarGeometry then NS.ApplyActionBarGeometry() end
    if NS.RelayoutStrips then NS.RelayoutStrips() end
end

local laidOut = nil
function NS.WatchScreen()
    if not dbClass then return end
    local now = screenKey()
    if laidOut and laidOut ~= now then NS.RelayoutAll() end
    laidOut = now
end
if C_Timer and C_Timer.NewTicker then C_Timer.NewTicker(1, NS.WatchScreen) end

-- 事件處理
local mainEv = CreateFrame("Frame")
mainEv:RegisterEvent("ADDON_LOADED")
mainEv:RegisterEvent("PLAYER_ENTERING_WORLD")
mainEv:RegisterEvent("PLAYER_REGEN_ENABLED")
mainEv:RegisterEvent("PLAYER_TARGET_CHANGED")
mainEv:RegisterEvent("SPELL_ACTIVATION_OVERLAY_GLOW_SHOW")
mainEv:RegisterEvent("SPELL_ACTIVATION_OVERLAY_GLOW_HIDE")
mainEv:RegisterEvent("CHAT_MSG_MONSTER_EMOTE")
mainEv:SetScript("OnEvent", function(_, event, arg1, arg2)
    if event == "ADDON_LOADED" and arg1 == ADDON_NAME then
        ensureDB()
        if NS.EnsureLayoutSyncDB then NS.EnsureLayoutSyncDB() end
        createBlocks()
        if NS.InitActionBar then NS.InitActionBar() end
        -- 不讓遊戲自己記住、還原拖過的位置（會和這裡存的打架）
        for _, f in pairs(blockFrames) do
            if f.SetDontSavePosition then f:SetDontSavePosition(true) end
        end
    elseif event == "PLAYER_REGEN_ENABLED" then
        if NS.BindLayoutKeys then NS.BindLayoutKeys(function() return dbClass end, DEFAULT_BLOCKS, applyBlockGeometry, refreshUIFields) end
    elseif event == "PLAYER_ENTERING_WORLD" then
        if NS.BindLayoutKeys then NS.BindLayoutKeys(function() return dbClass end, DEFAULT_BLOCKS, applyBlockGeometry, refreshUIFields) end
        glowingSpells = {}
        targetCasting = false
        targetUninterruptible = false
        targetFleeing = false
        targetFleeTime = 0
        snareAppliedUntil = 0
        if dbClass then
            for _, def in ipairs(DEFAULT_BLOCKS) do applyBlockGeometry(def.key) end
        end
        if NS.ApplyActionBarGeometry then NS.ApplyActionBarGeometry() end
        -- 新人物首次登入自動整理一次標準介面（EditMode + Dominos + 採點色塊）
        if NS.TryAutoApplyOnLogin then
            NS.TryAutoApplyOnLogin(dbClass, DEFAULT_BLOCKS, applyBlockGeometry, refreshUIFields)
        end
        -- 整合原 AutoChatLog：登入或切圖時自動開啟對話紀錄供釣魚拾取追蹤
        if ESP32AssistBlocksDB and ESP32AssistBlocksDB.autoChatLog ~= false then
            if LoggingChat and not LoggingChat() then
                LoggingChat(true)
            end
        end
        -- 自動開啟／連動完整戰鬥紀錄（/combatlog + 進階紀錄），供 Python 區分怪物／玩家／副本與分析承受傷害
        local combatLogPendingApplied = false
        if NS.PendingCombatLog ~= nil and ESP32AssistBlocksDB then
            ESP32AssistBlocksDB.autoCombatLog = (NS.PendingCombatLog ~= false)
            NS.PendingCombatLog = nil
            combatLogPendingApplied = true
        end
        local wantCombatLog = (ESP32AssistBlocksDB and ESP32AssistBlocksDB.autoCombatLog ~= false)
        if wantCombatLog then
            if C_CVar and C_CVar.SetCVar then
                pcall(C_CVar.SetCVar, "advancedCombatLogging", "1")
            elseif SetCVar then
                pcall(SetCVar, "advancedCombatLogging", "1")
            end
            if LoggingCombat and not LoggingCombat() then
                pcall(LoggingCombat, true)
            end
        elseif combatLogPendingApplied then
            if LoggingCombat and LoggingCombat() then
                pcall(LoggingCombat, false)
            end
        end
    elseif event == "PLAYER_TARGET_CHANGED" then
        targetCasting = false
        targetUninterruptible = false
        castStartTime = 0
        targetFleeing = false
        targetFleeTime = 0
        snareAppliedUntil = 0
    elseif event == "CHAT_MSG_MONSTER_EMOTE" then
        -- 方案 1：監聽目標怪物逃跑表情訊息（12.x 秘密值安全保護）
        if isSecret(arg1) or type(arg1) ~= "string" then return end
        local lowerMsg = arg1:lower()
        if arg1:find("逃跑", 1, true) or lowerMsg:find("run away", 1, true) or lowerMsg:find("flees", 1, true) then
            if UnitExists("target") and not UnitIsDead("target") and UnitCanAttack("player", "target") then
                local tName = UnitName("target")
                if not isSecret(arg2) and type(arg2) == "string" and arg2 ~= "" and not isSecret(tName) and type(tName) == "string" and tName ~= "" then
                    if arg2 == tName then
                        targetFleeing = true
                        targetFleeTime = GetTime()
                    end
                elseif UnitAffectingCombat("player") == true then
                    -- 若受限環境將發起者或目標名稱標記為秘密值，進戰中仍允許觸發
                    targetFleeing = true
                    targetFleeTime = GetTime()
                end
            end
        end
    elseif event == "SPELL_ACTIVATION_OVERLAY_GLOW_SHOW" then
        if not isSecret(arg1) and type(arg1) == "number" then glowingSpells[arg1] = true end
    elseif event == "SPELL_ACTIVATION_OVERLAY_GLOW_HIDE" then
        if not isSecret(arg1) and type(arg1) == "number" then glowingSpells[arg1] = nil end
    end
end)

local targetEv = CreateFrame("Frame")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_START", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_CHANNEL_START", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_STOP", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_CHANNEL_STOP", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_INTERRUPTED", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_FAILED", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_FAILED_QUIET", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_NOT_INTERRUPTIBLE", "target")
targetEv:RegisterUnitEvent("UNIT_SPELLCAST_INTERRUPTIBLE", "target")
targetEv:SetScript("OnEvent", function(_, event)
    if event == "UNIT_SPELLCAST_START" or event == "UNIT_SPELLCAST_CHANNEL_START" then
        targetCasting = true
        targetUninterruptible = false
        castStartTime = GetTime()
    elseif event == "UNIT_SPELLCAST_NOT_INTERRUPTIBLE" then
        targetUninterruptible = true
    elseif event == "UNIT_SPELLCAST_INTERRUPTIBLE" then
        targetUninterruptible = false
    else
        targetCasting = false
        targetUninterruptible = false
        castStartTime = 0
    end
end)

local playerEv = CreateFrame("Frame")
playerEv:RegisterUnitEvent("UNIT_SPELLCAST_SUCCEEDED", "player")
playerEv:SetScript("OnEvent", function(_, _, _, _, spellID)
    if dbClass and not isSecret(spellID) then
        if spellID == dbClass.interruptSpell then
            interruptReadyAt = GetTime() + (dbClass.interruptCd or 24)
        elseif spellID == dbClass.snareSpell and (dbClass.snareSpell or 0) > 0 then
            -- 成功施放緩速技後鎖定一個持續時間並清除逃跑旗標，防止重複消耗怒氣
            snareAppliedUntil = GetTime() + (dbClass.snareDuration or 12)
            targetFleeing = false
        end
    end
end)

-- WoW 12.1 秘密值安全更新低血量遮罩：以原生 StatusBar 直接吃 UnitHealth/UnitHealthMax
-- 血量 > pct% 時黑幕覆蓋整個 20x20 方塊；血量 <= pct% 時黑幕縮回露出純粉紅 (255,0,128)
local function updateLowHpSecretMask(f, cfg)
    local mask = f and f.hpMask
    if not mask then return false end
    local pct = (cfg and tonumber(cfg.pct)) or (dbClass and tonumber(dbClass.lowHpPct)) or 50
    if pct < 5 then pct = 5 elseif pct > 95 then pct = 95 end
    local barW = 2000
    local bh = f:GetHeight() or 20
    if mask._lastPct ~= pct or mask._lastH ~= bh then
        mask:SetSize(barW, bh + 4)
        mask:ClearAllPoints()
        mask:SetPoint("LEFT", f, "CENTER", -(barW * (pct / 100)), 0)
        mask._lastPct = pct
        mask._lastH = bh
    end
    local maxHp = UnitHealthMax("player")
    local curHp = UnitHealth("player")
    mask:SetMinMaxValues(0, maxHp)
    mask:SetValue(curHp)
    mask:Show()
    return true
end

-- 節流列印錯誤訊息（每個 key 最多每 30 秒印一次，避免聊天室洗頻）
local function reportThrottledError(errKey, errMsg)
    local now = GetTime()
    local prev = lastErrPrintAt[errKey] or 0
    if (now - prev) >= 30 then
        lastErrPrintAt[errKey] = now
        print(string.format("|cffff5555ESP32AssistBlocks 錯誤 [%s]:|r %s", tostring(errKey), tostring(errMsg)))
    end
end

local updater = CreateFrame("Frame")
local acc = 0
updater:SetScript("OnUpdate", function(_, elapsed)
    if not dbClass then return end
    acc = acc + elapsed
    if acc < 0.05 then return end
    acc = 0

    local now = GetTime()
    local forceShow = moveMode or (now < testUntil)
    for _, def in ipairs(DEFAULT_BLOCKS) do
        if def.key ~= "heartbeat" then
            local f = blockFrames[def.key]
            local cfg = dbClass.blocks[def.key]
            if f and cfg then
                if not cfg.enabled then
                    if f.hpMask then f.hpMask:Hide() end
                    f:Hide()
                elseif forceShow then
                    if f.hpMask then f.hpMask:Hide() end
                    f:Show()
                else
                    local activeLogic = (cfg.logicKey and cfg.logicKey ~= "") and cfg.logicKey or def.key
                    if activeLogic == "lowhp" and f.hpMask then
                        local ok, err = pcall(updateLowHpSecretMask, f, cfg)
                        if ok then
                            f:Show()
                        else
                            if f.hpMask then f.hpMask:Hide() end
                            f:Hide()
                            reportThrottledError(def.key, err)
                        end
                    else
                        if f.hpMask then f.hpMask:Hide() end
                        local ok, matched = pcall(function()
                            if def.key == "combat" and now < testErrorUntil then
                                error("模擬戰鬥色塊錯誤 (/eab testerror)")
                            end
                            return evalCondition(activeLogic, cfg)
                        end)
                        if ok then
                            if matched then
                                f:Show()
                            else
                                f:Hide()
                            end
                        else
                            -- 發生錯誤一律熄滅該色塊，不影響其他色塊更新
                            f:Hide()
                            reportThrottledError(def.key, matched)
                        end
                    end
                end
            end
        end
    end

    if NS.UpdateActionBar then
        local abOk, abErr = pcall(NS.UpdateActionBar, forceShow)
        if not abOk then
            if NS.HideAllActionBarSlots then
                pcall(NS.HideAllActionBarSlots)
            end
            reportThrottledError("actionBar", abErr)
        end
    end

    -- 心跳色塊：僅在整個更新迴圈完整跑完時切換 白 (255,255,255) <-> 橘 (255,128,0)
    -- 移動模式與測試模式期間同樣持續閃爍
    local hbFrame = blockFrames["heartbeat"]
    local hbCfg = dbClass.blocks["heartbeat"]
    if hbFrame and hbCfg then
        if hbCfg.enabled then
            heartbeatToggle = not heartbeatToggle
            if hbFrame.tex then
                if heartbeatToggle then
                    hbFrame.tex:SetColorTexture(1.0, 1.0, 1.0, 1)
                else
                    hbFrame.tex:SetColorTexture(1.0, 0.5, 0.0, 1)
                end
            end
            hbFrame:Show()
        else
            hbFrame:Hide()
        end
    end
end)

-- 唯讀匯出目前角色真實等級、專精、已學會主動技能、已點被動天賦與主快捷欄 1~0，供 Python 同步智慧判斷
local function exportPlayerSnapshot()
    if type(ESP32AssistBlocksDB) ~= "table" then return end
    if type(ESP32AssistBlocksDB.playerSnapshot) ~= "table" then
        ESP32AssistBlocksDB.playerSnapshot = {}
    end
    local ok, snap = pcall(function()
        local lv = UnitLevel("player") or 1
        local specIdx = GetSpecialization and GetSpecialization() or nil
        local specID, specName = 0, ""
        if specIdx and GetSpecializationInfo then
            local sid, sname = GetSpecializationInfo(specIdx)
            specID = tonumber(sid) or 0
            specName = tostring(sname or "")
        end

        local knownSpells = {}
        local knownPassives = {}

        if C_SpellBook and C_SpellBook.GetNumSpellBookSkillLines and C_SpellBook.GetSpellBookSkillLineInfo and C_SpellBook.GetSpellBookItemInfo then
            local bank = Enum and Enum.SpellBookSpellBank and Enum.SpellBookSpellBank.Player or 0
            local numLines = C_SpellBook.GetNumSpellBookSkillLines() or 0
            for lineIdx = 1, numLines do
                local lineInfo = C_SpellBook.GetSpellBookSkillLineInfo(lineIdx)
                if lineInfo and lineInfo.itemIndexOffset and lineInfo.numSpellBookItems then
                    for offset = 1, lineInfo.numSpellBookItems do
                        local slotIdx = lineInfo.itemIndexOffset + offset
                        local itemInfo = C_SpellBook.GetSpellBookItemInfo(slotIdx, bank)
                        if itemInfo and itemInfo.spellID and not isSecret(itemInfo.spellID) then
                            local spID = tonumber(itemInfo.spellID)
                            local itemType = itemInfo.itemType
                            local isKnown = (itemType == (Enum and Enum.SpellBookItemType and Enum.SpellBookItemType.Spell or 1))
                            if isKnown and spID and spID > 0 then
                                local spName = getSpellDisplayName(spID)
                                if spName and spName ~= "" then
                                    if itemInfo.isPassive then
                                        knownPassives[spID] = spName
                                    else
                                        knownSpells[spID] = spName
                                    end
                                end
                            end
                        end
                    end
                end
            end
        end

        -- 額外檢查幾個常見關鍵被動天賦（例如暗牧「悲慘」238558）
        local keyPassives = { 238558 }
        for _, pid in ipairs(keyPassives) do
            local learned = (IsPlayerSpell and IsPlayerSpell(pid)) or (IsSpellKnown and IsSpellKnown(pid))
            if learned then
                knownPassives[pid] = getSpellDisplayName(pid) or tostring(pid)
            end
        end

        local actionBar = {}
        for slot = 1, 10 do
            local aType, aId = GetActionInfo(slot)
            if aType == "spell" and aId and not isSecret(aId) then
                actionBar[slot] = getSpellDisplayName(aId) or tostring(aId)
            elseif aType == "macro" and aId and GetMacroSpell then
                local mSpell = GetMacroSpell(aId)
                if mSpell and not isSecret(mSpell) then
                    actionBar[slot] = getSpellDisplayName(mSpell) or tostring(mSpell)
                else
                    local mName = GetMacroInfo and GetMacroInfo(aId) or nil
                    if mName then actionBar[slot] = "[巨集] " .. tostring(mName) end
                end
            end
        end

        local pname = (UnitName and UnitName("player")) or ""
        if isSecret and isSecret(pname) then pname = "" end
        local prealm = (GetRealmName and GetRealmName()) or ""
        if isSecret and isSecret(prealm) then prealm = "" end
        local ts = (time and time()) or 0

        return {
            playerName = tostring(pname or ""),
            realm = tostring(prealm or ""),
            updatedAt = tonumber(ts) or 0,
            level = lv,
            classFile = PLAYER_CLASS,
            specID = specID,
            specName = specName,
            knownSpells = knownSpells,
            knownPassives = knownPassives,
            actionBar = actionBar,
        }
    end)
    if ok and type(snap) == "table" then
        ESP32AssistBlocksDB.playerSnapshot[PLAYER_CLASS] = snap
        ESP32AssistBlocksDB.lastPlayer = {
            playerName = snap.playerName,
            realm = snap.realm,
            updatedAt = snap.updatedAt,
            level = snap.level,
            classFile = snap.classFile,
            specID = snap.specID,
            specName = snap.specName,
        }
    end
end

local snapEv = CreateFrame("Frame")
snapEv:RegisterEvent("PLAYER_ENTERING_WORLD")
snapEv:RegisterEvent("PLAYER_LEVEL_UP")
snapEv:RegisterEvent("SPELLS_CHANGED")
snapEv:RegisterEvent("PLAYER_TALENT_UPDATE")
snapEv:RegisterEvent("ACTIONBAR_SLOT_CHANGED")
snapEv:SetScript("OnEvent", function()
    if C_Timer and C_Timer.After then
        C_Timer.After(0.4, exportPlayerSnapshot)
    else
        exportPlayerSnapshot()
    end
end)

SLASH_ESP32ASSISTBLOCKS1 = "/eab"
SLASH_ESP32ASSISTBLOCKS2 = "/mab"
SlashCmdList["ESP32ASSISTBLOCKS"] = function(msg)
    msg = (msg or ""):lower():match("^%s*(.-)%s*$")
    if msg == "move" or msg == "unlock" then
        setMoveMode(true)
        print("|cff38bdf8ESP32AssistBlocks:|r 已解鎖常亮！可直接拖曳色塊與綠燈條，調完打 /eab lock 鎖定")
    elseif msg == "lock" then
        setMoveMode(false)
        print("|cff38bdf8ESP32AssistBlocks:|r 已鎖定並恢復自動觸發")
    elseif msg == "test" then
        testUntil = GetTime() + 10
        print("|cff38bdf8ESP32AssistBlocks:|r 測試顯示第一排色塊與第二排綠燈 10 秒（心跳持續閃爍）")
    elseif msg == "testerror" then
        lastErrPrintAt["combat"] = 0
        testErrorUntil = GetTime() + 3
        print("|cffffaa00ESP32AssistBlocks:|r 開始 3 秒錯誤保護測試：戰鬥中色塊將故意出錯並熄滅，其餘色塊與心跳照常運作。")
    elseif msg == "m" or msg == "macro" or msg == "macros" then
        local f = buildUI()
        refreshUIFields()
        f.SelectTab("macro")
        f:Show()
    elseif msg == "bar" or msg == "ab" then
        local f = buildUI()
        refreshUIFields()
        f.SelectTab("actionbar")
        f:Show()
    elseif msg == "layout" then
        local f = buildUI()
        refreshUIFields()
        f.SelectTab("layout")
        f:Show()
    elseif msg:match("^probe") then
        local arg = msg:match("^probe%s+(%S+)")
        if arg == "stop" then
            if NS.StopSecretProbe then NS.StopSecretProbe(false) end
        elseif NS.StartSecretProbe then
            NS.StartSecretProbe(tonumber(arg) or 90)
        end
    elseif msg == "barapply" then
        if NS.ShowPendingBarLayout then NS.ShowPendingBarLayout(true) end
    elseif msg == "bind" then
        -- 列出並重新綁定 Python 需要的按鍵（同 /eab 第 6 分頁「重新建立並綁定」）
        if NS.ApplyPythonBindings then NS.ApplyPythonBindings(true) end
        if NS.PrintPythonBindings then NS.PrintPythonBindings() end
    elseif msg == "debug" then
        if NS.ToggleDebugHud then NS.ToggleDebugHud() end
    elseif msg == "s31" then
        if NS.ToggleS31Bar then NS.ToggleS31Bar() end
    elseif msg == "go" or msg:match("^go%s") then
        if NS.QuestGo then NS.QuestGo(msg:match("^go%s+(%S+)")) end
    elseif msg == "fishsound" then
        if NS.ToggleFishSound then NS.ToggleFishSound() end
    elseif msg == "combatlog on" or msg == "combatlog off" or msg == "combatlog" then
        local enable = (msg == "combatlog on") or (msg == "combatlog" and not (LoggingCombat and LoggingCombat()))
        if ESP32AssistBlocksDB then ESP32AssistBlocksDB.autoCombatLog = enable end
        if enable then
            if C_CVar and C_CVar.SetCVar then
                pcall(C_CVar.SetCVar, "advancedCombatLogging", "1")
            elseif SetCVar then
                pcall(SetCVar, "advancedCombatLogging", "1")
            end
            if LoggingCombat then pcall(LoggingCombat, true) end
            print("|cff38bdf8ESP32AssistBlocks:|r 已開啟完整戰鬥紀錄 (/combatlog + 進階紀錄)")
        else
            if LoggingCombat then pcall(LoggingCombat, false) end
            print("|cffffaa00ESP32AssistBlocks:|r 已關閉自動戰鬥紀錄 (/combatlog)")
        end
    elseif msg == "sync" then
        if NS.ApplyStandardLayout then
            NS.ApplyStandardLayout(dbClass, DEFAULT_BLOCKS, applyBlockGeometry, refreshUIFields, false)
        end
    else
        local f = buildUI()
        refreshUIFields()
        if f:IsShown() then f:Hide() else f:Show() end
    end
end

-- Python 同步時指定的色塊設定（目前是自動群怪的「附近敵人數」），由 BarApply 套用快捷列配置時呼叫。
-- 只改清單裡的格子；心跳不改；判斷邏輯必須是插件認得的種類。回傳已套用的說明清單。
function NS.ApplyPythonBlocks(list)
    local done = {}
    if type(list) ~= "table" or not dbClass or type(dbClass.blocks) ~= "table" then return done end
    for _, b in ipairs(list) do
        local cfg = type(b) == "table" and type(b.key) == "string" and dbClass.blocks[b.key]
        local meta = type(b) == "table" and BLOCK_LOGIC_META[b.logicKey or ""]
        if cfg and meta and b.key ~= "heartbeat" then
            if b.enabled then
                cfg.logicKey = (b.logicKey ~= b.key) and b.logicKey or nil
                if meta.paramKind == "pct" and tonumber(b.pct) then
                    cfg.pct = math.max(1, math.min(100, math.floor(tonumber(b.pct))))
                end
                if type(b.customName) == "string" and b.customName ~= "" then cfg.customName = b.customName end
                cfg.enabled = true
                done[#done + 1] = string.format("%s＝%s%s", b.key, meta.label,
                    cfg.pct and meta.unit and ("≥" .. cfg.pct .. meta.unit) or "")
            else
                cfg.enabled = false
                done[#done + 1] = string.format("%s 已關閉（%s）", b.key, meta.label)
            end
            applyBlockGeometry(b.key)
        end
    end
    if #done > 0 then pcall(refreshUIFields) end
    return done
end
