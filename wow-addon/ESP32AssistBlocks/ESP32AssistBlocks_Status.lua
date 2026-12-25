-- ESP32AssistBlocks 角色狀態（v5.2）
-- 等級、經驗、裝備耐久、背包空格、背包裡裝等較高的裝備、剛升級學會的技能，主控台收到後在 S31 上提醒。
--
-- 借用任務攻略那一排色塊（ESP32AssistBlocks_Quest.lua），沒在送任務、也不在戰鬥中時才送；有變才送，另外每兩分鐘重送一次。
-- 內容欄位用 \31 隔開，欄位裡的項目用 \30 隔開；順序見 build()，必須與主控台 game_status.rs 同步。
-- 遊戲不給或給保密值的資料就留空白，主控台看到空白就不提醒，不猜。
local _, NS = ...

local US, RS = "\31", "\30"
local AGAIN = 120
local LEARN_WINDOW = 20      -- 升級後這麼多秒內多出來的技能，才算是升級學會的（換專精、點天賦不算）
local BETTER_MAX, LEARNED_MAX = 4, 6

-- 裝備欄編號 → 名稱；順序就是檢查耐久的順序
local SLOT_NAME = {
    [1] = "頭部", [2] = "頸部", [3] = "肩部", [5] = "胸部", [6] = "腰部", [7] = "腿部", [8] = "腳", [9] = "手腕", [10] = "手",
    [11] = "手指", [12] = "手指", [13] = "飾品", [14] = "飾品", [15] = "背部", [16] = "主手", [17] = "副手",
}
-- 物品的裝備位置 → 可以放的欄位
local EQUIP = {
    INVTYPE_HEAD = { 1 }, INVTYPE_NECK = { 2 }, INVTYPE_SHOULDER = { 3 }, INVTYPE_CHEST = { 5 }, INVTYPE_ROBE = { 5 },
    INVTYPE_WAIST = { 6 }, INVTYPE_LEGS = { 7 }, INVTYPE_FEET = { 8 }, INVTYPE_WRIST = { 9 }, INVTYPE_HAND = { 10 },
    INVTYPE_FINGER = { 11, 12 }, INVTYPE_TRINKET = { 13, 14 }, INVTYPE_CLOAK = { 15 },
    INVTYPE_WEAPON = { 16, 17 }, INVTYPE_2HWEAPON = { 16 }, INVTYPE_WEAPONMAINHAND = { 16 }, INVTYPE_WEAPONOFFHAND = { 17 },
    INVTYPE_SHIELD = { 17 }, INVTYPE_HOLDABLE = { 17 }, INVTYPE_RANGED = { 16 }, INVTYPE_RANGEDRIGHT = { 16 },
}
-- 職業編號 → 該穿的護甲：1 布、2 皮、3 鎖、4 板
local ARMOR = { 4, 4, 3, 2, 1, 4, 3, 1, 1, 2, 2, 2, 3 }
local ARMOR_SLOT = { [1] = true, [3] = true, [5] = true, [6] = true, [7] = true, [8] = true, [9] = true, [10] = true }
local CLASS_WEAPON, CLASS_ARMOR = 2, 4
local PRIMARY = { "ITEM_MOD_STRENGTH_SHORT", "ITEM_MOD_AGILITY_SHORT", "ITEM_MOD_INTELLECT_SHORT" }

local function isSecret(v)
    return issecretvalue ~= nil and issecretvalue(v)
end

local function ask(fn, ...)
    if type(fn) ~= "function" then return nil end
    local r = { pcall(fn, ...) }
    if not r[1] then return nil end
    for i = 2, 12 do
        if isSecret(r[i]) then return nil end
    end
    return unpack(r, 2, 12)
end

