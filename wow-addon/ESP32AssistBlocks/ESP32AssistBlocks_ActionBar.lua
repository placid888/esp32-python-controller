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
}

-- 對應鍵盤按鍵名稱（主快捷欄 Slot 1..10 -> 1..9, 0）
local SLOT_KEY_LABELS = { "1", "2", "3", "4", "5", "6", "7", "8", "9", "0" }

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
    dotEventFrame:SetScript("OnEvent", function(_, event, arg1, _, arg3)
        local isSecret = NS.IsSecret
        if event == "PLAYER_TARGET_CHANGED" or event == "PLAYER_REGEN_ENABLED" then
            dotLockUntil = {}
            lastSpellCastAt = {}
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
            local lockSec = DOT_RECAST_LOCK_SEC[castSpellID]
            if lockSec and lockSec > 0 then
                dotLockUntil[castSpellID] = now + lockSec
            end
        end
    end)
end

-- 取得帳號共用快捷欄設定，若缺少則補齊預設值
local function getBarConfig()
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
    return ab
end

-- 取得單一格子的規則設定（未自訂時回傳與原本完全相同的預設規則）
local function getSlotRule(ab, slot)
    local saved = (type(ab.slotRules) == "table") and ab.slotRules[slot] or nil
    if type(saved) ~= "table" then
        return {
            enabled = true,
            checkUsable = true,
            checkRange = true,
            checkCooldown = true,
            gcdMode = "global",
            combatOnly = false,
            requireTarget = false,
            dotLockSec = -1,
            minCombo = 0,
            minEnergy = 0,
            requireGlow = false,
            stealthOnly = false,
            isCustom = false,
        }
    end
    return {
        enabled = (saved.enabled ~= false),
        checkUsable = (saved.checkUsable ~= false),
        checkRange = (saved.checkRange ~= false),
        checkCooldown = (saved.checkCooldown ~= false),
        gcdMode = (saved.gcdMode == "ignore" or saved.gcdMode == "strict") and saved.gcdMode or "global",
        combatOnly = (saved.combatOnly == true),
        requireTarget = (saved.requireTarget == true),
        dotLockSec = tonumber(saved.dotLockSec) or -1,
        minCombo = math.max(0, math.min(7, math.floor(tonumber(saved.minCombo) or 0))),
        minEnergy = math.max(0, math.min(200, math.floor(tonumber(saved.minEnergy) or 0))),
        requireGlow = (saved.requireGlow == true),
        stealthOnly = (saved.stealthOnly == true),
        isCustom = true,
    }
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
    if r.combatOnly then table.insert(tags, "戰鬥") end
    if r.requireTarget then table.insert(tags, "有目標") end
    if r.minCombo > 0 then table.insert(tags, "星>=" .. r.minCombo) end
    if r.minEnergy > 0 then table.insert(tags, "能>=" .. r.minEnergy) end
    if r.requireGlow then table.insert(tags, "高亮") end
    if r.stealthOnly then table.insert(tags, "潛行/暗舞") end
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

-- 安全檢查玩家資源是否達到下限（僅在 minVal > 0 時檢查；讀取失敗／nil／秘密值／非數字一律回傳 false 不亮燈）
local function checkMinPowerSafe(powerType, minVal)
    if not minVal or minVal <= 0 then
        return true
    end
    if not UnitPower or not powerType then
        return false
    end
    local ok, cur = pcall(UnitPower, "player", powerType)
    if not ok or cur == nil then
        return false
    end
    local isSecret = NS.IsSecret
    if isSecret and isSecret(cur) then
        return false
    end
    if type(cur) ~= "number" then
        return false
    end
    return cur >= minVal
end

-- 安全判斷玩家是否處於潛行或敏銳「暗影之舞 (185422)」期間
local function isPlayerStealthOrDance()
    local isSecret = NS.IsSecret
    if IsStealthed then
        local ok, st = pcall(IsStealthed)
        if ok and st ~= nil and (not isSecret or not isSecret(st)) and st == true then
            return true
        end
    end
    if C_UnitAuras and C_UnitAuras.GetPlayerAuraBySpellID then
        local ok, aura = pcall(C_UnitAuras.GetPlayerAuraBySpellID, 185422)
        if ok and aura ~= nil then
            return true
        end
    end
    return false
end

-- 安全判斷法術是否處於觸發高亮（Proc Glow）狀態（spellID 或回傳值為秘密值時一律回傳 false 不亮燈）
local function isSpellGlowingSafe(spellID)
    if not spellID then return false end
    local isSecret = NS.IsSecret
    if isSecret and isSecret(spellID) then return false end
    if slotGlowingSpells[spellID] then return true end
    if C_SpellActivationOverlay and C_SpellActivationOverlay.IsSpellOverlayed then
        local ok, glowing = pcall(C_SpellActivationOverlay.IsSpellOverlayed, spellID)
        if ok and glowing ~= nil and (not isSecret or not isSecret(glowing)) then
            return glowing == true
        end
    end
    return false
