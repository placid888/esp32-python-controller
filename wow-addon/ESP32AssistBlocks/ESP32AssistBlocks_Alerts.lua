-- ESP32AssistBlocks 遊戲警示色塊（v4.5）
-- 遊戲裡發生需要注意的事（團隊警告、準備確認、首領警報、佇列找到隊伍、密語…）時，
-- 在身分色塊下方第 4 排（y + 30）寫一筆「警示」，主控台讀到後轉給手機播音效、唸出內容。
--
-- 格式與身分色塊相同：[0x41 'A'][版本 1][長度][資料][CRC-8]
--   資料：序號(1) 種類(1) 文字 UTF-8（最多 34 bytes）
-- 序號每一筆 +1。主控台約每 0.12 秒讀一次，所以每筆至少顯示 0.35 秒，太密集時排隊依序顯示。
-- 種類代碼必須與主控台 game_alerts.rs、手機 GameAlertKind 同步。
local _, NS = ...

local CELLS, CELL_W, CELL_H = 56, 4, 8
local Y_OFFSET = 30
local MAX_TEXT = 34
local HOLD = 0.35
local QUEUE_MAX = 8

local KIND = {
    READY_CHECK = 1, RAID_WARNING = 2, BOSS_EMOTE = 3, BOSS_WHISPER = 4, BOSS_MOD = 5,
    QUEUE_POP = 6, PVP_QUEUE = 7, WHISPER = 8, PARTY_INVITE = 9, DUEL = 10,
    SUMMON = 11, RESURRECT = 12, PLAYER_DEAD = 13, LOSS_OF_CONTROL = 14, TRADE = 15,
    ROLE_CHECK = 16, GAME_SOUND = 17, BAG_FULL = 18, ENCOUNTER_START = 19, ENCOUNTER_WIN = 20,
    ENCOUNTER_WIPE = 21, LOW_HEALTH = 22,
}
NS.AlertKind = KIND

local strip, cells, seq = nil, {}, 0
local queue, showing = {}, false
local lastSent = {}   -- 種類 → 時間，避免同一件事連發

local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

-- 去掉顏色碼、材質與超連結，只留可讀文字
local function clean(s)
    if type(s) ~= "string" or isSecret(s) then return "" end
    s = s:gsub("|c%x%x%x%x%x%x%x%x", ""):gsub("|r", "")
    s = s:gsub("|T.-|t", ""):gsub("|A.-|a", ""):gsub("|H.-|h(.-)|h", "%1")
    s = s:gsub("|K.-|k", "Battle.net 好友")   -- Battle.net 名稱是加密代碼，讀不到真名
    s = s:gsub("%s+", " ")
    return strtrim and strtrim(s) or s
end

local function cfg()
    if NS.IdentityStripCfg then return NS.IdentityStripCfg() end
    return { enabled = true, x = 412, y = 166 }
end

local function enabled()
    local db = ESP32AssistBlocksDB
    if type(db) == "table" and type(db.alertStrip) == "table" and db.alertStrip.enabled == false then
        return false
    end
    return cfg().enabled ~= false
end

local function layout()
    if not strip or not NS.PhysToUi then return end
    local c = cfg()
    local physToUi = NS.PhysToUi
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
NS.AlertStripLayout = layout

function NS.AlertBuildCells(n, kind, text)
    text = NS.IdentityUtf8Truncate and NS.IdentityUtf8Truncate(text or "", MAX_TEXT) or ""
    local payload = { n % 256, kind % 256 }
    for i = 1, #text do payload[#payload + 1] = text:byte(i) end
    return NS.StripFrameToCells(0x41, payload)
end

local function draw(item)
    if not NS.PhysToUi or not NS.StripFrameToCells then return end
    if not strip then
        strip = CreateFrame("Frame", "EAB_AlertStrip", UIParent)
        strip:SetFrameStrata("TOOLTIP")
        strip:EnableMouse(false)
        for i = 1, CELLS do cells[i] = strip:CreateTexture(nil, "OVERLAY") end
    end
    seq = (seq + 1) % 256
    layout()
    local data = NS.AlertBuildCells(seq, item.kind, item.text)
    for i = 1, CELLS do
        local c = data[i]
        cells[i]:SetColorTexture(c[1] / 3, c[2] / 3, c[3] / 3, 1)
    end
    strip:Show()
