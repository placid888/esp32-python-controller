-- ESP32AssistBlocks：把 Python 天賦頁「套用此流派」送來的 1~0 技能放到遊戲主快捷列
--
-- 流程：Python 寫入 ESP32AssistBlocks_Pending.lua（NS.PendingBarLayout）→ 玩家 /reload →
-- 這裡跳出確認視窗 → 玩家按「套用」才放技能（戰鬥中會等脫戰）。
-- 已學會的技能才會放；還沒學會的保留原本格子內容並列出來。同一份配置（token）只會詢問一次，
-- 可用 /eab barapply 再叫出來。
local _, NS = ...

local function pending()
    local p = NS.PendingBarLayout
    if type(p) ~= "table" or type(p.slots) ~= "table" then return nil end
    return p
end

local function playerClassFile()
    if not UnitClass then return nil end
    local _, cls = UnitClass("player")
    return cls
end

-- 建立或更新角色巨集，回傳巨集編號（失敗回傳 nil）。
-- create=false 時只找現有巨集、不建立（登入初期巨集清單可能還沒載入，避免重複建立同名巨集）。
local function ensureMacro(name, body, icon, create)
    local mName = name:sub(1, 16)
    local mBody = body:sub(1, 255)
    local mIcon = (type(icon) == "string" and icon ~= "") and icon or "INV_MISC_QUESTIONMARK"
    local idx = (GetMacroIndexByName and GetMacroIndexByName(mName)) or 0
    if idx and idx > 0 then
        if create and EditMacro then
            pcall(EditMacro, idx, mName, mIcon, mBody)
        end
        return idx
    end
    if not create or not CreateMacro then return nil end
    local okC, newIdx = pcall(CreateMacro, mName, mIcon, mBody, true)
    if not okC or not newIdx or newIdx == 0 then
        print("|cffffaa00ESP32AssistBlocks:|r 無法建立角色巨集「" .. mName .. "」（可能角色巨集 18 格已滿，請清出 1 格後再 /eab barapply）。")
        return nil
    end
    return newIdx
end

