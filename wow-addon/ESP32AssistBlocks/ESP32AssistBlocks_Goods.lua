-- ESP32AssistBlocks 材料與專業（v5.9）
-- 記下每個角色背包、角色銀行、戰隊銀行裡的製作材料，還有各專業練到幾級；主控台用來算練專業還缺多少。
--
-- 背包隨時記；兩種銀行要打開才讀得到，所以打開時才記。專業等級登入時讀，打開專業視窗時再讀一次。
-- 存在 ESP32AssistBlocksDB.goods（登出或 /reload 後主控台也讀得到其他角色的），
-- 另外借任務攻略那一排色塊慢慢送現在這個角色的，不用 /reload 就會更新。戰鬥中不讀也不送。
-- 內容順序見 pack()，必須與主控台 goods.rs 同步。
local _, NS = ...

local US, RS = "\31", "\30"
local PART_BYTES = 1400
local AGAIN = 600            -- 主控台可能晚開：沒變也每十分鐘重送
local GAP = 15               -- 同一個地方至少隔這麼多秒才再送
-- 物品大類：寶石、試劑、商品；其他大類要遊戲說是製作材料才算
local MATERIAL = { [3] = true, [5] = true, [7] = true }
local PLACES = { "bag", "prof", "bank", "war" }

local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

local function ask(fn, ...)
    if type(fn) ~= "function" then return nil end
    local r = { pcall(fn, ...) }
    if not r[1] then return nil end
    for i = 2, 18 do
        if isSecret(r[i]) then return nil end
    end
    return unpack(r, 2, 18)
end

local function number(v) return type(v) == "number" and not isSecret(v) and v or nil end
local function text(s)
    if type(s) ~= "string" or isSecret(s) then return "" end
    s = s:gsub("|c%x%x%x%x%x%x%x%x", ""):gsub("|cn[^:]*:", ""):gsub("|r", "")
    return (s:gsub("|T.-|t", ""):gsub("|A.-|a", ""):gsub("[%c:]", " "):gsub("%s+$", ""))
end

local function sub(t, k)
    if type(t[k]) ~= "table" then t[k] = {} end
    return t[k]
end

local function db()
    ESP32AssistBlocksDB = ESP32AssistBlocksDB or {}
    local g = sub(ESP32AssistBlocksDB, "goods")
    sub(g, "chars")
    sub(g, "names")
    return g
end

-- 名字-伺服器；不同伺服器可能同名
local function whoami()
    local name, realm = text((ask(UnitName, "player"))), text((ask(GetRealmName)))
    if name == "" then return nil end
    return realm ~= "" and (name .. "-" .. realm) or name
end

local function mine()
    local who = whoami()
    if not who then return nil end
    local c = sub(db().chars, who)
    local _, class = ask(UnitClass, "player")
    c.class, c.level = text(class), number(ask(UnitLevel, "player")) or c.level
    return c, who
end

-- ============================================================ 收集
local function isMaterial(id)
    local _, _, _, _, _, class = ask(C_Item.GetItemInfoInstant, id)
    if MATERIAL[class or -1] then return true end
    return (select(17, ask(C_Item.GetItemInfo, id))) == true
end

-- 這幾個袋子裡的材料；一個袋子都讀不到回傳 nil，才不會把舊的蓋成空的
local function count(bags)
    if not C_Container or not C_Item then return nil end
    local out, any, names = {}, false, db().names
    for _, bag in ipairs(bags) do
        local n = number(ask(C_Container.GetContainerNumSlots, bag)) or 0
        any = any or n > 0
        for i = 1, n do
            local it = ask(C_Container.GetContainerItemInfo, bag, i)
            local id = type(it) == "table" and number(it.itemID)
            if id and isMaterial(id) then
                out[id] = (out[id] or 0) + (number(it.stackCount) or 1)
                local name = type(it.hyperlink) == "string" and not isSecret(it.hyperlink) and text(it.hyperlink:match("%[(.-)%]")) or ""
                if name ~= "" then names[id] = name end
            end
        end
    end
    return any and out or nil
end

