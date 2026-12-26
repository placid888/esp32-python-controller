-- ESP32AssistBlocks_Keys.lua
-- 數字鍵 1～0 要按到快捷列第 1～10 格，主控台才放得對技能。
-- 主控台的「一鍵檢查」看到綁錯時，用 Ctrl+Shift+F5 叫這裡改回來；登出或重新載入時把實際的綁定寫進存檔給主控台看。

local _, NS = ...

local KEYS = { "1", "2", "3", "4", "5", "6", "7", "8", "9", "0" }

local function bound(key)
    local ok, action = pcall(GetBindingAction, key)
    return ok and type(action) == "string" and action or ""
end

-- 這個綁定是不是快捷列第 n 格。Dominos 之類用「CLICK 按鈕名稱第幾個:」
local function fits(action, n)
    if action == "ACTIONBUTTON" .. n then return true end
    return tonumber(action:match("^CLICK .-(%d+):")) == n
end

-- 回傳改了幾個；不能改時回傳 nil
function NS.FixNumberKeys()
    if not (GetBindingAction and SetBinding and SaveBindings and GetCurrentBindingSet) then return nil end
    if InCombatLockdown and InCombatLockdown() then return nil end
    local db, said = NS.GetAccountConfig(), {}
    for n, key in ipairs(KEYS) do
        local old = bound(key)
        if not fits(old, n) then
            local ok, done = pcall(SetBinding, key, "ACTIONBUTTON" .. n)
            if ok and done then
                db.keysBefore = type(db.keysBefore) == "table" and db.keysBefore or {}
                db.keysBefore[key] = old
                said[#said + 1] = key .. "（原本是 " .. (old == "" and "沒有綁" or old) .. "）"
            end
        end
    end
    if #said > 0 then
        pcall(SaveBindings, GetCurrentBindingSet())
        print("|cff38bdf8ESP32AssistBlocks:|r 已對回快捷列：" .. table.concat(said, "、"))
    end
    return #said
end

local ev = CreateFrame("Frame")
ev:RegisterEvent("PLAYER_LOGOUT")   -- 重新載入也算
ev:SetScript("OnEvent", function()
    if not GetBindingAction then return end
    local db, now = NS.GetAccountConfig(), {}
    for _, key in ipairs(KEYS) do now[key] = bound(key) end
    db.keyState = type(db.keyState) == "table" and db.keyState or {}
    db.keyState[(UnitName("player") or "") .. " - " .. (GetRealmName() or "")] = now
end)