end

local function pump()
    local item = table.remove(queue, 1)
    if not item then
        showing = false
        return
    end
    showing = true
    draw(item)
    if C_Timer and C_Timer.After then
        C_Timer.After(HOLD, pump)
    else
        showing = false
    end
end

-- 送出一筆警示；minGap 秒內同種類不重送
function NS.PushAlert(kind, text, minGap)
    if not enabled() or not kind then return end
    local now = GetTime and GetTime() or 0
    if lastSent[kind] and now - lastSent[kind] < (minGap or 1.5) then return end
    lastSent[kind] = now
    if #queue >= QUEUE_MAX then table.remove(queue, 1) end
    queue[#queue + 1] = { kind = kind, text = clean(text) }
    if not showing then pump() end
end

-- ============================================================ 遊戲事件
local function fmtName(name)
    if type(name) ~= "string" or isSecret(name) then return "" end
    return (name:gsub("%-.*$", ""))   -- 去掉伺服器名
end

local handlers = {
    READY_CHECK = function(initiator) NS.PushAlert(KIND.READY_CHECK, fmtName(initiator)) end,
    CHAT_MSG_RAID_WARNING = function(msg) NS.PushAlert(KIND.RAID_WARNING, msg, 0.5) end,
    RAID_BOSS_EMOTE = function(msg, sender)
        local t = clean(msg)
        if t ~= "" and type(sender) == "string" and not isSecret(sender) then
            t = t:gsub("%%s", (sender:gsub("%%", "%%%%")))
        end
        NS.PushAlert(KIND.BOSS_EMOTE, t, 0.5)
    end,
    RAID_BOSS_WHISPER = function(msg) NS.PushAlert(KIND.BOSS_WHISPER, msg, 0.5) end,
    LFG_PROPOSAL_SHOW = function() NS.PushAlert(KIND.QUEUE_POP, "") end,
    UPDATE_BATTLEFIELD_STATUS = function(index)
        if not GetBattlefieldStatus or type(index) ~= "number" then return end
        local ok, status, mapName = pcall(GetBattlefieldStatus, index)
        if ok and status == "confirm" then NS.PushAlert(KIND.PVP_QUEUE, mapName, 5) end
    end,
    CHAT_MSG_WHISPER = function(_, sender) NS.PushAlert(KIND.WHISPER, fmtName(sender), 1) end,
    CHAT_MSG_BN_WHISPER = function(_, sender) NS.PushAlert(KIND.WHISPER, fmtName(sender), 1) end,
    PARTY_INVITE_REQUEST = function(name) NS.PushAlert(KIND.PARTY_INVITE, fmtName(name)) end,
    DUEL_REQUESTED = function(name) NS.PushAlert(KIND.DUEL, fmtName(name)) end,
    CONFIRM_SUMMON = function()
        local who = C_SummonInfo and C_SummonInfo.GetSummonConfirmSummoner and C_SummonInfo.GetSummonConfirmSummoner()
        NS.PushAlert(KIND.SUMMON, fmtName(who))
    end,
    RESURRECT_REQUEST = function(name) NS.PushAlert(KIND.RESURRECT, fmtName(name)) end,
    PLAYER_DEAD = function() NS.PushAlert(KIND.PLAYER_DEAD, "") end,
    LOSS_OF_CONTROL_ADDED = function() NS.PushAlert(KIND.LOSS_OF_CONTROL, "", 2) end,
    TRADE_SHOW = function() NS.PushAlert(KIND.TRADE, UnitName and fmtName(UnitName("npc")) or "") end,
    ROLE_POLL_BEGIN = function() NS.PushAlert(KIND.ROLE_CHECK, "") end,
    LFG_ROLE_CHECK_SHOW = function() NS.PushAlert(KIND.ROLE_CHECK, "") end,
    UI_ERROR_MESSAGE = function(_, msg)
        if type(msg) ~= "string" or isSecret(msg) then return end
        if msg == ERR_INV_FULL or msg == ERR_BAG_FULL or (ERR_ITEM_MAX_COUNT and msg == ERR_ITEM_MAX_COUNT) then
            NS.PushAlert(KIND.BAG_FULL, msg, 10)
        end
    end,
    ENCOUNTER_START = function(_, name) NS.PushAlert(KIND.ENCOUNTER_START, name, 3) end,
    ENCOUNTER_END = function(_, name, _, _, success)
        NS.PushAlert(success == 1 and KIND.ENCOUNTER_WIN or KIND.ENCOUNTER_WIPE, name, 3)
    end,
}

local ev = CreateFrame("Frame")
for name in pairs(handlers) do pcall(ev.RegisterEvent, ev, name) end
ev:SetScript("OnEvent", function(_, event, ...)
    local h = handlers[event]
    if h then pcall(h, ...) end
end)

-- 自己血量低於 30%（每次跌破提醒一次，回到 50% 以上才重新計算）
local lowArmed = true
local hp = CreateFrame("Frame")
pcall(hp.RegisterUnitEvent, hp, "UNIT_HEALTH", "player")
hp:SetScript("OnEvent", function()
    local ok, cur, max = pcall(function() return UnitHealth("player"), UnitHealthMax("player") end)
    if not ok or isSecret(cur) or isSecret(max) or type(cur) ~= "number" or type(max) ~= "number" or max <= 0 then return end
    local pct = cur / max
    if lowArmed and pct > 0 and pct < 0.3 then
        lowArmed = false
        NS.PushAlert(KIND.LOW_HEALTH, "", 3)
    elseif pct >= 0.5 then
        lowArmed = true
    end
end)

-- ============================================================ 首領模組（DBM／BigWigs）
local function hookBossMods()
    if DBM and DBM.RegisterCallback and not NS._alertDbmHooked then
        NS._alertDbmHooked = true
        pcall(DBM.RegisterCallback, DBM, "DBM_Announce", function(_, msg)
            NS.PushAlert(KIND.BOSS_MOD, msg, 0.4)
        end)
    end
    if BigWigsLoader and BigWigsLoader.RegisterMessage and not NS._alertBwHooked then
        NS._alertBwHooked = true
        pcall(BigWigsLoader.RegisterMessage, NS, "BigWigs_Message", function(_, _, _, text)
            NS.PushAlert(KIND.BOSS_MOD, text, 0.4)
        end)
    end
end
local bm = CreateFrame("Frame")
bm:RegisterEvent("ADDON_LOADED")
bm:RegisterEvent("PLAYER_LOGIN")
bm:SetScript("OnEvent", function() pcall(hookBossMods) end)

-- ============================================================ 遊戲內建警告音（含內建首領警報）
-- 只轉發名稱帶 WARNING／ALARM／ALERT 的音效，且上面的事件已處理過的不重複
local soundNames = nil
local function soundName(id)
    if not soundNames then
        soundNames = {}
        if type(SOUNDKIT) == "table" then
            for k, v in pairs(SOUNDKIT) do
                if type(v) == "number" and type(k) == "string" then soundNames[v] = k end
            end
        end
    end
    return soundNames[id]
end

local function onPlaySound(id)
    if type(id) ~= "number" or isSecret(id) then return end
    local name = soundName(id)
    if not name then return end
    if name:find("READY_CHECK") or name:find("RAID_WARNING") then return end
    if name:find("WARNING") or name:find("ALARM") or name:find("ALERT") then
        local now = GetTime and GetTime() or 0
        for _, t in pairs(lastSent) do
            if now - t < 0.5 then return end   -- 剛送過別的警示，這聲音多半就是它的
        end
        NS.PushAlert(KIND.GAME_SOUND, name, 1)
    end
end
if hooksecurefunc and PlaySound then
    hooksecurefunc("PlaySound", function(id) pcall(onPlaySound, id) end)
end

-- /eab 測試用：/run ESP32AssistBlocks_TestAlert()
function ESP32AssistBlocks_TestAlert()
    NS.PushAlert(KIND.RAID_WARNING, "測試：手機應該要響", 0)
end