local function number(v) return type(v) == "number" and not isSecret(v) and v or nil end
local function text(s)
    if type(s) ~= "string" or isSecret(s) then return "" end
    return (s:gsub("|c%x%x%x%x%x%x%x%x", ""):gsub("|r", ""):gsub("|T.-|t", ""):gsub("|A.-|a", ""):gsub("[%c]", " "))
end

-- ============================================================ 收集
local function xpPercent()
    local cur, max = number(ask(UnitXP, "player")), number(ask(UnitXPMax, "player"))
    if not cur or not max or max <= 0 or ask(IsLevelAtEffectiveMaxLevel, ask(UnitLevel, "player") or 0) then return "" end
    return tostring(math.floor(cur * 100 / max))
end

-- 最低的耐久百分比，和那是哪個欄位
local function wear()
    local low, where = nil, ""
    for slot = 1, 17 do
        if SLOT_NAME[slot] then
            local cur, max = ask(GetInventoryItemDurability, slot)
            if number(cur) and number(max) and max > 0 then
                local pct = math.floor(cur * 100 / max)
                if not low or pct < low then low, where = pct, SLOT_NAME[slot] end
            end
        end
    end
    return low and tostring(low) or "", where
end

local function primaries(link)
    local stats, out, any = ask(C_Item.GetItemStats, link), {}, false
    if type(stats) ~= "table" then return nil end
    for _, k in ipairs(PRIMARY) do
        if number(stats[k]) and stats[k] > 0 then out[k], any = true, true end
    end
    return any and out or nil
end

-- 兩件武器的主要屬性有沒有共同的；有一邊看不出來就當作可以
local function sameUse(a, b)
    local x, y = primaries(a), primaries(b)
    if not x or not y then return true end
    for k in pairs(x) do if y[k] then return true end end
    return false
end

-- 欄位上現在穿的：連結、裝等、物品大類、小類、裝備位置；第一個回傳值是「讀得到」
local function worn(slot)
    local link = ask(GetInventoryItemLink, "player", slot)
    if not link then
        -- 有東西卻讀不到連結（還沒載入）時不要當成空的
        return ask(GetInventoryItemID, "player", slot) == nil, nil, 0
    end
    local lv = number(ask(C_Item.GetDetailedItemLevelInfo, link))
    local _, _, _, loc, _, class, sub = ask(C_Item.GetItemInfoInstant, link)
    return lv ~= nil, link, lv or 0, class, sub, loc
end

-- 這件比身上的好就回傳：裝等、欄位、身上的裝等
local function upgrade(link, level, classID)
    local id, _, _, loc, _, class, sub = ask(C_Item.GetItemInfoInstant, link)
    local slots = EQUIP[loc or ""]
    if not slots or not id then return nil end
    local lv = number(ask(C_Item.GetDetailedItemLevelInfo, link))
    local _, _, _, _, need = ask(C_Item.GetItemInfo, link)
    if not lv or not number(need) or need > level then return nil end
    if C_PlayerInfo and ask(C_PlayerInfo.CanUseItem, id) == false then return nil end
    if class == CLASS_ARMOR and ARMOR_SLOT[slots[1]] and sub ~= ARMOR[classID] then return nil end

    local best, bestLv
    for _, slot in ipairs(slots) do
        local ok, old, oldLv, oldClass, oldSub, oldLoc = worn(slot)
        if not ok then return nil end
        local fits
        if class == CLASS_WEAPON or slot == 17 then
            -- 武器只跟同一種比：換種類可能就不能用技能了
            fits = old and oldClass == class and oldSub == sub and oldLoc == loc and sameUse(link, old)
        elseif slot == 13 or slot == 14 then
            fits = not old                                  -- 飾品要看效果，裝等高不一定好；只補空的
        else
            fits = true
        end
        if fits and (not best or oldLv < bestLv) then best, bestLv = slot, oldLv end
    end
    if not best or lv <= bestLv then return nil end
    -- 有裝 Pawn 而它說不是升級，就聽它的
    if ask(PawnShouldItemLinkHaveUpgradeArrow, link, true) == false then return nil end
    return lv, best, bestLv
