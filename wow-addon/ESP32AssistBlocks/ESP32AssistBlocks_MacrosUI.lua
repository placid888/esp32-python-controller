-- ESP32AssistBlocks_MacrosUI.lua
-- Visual drag-and-drop Macro Library + Custom Macro Editor integrated into /eab
local _, NS = ...
local _, PLAYER_CLASS = UnitClass("player")

local MAX_ACCOUNT_MACROS = 120
local MAX_CHAR_MACROS = 18

local function resolveIconTexture(entry)
    if entry.spellId and entry.spellId > 0 then
        if C_Spell and C_Spell.GetSpellTexture then
            local ok, tex = pcall(C_Spell.GetSpellTexture, entry.spellId)
            if ok and tex then return tex end
        elseif GetSpellTexture then
            local ok, tex = pcall(GetSpellTexture, entry.spellId)
            if ok and tex then return tex end
        end
    end
    if entry.icon and entry.icon ~= "" and entry.icon ~= 0 then
        local num = tonumber(entry.icon)
        return num or entry.icon
    end
    return 134400 -- Question mark
end

local function resolveCreateIconArg(entry)
    local body = entry.body or ""
    -- If macro uses #showtooltip, use question mark so WoW dynamically shows the spell icon on action bars!
    if body:find("#showtooltip", 1, true) and (not entry.forceIcon) then
        return "INV_MISC_QUESTIONMARK"
    end
    local tex = resolveIconTexture(entry)
    return tex or "INV_MISC_QUESTIONMARK"
end

local function trimStr(s)
    return (s or ""):match("^%s*(.-)%s*$")
end

-- 巨集名稱上限 16 bytes；中文一字 3 bytes，直接 sub 會切壞字，改成依 UTF-8 字元邊界截斷
local function utf8Truncate(s, maxBytes)
    if #s <= maxBytes then return s end
    local cut = maxBytes
    -- 往前退到字元開頭（續位元組為 0x80~0xBF）
    while cut > 0 do
        local b = s:byte(cut + 1)
        if not b or b < 0x80 or b >= 0xC0 then break end
        cut = cut - 1
    end
    return s:sub(1, cut)
end
NS.Utf8Truncate = utf8Truncate

local function currentSpecIndex()
    if GetSpecialization then
        local ok, idx = pcall(GetSpecialization)
        if ok and type(idx) == "number" then return idx end
    end
    return nil
end

-- 此巨集是否適用目前專精（沒標專精 = 全專精適用）
local function entryFitsSpec(entry, specIdx)
    if type(entry.specIdx) ~= "table" or #entry.specIdx == 0 or not specIdx then return true end
    for _, i in ipairs(entry.specIdx) do
        if i == specIdx then return true end
    end
    return false
end
NS.MacroEntryFitsSpec = entryFitsSpec

-- Create or update real WoW macro and pick it up onto the mouse cursor for instant action bar drop
local function pickupMacroEntry(entry, isCommon)
    if InCombatLockdown() then
        print("|cffff5555ESP32AssistBlocks:|r 戰鬥中無法建立或拖放巨集，請脫戰後再操作！")
        return false
    end

    local macroName = trimStr(entry.name)
    if macroName == "" then macroName = "EAB巨集" end
    macroName = utf8Truncate(macroName, 16)
    local body = entry.body or ""
    local iconArg = resolveCreateIconArg(entry)

    local idx = GetMacroIndexByName(macroName)
    if idx and idx > 0 then
        EditMacro(idx, macroName, iconArg, body)
    else
        local numGlobal, numPerChar = GetNumMacros()
        local wantPerChar = not isCommon
        local canPerChar = (numPerChar < MAX_CHAR_MACROS)
        local canGlobal = (numGlobal < MAX_ACCOUNT_MACROS)

        if wantPerChar and not canPerChar and canGlobal then
            wantPerChar = false
        elseif (not wantPerChar) and not canGlobal and canPerChar then
            wantPerChar = true
        elseif (not canPerChar) and (not canGlobal) then
            print("|cffff5555ESP32AssistBlocks:|r 系統巨集欄已滿（通用 120 / 角色 18），請先按 /m 刪除不要的巨集！")
            return false
        end

        idx = CreateMacro(macroName, iconArg, body, wantPerChar)
        if not idx or idx == 0 then
            print("|cffff5555ESP32AssistBlocks:|r 建立巨集失敗，請確認巨集名稱與格數。")
            return false
        end
    end

    PickupMacro(idx)
    print(string.format("|cff38bdf8ESP32AssistBlocks:|r 已拿取巨集「|cff00ff88%s|r」，直接點快捷列即可放置！", macroName))
    return true
