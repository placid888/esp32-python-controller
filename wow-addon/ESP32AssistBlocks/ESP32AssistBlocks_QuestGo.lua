-- ESP32AssistBlocks 指路（v5.0）
-- 交完任務，用遊戲內建的地圖標記指向下一個接任務的地方；/eab go 任務編號 可以指向任何任務。
-- 位置與順序來自另一個插件 ESP32QuestData（使用者自己電腦上產生的資料，沒裝就沒有這個功能）。
-- 只動自己放的標記：使用者自己標了別的地方，就不覆蓋。
local _, NS = ...

local TAG = "|cff38bdf8S31 指路：|r"
local data            -- nil 還沒載入、false 沒有

local function try(fn, ...)
    if type(fn) ~= "function" then return nil end
    local ok, a, b = pcall(fn, ...)
    if ok then return a, b end
end

local function load()
    if data == nil then
        try(C_AddOns and C_AddOns.LoadAddOn or LoadAddOn, "ESP32QuestData")
        data = type(ESP32QuestData) == "table" and ESP32QuestData or false
    end
    return data
end

local function row(kind, id)
    local d = load()
    local s = d and d[kind] and d[kind][math.floor(id / 1000)]
    if not s then return nil end
    local _, from = s:find("\n" .. id .. ";", 1, true)
    return from and s:sub(from + 1, s:find("\n", from, true) - 1)
end

local function place(id)
    local s = row("at", id)
    if not s then return nil end
    local map, x, y, who, title = s:match("^(%d+);([%d.]+);([%d.]+);([^;]*);(.*)$")
    if not map then return nil end
    return { id = id, map = tonumber(map), x = tonumber(x) / 100, y = tonumber(y) / 100, who = who, title = title }
end

local function onQuest(id) return try(C_QuestLog.IsOnQuest, id) == true end

-- 交完這個任務接下來的任務編號；做過的、另一個陣營的不列。沒有資料插件時回 nil
function NS.QuestAfter(id)
    if not load() then return nil end
    local out, mine = {}, (try(UnitFactionGroup, "player") or ""):sub(1, 1)
    for n, side in (row("after", id) or ""):gmatch("(%d+)([AH]?)") do
        n = tonumber(n)
        if (side == "" or side == mine) and not try(C_QuestLog.IsQuestFlaggedCompleted, n) then out[#out + 1] = n end
    end
    return out
end

local function cfg()
    ESP32AssistBlocksDB = ESP32AssistBlocksDB or {}
    if type(ESP32AssistBlocksDB.questGo) ~= "table" then ESP32AssistBlocksDB.questGo = {} end
    return ESP32AssistBlocksDB.questGo       -- off 不自動指路、pin 自己放的標記、last 上次交掉的任務
end

-- 回傳 有沒有標記, 是不是自己放的
local function current()
    local p = C_Map and try(C_Map.GetUserWaypoint)
    if type(p) ~= "table" or type(p.position) ~= "table" then return false, false end
    local m = cfg().pin
    return true, m ~= nil and p.uiMapID == m.map and math.abs(p.position.x - m.x) < 0.002 and math.abs(p.position.y - m.y) < 0.002
end

local function clear()
    local any, mine = current()
    if any and mine then try(C_Map.ClearUserWaypoint) end
    cfg().pin = nil
end

-- 有些地圖（例如室內）不能放標記，換算到上一層
local function allowed(map, x, y)
    for _ = 1, 4 do
        if try(C_Map.CanSetUserWaypointOnMap, map) then return map, x, y end
        local info = try(C_Map.GetMapInfo, map)
        local up = type(info) == "table" and info.parentMapID
        if not up or up == 0 or not CreateVector2D then return nil end
        local world, pos = try(C_Map.GetWorldPosFromMapPos, map, CreateVector2D(x, y))
        if not world or not pos then return nil end
        local _, p = try(C_Map.GetMapPosFromWorldPos, world, pos, up)
        if type(p) ~= "table" or not p.x then return nil end
        map, x, y = up, p.x, p.y
    end
end

local function where(p)
    local info = try(C_Map.GetMapInfo, p.map)
    local s = string.format("%s %.1f, %.1f", type(info) == "table" and info.name or "", p.x * 100, p.y * 100)
    return (p.who ~= "" and "找 " .. p.who .. "，" or "") .. s
end

local function pin(p)
    if not C_Map or not UiMapPoint then return false end
    local map, x, y = allowed(p.map, p.x, p.y)
    if not map then return false end
    local ok = pcall(function()
        C_Map.SetUserWaypoint(UiMapPoint.CreateFromCoordinates(map, x, y))
        C_SuperTrack.SetSuperTrackedUserWaypoint(true)
    end)
    if ok then cfg().pin = { id = p.id, map = map, x = x, y = y } end
    return ok
end

-- 第一個還沒接、而且知道在哪裡的；後面的任務已經接了就不用指路
local function nextPlace(id)
    local first
    for _, n in ipairs(NS.QuestAfter(id) or {}) do
        if onQuest(n) then return nil, true end
        first = first or place(n)
    end
    return first
end

local function turnedIn(id)
    local c = cfg()
    c.last = id
    -- 下一個常常就在同一個人身上，先給使用者時間接
    C_Timer.After(3, function()
        if c.off or c.last ~= id then return end
        local any, mine = current()
        if any and not mine then return end
        local p = nextPlace(id)
        if p and pin(p) then
            print(TAG .. "下一個任務「" .. p.title .. "」" .. where(p) .. "。已標在地圖上")
        elseif mine then
            clear()
        end
    end)
end

-- 按鈕與 /eab go：arg 是任務編號、on、off，空白＝開關目前的指路
function NS.QuestGo(arg)
    local c = cfg()
    if arg == "off" or arg == "on" then
        c.off = arg == "off" or nil
        if c.off then clear() end
        print(TAG .. (c.off and "交完任務不再自動指路，/eab go on 可再打開" or "交完任務會自動指向下一個"))
        return
    end
    if not load() then
        print(TAG .. "沒有任務位置資料（插件 ESP32QuestData 沒裝或沒勾選）")
        return
    end
    local id = tonumber(arg or "")
    if not id then
        local any, mine = current()
        if any and mine then
            clear()
            print(TAG .. "已清掉標記")
            return
        end
        if not c.last then
            print(TAG .. "交完任務會自動指向下一個；也可以輸入 /eab go 任務編號")
            return
        end
    end
    local p, have
    if id then p = place(id) else p, have = nextPlace(c.last) end
    if not p then
        print(TAG .. (have and "下一個任務已經接了，照遊戲的任務標記走" or id and "沒有這個任務的位置資料" or "查不到下一個任務"))
    elseif pin(p) then
        print(TAG .. "「" .. p.title .. "」" .. where(p) .. "。已標在地圖上")
    else
        print(TAG .. "「" .. p.title .. "」" .. where(p) .. "。這張地圖不能放標記")
    end
end

local ev = CreateFrame("Frame")
for _, name in ipairs({ "PLAYER_LOGIN", "QUEST_TURNED_IN", "QUEST_ACCEPTED" }) do pcall(ev.RegisterEvent, ev, name) end
ev:SetScript("OnEvent", function(_, event, id)
    if event == "PLAYER_LOGIN" then
        C_Timer.After(10, load)          -- 先載好，交任務時才不會頓一下
    elseif type(id) ~= "number" or (issecretvalue and issecretvalue(id)) then
        return
    elseif event == "QUEST_TURNED_IN" then
        turnedIn(id)
    elseif cfg().pin and cfg().pin.id == id then
        clear()                          -- 接到了
    end
end)