end

-- 背包：空格、總格數、灰色物品數、比身上好的裝備
local function bags(level, classID)
    if not C_Container then return "", "", "", {} end
    local free, total, junk, better = 0, 0, 0, {}
    for bag = 0, 4 do
        local n = number(ask(C_Container.GetContainerNumSlots, bag)) or 0
        local empty, kind = ask(C_Container.GetContainerNumFreeSlots, bag)
        if number(empty) and (kind == nil or kind == 0) then free, total = free + empty, total + n end
        for i = 1, n do
            local it = ask(C_Container.GetContainerItemInfo, bag, i)
            if type(it) == "table" and not isSecret(it.hyperlink) and it.hyperlink then
                if it.quality == 0 and not it.hasNoValue then
                    junk = junk + 1
                elseif number(it.quality) and it.quality > 0 then
                    local lv, slot, old = upgrade(it.hyperlink, level, classID)
                    if lv then
                        -- 同一個欄位只留最好的
                        local prev = better[slot]
                        if not prev or lv > prev.lv then
                            local name = text((ask(C_Item.GetItemInfo, it.hyperlink)))
                            better[slot] = { name = name, lv = lv, old = old, slot = slot }
                        end
                    end
                end
            end
        end
    end
    if total == 0 then return "", "", "", {} end
    local list = {}
    for _, b in pairs(better) do if b.name ~= "" then list[#list + 1] = b end end
    table.sort(list, function(a, b)
        if a.lv - a.old ~= b.lv - b.old then return a.lv - a.old > b.lv - b.old end
        return a.slot < b.slot
    end)
    return tostring(free), tostring(total), tostring(junk), list
end

-- 現在會的主動技能：編號 → 名稱；讀不到回傳 nil
local function spells()
    if not C_SpellBook or not Enum or not Enum.SpellBookSpellBank then return nil end
    local out, any = {}, false
    for i = 1, number(ask(C_SpellBook.GetNumSpellBookSkillLines)) or 0 do
        local line = ask(C_SpellBook.GetSpellBookSkillLineInfo, i)
        if type(line) == "table" and not line.offSpecID and not line.shouldHide then
            for k = line.itemIndexOffset + 1, line.itemIndexOffset + line.numSpellBookItems do
                local it = ask(C_SpellBook.GetSpellBookItemInfo, k, Enum.SpellBookSpellBank.Player)
                if type(it) == "table" and it.itemType == Enum.SpellBookItemType.Spell and it.spellID and not it.isPassive and not it.isOffSpec then
                    out[it.spellID], any = text(it.name), true
                end
            end
        end
    end
    return any and out or nil
end

-- 有沒有沒點的天賦、滿 10 級卻還沒選專精
local function talents(level)
    if level < 10 then return "0", "0" end
    local idx, count = number(ask(GetSpecialization)), number(ask(GetNumSpecializations))
    local none = count and (not idx or idx > count)
    if none then return "0", "1" end
    local any, class, spec = nil, nil, nil
    if C_ClassTalents then any, class, spec = ask(C_ClassTalents.HasUnspentTalentPoints) end
    local n = (number(class) or 0) + (number(spec) or 0)
    return tostring(any and math.max(n, 1) or 0), "0"
end

-- ============================================================ 升級學會的技能
local known, upAt, upTo, learned = nil, -1e9, 0, {}
local now, sentAt, again = "", -1e9, false

local function checkSpells()
    local s = spells()
    if not s then return end
    if known and GetTime() - upAt <= LEARN_WINDOW then
        local names = {}
        for id, name in pairs(s) do
            if not known[id] and name ~= "" then names[#names + 1] = { id, name } end
        end
        table.sort(names, function(a, b) return a[1] < b[1] end)
        for _, n in ipairs(names) do
            local dup = false
            for _, old in ipairs(learned) do dup = dup or old == n[2] end
            if not dup and #learned < LEARNED_MAX then learned[#learned + 1] = n[2] end
        end
    end
    known = s
end

-- 0、6、名字、等級、經驗%、最低耐久%、那件的欄位、背包空格、總格數、灰色物品、沒點的天賦、還沒選專精、
-- 這次登入後升到幾級（沒升過是 0）、學會的技能、較好的裝備（每件四項：名稱、欄位、裝等、身上的裝等）、金錢（銅）
local function build()
    local level = number(ask(UnitLevel, "player"))
    if not level or level <= 0 then return "" end
    local _, _, classID = ask(UnitClass, "player")
    local pct, where = wear()
    local free, total, junk, list = bags(level, classID)
    local points, nospec = talents(level)
    local better = {}
    for i = 1, math.min(#list, BETTER_MAX) do
        local b = list[i]
        for _, v in ipairs({ b.name, SLOT_NAME[b.slot], tostring(b.lv), tostring(b.old) }) do better[#better + 1] = v end
    end
    return table.concat({
        "0", "6", text((ask(UnitName, "player"))), tostring(level), xpPercent(), pct, where, free, total, junk, points, nospec,
        tostring(upTo), table.concat(learned, RS), table.concat(better, RS),
        tostring(number(ask(GetMoney)) or ""),
    }, US)
end
NS.StatusBuild = build

-- 經驗、耐久一直在變，差一點點不用馬上送；重要的變了才算有變
local function key(s)
    local f, i = {}, 0
    for v in (s .. US):gmatch("(.-)" .. US) do
        i = i + 1
        if i == 5 then v = "" end
        if i == 6 and tonumber(v) then v = tostring(math.ceil(tonumber(v) / 10)) end
        if i == 8 and tonumber(v) then v = tonumber(v) > 5 and "+" or v end
        if i == 10 or i == 16 then v = "" end
        f[i] = v
    end
    return table.concat(f, US)
end

local sentKey, waiting = "", false
local function refresh()
    waiting = false
    checkSpells()
    now = build()
end

local function later(sec)
    if waiting or not C_Timer then return end
    waiting = true
    C_Timer.After(sec, function() if not pcall(refresh) then waiting = false end end)
end

-- 任務色塊空著時來問：有該送的就回傳內容
function NS.StatusNext(t)
    if now == "" then return nil end
    if not again and key(now) == sentKey and t - sentAt < AGAIN then return nil end
    again, sentAt, sentKey = false, t, key(now)
    return now
end

-- 送到一半被使用者點的任務插隊，晚點重送
function NS.StatusAgain() again = true end

local ev = CreateFrame("Frame")
for _, name in ipairs({
    "PLAYER_LOGIN", "PLAYER_LEVEL_UP", "SPELLS_CHANGED", "PLAYER_XP_UPDATE", "UPDATE_INVENTORY_DURABILITY", "BAG_UPDATE_DELAYED",
    "PLAYER_EQUIPMENT_CHANGED", "GET_ITEM_INFO_RECEIVED", "TRAIT_CONFIG_UPDATED", "PLAYER_SPECIALIZATION_CHANGED", "PLAYER_REGEN_ENABLED",
}) do
    pcall(ev.RegisterEvent, ev, name)
end
ev:SetScript("OnEvent", function(_, event, level)
    if event == "PLAYER_LEVEL_UP" then
        upAt, learned = GetTime(), {}
        upTo = number(level) or upTo
        -- 新技能會晚一點才進技能書；兩次都看
        C_Timer.After(2, function() pcall(refresh) end)
        C_Timer.After(8, function() pcall(refresh) end)
    elseif InCombatLockdown and InCombatLockdown() then
        return      -- 戰鬥中不翻背包，脫戰後會再來
    else
        later(event == "PLAYER_LOGIN" and 8 or 1.5)
    end
end)
