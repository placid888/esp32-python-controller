-- ESP32AssistBlocks 任務攻略色塊（v5.0）
-- 點追蹤列、任務日誌或地圖上的任務時，把那個任務的內容（目標進度、地點座標、要用的物品、說明）
-- 寫在身分色塊下方第 5 排（y + 40），主控台收齊後排版顯示在 S31。之後目標進度有變也會再送一次。
--
-- 格式與身分色塊相同：[0x51 'Q'][版本 1][長度][資料][CRC-8]
--   資料：批號(1) 第幾段(1，1 起算) 共幾段(1) 內容（最多 33 bytes）
-- 所有段落接起來是一筆 UTF-8 文字，欄位用 \31 隔開，順序見 encode()；必須與主控台 quest_guide.rs 同步。
-- 主控台約 0.04～0.15 秒讀一次；每段顯示 0.12 秒，整筆重複播三輪，漏掉的段落下一輪補齊。
-- 剛點任務時先送不含劇情的重點（一兩秒就到），播兩輪後再送含劇情的完整版。
-- 沒事做的時候在背景送任務日誌的清單和每個任務的重點，S31 上就能直接挑任務來看；戰鬥中不送。
local _, NS = ...

local CELLS, CELL_W, CELL_H = 56, 4, 8
local Y_OFFSET = 40
local CHUNK = 33
local HOLD = 0.12
local LOOPS = 3
local MAX_BYTES = 1800
local US, RS = "\31", "\30"

local strip, cells = nil, {}
local txn = math.random(0, 255)
local frames, at, loops, ticker = nil, 0, 0, nil
local queue = {}             -- 目前這筆播完後要接著送的
local playing = nil          -- 目前這筆的內容
local MIN_FRAMES = 7         -- 很短的內容至少播這麼多格（約 0.8 秒），主控台才來得及讀
local send
local shown = nil            -- 目前顯示在 S31 的任務：{ id, sig }
-- 背景傳送：now 正在送什麼（"list"、"status" 或任務編號）、ids 等著送的任務、sig 上次看到的進度、order 清單順序
local bg = { ids = {}, sig = {}, order = {}, list = "", listAt = -1e9, slowAt = 0, slow = 0 }
local LIST_AGAIN, SLOW_AGAIN = 120, 30      -- 主控台可能晚開：清單每兩分鐘、任務每半分鐘輪一個重送
local pump
local mouseAt = -10

local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

-- 呼叫遊戲函式；沒有這個函式、出錯或拿到保密值都當作沒有
local function ask(fn, ...)
    if type(fn) ~= "function" then return nil end
    local r = { pcall(fn, ...) }
    if not r[1] then return nil end
    for i = 2, 12 do
        if isSecret(r[i]) then return nil end
    end
    return unpack(r, 2, 12)
end

local function clean(s)
    if type(s) ~= "string" or isSecret(s) then return "" end
    s = s:gsub("|c%x%x%x%x%x%x%x%x", ""):gsub("|cn[^:]*:", ""):gsub("|r", "")
    s = s:gsub("|T.-|t", ""):gsub("|A.-|a", ""):gsub("|H.-|h(.-)|h", "%1")
    s = s:gsub("|n", "\n"):gsub("\r", ""):gsub("[\30\31]", " "):gsub("\n%s*\n+", "\n")
    return (s:gsub("^%s+", ""):gsub("%s+$", ""))
end

local function cfg()
    if NS.IdentityStripCfg then return NS.IdentityStripCfg() end
    return { enabled = true, x = 412, y = 166 }
end

local function enabled()
    local db = ESP32AssistBlocksDB
    if type(db) == "table" and type(db.questStrip) == "table" and db.questStrip.enabled == false then return false end
    return cfg().enabled ~= false
end

-- ============================================================ 收集任務資料
local function mapName(id)
    local info = id and C_Map and ask(C_Map.GetMapInfo, id)
    return type(info) == "table" and clean(info.name) or ""
end

-- 回傳 目標地圖編號, x, y（0~1）
local function whereIs(id)
    local map, x, y = ask(C_QuestLog.GetNextWaypoint, id)
    if map and x and y then return map, x, y end
    map = ask(GetQuestUiMapID, id)
    if not map or map == 0 then map = C_TaskQuest and ask(C_TaskQuest.GetQuestZoneID, id) end
    if not map or map == 0 then return nil end
    for _, q in ipairs(ask(C_QuestLog.GetQuestsOnMap, map) or {}) do
        if q.questID == id then return map, q.x, q.y end
    end
    if C_TaskQuest then x, y = ask(C_TaskQuest.GetQuestLocation, id, map) end
    return map, x, y
