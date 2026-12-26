-- ESP32AssistBlocks_LayoutSync.lua
-- 全帳號標準介面一鍵整理模組：
-- 同步 1. 暴雪編輯模式（Edit Mode：小隊／團隊／頭像位置）
--      2. Dominos 快捷列設定檔（彩虹 UI 快捷列版面）
--      3. ESP32AssistBlocks 採點色塊與快捷欄綠燈條座標
-- 支援「基準角色（如烏躂躂）一鍵存檔」＋「新角色首次登入自動套用」＋「/eab 手動一鍵整理」。

local ADDON_NAME, NS = ...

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

-- 全部版面。遊戲給的清單不含內建版面，編號卻有算進去，所以內建的要先補在前面。
-- 回傳（清單, 內建的有幾個）；讀不到回傳 nil
local function editLayouts()
    if not (C_EditMode and C_EditMode.GetLayouts and EditModePresetLayoutManager) then return nil end
    local ok, info = pcall(C_EditMode.GetLayouts)
    if not ok or type(info) ~= "table" or type(info.layouts) ~= "table" then return nil end
    local okP, all = pcall(function() return EditModePresetLayoutManager:GetCopyOfPresetLayouts() end)
    if not okP or type(all) ~= "table" then return nil end
    local builtin = #all
    for _, l in ipairs(info.layouts) do all[#all + 1] = l end
    info.layouts = all
    return info, builtin
end

-- 這個角色啟用了哪些插件；連自己都讀不到就是遊戲給的不能信，回傳 nil
local function enabledAddons()
    local A = C_AddOns
    if not (A and A.GetNumAddOns and A.GetAddOnInfo and A.GetAddOnEnableState) then return nil end
    local me, out = UnitName("player"), {}
    for i = 1, A.GetNumAddOns() do
        local ok, name = pcall(A.GetAddOnInfo, i)
        local okS, on = pcall(A.GetAddOnEnableState, name, me)
        if ok and okS and type(name) == "string" and (tonumber(on) or 0) > 0 then
            out[name] = true
        end
    end
    return out[ADDON_NAME] and out or nil
end

-- 用角色名稱分設定檔、會影響版面的插件：全域變數名稱
local PROFILE_DBS = { "MiliUI_UnitFrames_DB", "XIVBarDB", "EditModeExpandedADB" }

local function profileOf(dbName)
    local db = _G[dbName]
    local p = type(db) == "table" and type(db.profileKeys) == "table" and db.profileKeys[getCharKey()]
    return type(p) == "string" and p or nil
end

-- 從目前角色（例如烏躂躂）擷取 EditMode、Dominos 與採點色塊，存為全帳號標準範本
function NS.CaptureStandardLayout(dbClass, defaultBlocks)
    if InCombatLockdown and InCombatLockdown() then
        print("|cffff5555ESP32AssistBlocks:|r 戰鬥中無法擷取編輯模式版面，請脫戰後再試！")
        return false
    end

    local st = NS.EnsureLayoutSyncDB()
    local summary = {}
    st.sourceChar = getCharKey()

    -- 1. 暴雪編輯模式目前用的版面；內建的（現代、經典）記編號，自己排的記匯出字串
    local info, builtin = editLayouts()
    local active = info and info.layouts[info.activeLayout]
    if active then
        if info.activeLayout <= builtin then
            st.editModePreset, st.editModeString = info.activeLayout, nil
            table.insert(summary, "編輯模式(內建：" .. (active.layoutName or info.activeLayout) .. ")")
        else
            local okStr, exportStr = pcall(C_EditMode.ConvertLayoutInfoToString, active)
            if okStr and type(exportStr) == "string" and exportStr ~= "" then
                st.editModeString, st.editModePreset = exportStr, nil
                table.insert(summary, "編輯模式(" .. (active.layoutName or "目前版面") .. ")")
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

    st.addons = enabledAddons()
    st.format = 2   -- 編輯模式編號正確的版本；主控台看到舊的會請人重存
    if profileOf("EditModeExpandedADB") then st.emeProfile = profileOf("EditModeExpandedADB") end

    -- 已經在用的角色不會自己被換掉，要在那個角色上按「套用標準介面」
    st.appliedChars[getCharKey()] = true

    print("|cff38bdf8ESP32AssistBlocks:|r 已將 [" .. getCharKey() .. "] 存為全帳號標準介面：" .. table.concat(summary, "、"))
    return true
end

-- 套用暴雪編輯模式版面：內建的直接切換；自己排的匯入成帳號共用版面再切換
local function applyEditModeLayout(st)
    local info, builtin = editLayouts()
    if not (info and C_EditMode.SetActiveLayout) then return false, "無法讀取編輯模式版面" end

    local function use(idx, name)
        if info.activeLayout ~= idx and not pcall(C_EditMode.SetActiveLayout, idx) then return false, "編輯模式切換失敗" end
        return true, "編輯模式(" .. (name or "") .. ")"
    end

    local preset = tonumber(st.editModePreset)
    if preset and preset <= builtin then
        return use(preset, info.layouts[preset].layoutName)
    end

    local targetName = st.editModeLayoutName or DEFAULT_LAYOUT_NAME
    local accountType = Enum and Enum.EditModeLayoutType and Enum.EditModeLayoutType.Account or 1
    if type(st.editModeString) == "string" and st.editModeString ~= "" and C_EditMode.ConvertStringToLayoutInfo and C_EditMode.SaveLayouts then
        local okConv, new = pcall(C_EditMode.ConvertStringToLayoutInfo, st.editModeString)
        if okConv and type(new) == "table" then
            new.layoutName, new.layoutType = targetName, accountType
            local idx, last = nil, builtin
            for i, l in ipairs(info.layouts) do
                if i > builtin and l.layoutType == accountType then
                    last = i
                    if l.layoutName == targetName then idx = i end
                end
            end
            if idx then
                info.layouts[idx] = new
            else
                -- 帳號共用的排在角色專用的前面
                idx = last + 1
                table.insert(info.layouts, idx, new)
            end
            info.activeLayout = idx
            if pcall(C_EditMode.SaveLayouts, info) and pcall(C_EditMode.SetActiveLayout, idx) then
                return true, "編輯模式(" .. targetName .. ")"
            end
            return false, "編輯模式存檔失敗"
        end
    end

    for idx, l in ipairs(info.layouts) do
        if idx > builtin and (l.layoutName == targetName or l.layoutName == "Universal Clean" or l.layoutName == "Hunter Clean") then
            return use(idx, l.layoutName)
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

-- 補開標準角色有開、這個角色沒開的插件；只開不關。回傳補開的名稱
local function enableMissing(st)
    local mine = enabledAddons()
    local added = {}
    if not mine or type(st.addons) ~= "table" or not C_AddOns.EnableAddOn then return added end
    for name in pairs(st.addons) do
        if not mine[name] and pcall(C_AddOns.EnableAddOn, name, UnitName("player")) then
            added[#added + 1] = name
        end
    end
    if #added > 0 and C_AddOns.SaveAddOns then pcall(C_AddOns.SaveAddOns) end
    return added
end

-- 套用之前先記下這個角色原本的樣子，之後才能還原。已經有的不蓋掉
local function remember(st, dbClass)
    st.before = type(st.before) == "table" and st.before or {}
    local key = getCharKey()
    if st.before[key] then return st.before[key] end
    local b = { profiles = {}, blocks = {}, added = {}, chatty = CHATTYNATOR_CURRENT_PROFILE }
    local info, builtin = editLayouts()
    local active = info and info.layouts[info.activeLayout]
    if active then
        if info.activeLayout <= builtin then b.preset = info.activeLayout else b.layoutName, b.layoutType = active.layoutName, active.layoutType end
    end
    if Dominos and Dominos.db and Dominos.db.GetCurrentProfile then
        local ok, p = pcall(function() return Dominos.db:GetCurrentProfile() end)
        if ok then b.dominos = p end
    end
    for _, n in ipairs(PROFILE_DBS) do b.profiles[n] = profileOf(n) end
    if dbClass and type(dbClass.blocks) == "table" then
        b.class, b.blockSize = select(2, UnitClass("player")), dbClass.blockSize
        for k, v in pairs(dbClass.blocks) do b.blocks[k] = { x = v.x, y = v.y } end
    end
    st.before[key] = b
    return b
end

-- 還原這個角色套用標準介面之前的樣子；要重新載入才會全部生效
function NS.RestoreLayout(dbClass)
    local st = NS.EnsureLayoutSyncDB()
    local key = getCharKey()
    local b = type(st.before) == "table" and st.before[key]
    if not b then
        print("|cffffcc00ESP32AssistBlocks:|r 這個角色沒有套用過標準介面，不用還原。")
        return false
    end
    if InCombatLockdown and InCombatLockdown() then return false end
    local info = editLayouts()
    if info then
        local idx = b.preset
        for i, l in ipairs(info.layouts) do
            if b.layoutName and l.layoutName == b.layoutName and l.layoutType == b.layoutType then idx = i end
        end
        if idx then pcall(C_EditMode.SetActiveLayout, idx) end
    end
    if b.dominos and Dominos and Dominos.db and Dominos.db.SetProfile then
        pcall(function() Dominos.db:SetProfile(b.dominos) end)
    end
    for n, p in pairs(b.profiles) do
        if type(_G[n]) == "table" and type(_G[n].profileKeys) == "table" then _G[n].profileKeys[key] = p end
    end
    if b.chatty then CHATTYNATOR_CURRENT_PROFILE = b.chatty end
    if dbClass and type(dbClass.blocks) == "table" and b.class == select(2, UnitClass("player")) then
        dbClass.blockSize = b.blockSize
        for k, v in pairs(b.blocks) do
            if dbClass.blocks[k] then dbClass.blocks[k].x, dbClass.blocks[k].y = v.x, v.y end
        end
    end
    for _, n in ipairs(b.added) do
        if n ~= ADDON_NAME then pcall(C_AddOns.DisableAddOn, n, UnitName("player")) end
    end
    if #b.added > 0 and C_AddOns.SaveAddOns then pcall(C_AddOns.SaveAddOns) end
    st.before[key] = nil
    st.appliedChars[key] = true   -- 還原了就不要下次登入又自動套用
    if st.again then st.again[key] = nil end
    return true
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
    local key = getCharKey()
    local before = key ~= st.sourceChar and remember(st, dbClass) or nil

    -- 少開的插件要重新載入才會出現，所以重新載入後還要再套用一次。新角色自動套用時不動插件清單
    st.again = type(st.again) == "table" and st.again or {}
    local second = st.again[key]
    st.again[key] = nil
    local added = (second or isAuto) and {} or enableMissing(st)
    if #added > 0 then
        for _, n in ipairs(added) do
            if before then before.added[#before.added + 1] = n end
        end
        table.insert(doneList, "補開 " .. #added .. " 個插件")
        st.again[key] = true
    end

    local okEm, msgEm = applyEditModeLayout(st)
    if okEm then table.insert(doneList, msgEm) else table.insert(warnList, msgEm) end

    local okDom, msgDom = applyDominosProfile(st)
    if okDom then table.insert(doneList, msgDom) else table.insert(warnList, msgDom) end

    local okMuf, msgMuf, needsReloadMuf = applyMiliUIProfile(st)
    if okMuf then table.insert(doneList, msgMuf) elseif msgMuf then table.insert(warnList, msgMuf) end

    local okChat, msgChat, needsReloadChat = applyChattynatorProfile(st)
    if okChat then table.insert(doneList, msgChat) elseif msgChat then table.insert(warnList, msgChat) end

    local needsReload = needsReloadMuf or needsReloadChat or #added > 0

    local eme = _G.EditModeExpandedADB
    if st.emeProfile and type(eme) == "table" and type(eme.profileKeys) == "table" and type(eme.profiles) == "table"
        and eme.profiles[st.emeProfile] and eme.profileKeys[key] ~= st.emeProfile then
        eme.profileKeys[key] = st.emeProfile
        needsReload = true
    end

    local okXiv, msgXiv = applyXivProfile(st)
    if okXiv and msgXiv then table.insert(doneList, msgXiv) end

    if applyBlocksStandard(st, dbClass, defaultBlocks, applyBlockGeometry) then
        table.insert(doneList, "採點色塊座標")
    end

    if refreshUIFields then refreshUIFields() end
    st.appliedChars[key] = (#added == 0) or nil

    local prefix = isAuto and "新角色首次登入自動整理介面" or "一鍵介面整理完成"
    if #doneList > 0 then
        print("|cff38bdf8ESP32AssistBlocks:|r " .. prefix .. "：" .. table.concat(doneList, "、"))
    end
    if needsReload then
        if isAuto and NS.RequestReloadForPython then
            NS.RequestReloadForPython("已換成標準介面（" .. (st.sourceChar or "") .. "）。\n\n重新載入後才會全部就位，要現在重新載入嗎？")
        end
        print("|cff34d399ESP32AssistBlocks 提醒:|r 重新載入（/reload）後才會全部就位。")
    end
    if #warnList > 0 then
        print("|cffffcc00ESP32AssistBlocks 提示:|r " .. table.concat(warnList, "；"))
    end
    return true
end

-- 首次登入自動套用檢查（每個角色僅自動執行一次）
function NS.TryAutoApplyOnLogin(dbClass, defaultBlocks, applyBlockGeometry, refreshUIFields)
    local st = NS.EnsureLayoutSyncDB()
    local function wanted()
        local key = getCharKey()
        if type(st.again) == "table" and st.again[key] then return true end   -- 補開插件後的第二次
        return st.autoApplyOnNewChar and not st.appliedChars[key]
    end
    if not wanted() then return end

    C_Timer.After(1.5, function()
        if not wanted() then return end
        if InCombatLockdown and InCombatLockdown() then
            print("|cffffcc00ESP32AssistBlocks:|r 新角色首次登入偵測到處於戰鬥中，請脫戰後輸入 /eab sync 或於 /eab 介面整理按下套用。")
            return
        end
        NS.ApplyStandardLayout(dbClass, defaultBlocks, applyBlockGeometry, refreshUIFields, true)
    end)
end

-- ===== 主控台（S31）用的按鍵：確認已經在 S31 上按過兩次，這裡直接做，做完重新載入（順便把結果寫進存檔讓主控台看到） =====
-- 必須與主控台 layout_std.rs 的按鍵一致；避開釣魚的 F10、F12 與重載提示的 F11。
NS.LAYOUT_KEYS = { apply = "CTRL-SHIFT-F9", standard = "CTRL-SHIFT-F8", restore = "CTRL-SHIFT-F7", reload = "CTRL-SHIFT-F6", keys = "CTRL-SHIFT-F5", level = "CTRL-SHIFT-F4" }

function NS.BindLayoutKeys(getDbClass, defaultBlocks, applyBlockGeometry, refreshUIFields)
    if NS.LayoutKeysBound or not SetOverrideBindingClick then return end
    if InCombatLockdown and InCombatLockdown() then return end   -- 戰鬥中不能改綁定，脫戰再綁
    local doit = {
        apply = function() return NS.ApplyStandardLayout(getDbClass(), defaultBlocks, applyBlockGeometry, refreshUIFields, false) end,
        standard = function() return NS.CaptureStandardLayout(getDbClass(), defaultBlocks) end,
        restore = function() return NS.RestoreLayout(getDbClass()) end,
        reload = function() return true end,
        keys = function() return NS.FixNumberKeys() ~= nil end,
        -- 等級同步：主控台剛寫好新的循環，載入後直接放上快捷列，不再問一次
        level = function() ESP32AssistBlocksDB.autoApplyAfterReload = true return true end,
    }
    for what, key in pairs(NS.LAYOUT_KEYS) do
        local b = CreateFrame("Button", "EAB_LayoutKey_" .. what, UIParent)
        b:Hide()
        b:SetScript("OnClick", function()
            if InCombatLockdown and InCombatLockdown() then
                print("|cffff5555ESP32AssistBlocks:|r 戰鬥中不能動介面，請脫戰後再按一次。")
                return
            end
            if doit[what]() and ReloadUI then
                -- 主控台從存檔看這個，知道做完了、要不要再來一次
                local st, me = NS.EnsureLayoutSyncDB(), getCharKey()
                st.last = { what = what, char = me, more = type(st.again) == "table" and st.again[me] or false }
                ReloadUI()
            end
        end)
        pcall(SetOverrideBindingClick, b, true, key, b:GetName())
    end
    NS.LayoutKeysBound = true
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
        local hasEm = (type(cur.editModeString) == "string" and cur.editModeString ~= "") and "已保存"
            or cur.editModePreset and "遊戲內建版面" or "沿用帳號既有"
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