end

-- 評估單一快捷欄格子是否應亮綠燈（支援單鍵自訂規則與盜賊雙資源／高亮／潛行條件）
local function evaluateSlot(slot, ab)
    local rule = getSlotRule(ab, slot)
    if not rule.enabled then
        return false, nil
    end

    if rule.combatOnly and UnitAffectingCombat and not UnitAffectingCombat("player") then
        return false, nil
    end

    if rule.requireTarget and UnitExists and not UnitExists("target") then
        return false, nil
    end

    -- 盜賊專屬：潛行／暗影之舞限定（例如敏銳暗影打擊）
    if rule.stealthOnly and not isPlayerStealthOrDance() then
        return false, nil
    end

    -- 盜賊專屬：連擊點數門檻（防止 1~3 豆誤放終結技）
    if rule.minCombo > 0 and Enum and Enum.PowerType and Enum.PowerType.ComboPoints then
        if not checkMinPowerSafe(Enum.PowerType.ComboPoints, rule.minCombo) then
            return false, nil
        end
    end

    -- 盜賊專屬：最低能量保留（防止集星技把能量打乾）
    if rule.minEnergy > 0 and Enum and Enum.PowerType and Enum.PowerType.Energy then
        if not checkMinPowerSafe(Enum.PowerType.Energy, rule.minEnergy) then
            return false, nil
        end
    end

    if not HasAction or not HasAction(slot) then
        return false, nil
    end

    local ok, usable, spellID = pcall(checkSlotUsable, slot)
    if not ok then
        return false, nil
    end
    if rule.checkUsable and not usable then
        return false, nil
    end

    -- 盜賊專屬：僅在觸發高亮時亮燈（例如暴徒免費手槍射擊）
    if rule.requireGlow and not isSpellGlowingSafe(spellID) then
        return false, nil
    end

    -- 無冷卻 DoT 或自訂鎖定秒數的防連發保護（-1=自動內建、0=關閉、>0=自訂秒數）
    if spellID and (not NS.IsSecret or not NS.IsSecret(spellID)) then
        if rule.dotLockSec > 0 then
            local castAt = lastSpellCastAt[spellID]
            if castAt and (GetTime() - castAt) < rule.dotLockSec then
                return false, nil
            end
        elseif rule.dotLockSec < 0 then
            local lockUntil = dotLockUntil[spellID]
            if lockUntil and GetTime() < lockUntil then
                return false, nil
            end
        end
    end

    if rule.checkRange then
        local rangeOk, inRange = pcall(checkSlotInRange, slot)
        if not rangeOk or not inRange then
            return false, nil
        end
    end

    if not rule.checkCooldown then
        return true, nil
    end

    local effectiveIgnoreGcd = ab.ignoreGcd
    if rule.gcdMode == "ignore" then
        effectiveIgnoreGcd = true
    elseif rule.gcdMode == "strict" then
        effectiveIgnoreGcd = false
    end

    local cdOk, ready, durObj = pcall(checkSlotCooldown, slot, spellID, effectiveIgnoreGcd)
    if not cdOk then
        return false, nil
    end
    return ready, durObj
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

    for slot = 1, 10 do
        local f = slotFrames[slot]
        local sx = startX + (slot - 1) * stepX
        if f then
            local ux, uy = physToUi(sx, barY)
            f:SetSize(bw, bh)
            f:ClearAllPoints()
            f:SetPoint("CENTER", UIParent, "TOPLEFT", ux, -uy)
        end
        if abPanelRefs.slotCoords and abPanelRefs.slotCoords[slot] then
            local tag = formatSlotRuleTag(ab, slot)
            abPanelRefs.slotCoords[slot]:SetText(string.format("鍵 %s (%d,%d) %s", SLOT_KEY_LABELS[slot], sx, barY, tag))
        end
    end
end

-- 建立 10 顆獨立快捷欄狀態色塊（純黑底 + 純綠燈 + 秘密值保護冷卻遮罩）
function NS.InitActionBar()
    ensureDotEventFrame()
    if #slotFrames > 0 then
        NS.ApplyActionBarGeometry()
        return
    end

    for slot = 1, 10 do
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

-- 隱藏 1~0 全部快捷欄綠燈並清除冷卻遮罩（UpdateActionBar 發生例外時呼叫）
function NS.HideAllActionBarSlots()
    for slot = 1, 10 do
        local f = slotFrames[slot]
        if f then
            if f.greenTex then f.greenTex:Hide() end
            if f.cd and f.cd.Clear then pcall(f.cd.Clear, f.cd) end
        end
    end
end