end

local function ensureCustomMacrosDB()
    if type(ESP32AssistBlocksDB) ~= "table" then ESP32AssistBlocksDB = {} end
    if type(ESP32AssistBlocksDB.customMacros) ~= "table" then
        ESP32AssistBlocksDB.customMacros = {}
    end
    return ESP32AssistBlocksDB.customMacros
end

-- Modal Custom Macro Editor
local editorFrame = nil
local editorRefs = {}
local editingCustomIndex = nil
local onEditorSavedCallback = nil

local function openMacroEditor(templateEntry, customIdx, onSaved)
    onEditorSavedCallback = onSaved
    editingCustomIndex = customIdx

    if not editorFrame then
        local ef = CreateFrame("Frame", "EAB_MacroEditorFrame", UIParent, "BasicFrameTemplateWithInset")
        ef:SetSize(430, 395)
        ef:SetPoint("CENTER", UIParent, "CENTER", 40, 0)
        ef:SetMovable(true)
        ef:EnableMouse(true)
        ef:RegisterForDrag("LeftButton")
        ef:SetScript("OnDragStart", ef.StartMoving)
        ef:SetScript("OnDragStop", ef.StopMovingOrSizing)
        ef:SetFrameStrata("FULLSCREEN_DIALOG")
        ef:Hide()

        ef.TitleBg:SetHeight(28)
        ef.title = ef:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
        ef.title:SetPoint("CENTER", ef.TitleBg, "CENTER", 0, 0)
        ef.title:SetText("自訂巨集編輯器")

        -- Preview icon
        local prevIcon = ef:CreateTexture(nil, "ARTWORK")
        prevIcon:SetSize(38, 38)
        prevIcon:SetPoint("TOPLEFT", ef, "TOPLEFT", 18, -38)
        prevIcon:SetTexture(134400)
        editorRefs.prevIcon = prevIcon

        local function makeField(label, x, y, w)
            local lbl = ef:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
            lbl:SetPoint("TOPLEFT", ef, "TOPLEFT", x, y)
            lbl:SetText(label)
            local eb = CreateFrame("EditBox", nil, ef, "InputBoxTemplate")
            eb:SetSize(w, 20)
            eb:SetAutoFocus(false)
            eb:SetPoint("TOPLEFT", ef, "TOPLEFT", x, y - 16)
            eb:SetScript("OnEscapePressed", eb.ClearFocus)
            return eb
        end

        editorRefs.nameBox = makeField("快捷列短名（最多5個中文字）:", 68, -36, 155)
        editorRefs.iconBox = makeField("圖示法術ID（留空自動抓）:", 240, -36, 165)
        editorRefs.titleBox = makeField("顯示標題 / 說明:", 18, -82, 235)

        -- Scope toggle button (COMMON vs PLAYER_CLASS)
        local scopeLbl = ef:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
        scopeLbl:SetPoint("TOPLEFT", ef, "TOPLEFT", 268, -82)
        scopeLbl:SetText("歸屬分類:")

        local scopeBtn = CreateFrame("Button", nil, ef, "GameMenuButtonTemplate")
        scopeBtn:SetSize(140, 22)
        scopeBtn:SetPoint("TOPLEFT", ef, "TOPLEFT", 268, -98)
        scopeBtn:SetScript("OnClick", function(self)
            if self.scope == "COMMON" then
                self.scope = PLAYER_CLASS
            else
                self.scope = "COMMON"
            end
            self:SetText(NS.CLASS_LABELS[self.scope] or self.scope)
        end)
        editorRefs.scopeBtn = scopeBtn

        -- Update preview icon live when typing spell ID / icon ID
        editorRefs.iconBox:SetScript("OnTextChanged", function(self)
            local val = tonumber(trimStr(self:GetText()))
            if val and val > 0 then
                local tex = resolveIconTexture({ spellId = val, icon = val })
                editorRefs.prevIcon:SetTexture(tex or 134400)
            else
                editorRefs.prevIcon:SetTexture(134400)
            end
        end)

        -- Multi-line macro body editor
        local bodyLbl = ef:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
        bodyLbl:SetPoint("TOPLEFT", ef, "TOPLEFT", 18, -130)
        bodyLbl:SetText("巨集內容（上限 255 字元）:")

        local countLbl = ef:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
        countLbl:SetPoint("TOPRIGHT", ef, "TOPRIGHT", -20, -130)
        countLbl:SetText("0 / 255")
        editorRefs.countLbl = countLbl

        local bodyBg = CreateFrame("Frame", nil, ef, "BackdropTemplate")
        bodyBg:SetPoint("TOPLEFT", ef, "TOPLEFT", 16, -148)
        bodyBg:SetSize(396, 185)
        bodyBg:SetBackdrop({
            bgFile = "Interface\\ChatFrame\\ChatFrameBackground",
            edgeFile = "Interface\\Tooltips\\UI-Tooltip-Border",
            tile = true, tileSize = 16, edgeSize = 12,
            insets = { left = 4, right = 4, top = 4, bottom = 4 },
        })
        bodyBg:SetBackdropColor(0.06, 0.07, 0.1, 0.92)
        bodyBg:SetBackdropBorderColor(0.35, 0.45, 0.55, 0.9)

        local scroll = CreateFrame("ScrollFrame", nil, bodyBg, "UIPanelScrollFrameTemplate")
        scroll:SetPoint("TOPLEFT", bodyBg, "TOPLEFT", 6, -6)
        scroll:SetPoint("BOTTOMRIGHT", bodyBg, "BOTTOMRIGHT", -26, 6)

        local bodyBox = CreateFrame("EditBox", nil, scroll)
        bodyBox:SetMultiLine(true)
        bodyBox:SetMaxLetters(255)
        bodyBox:SetFontObject("ChatFontNormal")
        bodyBox:SetWidth(356)
        bodyBox:SetAutoFocus(false)
        bodyBox:SetScript("OnEscapePressed", bodyBox.ClearFocus)
        bodyBox:SetScript("OnTextChanged", function(self)
            local len = #(self:GetText() or "")
            editorRefs.countLbl:SetText(string.format("%d / 255", len))
        end)
        scroll:SetScrollChild(bodyBox)
        bodyBg:EnableMouse(true)
        bodyBg:SetScript("OnMouseDown", function() bodyBox:SetFocus() end)
        editorRefs.bodyBox = bodyBox

        local function buildEntryFromEditor()
            local name = trimStr(editorRefs.nameBox:GetText())
            if name == "" then name = "自訂巨集" end
            local title = trimStr(editorRefs.titleBox:GetText())
            if title == "" then title = name end
            local rawIcon = trimStr(editorRefs.iconBox:GetText())
            local iconNum = tonumber(rawIcon) or 0
            local base = editorRefs.baseEntry or {}
            return {
                name = name,
                title = title,
                desc = (base.title == title and base.desc) or title,
                spec = base.spec,
                specIdx = base.specIdx,
                src = base.src,
                spellId = iconNum,
                icon = iconNum > 0 and iconNum or 134400,
                scope = editorRefs.scopeBtn.scope or "COMMON",
                body = editorRefs.bodyBox:GetText() or "",
            }
        end

        local saveBtn = CreateFrame("Button", nil, ef, "GameMenuButtonTemplate")
        saveBtn:SetSize(96, 26)
        saveBtn:SetPoint("BOTTOMLEFT", ef, "BOTTOMLEFT", 16, 16)
        saveBtn:SetText("儲存自訂")
        saveBtn:SetScript("OnClick", function()
            local list = ensureCustomMacrosDB()
            local item = buildEntryFromEditor()
            if editingCustomIndex and list[editingCustomIndex] then
                list[editingCustomIndex] = item
            else
                table.insert(list, item)
            end
            ef:Hide()
            if onEditorSavedCallback then onEditorSavedCallback() end
            print("|cff38bdf8ESP32AssistBlocks:|r 已儲存自訂巨集「" .. item.name .. "」！")
        end)

        local dragBtn = CreateFrame("Button", nil, ef, "GameMenuButtonTemplate")
        dragBtn:SetSize(128, 26)
        dragBtn:SetPoint("LEFT", saveBtn, "RIGHT", 8, 0)
        dragBtn:SetText("儲存並直接拿取")
        dragBtn:SetScript("OnClick", function()
            local list = ensureCustomMacrosDB()
            local item = buildEntryFromEditor()
            if editingCustomIndex and list[editingCustomIndex] then
                list[editingCustomIndex] = item
            else
                table.insert(list, item)
            end
            ef:Hide()
            if onEditorSavedCallback then onEditorSavedCallback() end
            pickupMacroEntry(item, item.scope == "COMMON")
        end)

        local delBtn = CreateFrame("Button", nil, ef, "GameMenuButtonTemplate")
        delBtn:SetSize(74, 26)
        delBtn:SetPoint("LEFT", dragBtn, "RIGHT", 8, 0)
        delBtn:SetText("刪除")
        delBtn:SetScript("OnClick", function()
            local list = ensureCustomMacrosDB()
            if editingCustomIndex and list[editingCustomIndex] then
                local removed = table.remove(list, editingCustomIndex)
                print("|cff38bdf8ESP32AssistBlocks:|r 已刪除自訂巨集「" .. (removed.name or "") .. "」")
            end
            ef:Hide()
            if onEditorSavedCallback then onEditorSavedCallback() end
        end)
        editorRefs.delBtn = delBtn

        local cancelBtn = CreateFrame("Button", nil, ef, "GameMenuButtonTemplate")
        cancelBtn:SetSize(74, 26)
        cancelBtn:SetPoint("LEFT", delBtn, "RIGHT", 8, 0)
        cancelBtn:SetText("取消")
        cancelBtn:SetScript("OnClick", function() ef:Hide() end)

        editorFrame = ef
    end

    local e = templateEntry or {}
    editorRefs.baseEntry = e
    editorFrame.title:SetText(customIdx and "編輯自訂巨集" or "新增自訂巨集")
    editorRefs.nameBox:SetText(e.name or "")
    editorRefs.titleBox:SetText(e.title or "")
    local iconVal = (e.spellId and e.spellId > 0) and tostring(e.spellId) or ((e.icon and e.icon ~= 134400) and tostring(e.icon) or "")
    editorRefs.iconBox:SetText(iconVal)
    editorRefs.bodyBox:SetText(e.body or "#showtooltip\n/cast ")
    editorRefs.scopeBtn.scope = e.scope or PLAYER_CLASS
    editorRefs.scopeBtn:SetText(NS.CLASS_LABELS[editorRefs.scopeBtn.scope] or editorRefs.scopeBtn.scope)
    editorRefs.prevIcon:SetTexture(resolveIconTexture(e))
    editorRefs.countLbl:SetText(string.format("%d / 255", #(editorRefs.bodyBox:GetText() or "")))
    if customIdx then
        editorRefs.delBtn:Show()
    else
        editorRefs.delBtn:Hide()
    end

    editorFrame:Show()
    editorFrame:Raise()
end

-- Build Macro Library Panel inside /eab
function NS.BuildMacroPanel(parent)
    local panel = CreateFrame("Frame", nil, parent)
    panel:SetPoint("TOPLEFT", parent, "TOPLEFT", 10, -60)
    panel:SetPoint("BOTTOMRIGHT", parent, "BOTTOMRIGHT", -10, 10)
    panel:Hide()

    local activeCategory = PLAYER_CLASS -- PLAYER_CLASS | "COMMON" | "CUSTOM" | any class key
    local otherClassIdx = 0             -- 0 = 還沒切換；第一次按會到 CLASS_ORDER[2]（法師）
    local onlyMySpec = false
    local cardPool = {}

    local filterBtns = {}
    local refreshGrid

    local function setFilterActive(cat)
        activeCategory = cat
        for k, b in pairs(filterBtns) do
            if k == cat then
                b:Disable()
            else
                b:Enable()
            end
        end
        if refreshGrid then refreshGrid() end
    end

    -- Top filter bar
    local myClassLabel = NS.CLASS_LABELS[PLAYER_CLASS] or PLAYER_CLASS
    local btnSpecs = {
        { key = PLAYER_CLASS, text = "本職業 (" .. myClassLabel .. ")", w = 124 },
        { key = "COMMON",     text = "全職業通用",                       w = 96 },
        { key = "CUSTOM",     text = "我的自訂",                         w = 84 },
    }

    local xOff = 10
    for _, sp in ipairs(btnSpecs) do
        local b = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
        b:SetSize(sp.w, 24)
        b:SetPoint("TOPLEFT", panel, "TOPLEFT", xOff, -4)
        b:SetText(sp.text)
        b:SetScript("OnClick", function() setFilterActive(sp.key) end)
        filterBtns[sp.key] = b
        xOff = xOff + sp.w + 8
    end

    -- Cycle other classes button
    local otherBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    otherBtn:SetSize(122, 24)
    otherBtn:SetPoint("TOPLEFT", panel, "TOPLEFT", xOff, -4)
    otherBtn:SetText("切換其他職業 >")
    otherBtn:SetScript("OnClick", function(self)
        -- Cycle through all 13 classes
        otherClassIdx = (otherClassIdx % (#NS.CLASS_ORDER - 1)) + 1
        local clsKey = NS.CLASS_ORDER[otherClassIdx + 1] -- skip COMMON at index 1
        self:SetText("職業: " .. (NS.CLASS_LABELS[clsKey] or clsKey) .. " >")
        activeCategory = clsKey
        for _, b in pairs(filterBtns) do b:Enable() end
        if refreshGrid then refreshGrid() end
    end)

    local addBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    addBtn:SetSize(100, 24)
    addBtn:SetPoint("TOPRIGHT", panel, "TOPRIGHT", -10, -4)
    addBtn:SetText("+ 新增自訂")

    -- 只看本專精：本職業分頁才有意義（其他職業／通用一律全部顯示）
    local specBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    specBtn:SetSize(96, 24)
    specBtn:SetPoint("RIGHT", addBtn, "LEFT", -6, 0)
    local function updateSpecBtn()
        specBtn:SetText(onlyMySpec and "顯示全部專精" or "只看本專精")
    end
    updateSpecBtn()
    specBtn:SetScript("OnClick", function()
        onlyMySpec = not onlyMySpec
        updateSpecBtn()
        if refreshGrid then refreshGrid() end
    end)
    specBtn:SetScript("OnEnter", function(self)
        GameTooltip:SetOwner(self, "ANCHOR_BOTTOM")
        GameTooltip:AddLine("只看本專精", 0.22, 0.74, 0.97)
        GameTooltip:AddLine("本職業分頁只列出適用目前專精（含全專精）的巨集；本專精適用的巨集永遠排在前面。", 1, 1, 1, true)
        GameTooltip:Show()
    end)
    specBtn:SetScript("OnLeave", function() GameTooltip:Hide() end)
    addBtn:SetScript("OnClick", function()
        openMacroEditor({ scope = (activeCategory == "COMMON") and "COMMON" or PLAYER_CLASS }, nil, function()
            setFilterActive("CUSTOM")
        end)
    end)

    -- Hint line
    local hint = panel:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
    hint:SetPoint("TOPLEFT", panel, "TOPLEFT", 12, -34)
    hint:SetWidth(692)
    hint:SetJustifyH("LEFT")
    hint:SetText("操作：拖曳或左鍵點一下即可放到快捷列｜右鍵編輯或另存為自訂｜滑鼠停在卡片上看完整介紹｜綠框＝適用目前專精")

    -- Scrollable grid container
    local listBg = CreateFrame("Frame", nil, panel, "BackdropTemplate")
    listBg:SetPoint("TOPLEFT", panel, "TOPLEFT", 10, -54)
    listBg:SetPoint("BOTTOMRIGHT", panel, "BOTTOMRIGHT", -10, 32)
    listBg:SetBackdrop({
        bgFile = "Interface\\ChatFrame\\ChatFrameBackground",
        edgeFile = "Interface\\Tooltips\\UI-Tooltip-Border",
        tile = true, tileSize = 16, edgeSize = 12,
        insets = { left = 4, right = 4, top = 4, bottom = 4 },
    })
    listBg:SetBackdropColor(0.05, 0.06, 0.09, 0.85)
    listBg:SetBackdropBorderColor(0.3, 0.4, 0.5, 0.7)

    local scroll = CreateFrame("ScrollFrame", "EAB_MacroScrollFrame", listBg, "UIPanelScrollFrameTemplate")
    scroll:SetPoint("TOPLEFT", listBg, "TOPLEFT", 6, -6)
    scroll:SetPoint("BOTTOMRIGHT", listBg, "BOTTOMRIGHT", -26, 6)

    local content = CreateFrame("Frame", nil, scroll)
    content:SetSize(656, 400)
    scroll:SetScrollChild(content)

    local emptyLbl = content:CreateFontString(nil, "OVERLAY", "GameFontNormal")
    emptyLbl:SetPoint("CENTER", listBg, "CENTER", -10, 0)
    emptyLbl:SetText("目前沒有自訂巨集，點右上角「+ 新增自訂」或右鍵複製內建巨集！")
    emptyLbl:Hide()

    local statusLbl = panel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    statusLbl:SetPoint("BOTTOMLEFT", panel, "BOTTOMLEFT", 12, 10)
    statusLbl:SetText("")

    local function getOrCreateCard(i)
        if cardPool[i] then return cardPool[i] end
        local card = CreateFrame("Button", nil, content, "BackdropTemplate")
        card:SetSize(210, 52)
        card:SetBackdrop({
            bgFile = "Interface\\ChatFrame\\ChatFrameBackground",
            edgeFile = "Interface\\Tooltips\\UI-Tooltip-Border",
            tile = true, tileSize = 16, edgeSize = 10,
            insets = { left = 3, right = 3, top = 3, bottom = 3 },
        })
        card:SetBackdropColor(0.11, 0.14, 0.20, 0.92)
        card:SetBackdropBorderColor(0.28, 0.42, 0.58, 0.85)

        local icon = card:CreateTexture(nil, "ARTWORK")
        icon:SetSize(34, 34)
        icon:SetPoint("LEFT", card, "LEFT", 7, 0)
        card.iconTex = icon

        local nameTxt = card:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
        nameTxt:SetPoint("TOPLEFT", icon, "TOPRIGHT", 6, -1)
        nameTxt:SetPoint("RIGHT", card, "RIGHT", -5, 0)
        nameTxt:SetJustifyH("LEFT")
        nameTxt:SetWordWrap(false)
        card.nameTxt = nameTxt

        local subTxt = card:CreateFontString(nil, "OVERLAY", "GameFontDisableSmall")
        subTxt:SetPoint("TOPLEFT", nameTxt, "BOTTOMLEFT", 0, -2)
        subTxt:SetPoint("RIGHT", card, "RIGHT", -5, 0)
        subTxt:SetJustifyH("LEFT")
        subTxt:SetWordWrap(false)
        card.subTxt = subTxt

        card:RegisterForClicks("LeftButtonUp", "RightButtonUp")
        card:RegisterForDrag("LeftButton")

        card:SetScript("OnEnter", function(self)
            self:SetBackdropBorderColor(0.22, 0.74, 0.97, 1)
            self:SetBackdropColor(0.15, 0.22, 0.32, 0.98)
            if not self.entry then return end
            GameTooltip:SetOwner(self, "ANCHOR_RIGHT")
            GameTooltip:AddLine(self.entry.title or self.entry.name, 0.22, 0.74, 0.97)
            GameTooltip:AddDoubleLine("快捷列名稱: " .. (self.entry.name or ""),
                "適用: " .. (self.entry.spec or "全專精"), 1, 0.82, 0, 0.6, 0.9, 0.6)
            if self.entry.desc and self.entry.desc ~= "" then
                GameTooltip:AddLine(" ")
                GameTooltip:AddLine("介紹", 1, 0.82, 0)
                GameTooltip:AddLine(self.entry.desc, 1, 1, 1, true)
            end
            GameTooltip:AddLine(" ")
            GameTooltip:AddLine("巨集內容", 1, 0.82, 0)
            GameTooltip:AddLine(self.entry.body or "", 0.65, 0.95, 0.75, true)
            local srcLabel = self.entry.src and NS.MACRO_SOURCES and NS.MACRO_SOURCES[self.entry.src]
            if srcLabel then
                GameTooltip:AddLine("來源：" .. srcLabel, 0.55, 0.55, 0.55)
            end
            GameTooltip:AddLine(" ")
            GameTooltip:AddLine("|cff00ff88左鍵點擊/拖曳|r：直接拿取放到快捷列", 0.8, 0.8, 0.8)
            GameTooltip:AddLine("|cff38bdf8右鍵點擊|r：" .. (self.customIdx and "編輯或刪除此自訂巨集" or "複製並修改為自訂巨集"), 0.8, 0.8, 0.8)
            GameTooltip:Show()
        end)

        card:SetScript("OnLeave", function(self)
            if self.fitsSpec then
                self:SetBackdropBorderColor(0.25, 0.75, 0.45, 0.9)
            else
                self:SetBackdropBorderColor(0.28, 0.42, 0.58, 0.85)
            end
            self:SetBackdropColor(0.11, 0.14, 0.20, 0.92)
            GameTooltip:Hide()
        end)

        card:SetScript("OnDragStart", function(self)
            if self.entry then
                pickupMacroEntry(self.entry, self.isCommon)
            end
        end)

        card:SetScript("OnClick", function(self, btn)
            if not self.entry then return end
            if btn == "RightButton" then
                if self.customIdx then
                    openMacroEditor(self.entry, self.customIdx, refreshGrid)
                else
                    -- Clone built-in into custom editor
                    local copy = {
                        name = self.entry.name,
                        title = self.entry.title,
                        desc = self.entry.desc,
                        spec = self.entry.spec,
                        specIdx = self.entry.specIdx,
                        src = self.entry.src,
                        spellId = self.entry.spellId,
                        icon = self.entry.icon,
                        scope = self.isCommon and "COMMON" or PLAYER_CLASS,
                        body = self.entry.body,
                    }
                    openMacroEditor(copy, nil, function() setFilterActive("CUSTOM") end)
                end
            else
                pickupMacroEntry(self.entry, self.isCommon)
            end
        end)

        cardPool[i] = card
        return card
    end

    refreshGrid = function()
        for _, c in ipairs(cardPool) do c:Hide() end

        local items = {}
        if activeCategory == "CUSTOM" then
            local list = ensureCustomMacrosDB()
            for idx, m in ipairs(list) do
                table.insert(items, {
                    entry = m,
                    customIdx = idx,
                    isCommon = (m.scope == "COMMON"),
                    tag = (NS.CLASS_LABELS[m.scope] or "自訂"),
                })
            end
        else
            local src = NS.BUILTIN_MACROS[activeCategory] or {}
            local isCommon = (activeCategory == "COMMON")
            local tag = NS.CLASS_LABELS[activeCategory] or activeCategory
            local isMine = (activeCategory == PLAYER_CLASS)
            local specIdx = isMine and currentSpecIndex() or nil
            local fit, other = {}, {}
            for _, m in ipairs(src) do
                local fits = isMine and entryFitsSpec(m, specIdx)
                local it = { entry = m, customIdx = nil, isCommon = isCommon, tag = tag, fitsSpec = fits }
                if fits then
                    table.insert(fit, it)
                elseif not (isMine and onlyMySpec) then
                    table.insert(other, it)
                end
            end
            -- 本專精適用的排前面（原順序不變）
            for _, it in ipairs(fit) do table.insert(items, it) end
            for _, it in ipairs(other) do table.insert(items, it) end
        end

        if #items == 0 then
            emptyLbl:Show()
            content:SetHeight(100)
        else
            emptyLbl:Hide()
            local cols = 3
            local cardW, cardH = 210, 52
            local gapX, gapY = 8, 8
            for i, it in ipairs(items) do
                local card = getOrCreateCard(i)
                local col = (i - 1) % cols
                local row = math.floor((i - 1) / cols)
                card:ClearAllPoints()
                card:SetPoint("TOPLEFT", content, "TOPLEFT", 2 + col * (cardW + gapX), -2 - row * (cardH + gapY))
                card.entry = it.entry
                card.customIdx = it.customIdx
                card.isCommon = it.isCommon
                card.fitsSpec = it.fitsSpec
                card:SetBackdropBorderColor(unpack(it.fitsSpec and { 0.25, 0.75, 0.45, 0.9 } or { 0.28, 0.42, 0.58, 0.85 }))
                card.iconTex:SetTexture(resolveIconTexture(it.entry))
                local specTag = it.entry.spec and it.entry.spec ~= "全專精" and ("  |cff7fd8a0" .. it.entry.spec .. "|r") or ""
                card.nameTxt:SetText((it.entry.name or "巨集") .. specTag)
                card.subTxt:SetText(it.entry.title or it.tag)
                card:Show()
            end
            local totalRows = math.ceil(#items / cols)
            content:SetHeight(math.max(100, totalRows * (cardH + gapY) + 12))
        end

        local numGlobal, numPerChar = GetNumMacros()
        statusLbl:SetText(string.format(
            "顯示 %d 個巨集｜系統巨集用量：通用 %d/%d、本角色 %d/%d",
            #items, numGlobal, MAX_ACCOUNT_MACROS, numPerChar, MAX_CHAR_MACROS
        ))
    end

    panel:SetScript("OnShow", function()
        refreshGrid()
    end)

    setFilterActive(PLAYER_CLASS)
    panel.Refresh = refreshGrid
    return panel
end
