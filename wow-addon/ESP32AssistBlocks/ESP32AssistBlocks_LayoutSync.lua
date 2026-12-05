-- ESP32AssistBlocks_LayoutSync.lua
-- 全帳號標準介面一鍵整理模組：
-- 同步 1. 暴雪編輯模式（Edit Mode：小隊／團隊／頭像位置）
--      2. Dominos 快捷列設定檔（彩虹 UI 快捷列版面）
--      3. ESP32AssistBlocks 採點色塊與快捷欄綠燈條座標
-- 支援「基準角色（如烏躂躂）一鍵存檔」＋「新角色首次登入自動套用」＋「/eab 手動一鍵整理」。

local _, NS = ...

local DEFAULT_LAYOUT_NAME = "Wudada Standard"
local DEFAULT_DOMINOS_PROFILE = "Hunter Clean"
local DEFAULT_MUF_PROFILE = "Hunter Clean"
local DEFAULT_CHATTYNATOR_PROFILE = "Hunter Clean"
local DEFAULT_XIV_PROFILE = "烏躂躂 - 日落沼澤"

local function getCharKey()
    local name, realm = UnitName("player"), GetRealmName()
    return (name or "Unknown") .. " - " .. (realm or "Unknown")
end

-- 確保帳號層級 standardLayout 結構完整
function NS.EnsureLayoutSyncDB()
    local db = NS.GetAccountConfig()
    if type(db.standardLayout) ~= "table" then
        db.standardLayout = {}
    end
    local st = db.standardLayout
    if st.autoApplyOnNewChar == nil then st.autoApplyOnNewChar = true end
    if type(st.editModeLayoutName) ~= "string" or st.editModeLayoutName == "" then
        st.editModeLayoutName = DEFAULT_LAYOUT_NAME
    end
    if type(st.dominosProfile) ~= "string" or st.dominosProfile == "" then
        st.dominosProfile = DEFAULT_DOMINOS_PROFILE
    end
    if type(st.mufProfile) ~= "string" or st.mufProfile == "" then
        st.mufProfile = DEFAULT_MUF_PROFILE
    end
    if type(st.chattyProfile) ~= "string" or st.chattyProfile == "" then
        st.chattyProfile = DEFAULT_CHATTYNATOR_PROFILE
    end
    if type(st.xivProfile) ~= "string" or st.xivProfile == "" then
        st.xivProfile = DEFAULT_XIV_PROFILE
    end
    if type(st.appliedChars) ~= "table" then
        st.appliedChars = {}
    end
    if type(st.blocks) ~= "table" then
        st.blocks = {}
    end
    return st
end

