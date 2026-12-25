-- ESP32AssistBlocks 任務線（v4.8）
-- 這個任務屬於哪條任務線、完成幾個、下一個要找誰接，給 ESP32AssistBlocks_Quest.lua 一起送到 S31。
-- 優先用玩家自己裝的「BtWQuests 任務指南」（有接任務的 NPC 與座標）；沒開或沒收錄，才用遊戲內建的任務線順序。
local _, NS = ...

local GS = "\29"             -- 一筆「下一個」裡的欄位分隔
local MAX_NEXT, MAX_NEED = 3, 4

local function secret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

local function text(v, max)
    if type(v) ~= "string" or secret(v) or v == "Unnamed" then return "" end
    v = v:gsub("|c%x%x%x%x%x%x%x%x", ""):gsub("|r", ""):gsub("[%c]", " ")
    return NS.IdentityUtf8Truncate(v, max or 60)
end

local function try(fn, ...)
    if type(fn) ~= "function" then return nil end
    local ok, a, b = pcall(fn, ...)
    if ok and not secret(a) and not secret(b) then return a, b end
end

-- 遊戲已經載入的名稱是最準的；沒有才用資料裡的
local function questName(id, fallback)
    local s = text((try(C_QuestLog.GetTitleForQuestID, id)))
    return s ~= "" and s or text(fallback)
end

local function inLog(id)
    local i = try(C_QuestLog.GetLogIndexForQuestID, id)
    return type(i) == "number" and i > 0
end

-- how：> 還沒接、= 已經在任務日誌裡、~ 接到另一條任務線
local function entry(how, name, who, map, at, need)
    return how .. table.concat({ name, who or "", map or "", at or "", need or "" }, GS)
end

-- ============================================================ BtWQuests
-- 接任務的人（或物件）和位置
local function giver(item, me)
    local src = item:GetSource(me)
    local target = src and src:GetTarget()
    if not target then return end
    local who, map, at = text(target:GetName(), 40), "", ""
    local id, pos = try(function() return src:GetLocation() end)
    if id and type(pos) == "table" and pos.x and pos.y then
        local info = C_Map and try(C_Map.GetMapInfo, id)
        map = type(info) == "table" and text(info.name, 40) or ""
        at = string.format("%.1f, %.1f", pos.x * 100, pos.y * 100)
    end
    return who, map, at
end

local function fromBtw(id)
    local db, chars = BtWQuestsDatabase, BtWQuestsCharacters
    if type(db) ~= "table" or type(chars) ~= "table" then return nil end
    local me = chars:GetPlayer()
    local found = db:GetQuestItem(id, me)
    if not found or found:GetType() ~= "chain" then return nil end
    local chain = db:GetChainByID(found:GetID())
    local name = chain and text(chain:GetName())
    if not name or name == "" then return nil end

    -- 走過整條任務線：算進度、找出自己、記下每個任務前面接著誰
    local mine, before, done, total = {}, {}, 0, 0
    local function shown(it) return it:IsValidForCharacter(me) and it:Visible(me) end
    local function each(it, k, fn)      -- 逐一走 it 接到的項目
        k = k or 1
        local c = it:GetConnection(k, me)
        if c then
            fn(c)
            each(it, k + 1, fn)
        end
    end
    local function visit(holder)
        for i = 1, holder:GetNumItems() do
            local it = holder:GetItem(i, me)
            if it and it:GetType() == "chain" and it:IsEmbed() then
                visit(it)
            elseif it and it:GetType() == "quest" and shown(it) then
                total = total + 1
                local completed = it:IsCompleted(me)
                if completed then done = done + 1 end
                local n = 1
                local qid = it:GetID(1)
                while qid do
                    if qid == id then mine[#mine + 1] = it end
                    n = n + 1
                    local more = it:GetID(n)
                    qid = more ~= it:GetID(1) and more or nil     -- 只有單一編號時每次都回同一個
                end
                if not completed then
                    each(it, 1, function(c)
                        local key = c.item
                        before[key] = before[key] or {}
                        table.insert(before[key], it)
                    end)
                end
            end
        end
    end
    visit(chain)
    if not mine[1] then return nil end

    local out, seen = {}, {}
    local function follow(it, depth)
        each(it, 1, function(c)
            if #out >= MAX_NEXT or seen[c.item] or not shown(c) then return end
            seen[c.item] = true
            local kind = c:GetType()
            if kind == "chain" and not c:IsEmbed() then
                local s = text(c:GetName(me))
                if s ~= "" and not c:IsCompleted(me) then out[#out + 1] = entry("~", s) end
            elseif kind == "quest" and not c:IsCompleted(me) then
                local qid = c:GetID()
                local s = questName(qid, c:GetName(me))
                if s == "" then return end
                local need = {}
                for _, p in ipairs(before[c.item] or {}) do
                    if p:GetID() ~= id and p.item ~= mine[1].item and #need < MAX_NEED then
                        local t = questName(p:GetID(), p:GetName(me))
                        if t ~= "" then need[#need + 1] = t end
                    end
                end
                local ok, who, map, at = pcall(giver, c, me)
                if not ok then who, map, at = "", "", "" end
                out[#out + 1] = entry(inLog(qid) and "=" or ">", s, who, map, at, table.concat(need, "、"))
            elseif depth < 6 then       -- 「去找某人」之類的提示，或已經做完的任務：看它後面
                follow(c, depth + 1)
            end
        end)
    end
    follow(mine[1], 1)
    return name, done, total, out
end

-- ============================================================ 遊戲內建的任務線（只有順序，沒有誰給的）
local function fromGame(id, map)
    if not C_QuestLine or not map then return nil end
    local line = try(C_QuestLine.GetQuestLineInfo, id, map)
    if type(line) ~= "table" or not line.questLineID then return nil end
    local name, ids = text(line.questLineName), try(C_QuestLine.GetQuestLineQuests, line.questLineID)
    if name == "" or type(ids) ~= "table" then return nil end
    local at, done, out, wait = nil, 0, {}, false
    for i, q in ipairs(ids) do
        if q == id then at = i end
        if try(C_QuestLog.IsQuestFlaggedCompleted, q) then
            done = done + 1
        elseif at and i > at and not out[1] and not wait then
            local s = questName(q)
            if s ~= "" then
                out[1] = entry(inLog(q) and "=" or ">", s)
            else
                wait = true      -- 名稱要等伺服器回覆
                try(C_QuestLog.RequestLoadQuestByID, q)
            end
        end
    end
    if not at then return nil end
    return name, done, #ids, out, wait
end

-- 回傳 { 名稱, 完成幾個, 共幾個, 下一個… }；第二個值是「過一下再問會更完整」
function NS.QuestLineInfo(id, map)
    local ok, name, done, total, nexts, wait = pcall(fromBtw, id)
    if not ok or not name then
        ok, name, done, total, nexts, wait = pcall(fromGame, id, map)
    end
    if not ok or not name then return nil end
    local r = { name, tostring(done), tostring(total) }
    for _, v in ipairs(nexts) do r[#r + 1] = v end
    return r, wait
end