local function tabs(name)
    local out = {}
    for i = 1, 9 do
        local v = Enum and Enum.BagIndex and Enum.BagIndex[name .. i]
        if number(v) then out[#out + 1] = v end
    end
    return out
end

local function canView(kind)
    local t = Enum and Enum.BankType and Enum.BankType[kind]
    if not t or not C_Bank then return true end
    return ask(C_Bank.CanViewBank, t) ~= false
end

-- 各專業每個資料片的等級：編號 → { 等級, 上限, 哪個專業, 名稱 }
local function professions(old)
    local T = C_TradeSkillUI
    local out, have, any = {}, {}, false
    local slots = { ask(GetProfessions) }
    for i = 1, 5 do
        if slots[i] then
            local name, _, rank, max, _, _, line = ask(GetProfessionInfo, slots[i])
            if number(line) then
                have[line], any = true, true
                -- 專業本身；等級是遊戲現在顯示的那個資料片的，只用來知道有學
                out[line] = { number(rank) or 0, number(max) or 0, 0, text(name) }
            end
        end
    end
    if not any then return nil end
    -- 忘掉的專業不留；還在的先沿用上次的，讀得到再換新的
    for id, p in pairs(old or {}) do
        if type(p) == "table" and have[p[3]] then out[id] = p end
    end
    local function add(p)
        if type(p) ~= "table" then return end
        local id, rank, max, parent = number(p.professionID), number(p.skillLevel), number(p.maxSkillLevel), number(p.parentProfessionID)
        if id and rank and max and max > 0 and have[parent or 0] then out[id] = { rank, max, parent, text(p.professionName) } end
    end
    if T then
        for _, id in ipairs(ask(T.GetAllProfessionTradeSkillLines) or {}) do add(ask(T.GetProfessionInfoBySkillLineID, id)) end
        -- 看別人的專業連結時不算自己的
        if not ask(T.IsTradeSkillLinked) and not ask(T.IsTradeSkillGuild) and not ask(T.IsNPCCrafting) then
            for _, p in ipairs(ask(T.GetChildProfessionInfos) or {}) do add(p) end
        end
    end
    return out
end

-- ============================================================ 記下來
local state = {}             -- 地方 → { key, at, sentKey, sentAt }
local bankOpen = false

local function keyOf(t)
    local ids = {}
    for id in pairs(t) do ids[#ids + 1] = id end
    table.sort(ids)
    for i, id in ipairs(ids) do
        local v = t[id]
        ids[i] = id .. ":" .. (type(v) == "table" and (v[1] .. "/" .. v[2]) or v)
    end
    return table.concat(ids, ",")
end

local function keep(place, box, field, items)
    if not items then return end
    local s = sub(state, place)
    local key = keyOf(items)
    if box[field] and s.key == key then return end
    s.key = key
    box[field], box[field .. "At"] = items, ask(time) or 0
end

local function scan()
    if InCombatLockdown and InCombatLockdown() then return end
    local c = mine()
    if not c then return end
    keep("bag", c, "bag", count({ 0, 1, 2, 3, 4, 5 }))
    keep("prof", c, "prof", professions(c.prof))
    if bankOpen then
        if canView("Character") then keep("bank", c, "bank", count(tabs("CharacterBankTab_"))) end
        if canView("Account") then keep("war", db(), "war", count(tabs("AccountBankTab_"))) end
    end
end
NS.GoodsScan = scan

-- ============================================================ 送出去
-- 0、9、角色、職業、等級、哪裡、什麼時候記的、第幾段、共幾段、內容（\30 隔開）
--   材料：編號:數量:名稱；專業：編號:等級:上限:哪個專業:名稱
local function pack(place)
    local c, who = mine()
    if not c then return nil end
    local box = place == "war" and db() or c
    local items = box[place]
    if type(items) ~= "table" then return nil end
    local ids, parts, cur, size = {}, {}, {}, 0
    for id in pairs(items) do ids[#ids + 1] = id end
    table.sort(ids)
    for _, id in ipairs(ids) do
        local v = items[id]
        local s = type(v) == "table" and table.concat({ id, v[1], v[2], v[3], v[4] }, ":") or (id .. ":" .. v .. ":" .. (db().names[id] or ""))
        if size + #s > PART_BYTES and #cur > 0 then
            parts[#parts + 1] = table.concat(cur, RS)
            cur, size = {}, 0
        end
        cur[#cur + 1], size = s, size + #s + 1
    end
    parts[#parts + 1] = table.concat(cur, RS)
    for i, p in ipairs(parts) do
        parts[i] = table.concat({ "0", "9", who, c.class or "", tostring(c.level or 0), place, tostring(box[place .. "At"] or 0), tostring(i), tostring(#parts), p }, US)
    end
    return parts
end

local out, last = {}, nil    -- 還沒送完的段落、剛送的那一段

-- 任務色塊空著時來問：有該送的就回傳內容
function NS.GoodsNext(now)
    if #out == 0 then
        for _, place in ipairs(PLACES) do
            local s = state[place]
            if s and s.key and now - (s.sentAt or -1e9) >= (s.sentKey == s.key and AGAIN or GAP) then
                s.sentKey, s.sentAt = s.key, now
                out = pack(place) or {}
                if #out > 0 then break end
            end
        end
    end
    last = table.remove(out, 1)
    return last
end

-- 送到一半被使用者點的任務插隊，晚點重送
function NS.GoodsAgain()
    if last then table.insert(out, 1, last) end
    last = nil
end

-- ============================================================ 什麼時候看
local waiting = false
local function later(sec)
    if waiting or not C_Timer then return end
    waiting = true
    C_Timer.After(sec, function()
        waiting = false
        pcall(scan)
    end)
end

local BANKERS = { "Banker", "AccountBanker", "CharacterBanker" }
local function isBanker(kind)
    local t = Enum and Enum.PlayerInteractionType
    for _, k in ipairs(BANKERS) do
        if t and t[k] ~= nil and t[k] == kind then return true end
    end
    return false
end

local ev = CreateFrame("Frame")
for _, name in ipairs({
    "PLAYER_LOGIN", "BAG_UPDATE_DELAYED", "PLAYER_REGEN_ENABLED", "SKILL_LINES_CHANGED", "TRADE_SKILL_SHOW", "TRADE_SKILL_LIST_UPDATE",
    "BANKFRAME_OPENED", "BANKFRAME_CLOSED", "PLAYER_INTERACTION_MANAGER_FRAME_SHOW", "PLAYER_INTERACTION_MANAGER_FRAME_HIDE",
    "PLAYERBANKSLOTS_CHANGED", "PLAYER_ACCOUNT_BANK_TAB_SLOTS_CHANGED",
}) do
    pcall(ev.RegisterEvent, ev, name)
end
ev:SetScript("OnEvent", function(_, event, kind)
    if event == "BANKFRAME_CLOSED" or (event == "PLAYER_INTERACTION_MANAGER_FRAME_HIDE" and isBanker(kind)) then
        bankOpen = false
        return
    end
    if event == "BANKFRAME_OPENED" or (event == "PLAYER_INTERACTION_MANAGER_FRAME_SHOW" and isBanker(kind)) then
        bankOpen = true
        -- 銀行內容會晚一點才到；兩次都看
        if C_Timer then C_Timer.After(2.5, function() pcall(scan) end) end
    elseif event:find("^PLAYER_INTERACTION") then
        return
    end
    later(event == "PLAYER_LOGIN" and 10 or 1)
end)