-- 從目前角色（例如烏躂躂）擷取 EditMode、Dominos 與採點色塊，存為全帳號標準範本
function NS.CaptureStandardLayout(dbClass, defaultBlocks)
    if InCombatLockdown and InCombatLockdown() then
        print("|cffff5555ESP32AssistBlocks:|r 戰鬥中無法擷取編輯模式版面，請脫戰後再試！")
        return false
    end

    local st = NS.EnsureLayoutSyncDB()
    local summary = {}

    -- 1. 擷取暴雪 Edit Mode 目前啟用版面的匯出字串
    if C_EditMode and C_EditMode.GetLayouts and C_EditMode.ConvertLayoutInfoToString then
        local okLayouts, layoutsInfo = pcall(C_EditMode.GetLayouts)
        if okLayouts and type(layoutsInfo) == "table" and type(layoutsInfo.layouts) == "table" then
            local activeIdx = layoutsInfo.activeLayout
            local activeInfo = activeIdx and layoutsInfo.layouts[activeIdx]
            if activeInfo then
                local okStr, exportStr = pcall(C_EditMode.ConvertLayoutInfoToString, activeInfo)
                if okStr and type(exportStr) == "string" and exportStr ~= "" then
                    st.editModeString = exportStr
                    st.sourceChar = getCharKey()
                    table.insert(summary, "編輯模式(" .. (activeInfo.layoutName or "目前版面") .. ")")
                end
            end
        end
    end

    -- 2. 擷取 Dominos 目前使用的設定檔名稱
    if Dominos and Dominos.db and Dominos.db.GetCurrentProfile then
        local okProf, profName = pcall(function() return Dominos.db:GetCurrentProfile() end)
        if okProf and type(profName) == "string" and profName ~= "" then
            st.dominosProfile = profName
            table.insert(summary, "Dominos(" .. profName .. ")")
        end
    end

    -- 2b. 擷取米利單位框架 (MiliUI_UnitFrames) 目前使用的設定檔（控制玩家／目標／施法條位置）
    if type(MiliUI_UnitFrames_DB) == "table" and type(MiliUI_UnitFrames_DB.profileKeys) == "table" then
        local mufProf = MiliUI_UnitFrames_DB.profileKeys[getCharKey()]
        if type(mufProf) == "string" and mufProf ~= "" then
            st.mufProfile = mufProf
            table.insert(summary, "米利頭像(" .. mufProf .. ")")
        end
    end

    -- 2c. 擷取聊天視窗插件 (Chattynator) 目前使用的設定檔（控制聊天室在左下角）
    if type(CHATTYNATOR_CURRENT_PROFILE) == "string" and CHATTYNATOR_CURRENT_PROFILE ~= "" then
        st.chattyProfile = CHATTYNATOR_CURRENT_PROFILE
        table.insert(summary, "聊天室(" .. CHATTYNATOR_CURRENT_PROFILE .. ")")
    end

    -- 2d. 擷取底部資訊條 (XIV_Databar) 目前使用的設定檔
    if type(XIVBarDB) == "table" and type(XIVBarDB.profileKeys) == "table" then
        local xivProf = XIVBarDB.profileKeys[getCharKey()]
        if type(xivProf) == "string" and xivProf ~= "" then
            st.xivProfile = xivProf
            table.insert(summary, "資訊條(" .. xivProf .. ")")
        end
    end

    -- 3. 擷取目前職業的 13 顆狀態色塊與快捷欄綠燈條座標
    if dbClass and type(dbClass.blocks) == "table" then
        st.blockSize = dbClass.blockSize or 20
        st.blocks = {}
        for _, def in ipairs(defaultBlocks or {}) do
            local b = dbClass.blocks[def.key]
            if b then
                st.blocks[def.key] = { x = b.x, y = b.y }
            end
        end
        table.insert(summary, "採點色塊座標")
    end

    local db = NS.GetAccountConfig()
    if type(db.actionBar) == "table" then
        st.actionBar = {
            startX = db.actionBar.startX,
            stepX = db.actionBar.stepX,
            y = db.actionBar.y,
            size = db.actionBar.size,
        }
    end

    -- 基準角色本身視為已套用，避免自己重登被覆蓋
    st.appliedChars[getCharKey()] = true

    print("|cff38bdf8ESP32AssistBlocks:|r 已將 [" .. getCharKey() .. "] 存為全帳號標準介面：" .. table.concat(summary, "、"))
    return true
end

-- 套用暴雪 Edit Mode 版面（優先匯入 standardLayout.editModeString；若尚未存檔則尋找帳號既有版面）
local function applyEditModeLayout(st)
    if not (C_EditMode and C_EditMode.GetLayouts and C_EditMode.SetActiveLayout) then
        return false, "不支援 C_EditMode"
    end

    local okLayouts, layoutsInfo = pcall(C_EditMode.GetLayouts)
    if not okLayouts or type(layoutsInfo) ~= "table" or type(layoutsInfo.layouts) ~= "table" then
        return false, "無法讀取編輯模式版面"
    end

    local targetName = st.editModeLayoutName or DEFAULT_LAYOUT_NAME
    local accountType = Enum and Enum.EditModeLayoutType and Enum.EditModeLayoutType.Account or 1

    -- 若已有從基準角色擷取的匯出字串，轉換並覆寫/新增至帳號共用版面後切換
    if type(st.editModeString) == "string" and st.editModeString ~= "" and C_EditMode.ConvertStringToLayoutInfo and C_EditMode.SaveLayouts then
        local okConv, importedInfo = pcall(C_EditMode.ConvertStringToLayoutInfo, st.editModeString)
        if okConv and type(importedInfo) == "table" then
            importedInfo.layoutName = targetName
            importedInfo.layoutType = accountType

            local targetIdx = nil
            for idx, info in ipairs(layoutsInfo.layouts) do
                if info.layoutName == targetName and info.layoutType == accountType then
                    targetIdx = idx
                    break
                end
            end

            if targetIdx then
                layoutsInfo.layouts[targetIdx] = importedInfo
            else
                table.insert(layoutsInfo.layouts, importedInfo)
                targetIdx = #layoutsInfo.layouts
            end

            local okSave = pcall(C_EditMode.SaveLayouts, layoutsInfo)
            if okSave then
                local okSet = pcall(C_EditMode.SetActiveLayout, targetIdx)
                if okSet then
                    return true, "編輯模式(" .. targetName .. ")"
                end
            end
        end
    end

    -- 備援：若尚未從基準角色存檔，嘗試切換到現有帳號共用版面（如 Universal Clean / Hunter Clean）
    for idx, info in ipairs(layoutsInfo.layouts) do
        if info.layoutName == targetName or info.layoutName == "Universal Clean" or info.layoutName == "Hunter Clean" then
            local okSet = pcall(C_EditMode.SetActiveLayout, idx)
            if okSet then
                return true, "編輯模式(" .. (info.layoutName or "") .. ")"
            end
        end
    end

    return false, "未找到標準編輯模式版面"
