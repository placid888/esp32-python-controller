-- ESP32AssistBlocks 任務攻略色塊（v4.6）
-- 點追蹤列、任務日誌或地圖上的任務時，把那個任務的內容（目標進度、地點座標、要用的物品、說明）
-- 寫在身分色塊下方第 5 排（y + 40），主控台收齊後排版顯示在 S31。之後目標進度有變也會再送一次。
--
-- 格式與身分色塊相同：[0x51 'Q'][版本 1][長度][資料][CRC-8]
--   資料：批號(1) 第幾段(1，1 起算) 共幾段(1) 內容（最多 33 bytes）
-- 所有段落接起來是一筆 UTF-8 文字，欄位用 \31 隔開，順序見 encode()；必須與主控台 quest_guide.rs 同步。
-- 主控台約 0.04～0.15 秒讀一次；每段顯示 0.12 秒，整筆重複播三輪，漏掉的段落下一輪補齊。
-- 剛點任務時先送不含劇情的重點（一兩秒就到），播兩輪後再送含劇情的完整版。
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
    local line = C_QuestLine and map and ask(C_QuestLine.GetQuestLineInfo, id, map)
    if type(line) == "table" and clean(line.questLineName) ~= "" then tags[#tags + 1] = clean(line.questLineName) end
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

-- kind：1 使用者點的、0 進度更新、2 已交任務（S31 收掉這一頁）
local function encode(q, kind, brief)
    local head = table.concat({
        tostring(q.id), tostring(kind), q.title, q.tags, q.map, q.x, q.y, q.dx, q.dy, q.dist, q.hint,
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
        if loops >= LOOPS and loops * #frames >= MIN_FRAMES then
            frames, playing = nil, nil
            strip:Hide()
            if ticker then ticker:Cancel(); ticker = nil end
            return
        end
    end
    local data = frames[at]
    for i = 1, CELLS do
        local c = data[i]
        cells[i]:SetColorTexture(c[1] / 3, c[2] / 3, c[3] / 3, 1)
    end
end

function send(text, after)
    if not NS.PhysToUi or not NS.StripFrameToCells or not C_Timer then return end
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

-- S31 在遊戲模式與副屏模式之間切換。正在送的任務先讓路，之後接著送完
local modeAt = -10
function NS.ToggleS31Mode()
    if GetTime() - modeAt < 1.5 then return end
    if not enabled() then
        print("|cffffaa00S31：|r色塊已關閉，不能傳送")
        return
    end
    modeAt = GetTime()
    local after = {}
    if frames and playing then
        after[1] = playing
        for _, t in ipairs(queue) do after[#after + 1] = t end
    end
    send(table.concat({ "0", "3" }, US), after)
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
    bar:SetSize(222, 28)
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

local ev = CreateFrame("Frame")
for _, name in ipairs({ "PLAYER_LOGIN", "GLOBAL_MOUSE_DOWN", "QUEST_LOG_UPDATE", "QUEST_TURNED_IN", "QUEST_REMOVED" }) do
    pcall(ev.RegisterEvent, ev, name)
end
ev:SetScript("OnEvent", function(_, event, id)
    if event == "GLOBAL_MOUSE_DOWN" then
        mouseAt = GetTime()
    elseif event == "QUEST_LOG_UPDATE" then
        if shown and not pending then
            pending = true
            C_Timer.After(0.7, onProgress)
        end
    elseif event == "QUEST_TURNED_IN" or event == "QUEST_REMOVED" then
        if shown and id == shown.id then
            shown = nil
            if enabled() then send(table.concat({ tostring(id), "2" }, US)) end
        end
    elseif event == "PLAYER_LOGIN" and hooksecurefunc then
        if not barCfg().hidden then buildBar() end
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
