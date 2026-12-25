-- ESP32AssistBlocks 副本首領（v5.3）
-- 告訴主控台：進了哪個副本、正在打哪一隻、打贏或滅團、離開。主控台查自己的攻略，顯示在 S31。
-- 只送遊戲公開的副本與戰鬥編號，不讀戰鬥中的數值；遊戲不給或給保密值的就留空白。
--
-- 借用任務攻略那一排色塊（ESP32AssistBlocks_Quest.lua）。內容：0、7、什麼事、副本地圖編號、難度、戰鬥編號、職責，
-- 用 \31 隔開，必須與主控台 boss_data.rs 同步。什麼事：in 進副本、out 離開、pull 開打、win 打贏、wipe 滅團、
-- here 還在副本裡（主控台可能晚開，每兩分鐘重送一次，不會換掉 S31 的畫面）
local _, NS = ...

local US = "\31"
local AGAIN = 120

local inside = nil           -- 目前在哪個副本
local first = true           -- 剛登入或重新載入介面：人本來就在裡面，不算剛進去
local hereAt, dirty = 0, false

local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

local function number(v) return type(v) == "number" and not isSecret(v) and v or nil end

local function instance()
    if type(GetInstanceInfo) ~= "function" then return nil end
    local ok, _, kind, difficulty, _, _, _, _, map = pcall(GetInstanceInfo)
    if not ok or isSecret(kind) or (kind ~= "party" and kind ~= "raid") then return nil end
    return number(map), number(difficulty)
end

-- 組隊時選的職責；沒選就看專精
local function role()
    local ok, r = pcall(UnitGroupRolesAssigned, "player")
    if ok and not isSecret(r) and (r == "TANK" or r == "HEALER" or r == "DAMAGER") then return r end
    local okSpec, spec = pcall(function() return GetSpecializationRole(GetSpecialization()) end)
    return okSpec and not isSecret(spec) and type(spec) == "string" and spec or ""
end

local function build(what, encounter)
    local map, difficulty = instance()
    return table.concat({ "0", "7", what, tostring(map or ""), tostring(difficulty or ""), tostring(number(encounter) or ""), role() }, US)
end

local function tell(what, encounter)
    if NS.S31Send then NS.S31Send(build(what, encounter)) end
end

-- 任務色塊空著時來問：在副本裡就定時再說一次
function NS.BossNext(now)
    if not inside or (not dirty and now - hereAt < AGAIN) then return nil end
    dirty, hereAt = false, now
    return build("here")
end

-- 送到一半被插隊，晚點重送
function NS.BossAgain() dirty = true end

local function look()
    local map = instance()
    if map == inside then
        first = false
        return
    end
    inside, dirty, hereAt = map, false, GetTime()
    if first and map then
        dirty = true
    elseif not first then
        tell(map and "in" or "out")
    end
    first = false
end

local ev = CreateFrame("Frame")
for _, name in ipairs({ "PLAYER_ENTERING_WORLD", "ENCOUNTER_START", "ENCOUNTER_END" }) do
    pcall(ev.RegisterEvent, ev, name)
end
ev:SetScript("OnEvent", function(_, event, id, _, _, _, success)
    if event == "PLAYER_ENTERING_WORLD" then
        -- 剛載入時副本資料可能還沒好
        C_Timer.After(2, function() pcall(look) end)
    elseif not instance() then
        return
    elseif event == "ENCOUNTER_START" then
        pcall(tell, "pull", id)
    elseif not isSecret(success) then
        pcall(tell, success == 1 and "win" or "wipe", id)
    end
end)