end

-- 套用 Dominos 快捷列設定檔
local function applyDominosProfile(st)
    if not (Dominos and Dominos.db and Dominos.db.SetProfile) then
        return false, "未載入 Dominos"
    end
    local targetProf = st.dominosProfile or DEFAULT_DOMINOS_PROFILE
    local profiles = Dominos.db.GetProfiles and Dominos.db:GetProfiles() or {}
    local exists = false
    for _, name in ipairs(profiles) do
        if name == targetProf then
            exists = true
            break
        end
    end
    if not exists then
        return false, "找不到 Dominos 版面(" .. targetProf .. ")"
    end

    local current = Dominos.db.GetCurrentProfile and Dominos.db:GetCurrentProfile()
    if current == targetProf then
        return true, "Dominos(" .. targetProf .. ")"
    end
    local okSet = pcall(function() Dominos.db:SetProfile(targetProf) end)
    if okSet then
        return true, "Dominos(" .. targetProf .. ")"
    end
    return false, "Dominos 切換失敗"
end

-- 同步採點色塊與快捷欄綠燈條座標
local function applyBlocksStandard(st, dbClass, defaultBlocks, applyBlockGeometry)
    local updated = false
    if dbClass and type(dbClass.blocks) == "table" then
        if st.blockSize then
            dbClass.blockSize = st.blockSize
        end
        for _, def in ipairs(defaultBlocks or {}) do
            local src = st.blocks and st.blocks[def.key]
            local dst = dbClass.blocks[def.key]
            if dst then
                dst.x = (src and src.x) or def.x
                dst.y = (src and src.y) or def.y
                if applyBlockGeometry then applyBlockGeometry(def.key) end
                updated = true
            end
        end
    end

    local db = NS.GetAccountConfig()
    if type(st.actionBar) == "table" and type(db.actionBar) == "table" then
        db.actionBar.startX = st.actionBar.startX or db.actionBar.startX
        db.actionBar.stepX = st.actionBar.stepX or db.actionBar.stepX
        db.actionBar.y = st.actionBar.y or db.actionBar.y
        db.actionBar.size = st.actionBar.size or db.actionBar.size
        if NS.ApplyActionBarGeometry then NS.ApplyActionBarGeometry() end
        updated = true
    end
    return updated
end

-- 套用米利單位框架 (MiliUI_UnitFrames) 頭像與血條設定檔
local function applyMiliUIProfile(st)
    if type(MiliUI_UnitFrames_DB) ~= "table" then
        return false, "未載入米利頭像(MiliUI_UnitFrames)", false
    end
    local targetProf = st.mufProfile or DEFAULT_MUF_PROFILE
    if type(MiliUI_UnitFrames_DB.profileKeys) ~= "table" then
        MiliUI_UnitFrames_DB.profileKeys = {}
    end
    local curKey = getCharKey()
    if MiliUI_UnitFrames_DB.profileKeys[curKey] == targetProf then
        return true, "米利頭像(" .. targetProf .. ")", false
    end
    MiliUI_UnitFrames_DB.profileKeys[curKey] = targetProf
    return true, "米利頭像(" .. targetProf .. "，需 /reload 生效)", true
end