-- 每幀輪詢更新 10 顆快捷欄紅綠燈狀態（每一格各自 pcall 保護，出錯只熄滅該格）
function NS.UpdateActionBar(forceGreen)
    local ab = getBarConfig()
    if not ab.enabled then
        for slot = 1, 10 do
            local f = slotFrames[slot]
            if f then
                if f.greenTex then f.greenTex:Hide() end
                if f.cd and f.cd.Clear then pcall(f.cd.Clear, f.cd) end
                f:Hide()
            end
        end
        return
    end

    for slot = 1, 10 do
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
end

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
    chatLogLbl:SetText("登入自動開啟 /chatlog（已整合原 AutoChatLog 釣魚拾取統計）")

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
            dlg:SetSize(440, 495)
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
            dlg.title:SetPoint("TOPLEFT", dlg, "TOPLEFT", 18, -16)

            local function makeChk(yOff, label)
                local cb = CreateFrame("CheckButton", nil, dlg, "UICheckButtonTemplate")
                cb:SetPoint("TOPLEFT", dlg, "TOPLEFT", 16, yOff)
                local tx = dlg:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
                tx:SetPoint("LEFT", cb, "RIGHT", 4, 0)
                tx:SetText(label)
                return cb
            end

            dlg.cbEnabled  = makeChk(-50,  "啟用此格綠燈（取消勾選＝永遠黑底停用）")
            dlg.cbUsable   = makeChk(-80,  "檢查技能可用與能量足夠（魔力／狂亂／怒氣）")
            dlg.cbRange    = makeChk(-110, "檢查目標在射程內（戰鬥中讀不到時不亮燈）")
            dlg.cbCooldown = makeChk(-140, "檢查技能冷卻（CD）")
            dlg.cbCombat   = makeChk(-170, "僅在戰鬥中亮燈（平時維持黑底，適合大招）")
            dlg.cbTarget   = makeChk(-200, "僅在有選取目標時亮燈")

            local gcdTitle = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            gcdTitle:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -238)
            gcdTitle:SetText("共用冷卻 (GCD) 處理方式：")

            dlg.gcdBtns = {}
            local gcdModes = {
                { id = "global", text = "跟隨全域" },
                { id = "ignore", text = "強制忽略 GCD" },
                { id = "strict", text = "嚴格等待 GCD" },
            }
            for i, m in ipairs(gcdModes) do
                local b = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
                b:SetSize(116, 24)
                b:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20 + (i - 1) * 124, -258)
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

            local dotLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            dotLbl:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -296)
            dotLbl:SetWidth(390)
            dotLbl:SetJustifyH("LEFT")
            dotLbl:SetText("防連發鎖定(秒) (-1=自動DoT, 0=關閉, 1~60=自訂):")

            dlg.dotBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.dotBox:SetSize(70, 22)
            dlg.dotBox:SetAutoFocus(false)
            dlg.dotBox:SetPoint("TOPLEFT", dlg, "TOPLEFT", 24, -318)
            dlg.dotBox:SetScript("OnEscapePressed", dlg.dotBox.ClearFocus)

            -- 盜賊與連擊點職業進階條件（星數門檻、能量保留、高亮觸發、潛行/暗舞限定）
            local comboLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            comboLbl:SetPoint("TOPLEFT", dlg, "TOPLEFT", 118, -322)
            comboLbl:SetText("最少星數(0=關):")
            dlg.comboBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.comboBox:SetSize(42, 22)
            dlg.comboBox:SetAutoFocus(false)
            dlg.comboBox:SetPoint("LEFT", comboLbl, "RIGHT", 6, 0)
            dlg.comboBox:SetScript("OnEscapePressed", dlg.comboBox.ClearFocus)

            local energyLbl = dlg:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            energyLbl:SetPoint("LEFT", dlg.comboBox, "RIGHT", 10, 0)
            energyLbl:SetText("最少能量(0=關):")
            dlg.energyBox = CreateFrame("EditBox", nil, dlg, "InputBoxTemplate")
            dlg.energyBox:SetSize(48, 22)
            dlg.energyBox:SetAutoFocus(false)
            dlg.energyBox:SetPoint("LEFT", energyLbl, "RIGHT", 6, 0)
            dlg.energyBox:SetScript("OnEscapePressed", dlg.energyBox.ClearFocus)

            dlg.cbGlow    = makeChk(-352, "僅在觸發高亮時亮燈（戰鬥中讀不到時不亮燈）")
            dlg.cbStealth = makeChk(-382, "僅在潛行／暗影之舞期間亮燈（如敏銳暗影打擊）")

            local secretHint = dlg:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
            secretHint:SetPoint("TOPLEFT", dlg, "TOPLEFT", 20, -412)
            secretHint:SetWidth(400)
            secretHint:SetJustifyH("LEFT")
            secretHint:SetText("註：最少星數、最少能量、射程與高亮檢查於戰鬥中讀不到時一律不亮燈。")

            local applyBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            applyBtn:SetSize(120, 26)
            applyBtn:SetPoint("BOTTOMLEFT", dlg, "BOTTOMLEFT", 18, 16)
            applyBtn:SetText("套用並儲存")
            applyBtn:SetScript("OnClick", function()
                local s = dlg.activeSlot
                local ab = getBarConfig()
                if type(ab.slotRules) ~= "table" then ab.slotRules = {} end
                local rawDot = tonumber(dlg.dotBox:GetText())
                local dotVal = -1
                if rawDot ~= nil then
                    if rawDot < 0 then
                        dotVal = -1
                    else
                        dotVal = math.max(0, math.min(60, math.floor(rawDot)))
                    end
                end
                local comboVal = math.max(0, math.min(7, math.floor(tonumber(dlg.comboBox:GetText()) or 0)))
                local energyVal = math.max(0, math.min(200, math.floor(tonumber(dlg.energyBox:GetText()) or 0)))
                ab.slotRules[s] = {
                    enabled = dlg.cbEnabled:GetChecked() and true or false,
                    checkUsable = dlg.cbUsable:GetChecked() and true or false,
                    checkRange = dlg.cbRange:GetChecked() and true or false,
                    checkCooldown = dlg.cbCooldown:GetChecked() and true or false,
                    combatOnly = dlg.cbCombat:GetChecked() and true or false,
                    requireTarget = dlg.cbTarget:GetChecked() and true or false,
                    gcdMode = dlg.selectedGcdMode or "global",
                    dotLockSec = dotVal,
                    minCombo = comboVal,
                    minEnergy = energyVal,
                    requireGlow = dlg.cbGlow:GetChecked() and true or false,
                    stealthOnly = dlg.cbStealth:GetChecked() and true or false,
                }
                if abPanelRefs.refresh then abPanelRefs.refresh() end
                print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已儲存【鍵 %s】自訂規則！", SLOT_KEY_LABELS[s]))
                dlg:Hide()
            end)

            local resetOneBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            resetOneBtn:SetSize(120, 26)
            resetOneBtn:SetPoint("LEFT", applyBtn, "RIGHT", 10, 0)
            resetOneBtn:SetText("還原此格預設")
            resetOneBtn:SetScript("OnClick", function()
                local s = dlg.activeSlot
                local ab = getBarConfig()
                if type(ab.slotRules) == "table" then
                    ab.slotRules[s] = nil
                end
                if abPanelRefs.refresh then abPanelRefs.refresh() end
                print(string.format("|cff38bdf8ESP32AssistBlocks:|r 【鍵 %s】已還原為預設規則。", SLOT_KEY_LABELS[s]))
                dlg:Hide()
            end)

            local closeBtn = CreateFrame("Button", nil, dlg, "GameMenuButtonTemplate")
            closeBtn:SetSize(90, 26)
            closeBtn:SetPoint("BOTTOMRIGHT", dlg, "BOTTOMRIGHT", -18, 16)
            closeBtn:SetText("關閉")
            closeBtn:SetScript("OnClick", function() dlg:Hide() end)

            slotDialog = dlg
        end

        local ab = getBarConfig()
        local rule = getSlotRule(ab, slot)
        slotDialog.activeSlot = slot
        slotDialog.title:SetText(string.format("自訂【鍵 %s】綠燈觸發規則", SLOT_KEY_LABELS[slot]))
        slotDialog.cbEnabled:SetChecked(rule.enabled)
        slotDialog.cbUsable:SetChecked(rule.checkUsable)
        slotDialog.cbRange:SetChecked(rule.checkRange)
        slotDialog.cbCooldown:SetChecked(rule.checkCooldown)
        slotDialog.cbCombat:SetChecked(rule.combatOnly)
        slotDialog.cbTarget:SetChecked(rule.requireTarget)
        slotDialog.selectedGcdMode = rule.gcdMode
        for _, item in ipairs(slotDialog.gcdBtns) do
            if item.id == rule.gcdMode then
                item.btn:SetText("|cff34d399[V] " .. item.label .. "|r")
            else
                item.btn:SetText(item.label)
            end
        end
        slotDialog.dotBox:SetText(tostring(rule.dotLockSec))
        slotDialog.comboBox:SetText(tostring(rule.minCombo))
        slotDialog.energyBox:SetText(tostring(rule.minEnergy))
        slotDialog.cbGlow:SetChecked(rule.requireGlow)
        slotDialog.cbStealth:SetChecked(rule.stealthOnly)
        slotDialog:Show()
        slotDialog:Raise()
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

    panel:SetScript("OnShow", refreshPanel)
    refreshPanel()
    return panel
end