end

local function num(v, scale)
    return type(v) == "number" and string.format("%.1f", v * (scale or 1)) or ""
end

local function collect(id)
    local idx = ask(C_QuestLog.GetLogIndexForQuestID, id)
    local q = { id = id }
    q.title = clean((ask(C_QuestLog.GetTitleForQuestID, id)))
    if q.title == "" and C_TaskQuest then q.title = clean((ask(C_TaskQuest.GetQuestInfoByQuestID, id))) end
    if q.title == "" then return nil end

    local map, x, y = whereIs(id)
    q.map, q.x, q.y = mapName(map), num(x, 100), num(y, 100)
    q.hint = clean((ask(C_QuestLog.GetNextWaypointText, id)))
    -- 自己和目標在同一張地圖上才算得出方向；地圖長寬不同，要換算成實際距離
    q.dx, q.dy, q.dist = "", "", ""
    local mine = C_Map and ask(C_Map.GetBestMapForUnit, "player")
    if mine then
        local tx, ty = ask(C_QuestLog.GetNextWaypointForMap, id, mine)
        if not tx and mine == map then tx, ty = x, y end
        local pos = ask(C_Map.GetPlayerMapPosition, mine, "player")
        if tx and ty and type(pos) == "table" and pos.x and pos.y and not isSecret(pos.x) and not isSecret(pos.y) then
            local w, h = ask(C_Map.GetMapWorldSize, mine)
            if not w or not h or w == 0 or h == 0 then w, h = 150, 100 end
            q.dx, q.dy = num((tx - pos.x) * w), num((ty - pos.y) * h)
        end
    end
    local sq, near = ask(C_QuestLog.GetDistanceSqToQuest, id)
    if type(sq) == "number" and near then q.dist = tostring(math.floor(math.sqrt(sq) + 0.5)) end

    local tags = {}
    local cid = C_CampaignInfo and ask(C_CampaignInfo.GetCampaignID, id)
    local camp = cid and cid ~= 0 and ask(C_CampaignInfo.GetCampaignInfo, cid)
    if type(camp) == "table" and clean(camp.name) ~= "" then tags[#tags + 1] = "戰役 " .. clean(camp.name) end
    if NS.QuestLineInfo then q.line, q.lineWait = NS.QuestLineInfo(id, map) end
    local tag = ask(C_QuestLog.GetQuestTagInfo, id)
    if type(tag) == "table" and clean(tag.tagName) ~= "" then tags[#tags + 1] = clean(tag.tagName) end
    local size = ask(C_QuestLog.GetSuggestedGroupSize, id)
    if type(size) == "number" and size > 1 then tags[#tags + 1] = "建議 " .. size .. " 人" end
    q.tags = table.concat(tags, "　")

    local obj = {}
    for _, o in ipairs(ask(C_QuestLog.GetQuestObjectives, id) or {}) do
        local t = clean(o.text)
        if t ~= "" then obj[#obj + 1] = (o.finished and "1" or "0") .. t end
    end
    q.objectives = table.concat(obj, RS)
    q.ready = ask(C_QuestLog.ReadyForTurnIn, id) and "1" or "0"

    q.item, q.summary, q.desc = "", "", ""
    if idx and idx > 0 then
        local link = ask(GetQuestLogSpecialItemInfo, idx)
        q.item = type(link) == "string" and (link:match("%[(.-)%]") or "") or ""
        local desc, sum = ask(GetQuestLogQuestText, idx)
        q.summary, q.desc = clean(sum), clean(desc)
    end
    return q
end

-- kind：1 使用者點的、0 進度更新、2 任務不在了（後面有 1＝交掉了，再後面是接下來的任務編號，用空白隔開，沒有資料就省略；沒有 1＝放棄）、3 切換模式、4 背景送的（只存起來）、5 任務清單、6 角色狀態（見 ESP32AssistBlocks_Status.lua）、7 副本首領（見 ESP32AssistBlocks_Boss.lua）、8 技能說明（見 ESP32AssistBlocks_SkillInfo.lua）、9 材料與專業（見 ESP32AssistBlocks_Goods.lua）
local function encode(q, kind, brief)
    -- 任務線接在標籤後面，用 \30 隔開：名稱、完成幾個、共幾個、下一個…（見 ESP32AssistBlocks_QuestLine.lua）
    local tags = q.line and q.tags .. RS .. table.concat(q.line, RS) or q.tags
    local head = table.concat({
        tostring(q.id), tostring(kind), q.title, tags, q.map, q.x, q.y, q.dx, q.dy, q.dist, q.hint,
        q.ready, q.item, q.objectives, q.summary, "",
    }, US)
    head = NS.IdentityUtf8Truncate(head, MAX_BYTES)
    if brief then return head end
    return head .. NS.IdentityUtf8Truncate(q.desc, MAX_BYTES - #head)
end
NS.QuestEncode = encode
NS.QuestCollect = collect

-- ============================================================ 顯示色塊
local function layout()
    if not strip then return end
    local c, physToUi = cfg(), NS.PhysToUi
    local w, h = physToUi(CELLS * CELL_W, CELL_H)
    local ux, uy = physToUi(c.x, c.y + Y_OFFSET - CELL_H / 2)
    strip:SetSize(w, h)
    strip:ClearAllPoints()
    strip:SetPoint("TOPLEFT", UIParent, "TOPLEFT", ux, -uy)
    for i = 1, CELLS do
        local cx = physToUi((i - 1) * CELL_W, 0)
        local cw, ch = physToUi(CELL_W, CELL_H)
        cells[i]:ClearAllPoints()
        cells[i]:SetPoint("TOPLEFT", strip, "TOPLEFT", cx, 0)
        cells[i]:SetSize(cw, ch)
    end
end
NS.QuestStripLayout = layout

function NS.QuestFrames(n, text)
    local out, total = {}, math.max(1, math.ceil(#text / CHUNK))
    for i = 1, total do
        local p = { n % 256, i, total }
        for k = (i - 1) * CHUNK + 1, math.min(i * CHUNK, #text) do p[#p + 1] = text:byte(k) end
        out[i] = NS.StripFrameToCells(0x51, p)
    end
    return out
end

local function step()
    if not frames then return end
    at = at + 1
    if at > #frames then
        at, loops = 1, loops + 1
        if queue[1] and loops >= 2 and loops * #frames >= MIN_FRAMES then
            send(table.remove(queue, 1), queue)
            return
        end
        if loops >= (bg.now and 2 or LOOPS) and loops * #frames >= MIN_FRAMES then
            frames, playing, bg.now = nil, nil, nil
            strip:Hide()
            if ticker then ticker:Cancel(); ticker = nil end
            pump()
            return
        end
    end
    local data = frames[at]
    for i = 1, CELLS do
        local c = data[i]
        cells[i]:SetColorTexture(c[1] / 3, c[2] / 3, c[3] / 3, 1)
    end
end

function send(text, after, background)
    if not NS.PhysToUi or not NS.StripFrameToCells or not C_Timer then return end
    if frames and bg.now == "list" then      -- 背景的被插隊，晚點重送
        bg.dirty = true
    elseif frames and bg.now == "status" then
        NS.StatusAgain()
    elseif frames and bg.now == "boss" then
        NS.BossAgain()
    elseif frames and bg.now == "skill" then
        NS.SkillAgain()
    elseif frames and bg.now == "goods" then
        NS.GoodsAgain()
    elseif frames and bg.now then
        table.insert(bg.ids, 1, bg.now)
    end
    bg.now = background
    if not strip then
        strip = CreateFrame("Frame", "EAB_QuestStrip", UIParent)
        strip:SetFrameStrata("TOOLTIP")
        strip:EnableMouse(false)
        for i = 1, CELLS do cells[i] = strip:CreateTexture(nil, "OVERLAY") end
    end
    txn, playing, queue = (txn + 1) % 256, text, after or {}
    frames, at, loops = NS.QuestFrames(txn, text), 0, 0
    layout()
    step()
    strip:Show()
    if not ticker then ticker = C_Timer.NewTicker(HOLD, step) end
end

-- 使用者點了任務
local function present(q)
    shown = { id = q.id, sig = q.objectives .. q.ready }
    send(encode(q, 1, true), q.desc ~= "" and { encode(q, 0) } or nil)
    if not q.lineWait then return end
    -- 下一個任務的名稱還沒從伺服器載入，晚一點補送一次
    C_Timer.After(4, function()
        local again = shown and shown.id == q.id and enabled() and collect(q.id)
        if again and again.line and #again.line > #q.line then send(encode(again, 0)) end
    end)
end

local function signature(q) return q.objectives .. q.ready end

-- 顯示這個任務；同一個任務連點、或一次點擊觸發好幾個函式時只送一次
local lastShow, lastId = -10, nil
function NS.ShowQuestGuide(id)
    if isSecret(id) or type(id) ~= "number" or id <= 0 or not enabled() then return end
    local now = GetTime()
    if id == lastId and now - lastShow < 1 then return end
    lastShow, lastId = now, id
    local q = collect(id)
    if not q then
        -- 沒看過的任務名稱要等伺服器回覆，晚一點再試一次
        C_Timer.After(0.8, function()
            local q2 = lastId == id and collect(id)
            if q2 then present(q2) end
        end)
        return
    end
    present(q)
end

-- 看目前追蹤的任務：先看導航中的，再看上次看過的，最後拿追蹤列第一個
function NS.ShowTrackedQuest()
    local id = C_SuperTrack and ask(C_SuperTrack.GetSuperTrackedQuestID)
    if not id or id == 0 then id = shown and shown.id end
    if not id then id = ask(C_QuestLog.GetQuestIDForQuestWatchIndex, 1) end
    if not id or id == 0 then
        print("|cff38bdf8S31：|r目前沒有追蹤任務，請先點一個任務")
        return
    end
    if not enabled() then
        print("|cffffaa00S31：|r色塊已關閉，不能傳送")
        return
    end
    NS.ShowQuestGuide(id)
end

-- 馬上送這一筆（戰鬥中也送）；正在送的任務先讓路，之後接著送完。副本首領的舊消息過時了，不補送
function NS.S31Send(text)
    if not enabled() then return end
    local after = {}
    if frames and playing and not bg.now then
        if not playing:find("^0\0317\031") then after[1] = playing end
        for _, t in ipairs(queue) do after[#after + 1] = t end
    end
    send(text, after)
end

-- S31 在遊戲模式與副屏模式之間切換
local modeAt = -10
function NS.ToggleS31Mode()
    if GetTime() - modeAt < 1.5 then return end
    if not enabled() then
        print("|cffffaa00S31：|r色塊已關閉，不能傳送")
        return
    end
    modeAt = GetTime()
    NS.S31Send(table.concat({ "0", "3" }, US))
end

-- ============================================================ 背景送任務日誌
local function queued(id)
    for _, v in ipairs(bg.ids) do if v == id then return true end end
    return bg.now == id
end

-- 看一遍任務日誌：清單有變就重送清單，哪個任務的進度變了就排隊重送
local function scan()
    if not enabled() then return end
    local head, watched, rest, order = "", {}, {}, {}
    for i = 1, ask(C_QuestLog.GetNumQuestLogEntries) or 0 do
        local info = ask(C_QuestLog.GetInfo, i)
        if type(info) == "table" and info.isHeader then
            head = clean(info.title)
        elseif type(info) == "table" and info.questID and not info.isHidden and not info.isTask and not info.isBounty then
            local id, done, total, sig = info.questID, 0, 0, ""
            for _, o in ipairs(ask(C_QuestLog.GetQuestObjectives, id) or {}) do
                total = total + 1
                if o.finished then done = done + 1 end
                sig = sig .. clean(o.text)
            end
            local ready = ask(C_QuestLog.ReadyForTurnIn, id) and "1" or "0"
            local row = table.concat({ tostring(id), NS.IdentityUtf8Truncate(clean(info.title), 60), NS.IdentityUtf8Truncate(head, 45),
                ready, tostring(done), tostring(total) }, US)
            -- 追蹤中的排前面，其餘照任務日誌的順序
            local into = ask(C_QuestLog.GetQuestWatchType, id) and watched or rest
            into[#into + 1] = { id, row }
            sig = sig .. ready
            if bg.sig[id] ~= sig then
                bg.sig[id] = sig
                -- 正在看的那個由 onProgress 送
                if not (shown and shown.id == id) and not queued(id) then bg.ids[#bg.ids + 1] = id end
            end
        end
    end
    local rows = { "0", "5" }
    for _, t in ipairs({ watched, rest }) do
        for _, q in ipairs(t) do
            rows[#rows + 1], order[#order + 1] = q[2], q[1]
        end
    end
    -- 剛登入時日誌可能還沒載入，不要把主控台記著的清單清空
    if #order == 0 and #bg.order == 0 then return end
    local list = NS.IdentityUtf8Truncate(table.concat(rows, US), 8000)
    if list ~= bg.list then bg.list, bg.dirty = list, true end
    bg.order = order
end

local function rescan(wait)
    if bg.waiting then return end
    bg.waiting = true
    C_Timer.After(wait, function()
        bg.waiting = false
        pcall(scan)
    end)
end

local function inLog(id)
    for _, v in ipairs(bg.order) do if v == id then return true end end
end

local function pumpSkill(now)
    local skill = NS.SkillNext and NS.SkillNext(now)
    if skill then send(skill, nil, "skill") end
    if skill then return skill end
    -- 材料與專業（ESP32AssistBlocks_Goods.lua）最不急
    local goods = NS.GoodsNext and NS.GoodsNext(now)
    if goods then send(goods, nil, "goods") end
    return goods
end

-- 色塊空著時送下一樣：清單優先，再來是有變的任務、技能說明，最後任務慢慢輪
function pump()
    if frames or not enabled() or (InCombatLockdown and InCombatLockdown()) then return end
    local now = GetTime()
    -- 角色狀態（ESP32AssistBlocks_Status.lua）很短，先送
    local status = NS.StatusNext and NS.StatusNext(now)
    if status then
        send(status, nil, "status")
        return
    end
    local boss = NS.BossNext and NS.BossNext(now)
    if boss then
        send(boss, nil, "boss")
        return
    end
    if #bg.order == 0 and not bg.dirty then
        pumpSkill(now)
        return
    end
    if bg.dirty or now - bg.listAt >= LIST_AGAIN then
        bg.dirty, bg.listAt = false, now
        send(bg.list, nil, "list")
        return
    end
    local id = table.remove(bg.ids, 1)
    if not id and pumpSkill(now) then return end
    if not id and now - bg.slowAt >= SLOW_AGAIN then
        bg.slow = bg.slow % #bg.order + 1
        id = bg.order[bg.slow]
    end
    if not id or not inLog(id) then return end
    bg.slowAt = now
    local q = collect(id)
    if q then send(encode(q, 4, true), nil, id) end
end

-- ============================================================ 遊戲裡的小按鈕列（可拖曳；/eab s31 顯示或隱藏）
local bar
local function barCfg()
    ESP32AssistBlocksDB = ESP32AssistBlocksDB or {}
    local db = ESP32AssistBlocksDB
    if type(db.s31Bar) ~= "table" then db.s31Bar = {} end
    return db.s31Bar
end

local function buildBar()
    if bar then return end
    local c = barCfg()
    bar = CreateFrame("Frame", "EAB_S31Bar", UIParent)
    bar:SetSize(313, 28)
    bar:SetFrameStrata("MEDIUM")
    bar:SetClampedToScreen(true)
    if type(c.x) == "number" and type(c.y) == "number" then
        bar:SetPoint("BOTTOMLEFT", UIParent, "BOTTOMLEFT", c.x, c.y)
    else
        bar:SetPoint("RIGHT", UIParent, "RIGHT", -330, 120)
    end
    bar:SetMovable(true)
    bar:EnableMouse(true)
    bar:RegisterForDrag("LeftButton")
    bar:SetScript("OnDragStart", bar.StartMoving)
    bar:SetScript("OnDragStop", function(self)
        self:StopMovingOrSizing()
        c.x, c.y = self:GetLeft(), self:GetBottom()
    end)
    local bg = bar:CreateTexture(nil, "BACKGROUND")
    bg:SetAllPoints()
    bg:SetColorTexture(0.04, 0.05, 0.06, 0.8)
    local label = bar:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    label:SetPoint("LEFT", 8, 0)
    label:SetText("S31")
    for i, b in ipairs({
        { "任務攻略", "把目前追蹤的任務顯示在 S31", NS.ShowTrackedQuest },
        { "指路", "在地圖上標出下一個任務去哪裡接；再按一次清掉", function() if NS.QuestGo then NS.QuestGo() end end },
        { "切換模式", "S31 在遊戲模式與副屏模式之間切換", NS.ToggleS31Mode },
    }) do
        local btn = CreateFrame("Button", nil, bar, "UIPanelButtonTemplate")
        btn:SetSize(88, 24)
        btn:SetPoint("LEFT", 38 + (i - 1) * 91, 0)
        btn:SetText(b[1])
        btn:SetScript("OnClick", function() b[3]() end)
        btn:SetScript("OnEnter", function(self)
            GameTooltip:SetOwner(self, "ANCHOR_TOP")
            GameTooltip:SetText(b[2])
            GameTooltip:AddLine("拖曳左邊的 S31 可以移動；/eab s31 顯示或隱藏", 0.7, 0.7, 0.7)
            GameTooltip:Show()
        end)
        btn:SetScript("OnLeave", function() GameTooltip:Hide() end)
    end
end

function NS.ToggleS31Bar()
    local c = barCfg()
    c.hidden = not c.hidden
    if not c.hidden then buildBar() end
    if bar then bar:SetShown(not c.hidden) end
    print("|cff38bdf8S31：|r按鈕列已" .. (c.hidden and "隱藏，/eab s31 可再打開" or "顯示"))
end

BINDING_NAME_EAB_S31_GUIDE = "S31：顯示追蹤中的任務攻略"
BINDING_NAME_EAB_S31_MODE = "S31：切換遊戲模式／副屏模式"
function ESP32AssistBlocks_S31Guide() NS.ShowTrackedQuest() end
function ESP32AssistBlocks_S31Mode() NS.ToggleS31Mode() end

-- ============================================================ 觸發：使用者點任務、進度改變、交任務
local pending = false
local function onProgress()
    pending = false
    if not shown or not enabled() then return end
    local q = collect(shown.id)
    if not q or signature(q) == shown.sig then return end
    shown.sig = signature(q)
    send(encode(q, 0))
end

-- 告訴主控台這個任務交掉或放棄了。交的不是正在看的那個時排在後面，不打斷正在送的
local function sendGone(id, done)
    local mine = shown and shown.id == id
    if mine then shown = nil end
    if not enabled() then return end
    local t = tostring(id) .. US .. "2"
    if done then
        local after = NS.QuestAfter and NS.QuestAfter(id)
        t = t .. US .. "1" .. (after and US .. table.concat(after, " ") or "")
    end
    if not mine and frames and not bg.now then queue[#queue + 1] = t else send(t) end
end

local ev = CreateFrame("Frame")
for _, name in ipairs({ "PLAYER_LOGIN", "GLOBAL_MOUSE_DOWN", "QUEST_LOG_UPDATE", "QUEST_WATCH_LIST_CHANGED", "QUEST_TURNED_IN", "QUEST_REMOVED" }) do
    pcall(ev.RegisterEvent, ev, name)
end
ev:SetScript("OnEvent", function(_, event, id)
    if event == "GLOBAL_MOUSE_DOWN" then
        mouseAt = GetTime()
    elseif event == "QUEST_WATCH_LIST_CHANGED" then
        rescan(3)
    elseif event == "QUEST_LOG_UPDATE" then
        rescan(3)
        if shown and not pending then
            pending = true
            C_Timer.After(0.7, onProgress)
        end
    elseif event == "QUEST_TURNED_IN" then
        -- 從 S31 或手機挑來看的任務，這裡不知道正在看，所以任務日誌裡的都說一聲
        if type(id) == "number" and not isSecret(id) and (shown and shown.id == id or inLog(id)) then sendGone(id, true) end
    elseif event == "QUEST_REMOVED" then
        -- 交任務也會觸發，先等上面那個；等過了還在才是放棄
        C_Timer.After(0.5, function()
            if shown and id == shown.id then sendGone(id, ask(C_QuestLog.IsQuestFlaggedCompleted, id)) end
        end)
    elseif event == "PLAYER_LOGIN" and hooksecurefunc then
        if not barCfg().hidden then buildBar() end
        rescan(5)
        C_Timer.NewTicker(2, function() pcall(pump) end)
        -- 內建追蹤列與 Kaliel's Tracker 點任務名稱都會走第一個；第二個是在任務日誌裡點
        for _, name in ipairs({ "QuestMapFrame_OpenToQuestDetails", "QuestMapFrame_ShowQuestDetails" }) do
            if type(_G[name]) == "function" then
                hooksecurefunc(name, function(q) pcall(NS.ShowQuestGuide, q) end)
            end
        end
        -- 點任務圖示＝設為導航目標。遊戲也會自己換目標，所以只認剛按過滑鼠的
        if C_SuperTrack and C_SuperTrack.SetSuperTrackedQuestID then
            hooksecurefunc(C_SuperTrack, "SetSuperTrackedQuestID", function(q)
                if GetTime() - mouseAt < 1 then pcall(NS.ShowQuestGuide, q) end
            end)
        end
    end
end)