-- 套用聊天視窗插件 (Chattynator) 設定檔（避免新角色聊天室卡在左上角）
local function applyChattynatorProfile(st)
    if type(CHATTYNATOR_CONFIG) ~= "table" or type(CHATTYNATOR_CONFIG.Profiles) ~= "table" then
        return false, nil, false
    end
    local targetProf = st.chattyProfile or DEFAULT_CHATTYNATOR_PROFILE
    if CHATTYNATOR_CONFIG.Profiles[targetProf] == nil then
        return false, "找不到 Chattynator 版面(" .. targetProf .. ")", false
    end
    if CHATTYNATOR_CURRENT_PROFILE == targetProf then
        return true, "聊天室(" .. targetProf .. ")", false
    end
    CHATTYNATOR_CURRENT_PROFILE = targetProf
    return true, "聊天室(" .. targetProf .. "，需 /reload 生效)", true
end

-- 套用底部資訊條 (XIV_Databar) 設定檔
local function applyXivProfile(st)
    if type(XIVBarDB) ~= "table" or type(XIVBarDB.profileKeys) ~= "table" then
        return false, nil
    end
    local targetProf = st.xivProfile or DEFAULT_XIV_PROFILE
    if type(XIVBarDB.profiles) == "table" and XIVBarDB.profiles[targetProf] == nil then
        return false, nil
    end
    XIVBarDB.profileKeys[getCharKey()] = targetProf
    return true, "資訊條(" .. targetProf .. ")"
end

-- 一鍵整理目前角色介面（Edit Mode + Dominos + 米利頭像 + 資訊條 + 採點色塊）
function NS.ApplyStandardLayout(dbClass, defaultBlocks, applyBlockGeometry, refreshUIFields, isAuto)
    if InCombatLockdown and InCombatLockdown() then
        if not isAuto then
            print("|cffff5555ESP32AssistBlocks:|r 戰鬥中無法整理介面，請脫戰後再按一次！")
        end
        return false
    end

    local st = NS.EnsureLayoutSyncDB()
    local doneList = {}
    local warnList = {}

    local okEm, msgEm = applyEditModeLayout(st)
    if okEm then table.insert(doneList, msgEm) else table.insert(warnList, msgEm) end

    local okDom, msgDom = applyDominosProfile(st)
    if okDom then table.insert(doneList, msgDom) else table.insert(warnList, msgDom) end

    local okMuf, msgMuf, needsReloadMuf = applyMiliUIProfile(st)
    if okMuf then table.insert(doneList, msgMuf) elseif msgMuf then table.insert(warnList, msgMuf) end

    local okChat, msgChat, needsReloadChat = applyChattynatorProfile(st)
    if okChat then table.insert(doneList, msgChat) elseif msgChat then table.insert(warnList, msgChat) end

    local needsReload = needsReloadMuf or needsReloadChat

    local okXiv, msgXiv = applyXivProfile(st)
    if okXiv and msgXiv then table.insert(doneList, msgXiv) end

    if applyBlocksStandard(st, dbClass, defaultBlocks, applyBlockGeometry) then
        table.insert(doneList, "採點色塊座標")
    end

    if refreshUIFields then refreshUIFields() end
    st.appliedChars[getCharKey()] = true

    local prefix = isAuto and "新角色首次登入自動整理介面" or "一鍵介面整理完成"
    if #doneList > 0 then
        print("|cff38bdf8ESP32AssistBlocks:|r " .. prefix .. "：" .. table.concat(doneList, "、"))
    end
    if needsReload then
        print("|cff34d399ESP32AssistBlocks 提醒:|r 米利頭像(血條)設定檔已切換為 [" .. (st.mufProfile or DEFAULT_MUF_PROFILE) .. "]，請輸入 /reload 讓頭像位置立刻對齊！")
    end
    if #warnList > 0 then
        print("|cffffcc00ESP32AssistBlocks 提示:|r " .. table.concat(warnList, "；"))
    end
    return true
end