-- 取得可拿到游標上的技能或自動建立／更新專屬巨集（脫戰時由玩家點「套用到快捷列」觸發）
local function pickup(slot)
    ClearCursor()
    if type(slot.macroName) == "string" and slot.macroName ~= "" and type(slot.macroBody) == "string" and slot.macroBody ~= "" then
        local mName = slot.macroName:sub(1, 16)
        if not ensureMacro(slot.macroName, slot.macroBody, slot.macroIcon, true) then
            return false
        end
        if PickupMacro then
            pcall(PickupMacro, mName)
        end
        local kind = GetCursorInfo and GetCursorInfo()
        if kind == "macro" then return true end
        ClearCursor()
        return false
    end
    local tries = {}
    if slot.id then tries[#tries + 1] = slot.id end
    if slot.name and slot.name ~= "" then tries[#tries + 1] = slot.name end
    for _, ident in ipairs(tries) do
        if C_Spell and C_Spell.PickupSpell then
            pcall(C_Spell.PickupSpell, ident)
        elseif PickupSpell then
            pcall(PickupSpell, ident)
        end
        local kind = GetCursorInfo and GetCursorInfo()
        if kind == "spell" then return true end
        ClearCursor()
    end
    return false
end

-- 主快捷列第 n 格對應的 action ID（目前翻到的頁）
local function actionSlotFor(n)
    local page = (GetActionBarPage and GetActionBarPage()) or 1
    return (page - 1) * 12 + n
end

local waitingForCombatEnd = false

-- 取得目前角色的專精 ID（Lv.1~9 尚未選專精時回傳 0 或初始專精 ID，與 ActionBar 模組一致）
local function currentSpecID()
    local id = 0
    if GetSpecialization and GetSpecializationInfo then
        local okIdx, idx = pcall(GetSpecialization)
        if okIdx and type(idx) == "number" then
            local okInfo, sid = pcall(GetSpecializationInfo, idx)
            if okInfo and type(sid) == "number" then id = sid end
        end
    end
    return id
end

-- 變身／潛行時主快捷列會換成「形態快捷列」（遊戲固定的 action ID 區段），
-- 只放第 1 頁的話，潛行後按 2 會按到形態列上的空格。這裡列出要同步複製的形態列起點（第 n 格 = 起點 + n）。
-- 盜賊：潛行／暗影之舞 73~84；德魯伊依專精：野性＝獵豹 73~84＋潛行獵豹 85~96、守護＝熊 97~108、平衡＝梟獸 109~120。
local DRUID_FORM_BARS = { [102] = { 108 }, [103] = { 72, 84 }, [104] = { 96 } }
local function formBarOffsets()
    local cls = playerClassFile()
    if cls == "ROGUE" then return { 72 } end
    if cls == "DRUID" then return DRUID_FORM_BARS[currentSpecID()] or {} end
    return {}
end
NS._formBarOffsets = formBarOffsets


-- 複製並過濾單格規則欄位，避免異常鍵值污染 SavedVariables
local ALLOWED_RULE_KEYS = {
    enabled = true,
    dotLockSec = true,
    pwrMin = true,
    pwrMax = true,
    secMin = true,
    secMax = true,
    minCharges = true,
    tgtHpBelow = true,
    tgtHpAbove = true,
    selfHpBelow = true,
    checkRange = true,
    buffId = true,
    buffMode = true,
    buffStacks = true,
    requireGlow = true,
    stealthOnly = true,
    noMove = true,
    unknownPolicy = true,
    targetMode = true,
    stunGapSec = true,
}

local function sanitizeRule(raw)
    if raw == false then return false end
    if type(raw) ~= "table" then return nil end
    local out = {}
    local hasAny = false
    for k, v in pairs(raw) do
        if ALLOWED_RULE_KEYS[k] and v ~= nil then
            out[k] = v
            hasAny = true
        end
    end
    if not hasAny then return nil end
    return out
end

-- 將 Python 送來的 p.rules 與第二排戰術開關同步寫入目前專精的 /eab 色塊規則（specRules[specID]）
local function applyPendingSlotRules(p)
    local db = (NS.GetAccountConfig and NS.GetAccountConfig()) or ESP32AssistBlocksDB
    if type(db) ~= "table" then return 0 end
    if type(db.actionBar) ~= "table" then db.actionBar = {} end
    local ab = db.actionBar

    if p.row2Enabled ~= nil then
        ab.row2Enabled = (p.row2Enabled == true)
    end
    if p.tacticalMode == "auto" or p.tacticalMode == "dps" or p.tacticalMode == "control" then
        ab.tacticalMode = p.tacticalMode
    end
    if type(p.tacticalHpMult) == "number" and p.tacticalHpMult >= 1.2 and p.tacticalHpMult <= 20 then
        ab.tacticalHpMult = p.tacticalHpMult
    end

    local count = 0
    if type(p.rules) == "table" then
        if type(ab.specRules) ~= "table" then ab.specRules = {} end
        local sid = currentSpecID()
        if type(ab.specRules[sid]) ~= "table" then ab.specRules[sid] = {} end

        for n = 1, 20 do
            local raw = p.rules[n]
            if raw ~= nil then
                local clean = sanitizeRule(raw)
                if clean ~= nil then
                    ab.specRules[sid][n] = clean
                    count = count + 1
                end
            end
        end
    end
    if NS.InvalidateSlotRules then pcall(NS.InvalidateSlotRules) end
    if NS.ApplyActionBarGeometry then pcall(NS.ApplyActionBarGeometry) end
    return count
end

-- 產生單格規則的人類可讀簡短摘要，顯示於確認視窗
local function formatRuleTag(raw)
    if type(raw) ~= "table" then return "" end
    if raw.enabled == false then return " [不參與輸出燈]" end
    local tags = {}
    if type(raw.secMin) == "number" and raw.secMin > 0 then
        tags[#tags + 1] = "次資源>=" .. tostring(raw.secMin)
    end
    if type(raw.pwrMin) == "number" and raw.pwrMin > 0 then
        tags[#tags + 1] = "主資源>=" .. tostring(raw.pwrMin)
    end
    if type(raw.tgtHpBelow) == "number" and raw.tgtHpBelow > 0 then
        tags[#tags + 1] = "目標血量<=" .. tostring(raw.tgtHpBelow) .. "%"
    end
    if raw.requireGlow == true then
        tags[#tags + 1] = "限發光"
    end
    if raw.noMove == true then
        tags[#tags + 1] = "移動中不放"
    end
    if raw.stealthOnly == true then
        tags[#tags + 1] = "限潛行"
    end
    if type(raw.dotLockSec) == "number" and raw.dotLockSec > 0 then
        tags[#tags + 1] = "防連發" .. tostring(raw.dotLockSec) .. "秒"
    end
    if raw.targetMode == "control" then
        tags[#tags + 1] = "精英/PvP控場"
    elseif raw.targetMode == "boss" then
        tags[#tags + 1] = "限王爆發"
    elseif raw.targetMode == "pvp" then
        tags[#tags + 1] = "PvP專用"
    elseif raw.targetMode == "group_ot" then
        tags[#tags + 1] = "組隊防OT"
    elseif raw.targetMode == "self_lowhp" then
        local lim = (type(raw.selfHpBelow) == "number" and raw.selfHpBelow > 0) and raw.selfHpBelow or 45
        tags[#tags + 1] = "低血自補<=" .. tostring(lim) .. "%"
    elseif raw.targetMode == "self_cc" then
        tags[#tags + 1] = "被控解暈"
    elseif raw.targetMode == "self_dispel_magic" then
        tags[#tags + 1] = "驅自身魔法"
    elseif raw.targetMode == "self_dispel_poison" then
        tags[#tags + 1] = "解毒"
    elseif raw.targetMode == "self_dispel_disease" then
        tags[#tags + 1] = "解疾病"
    elseif raw.targetMode == "self_dispel_curse" then
        tags[#tags + 1] = "解詛咒"
    elseif raw.targetMode == "self_dispel_pd" then
        tags[#tags + 1] = "解毒/疾病"
    elseif raw.targetMode == "self_dispel_pc" then
        tags[#tags + 1] = "解毒/詛咒"
    elseif raw.targetMode == "self_dispel_pdc" then
        tags[#tags + 1] = "解毒/病/咒"
    elseif raw.targetMode == "multi_cc_focus" then
        tags[#tags + 1] = "多怪專注控"
    elseif raw.targetMode == "multi_cc_auto" then
        tags[#tags + 1] = "多怪自動控"
    end
    if type(raw.stunGapSec) == "number" and raw.stunGapSec > 0 then
        tags[#tags + 1] = "暈隔" .. tostring(raw.stunGapSec) .. "秒"
    end
    if #tags == 0 then return "" end
    return " [" .. table.concat(tags, "、") .. "]"
end

-- 配置的職業／專精和目前角色不同時回傳說明文字（專精不同也不套用，避免把別的專精規則寫進目前專精的 specRules）
local function layoutMismatch(p)
    local cls = playerClassFile()
    if p.class and cls and p.class ~= cls then
        return string.format("Python 送來的是 %s 的配置，和目前角色職業不同，不套用。", p.title or p.class)
    end
    local want = tonumber(p.specID) or 0
    local cur = currentSpecID()
    if want > 0 and cur > 0 and want ~= cur then
        return string.format("Python 送來的是 %s（專精 %d），目前角色是專精 %d，不套用。請先切換專精再 /eab barapply。", p.title or "", want, cur)
    end
    return nil
end
NS._layoutMismatch = layoutMismatch

-- ===== Python 送鍵需要的遊戲按鍵綁定（換目標巨集、補師協助打怪巨集、小隊選人鍵）=====
-- 用 override binding：只在插件載入期間有效、不改玩家存檔裡的按鍵設定；每次登入自動重新綁上。
-- 清單存在 ESP32AssistBlocksDB.pythonBindings，由套用快捷列配置時從 Python 的 Pending 寫入。
local bindOwner = CreateFrame("Frame", "ESP32AssistBlocksPythonBindingOwner", UIParent)
local bindingsPending = false   -- 戰鬥中或巨集清單還沒載入，等事件再綁一次

local function savedBindings()
    if type(ESP32AssistBlocksDB) ~= "table" or type(ESP32AssistBlocksDB.pythonBindings) ~= "table" then
        return {}
    end
    return ESP32AssistBlocksDB.pythonBindings
end

local function sanitizeBindings(raw)
    local out = {}
    if type(raw) ~= "table" then return out end
    for _, b in ipairs(raw) do
        if type(b) == "table" and type(b.key) == "string" and b.key ~= "" then
            local item = { key = b.key, label = type(b.label) == "string" and b.label or "" }
            if type(b.command) == "string" and b.command ~= "" then
                item.command = b.command
                out[#out + 1] = item
            elseif type(b.macroName) == "string" and b.macroName ~= "" and type(b.macroBody) == "string" and b.macroBody ~= "" then
                item.macroName = b.macroName
                item.macroBody = b.macroBody
                out[#out + 1] = item
            end
        end
    end
    return out
end

-- 每個鍵目前的狀態：ok 已綁定／off 玩家在 /eab 停用／wait 巨集還沒載入／combat 戰鬥中等脫戰／fail 失敗
NS.PythonBindingStatus = NS.PythonBindingStatus or {}

local function disabledKeys()
    if type(ESP32AssistBlocksDB) ~= "table" then return {} end
    if type(ESP32AssistBlocksDB.pythonBindingsOff) ~= "table" then ESP32AssistBlocksDB.pythonBindingsOff = {} end
    return ESP32AssistBlocksDB.pythonBindingsOff
end

-- 綁上 savedBindings()；create=true 時會建立／更新需要的巨集（只在玩家按「套用」或 /eab 重新綁定時）。回傳 (成功數, 失敗清單)
function NS.ApplyPythonBindings(create)
    local status = NS.PythonBindingStatus
    if not ClearOverrideBindings or not SetOverrideBinding then return 0, {} end
    if InCombatLockdown and InCombatLockdown() then
        bindingsPending = true
        for _, b in ipairs(savedBindings()) do status[b.key] = "combat" end
        if NS.RefreshBindingsPanel then NS.RefreshBindingsPanel() end
        return 0, {}
    end
    ClearOverrideBindings(bindOwner)
    for k in pairs(status) do status[k] = nil end
    local off = disabledKeys()
    local ok, failed = 0, {}
    local waiting = false
    for _, b in ipairs(savedBindings()) do
        local done = false
        if off[b.key] then
            status[b.key] = "off"
        else
            if b.command then
                done = pcall(SetOverrideBinding, bindOwner, false, b.key, b.command)
            elseif b.macroName and SetOverrideBindingMacro then
                local idx = ensureMacro(b.macroName, b.macroBody, nil, create)
                if idx then
                    done = pcall(SetOverrideBindingMacro, bindOwner, false, b.key, idx)
                elseif not create then
                    waiting = true
                    status[b.key] = "wait"
                end
            end
            if done then
                ok = ok + 1
                status[b.key] = "ok"
            elseif status[b.key] ~= "wait" then
                status[b.key] = "fail"
                failed[#failed + 1] = b.key .. " " .. (b.label or "")
            end
        end
    end
    bindingsPending = waiting
    if NS.RefreshBindingsPanel then NS.RefreshBindingsPanel() end
    return ok, failed
end

-- /eab「Python 按鍵」分頁用：目前清單（含停用狀態）
function NS.GetPythonBindingRows()
    local rows, off = {}, disabledKeys()
    for _, b in ipairs(savedBindings()) do
        rows[#rows + 1] = {
            key = b.key, label = b.label or "", command = b.command, macroName = b.macroName,
            enabled = not off[b.key], status = NS.PythonBindingStatus[b.key],
        }
    end
    return rows
end

-- 在 /eab 開關單一按鍵（停用的鍵恢復成玩家自己原本的綁定）；設定跨登入保存，Python 重新同步也不會被打開
function NS.SetPythonBindingEnabled(key, enabled)
    local off = disabledKeys()
    off[key] = (not enabled) or nil
    return NS.ApplyPythonBindings(true)
end

local STATUS_TEXT = {
    ok = "|cff4ade80已綁定|r", off = "|cff94a3b8已停用（用你原本的按鍵）|r", wait = "|cfffacc15等待巨集載入|r",
    combat = "|cfffacc15戰鬥中，脫戰後綁定|r", fail = "|cfff87171綁定失敗|r",
}

function NS.PrintPythonBindings()
    local rows = NS.GetPythonBindingRows()
    if #rows == 0 then
        print("|cff38bdf8ESP32AssistBlocks:|r 目前沒有 Python 需要的按鍵綁定（Python 沒啟用 AoE 換目標或小隊補血）。")
        return
    end
    for _, r in ipairs(rows) do
        local what = r.command and ("指令 " .. r.command) or ("巨集「" .. (r.macroName or "?") .. "」")
        print(string.format("|cff38bdf8ESP32AssistBlocks:|r %s＝%s（%s）%s", r.key, r.label, what,
            STATUS_TEXT[r.status or ""] or ""))
    end
end

local bindingsPanel = nil
local MAX_BIND_ROWS = 10

function NS.RefreshBindingsPanel()
    if not bindingsPanel or not bindingsPanel.rows then return end
    local rows = NS.GetPythonBindingRows()
    bindingsPanel.empty:SetShown(#rows == 0)
    for i = 1, MAX_BIND_ROWS do
        local ui, r = bindingsPanel.rows[i], rows[i]
        if r then
            ui.key = r.key
            ui.check:SetChecked(r.enabled)
            local what = r.command and ("WoW 指令 " .. r.command) or ("巨集「" .. (r.macroName or "?") .. "」")
            ui.text:SetText(string.format("|cffffffff%s|r  %s  |cff94a3b8%s|r  %s", r.key, r.label, what,
                STATUS_TEXT[r.status or ""] or ""))
            ui.check:Show()
            ui.text:Show()
        else
            ui.key = nil
            ui.check:Hide()
            ui.text:Hide()
        end
    end
end

-- /eab 第 6 分頁「Python 按鍵」
function NS.BuildBindingsPanel(parent)
    local panel = CreateFrame("Frame", nil, parent)
    panel:SetPoint("TOPLEFT", parent, "TOPLEFT", 0, -56)
    panel:SetPoint("BOTTOMRIGHT", parent, "BOTTOMRIGHT", 0, 0)
    panel:Hide()

    local title = panel:CreateFontString(nil, "OVERLAY", "GameFontNormal")
    title:SetPoint("TOPLEFT", panel, "TOPLEFT", 20, -8)
    title:SetText("Python 送鍵需要的遊戲按鍵")
    local desc = panel:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
    desc:SetPoint("TOPLEFT", title, "BOTTOMLEFT", 0, -6)
    desc:SetWidth(680)
    desc:SetJustifyH("LEFT")
    desc:SetText("Python 同步時依你啟用的功能自動產生（AoE 換目標、小隊補血選人、補師回去打怪）。\n"
        .. "只在本插件啟用時有效，不會改到你存檔裡的按鍵設定；取消勾選就恢復成你原本的綁定。巨集與 /eab 巨集庫同名共用。")

    panel.empty = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    panel.empty:SetPoint("TOPLEFT", desc, "BOTTOMLEFT", 0, -16)
    panel.empty:SetText("目前沒有：Python 沒有啟用需要綁鍵的功能。啟用後在 Python 按「同步到遊戲」並套用即可。")

    panel.rows = {}
    local anchor = desc
    for i = 1, MAX_BIND_ROWS do
        local cb = CreateFrame("CheckButton", nil, panel, "UICheckButtonTemplate")
        cb:SetSize(24, 24)
        cb:SetPoint("TOPLEFT", anchor, "BOTTOMLEFT", (i == 1) and 0 or 0, (i == 1) and -14 or -2)
        local fs = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
        fs:SetPoint("LEFT", cb, "RIGHT", 4, 0)
        fs:SetWidth(640)
        fs:SetJustifyH("LEFT")
        local row = { check = cb, text = fs }
        cb:SetScript("OnClick", function(self)
            if row.key then NS.SetPythonBindingEnabled(row.key, self:GetChecked() and true or false) end
        end)
        panel.rows[i] = row
        anchor = cb
    end

    local rebind = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    rebind:SetSize(160, 24)
    rebind:SetPoint("BOTTOMLEFT", panel, "BOTTOMLEFT", 20, 16)
    rebind:SetText("重新建立並綁定")
    rebind:SetScript("OnClick", function()
        local ok, failed = NS.ApplyPythonBindings(true)
        print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已重新綁定 %d 個按鍵。", ok))
        if #failed > 0 then
            print("|cffffaa00ESP32AssistBlocks:|r 綁定失敗：" .. table.concat(failed, "、"))
        end
    end)

    bindingsPanel = panel
    panel:SetScript("OnShow", NS.RefreshBindingsPanel)
    return panel
end

local function applyPendingBindings(p)
    if type(ESP32AssistBlocksDB) ~= "table" then return 0, {} end
    -- 新配置沒有 bindings 代表 Python 目前沒啟用需要綁鍵的功能：清掉舊綁定
    ESP32AssistBlocksDB.pythonBindings = sanitizeBindings(p.bindings)
    return NS.ApplyPythonBindings(true)
end

function NS.ApplyPendingBarLayout()
    local p = pending()
    if not p then
        print("|cff38bdf8ESP32AssistBlocks:|r 沒有 Python 送來的快捷列配置。請在 Python 職業邏輯或天賦頁按「同步到遊戲 /eab」後 /reload。")
        return
    end
    local why = layoutMismatch(p)
    if why then
        print("|cffffaa00ESP32AssistBlocks:|r " .. why)
        return
    end
    if InCombatLockdown and InCombatLockdown() then
        waitingForCombatEnd = true
        print("|cffffaa00ESP32AssistBlocks:|r 戰鬥中不能改快捷列，脫戰後自動套用。")
        return
    end
    local placed, missing = {}, {}
    local formCopies = 0
    for n = 1, 20 do
        local slot = p.slots[n]
        if type(slot) == "table" and (slot.id or slot.name) then
            local key = (n <= 10) and ((n == 10) and "0" or tostring(n)) or ((n == 20) and "S0" or ("S" .. tostring(n - 10)))
            local targetAct = (n <= 10) and actionSlotFor(n) or (NS.ResolveActionSlot and NS.ResolveActionSlot(n) or (60 + n - 10))
            if pickup(slot) then
                PlaceAction(targetAct)
                ClearCursor()
                placed[#placed + 1] = key .. " " .. (slot.name or "?")
                if n <= 10 then
                    for _, base in ipairs(formBarOffsets()) do
                        if pickup(slot) then
                            PlaceAction(base + n)
                        end
                        ClearCursor()
                        formCopies = formCopies + 1
                    end
                end
            else
                missing[#missing + 1] = key .. " " .. (slot.name or "?")
                -- 第二排輸出擴充格：天賦沒點就清空這格，避免格子裡的舊動作亮燈被 Python 當成這個技能按出去
                if slot.clearIfMissing and PickupAction and (not HasAction or HasAction(targetAct)) then
                    ClearCursor()
                    pcall(PickupAction, targetAct)
                    ClearCursor()
                end
            end
        end
    end
    ClearCursor()
    local ruleCount = applyPendingSlotRules(p)
    local bindOk, bindFailed = applyPendingBindings(p)
    local blocksDone = (NS.ApplyPythonBlocks and NS.ApplyPythonBlocks(p.eabBlocks)) or {}
    if type(ESP32AssistBlocksDB) == "table" then
        ESP32AssistBlocksDB.appliedBarToken = p.token
    end
    print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已把 %d 個技能放到主快捷列：%s", #placed, table.concat(placed, "、")))
    if formCopies > 0 then
        print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已把同樣的 1~0 配置複製到潛行／變身快捷列（%d 格），潛行或變身後按鍵位置不變。", formCopies))
    end
    if ruleCount > 0 then
        print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已同步寫入 %d 條本專精 /eab 色塊循環規則（已立即生效）。", ruleCount))
    end
    if #missing > 0 then
        print("|cffffaa00ESP32AssistBlocks:|r 還沒學會、沒放的鍵（原本格子不動）：" .. table.concat(missing, "、"))
    end
    if #blocksDone > 0 then
        print("|cff38bdf8ESP32AssistBlocks:|r 已依 Python 設定色塊：" .. table.concat(blocksDone, "、"))
    end
    if bindOk > 0 then
        local names = {}
        for _, b in ipairs(savedBindings()) do names[#names + 1] = b.key .. "＝" .. (b.label or "") end
        print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已自動綁定 %d 個 Python 需要的按鍵：%s", bindOk, table.concat(names, "、")))
    end
    if #bindFailed > 0 then
        print("|cffffaa00ESP32AssistBlocks:|r 這些按鍵綁定失敗，請手動設定：" .. table.concat(bindFailed, "、"))
    end
end

local function describe(p)
    local lines = {}
    local rules = type(p.rules) == "table" and p.rules or {}
    for n = 1, 20 do
        local slot = p.slots[n]
        local key = (n <= 10) and ((n == 10) and "0" or tostring(n)) or ((n == 20) and "S0" or ("S" .. tostring(n - 10)))
        if type(slot) == "table" then
            lines[#lines + 1] = string.format("%s：%s%s", key, slot.name or "?", formatRuleTag(rules[n]))
        elseif type(rules[n]) == "table" and rules[n].enabled == false then
            lines[#lines + 1] = string.format("%s：（保命／斷法不參與輸出燈）", key)
        end
    end
    if type(p.eabBlocks) == "table" and #p.eabBlocks > 0 then
        lines[#lines + 1] = "色塊設定（Python 自動群怪）："
        for _, b in ipairs(p.eabBlocks) do
            if type(b) == "table" and b.key then
                lines[#lines + 1] = string.format("  %s：%s", b.key,
                    b.enabled and ("附近交戰敵人 ≥" .. tostring(b.pct or "?") .. " 隻亮燈") or "關閉")
            end
        end
    end
    if type(p.bindings) == "table" and #p.bindings > 0 then
        lines[#lines + 1] = "按鍵綁定（Python 送鍵需要）："
        for _, b in ipairs(p.bindings) do
            if type(b) == "table" and b.key then
                lines[#lines + 1] = string.format("  %s＝%s", b.key, b.label or "")
            end
        end
    end
    return table.concat(lines, "\n")
end

StaticPopupDialogs = StaticPopupDialogs or {}
StaticPopupDialogs["EAB_APPLY_BAR_LAYOUT"] = {
    text = "%s",
    button1 = "套用到快捷列",
    button2 = "這次略過",
    OnAccept = function() NS.ApplyPendingBarLayout() end,
    OnCancel = function()
        local p = pending()
        if p and type(ESP32AssistBlocksDB) == "table" then ESP32AssistBlocksDB.appliedBarToken = p.token end
        print("|cff38bdf8ESP32AssistBlocks:|r 已略過。之後想套用請打 /eab barapply")
    end,
    timeout = 0,
    whileDead = true,
    hideOnEscape = true,
    preferredIndex = 3,
}

function NS.ShowPendingBarLayout(force)
    local p = pending()
    if not p then
        if force then NS.ApplyPendingBarLayout() end
        return
    end
    local why = layoutMismatch(p)
    if why then
        if force then print("|cffffaa00ESP32AssistBlocks:|r " .. why) end
        return
    end
    if not force and type(ESP32AssistBlocksDB) == "table" and ESP32AssistBlocksDB.appliedBarToken == p.token then
        return
    end
    local suffix = (type(p.rules) == "table")
        and "會套用主快捷列 1~0 並同步寫入本專精 /eab 色塊循環規則（還沒學會的技能那格保持原樣）。"
        or "會覆蓋主快捷列 1~0（還沒學會的技能那格保持原樣）。"
    local text = string.format("Python 送來新的循環與快捷列配置：\n%s\n\n%s\n\n%s",
        p.title or "", describe(p), suffix)
    if StaticPopup_Show then StaticPopup_Show("EAB_APPLY_BAR_LAYOUT", text) end
end

-- ===== Python 一鍵重新載入：Python 存好設定後用 ESP32 按 Ctrl+Shift+F11，遊戲跳出確認視窗 =====
-- 按「立即重新載入」才 ReloadUI；重新載入後若有 Python 送來的快捷列配置就直接套用（不再問第二次）。
NS.RELOAD_PROMPT_KEY = "CTRL-SHIFT-F11"

if StaticPopupDialogs then
    StaticPopupDialogs["EAB_RELOAD_FOR_PYTHON"] = {
        text = "%s",
        button1 = "立即重新載入",
        button2 = "稍後",
        OnAccept = function()
            if type(ESP32AssistBlocksDB) == "table" then ESP32AssistBlocksDB.autoApplyAfterReload = true end
            ReloadUI()
        end,
        timeout = 0,
        whileDead = true,
        hideOnEscape = true,
        preferredIndex = 3,
    }
end

function NS.RequestReloadForPython(text)
    if not StaticPopup_Show then return end
    StaticPopup_Show("EAB_RELOAD_FOR_PYTHON", text or
        "Python 已更新設定（快捷列擺位／色塊規則）。\n\n重新載入介面後才會生效，要現在重新載入嗎？")
end

local reloadButton = CreateFrame("Button", "ESP32AssistBlocksReloadPromptButton", UIParent)
reloadButton:Hide()
reloadButton:SetScript("OnClick", function() NS.RequestReloadForPython() end)

local bindingDone = false
local function bindReloadKey()
    if bindingDone or not SetOverrideBindingClick then return end
    if InCombatLockdown and InCombatLockdown() then return end   -- 戰鬥中不能改按鍵綁定，脫戰再綁
    local ok = pcall(SetOverrideBindingClick, reloadButton, true, NS.RELOAD_PROMPT_KEY, reloadButton:GetName())
    bindingDone = ok
end

local ev = CreateFrame("Frame")
ev:RegisterEvent("PLAYER_ENTERING_WORLD")
ev:RegisterEvent("PLAYER_REGEN_ENABLED")
ev:RegisterEvent("UPDATE_MACROS")
ev:SetScript("OnEvent", function(_, event)
    if event == "UPDATE_MACROS" then
        -- 巨集清單載入／變動後，補綁登入時還找不到巨集的按鍵
        if bindingsPending then NS.ApplyPythonBindings(false) end
        return
    end
    bindReloadKey()
    if event == "PLAYER_REGEN_ENABLED" then
        if waitingForCombatEnd then
            waitingForCombatEnd = false
            NS.ApplyPendingBarLayout()
        elseif bindingsPending then
            NS.ApplyPythonBindings(false)
        end
        return
    end
    NS.ApplyPythonBindings(false)
    local auto = type(ESP32AssistBlocksDB) == "table" and ESP32AssistBlocksDB.autoApplyAfterReload
    if type(ESP32AssistBlocksDB) == "table" then ESP32AssistBlocksDB.autoApplyAfterReload = nil end
    local function afterLoad()
        local p = pending()
        -- 從確認視窗重新載入的：配置是新的而且職業／專精相符就直接套用（剛剛已經按過確定）
        if auto and p and not layoutMismatch(p)
            and not (type(ESP32AssistBlocksDB) == "table" and ESP32AssistBlocksDB.appliedBarToken == p.token) then
            NS.ApplyPendingBarLayout()
        else
            NS.ShowPendingBarLayout(false)
        end
    end
    if C_Timer and C_Timer.After then
        C_Timer.After(2, afterLoad)
    else
        afterLoad()
    end
end)
