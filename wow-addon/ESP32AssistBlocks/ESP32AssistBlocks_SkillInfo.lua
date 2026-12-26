-- ESP32AssistBlocks 技能說明（v5.7）
-- 快捷列上每一格是什麼技能、消耗、冷卻、射程和作用，主控台收到後在 S31 與手機的「技能說明」頁顯示，
-- 設定檔沒寫名稱的技能格也用這裡的名稱。
--
-- 借用任務攻略那一排色塊（ESP32AssistBlocks_Quest.lua），任務和角色狀態都送完、也不在戰鬥中時才送，一次一格。
-- 換了技能或升級就重送那一格；沒事時慢慢輪一遍，主控台晚開也收得到。
-- 內容欄位用 \31 隔開，順序見 build()，必須與主控台 skill_book.rs 同步。遊戲不給或給保密值的就留空白。
local _, NS = ...

local US = "\31"
local SLOTS = 20
local AGAIN = 40            -- 沒事時每隔這麼多秒重送一格
local TEXT_BYTES = 1000

local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

local function ask(fn, ...)
    if type(fn) ~= "function" then return nil end
    local r = { pcall(fn, ...) }
    if not r[1] then return nil end
    for i = 2, 6 do
        if isSecret(r[i]) then return nil end
    end
    return unpack(r, 2, 6)
end

local function number(v) return type(v) == "number" and not isSecret(v) and v or 0 end
local function text(s)
    if type(s) ~= "string" or isSecret(s) then return "" end
    s = s:gsub("|c%x%x%x%x%x%x%x%x", ""):gsub("|cn[^:]*:", ""):gsub("|r", "")
    s = s:gsub("|T.-|t", ""):gsub("|A.-|a", ""):gsub("|H.-|h(.-)|h", "%1"):gsub("|n", "\n"):gsub("\r", "")
    s = s:gsub("[%z\1-\9\11-\31]", " "):gsub("\n%s*\n+", "\n")
    return (s:gsub("^%s+", ""):gsub("%s+$", ""))
end

-- 「35 能量」；不用消耗或讀不到就是空的
local function cost(id)
    for _, c in ipairs(ask(C_Spell.GetSpellPowerCost, id) or {}) do
        local n = type(c) == "table" and number(c.cost) or 0
        if n > 0 then
            local name = not isSecret(c.name) and type(c.name) == "string" and text(_G[c.name]) or ""
            return name ~= "" and (n .. " " .. name) or tostring(n)
        end
    end
    return ""
end

local function cooldown(id)
    local ms = number((ask(GetSpellBaseCooldown, id)))
    if ms > 0 then return ms end
    -- 可以存幾次的技能，冷卻寫在另一個地方
    local c = ask(C_Spell.GetSpellCharges, id)
    return type(c) == "table" and math.floor(number(c.cooldownDuration) * 1000 + 0.5) or 0
end

-- 0、8、角色、第幾格、技能編號、名稱、施法毫秒、冷卻毫秒、消耗、射程、說明。空的格子編號是 0
-- 說明還沒從伺服器載入時回傳 nil，等一下再來
local function build(who, slot, id)
    local f = { "0", "8", who, tostring(slot), "0", "", "0", "0", "", "0", "" }
    local info = id and ask(C_Spell.GetSpellInfo, id)
    if type(info) == "table" then
        if ask(C_Spell.IsSpellDataCached, id) == false then
            ask(C_Spell.RequestLoadSpellData, id)
            return nil
        end
        f[5], f[6] = tostring(id), text(info.name)
        f[7], f[8] = tostring(number(info.castTime)), tostring(cooldown(id))
        f[9], f[10] = cost(id), tostring(math.floor(number(info.maxRange)))
        f[11] = NS.IdentityUtf8Truncate(text((ask(C_Spell.GetSpellDescription, id))), TEXT_BYTES)
    end
    return table.concat(f, US)
end

local sent, last, lastAt, turn, who = {}, nil, -1e9, 0, nil

-- 任務色塊空著時來問：有該送的就回傳內容
function NS.SkillNext(now)
    if not C_Spell or not NS.CastSlotSpell then return nil end
    local name, level = text((ask(UnitName, "player"))), number((ask(UnitLevel, "player")))
    if name == "" then return nil end
    if who ~= name then sent, who = {}, name end
    local function try(slot, key, id)
        local t = build(name, slot, id)
        if not t then return nil end
        sent[slot], last, lastAt = key, slot, now
        return t
    end
    for slot = 1, SLOTS do
        local id = NS.CastSlotSpell(slot)
        local key = (id or 0) .. ":" .. level
        if sent[slot] ~= key then
            local t = try(slot, key, id)
            if t then return t end
        end
    end
    if now - lastAt < AGAIN then return nil end
    turn = turn % SLOTS + 1
    local id = NS.CastSlotSpell(turn)
    return try(turn, (id or 0) .. ":" .. level, id)
end

-- 送到一半被使用者點的任務插隊，晚點重送
function NS.SkillAgain()
    if last then sent[last] = nil end
end