-- 首次登入自動套用檢查（每個角色僅自動執行一次）
function NS.TryAutoApplyOnLogin(dbClass, defaultBlocks, applyBlockGeometry, refreshUIFields)
    local st = NS.EnsureLayoutSyncDB()
    if not st.autoApplyOnNewChar then return end
    if st.appliedChars[getCharKey()] then return end

    C_Timer.After(1.5, function()
        if st.appliedChars[getCharKey()] then return end
        if InCombatLockdown and InCombatLockdown() then
            print("|cffffcc00ESP32AssistBlocks:|r 新角色首次登入偵測到處於戰鬥中，請脫戰後輸入 /eab sync 或於 /eab 介面整理按下套用。")
            return
        end
        NS.ApplyStandardLayout(dbClass, defaultBlocks, applyBlockGeometry, refreshUIFields, true)
    end)
end

-- 建立 /eab 第 4 分頁：「介面整理」管理面板
function NS.BuildLayoutSyncPanel(parent, getDbClass, defaultBlocks, applyBlockGeometry, refreshUIFields)
    local panel = CreateFrame("Frame", nil, parent)
    panel:SetPoint("TOPLEFT", parent, "TOPLEFT", 0, -56)
    panel:SetPoint("BOTTOMRIGHT", parent, "BOTTOMRIGHT", 0, 0)
    panel:Hide()

    local st = NS.EnsureLayoutSyncDB()

    local title = panel:CreateFontString(nil, "OVERLAY", "GameFontNormal")
    title:SetPoint("TOPLEFT", panel, "TOPLEFT", 20, -14)
    title:SetWidth(680)
    title:SetJustifyH("LEFT")
    title:SetText("新人物／多職業介面一鍵整理（同步編輯模式、Dominos 與採點座標）")

    local desc = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    desc:SetPoint("TOPLEFT", title, "BOTTOMLEFT", 0, -12)
    desc:SetWidth(680)
    desc:SetJustifyH("LEFT")
    desc:SetText("使用步驟：\n1. 登入已調好的基準角色（例如「烏躂躂」），按下下方「將目前介面存為全帳號標準」。\n2. 之後開任何新角色或切換職業，首次登入會自動套用一次（含組隊／團隊框架、頭像、Dominos 快捷列與採點色塊）；也可隨時點擊「立即一鍵整理目前介面」。")

    local statusText = panel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    statusText:SetPoint("TOPLEFT", desc, "BOTTOMLEFT", 0, -18)
    statusText:SetWidth(680)
    statusText:SetJustifyH("LEFT")

    local function updateStatusText()
        local cur = NS.EnsureLayoutSyncDB()
        local src = cur.sourceChar or "預設基準（烏躂躂 / Hunter Clean）"
        local hasEm = (type(cur.editModeString) == "string" and cur.editModeString ~= "") and "已保存" or "沿用帳號既有"
        local applied = cur.appliedChars[getCharKey()] and "是" or "否"
        statusText:SetText(string.format(
            "基準來源：%s\nEditMode 版面：%s（狀態：%s）\nDominos 快捷列：%s  ｜  米利頭像 (MiliUI)：%s\n目前角色（%s）是否已套用過：%s",
            src, cur.editModeLayoutName or DEFAULT_LAYOUT_NAME, hasEm,
            cur.dominosProfile or DEFAULT_DOMINOS_PROFILE,
            cur.mufProfile or DEFAULT_MUF_PROFILE,
            getCharKey(), applied
        ))
    end

    -- 設定輸入區（改採相對錨點，避免字體放大造成上下文字重疊）
    local emLabel = panel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    emLabel:SetPoint("TOPLEFT", statusText, "BOTTOMLEFT", 0, -18)
    emLabel:SetText("EditMode 目標名稱：")
    local emBox = CreateFrame("EditBox", nil, panel, "InputBoxTemplate")
    emBox:SetSize(220, 22)
    emBox:SetPoint("LEFT", emLabel, "RIGHT", 10, 0)
    emBox:SetAutoFocus(false)
    emBox:SetText(st.editModeLayoutName or DEFAULT_LAYOUT_NAME)

    local domLabel = panel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    domLabel:SetPoint("TOPLEFT", emLabel, "BOTTOMLEFT", 0, -18)
    domLabel:SetText("Dominos 目標版面：")
    local domBox = CreateFrame("EditBox", nil, panel, "InputBoxTemplate")
    domBox:SetSize(220, 22)
    domBox:SetPoint("LEFT", domLabel, "RIGHT", 10, 0)
    domBox:SetAutoFocus(false)
    domBox:SetText(st.dominosProfile or DEFAULT_DOMINOS_PROFILE)

    local mufLabel = panel:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    mufLabel:SetPoint("TOPLEFT", domLabel, "BOTTOMLEFT", 0, -18)
    mufLabel:SetText("米利頭像 (MiliUI)：")
    local mufBox = CreateFrame("EditBox", nil, panel, "InputBoxTemplate")
    mufBox:SetSize(220, 22)
    mufBox:SetPoint("LEFT", mufLabel, "RIGHT", 10, 0)
    mufBox:SetAutoFocus(false)
    mufBox:SetText(st.mufProfile or DEFAULT_MUF_PROFILE)

    local autoCheck = CreateFrame("CheckButton", nil, panel, "UICheckButtonTemplate")
    autoCheck:SetSize(24, 24)
    autoCheck:SetPoint("TOPLEFT", mufLabel, "BOTTOMLEFT", -2, -16)
    autoCheck:SetChecked(st.autoApplyOnNewChar ~= false)
    local autoText = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    autoText:SetPoint("LEFT", autoCheck, "RIGHT", 4, 0)
    autoText:SetText("新角色首次登入自動套用標準介面（僅自動執行一次）")
    autoCheck:SetScript("OnClick", function(self)
        local cur = NS.EnsureLayoutSyncDB()
        cur.autoApplyOnNewChar = self:GetChecked() and true or false
        updateStatusText()
    end)

    local function syncBoxesToDB()
        local cur = NS.EnsureLayoutSyncDB()
        cur.editModeLayoutName = emBox:GetText():match("^%s*(.-)%s*$")
        if cur.editModeLayoutName == "" then cur.editModeLayoutName = DEFAULT_LAYOUT_NAME end
        cur.dominosProfile = domBox:GetText():match("^%s*(.-)%s*$")
        if cur.dominosProfile == "" then cur.dominosProfile = DEFAULT_DOMINOS_PROFILE end
        cur.mufProfile = mufBox:GetText():match("^%s*(.-)%s*$")
        if cur.mufProfile == "" then cur.mufProfile = DEFAULT_MUF_PROFILE end
        return cur
    end

    -- 操作按鈕 1：從基準角色存檔
    local captureBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    captureBtn:SetSize(215, 30)
    captureBtn:SetPoint("TOPLEFT", autoCheck, "BOTTOMLEFT", 2, -18)
    captureBtn:SetText("將目前介面存為全帳號標準")
    captureBtn:SetScript("OnClick", function()
        syncBoxesToDB()
        NS.CaptureStandardLayout(getDbClass(), defaultBlocks)
        updateStatusText()
    end)

    -- 操作按鈕 2：一鍵整理目前角色介面
    local applyBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    applyBtn:SetSize(205, 30)
    applyBtn:SetPoint("LEFT", captureBtn, "RIGHT", 10, 0)
    applyBtn:SetText("立即一鍵整理目前介面")
    applyBtn:SetScript("OnClick", function()
        syncBoxesToDB()
        NS.ApplyStandardLayout(getDbClass(), defaultBlocks, applyBlockGeometry, refreshUIFields, false)
        updateStatusText()
    end)

    -- 操作按鈕 3：一鍵套用並立刻 /reload 讓米利頭像血條立即就位
    local reloadBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    reloadBtn:SetSize(185, 30)
    reloadBtn:SetPoint("LEFT", applyBtn, "RIGHT", 10, 0)
    reloadBtn:SetText("套用並重載 (/reload)")
    reloadBtn:SetScript("OnClick", function()
        syncBoxesToDB()
        if NS.ApplyStandardLayout(getDbClass(), defaultBlocks, applyBlockGeometry, refreshUIFields, false) then
            if ReloadUI then ReloadUI() end
        end
    end)

    panel:SetScript("OnShow", function()
        local cur = NS.EnsureLayoutSyncDB()
        emBox:SetText(cur.editModeLayoutName or DEFAULT_LAYOUT_NAME)
        domBox:SetText(cur.dominosProfile or DEFAULT_DOMINOS_PROFILE)
        mufBox:SetText(cur.mufProfile or DEFAULT_MUF_PROFILE)
        autoCheck:SetChecked(cur.autoApplyOnNewChar ~= false)
        updateStatusText()
    end)

    updateStatusText()
    return panel
end
