-- ESP32AssistBlocks 身分色塊（v4.3）
-- 在心跳色塊右邊畫一排 56 格小色塊，把「職業、專精、等級、英雄天賦、角色名稱」寫成顏色，
-- 讓 Python 截圖後解碼，用來確認遊戲裡的角色和 Python 選的職業／專精一致。
--
-- 格式（Python identity_guard.py 必須同步）：
--   每格 4x8 實體像素；R、G、B 各取 0/85/170/255 四階 → 每格 6 bits（R 高 2 位、G 中 2 位、B 低 2 位）
--   第 0 格固定 (3,0,3) 洋紅、第 1 格固定 (0,3,3) 青色，作為定位記號
--   第 2 格起：位元組串 [0x45 'E'][版本 1][長度 N][N 個資料位元組][CRC-8]，依序以 MSB 先排成位元流
--   資料：classID(1) specID(2, 大端) level(1) 英雄天賦名稱長度(1) 英雄天賦名稱 UTF-8 + 角色名稱 UTF-8（剩下的位元組）
local _, NS = ...

local CELLS = 56
local CELL_W, CELL_H = 4, 8
local MAX_PAYLOAD = math.floor((CELLS - 2) * 6 / 8) - 4   -- 36
local MAX_HERO_BYTES = 12

local strip, cells = nil, {}
local lastKey = nil
local lastIdentity = nil   -- 供 /eab 分頁顯示目前寫入的內容
local lastLoot = nil
local DEFAULT_X, DEFAULT_Y = 412, 166

local function crc8(bytes)
    local crc = 0
    for i = 1, #bytes do
        crc = bit.bxor(crc, bytes[i])
        for _ = 1, 8 do
            if bit.band(crc, 0x80) ~= 0 then
                crc = bit.band(bit.bxor(bit.lshift(crc, 1), 0x07), 0xFF)
            else
                crc = bit.band(bit.lshift(crc, 1), 0xFF)
            end
        end
    end
    return crc
end
NS.IdentityCrc8 = crc8

-- 在 UTF-8 字元邊界截斷到 maxBytes 以內
local function utf8Truncate(s, maxBytes)
    s = s or ""
    if #s <= maxBytes then return s end
    local cut = maxBytes
    while cut > 0 do
        local b = s:byte(cut + 1)
        if not b or bit.band(b, 0xC0) ~= 0x80 then break end
        cut = cut - 1
    end
    return s:sub(1, cut)
end
NS.IdentityUtf8Truncate = utf8Truncate

local function readIdentity()
    local classID = 0
    if UnitClass then
        local ok, _, _, cid = pcall(UnitClass, "player")
        if ok and type(cid) == "number" then classID = cid end
    end
    local specID = 0
    if GetSpecialization and GetSpecializationInfo then
        local ok, idx = pcall(GetSpecialization)
        if ok and idx then
            local ok2, sid = pcall(GetSpecializationInfo, idx)
            if ok2 and type(sid) == "number" then specID = sid end
        end
    end
    local level = 0
    if UnitLevel then
        local ok, lv = pcall(UnitLevel, "player")
        if ok and type(lv) == "number" then level = lv end
    end
    local hero = ""
    if C_ClassTalents and C_ClassTalents.GetActiveHeroTalentSpec and C_Traits and C_Traits.GetSubTreeInfo then
        local ok, subTreeID = pcall(C_ClassTalents.GetActiveHeroTalentSpec)
        if ok and subTreeID then
            local cfgID = C_ClassTalents.GetActiveConfigID and C_ClassTalents.GetActiveConfigID()
            if cfgID then
                local ok2, info = pcall(C_Traits.GetSubTreeInfo, cfgID, subTreeID)
                if ok2 and type(info) == "table" and type(info.name) == "string" then hero = info.name end
            end
        end
    end
    local name = ""
    if UnitName then
        local ok, n = pcall(UnitName, "player")
        if ok and type(n) == "string" then name = n end
    end
    return classID, specID, level, hero, name
end

-- 回傳 CELLS 個 {r,g,b}（0~3 階）
local function buildCells(classID, specID, level, hero, name)
    hero = utf8Truncate(hero, MAX_HERO_BYTES)
    name = utf8Truncate(name, MAX_PAYLOAD - 5 - #hero)
    local payload = {
        bit.band(classID, 0xFF),
        bit.band(bit.rshift(specID, 8), 0xFF), bit.band(specID, 0xFF),
        math.max(0, math.min(255, level)),
        #hero,
    }
    for i = 1, #hero do payload[#payload + 1] = hero:byte(i) end
    for i = 1, #name do payload[#payload + 1] = name:byte(i) end

    return NS.StripFrameToCells(0x45, payload)
end
NS.IdentityBuildCells = buildCells

-- 共用：[magic][版本 1][長度][資料][CRC-8] → 56 格顏色（身分 'E'、拾取 'L' 共用同一種格式）
function NS.StripFrameToCells(magic, payload)
    local bytes = { magic, 1, #payload }
    for i = 1, #payload do bytes[#bytes + 1] = payload[i] end
    bytes[#bytes + 1] = crc8(bytes)

    local out = { { 3, 0, 3 }, { 0, 3, 3 } }
    local acc, nbits = 0, 0
    local bi = 1
    for c = 3, CELLS do
        while nbits < 6 do
            local b = bytes[bi] or 0
            bi = bi + 1
            acc = bit.bor(bit.lshift(acc, 8), b)
            nbits = nbits + 8
        end
        local v = bit.band(bit.rshift(acc, nbits - 6), 0x3F)
        nbits = nbits - 6
        acc = bit.band(acc, bit.lshift(1, nbits) - 1)
        out[c] = { bit.rshift(v, 4), bit.band(bit.rshift(v, 2), 3), bit.band(v, 3) }
    end
    return out
end

local function identityCfg()
    local db = ESP32AssistBlocksDB
    if type(db) ~= "table" then return { enabled = true, x = DEFAULT_X, y = DEFAULT_Y } end
    if type(db.identityStrip) ~= "table" then db.identityStrip = {} end
    local c = db.identityStrip
    if c.enabled == nil then c.enabled = true end
    c.x = tonumber(c.x) or DEFAULT_X
    c.y = tonumber(c.y) or DEFAULT_Y
    return c
end

NS.IdentityStripCfg = identityCfg

local function ensureStrip()
    if strip or not NS.PhysToUi then return strip end
    strip = CreateFrame("Frame", "EAB_IdentityStrip", UIParent)
    strip:SetFrameStrata("TOOLTIP")
    strip:SetClampedToScreen(true)
    strip:EnableMouse(false)
    for i = 1, CELLS do
        local t = strip:CreateTexture(nil, "OVERLAY")
        cells[i] = t
    end
    return strip
end

local function layout()
    if not strip then return end
    local cfg = identityCfg()
    local physToUi = NS.PhysToUi
    local w, h = physToUi(CELLS * CELL_W, CELL_H)
    local ux, uy = physToUi(cfg.x, cfg.y - CELL_H / 2)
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

function NS.RefreshIdentityStrip(force)
    if not ensureStrip() then return end
    local cfg = identityCfg()
    if not cfg.enabled then strip:Hide(); return end
    local classID, specID, level, hero, name = readIdentity()
    lastIdentity = { classID = classID, specID = specID, level = level, hero = hero, name = name }
    local key = table.concat({ classID, specID, level, hero, name }, "|")
    if force or key ~= lastKey then
        lastKey = key
        layout()
        local data = buildCells(classID, specID, level, hero, name)
        for i = 1, CELLS do
            local c = data[i]
            cells[i]:SetColorTexture(c[1] / 3, c[2] / 3, c[3] / 3, 1)
        end
    end
    strip:Show()
end

local ev = CreateFrame("Frame")
ev:RegisterEvent("PLAYER_LOGIN")
ev:RegisterEvent("PLAYER_ENTERING_WORLD")
ev:RegisterEvent("PLAYER_SPECIALIZATION_CHANGED")
ev:RegisterEvent("ACTIVE_TALENT_GROUP_CHANGED")
ev:RegisterEvent("PLAYER_LEVEL_UP")
ev:RegisterEvent("UI_SCALE_CHANGED")
ev:RegisterEvent("DISPLAY_SIZE_CHANGED")
pcall(ev.RegisterEvent, ev, "TRAIT_CONFIG_UPDATED")
ev:SetScript("OnEvent", function(_, event)
    local force = (event == "UI_SCALE_CHANGED" or event == "DISPLAY_SIZE_CHANGED" or event == "PLAYER_ENTERING_WORLD")
    if C_Timer and C_Timer.After then
        C_Timer.After(0.5, function() NS.RefreshIdentityStrip(force) end)
    else
        NS.RefreshIdentityStrip(force)
    end
end)
-- 保底：每 5 秒檢查一次（英雄天賦切換等事件漏接時）
if C_Timer and C_Timer.NewTicker then
    C_Timer.NewTicker(5, function() NS.RefreshIdentityStrip(false) end)
end

-- ============================================================ 拾取色塊（釣魚即時顯示）
-- 在身分色塊正下方（y + 10）再畫一排 56 格，內容是「最近一次自己拾取的物品」：
--   資料：序號(1) 品質(1) 數量(2) 物品ID(3) 物品名稱 UTF-8（最多 29 bytes）
-- 序號每拾取一次 +1，Python 看到序號改變就知道有新物品。聊天紀錄檔不是即時寫入，所以改用色塊。
local lootStrip, lootCells, lootSeq = nil, {}, 0
local LOOT_MAX_NAME = MAX_PAYLOAD - 7

local function lootLayout()
    local cfg = identityCfg()
    local physToUi = NS.PhysToUi
    local w, h = physToUi(CELLS * CELL_W, CELL_H)
    local ux, uy = physToUi(cfg.x, cfg.y + 10 - CELL_H / 2)
    lootStrip:SetSize(w, h)
    lootStrip:ClearAllPoints()
    lootStrip:SetPoint("TOPLEFT", UIParent, "TOPLEFT", ux, -uy)
    for i = 1, CELLS do
        local cx = physToUi((i - 1) * CELL_W, 0)
        local cw, ch = physToUi(CELL_W, CELL_H)
        lootCells[i]:ClearAllPoints()
        lootCells[i]:SetPoint("TOPLEFT", lootStrip, "TOPLEFT", cx, 0)
        lootCells[i]:SetSize(cw, ch)
    end
end

function NS.LootBuildCells(seq, quality, qty, itemID, name)
    name = utf8Truncate(name or "", LOOT_MAX_NAME)
    qty = math.max(0, math.min(65535, qty or 1))
    itemID = math.max(0, math.min(0xFFFFFF, itemID or 0))
    local payload = {
        bit.band(seq, 0xFF), bit.band(quality or 1, 0xFF),
        bit.band(bit.rshift(qty, 8), 0xFF), bit.band(qty, 0xFF),
        bit.band(bit.rshift(itemID, 16), 0xFF), bit.band(bit.rshift(itemID, 8), 0xFF), bit.band(itemID, 0xFF),
    }
    for i = 1, #name do payload[#payload + 1] = name:byte(i) end
    return NS.StripFrameToCells(0x4C, payload)
end

local function showLoot(quality, qty, itemID, name)
    if not NS.PhysToUi then return end
    local cfg = identityCfg()
    if not cfg.enabled then return end
    if not lootStrip then
        lootStrip = CreateFrame("Frame", "EAB_LootStrip", UIParent)
        lootStrip:SetFrameStrata("TOOLTIP")
        lootStrip:EnableMouse(false)
        for i = 1, CELLS do lootCells[i] = lootStrip:CreateTexture(nil, "OVERLAY") end
    end
    lootSeq = (lootSeq + 1) % 256
    lastLoot = { seq = lootSeq, quality = quality, qty = qty, itemID = itemID, name = name }
    lootLayout()
    local data = NS.LootBuildCells(lootSeq, quality, qty, itemID, name)
    for i = 1, CELLS do
        local c = data[i]
        lootCells[i]:SetColorTexture(c[1] / 3, c[2] / 3, c[3] / 3, 1)
    end
    lootStrip:Show()
end

local QUALITY_BY_HEX = { ["9d9d9d"] = 0, ["ffffff"] = 1, ["1eff00"] = 2, ["0070dd"] = 3, ["a335ee"] = 4, ["ff8000"] = 5 }

-- 從拾取訊息解析（只處理自己的拾取）；回傳 itemID, 名稱, 數量, 品質
function NS.ParseLootMessage(msg)
    if type(msg) ~= "string" then return nil end
    local itemID = tonumber(msg:match("|Hitem:(%d+)"))
    local name = msg:match("|h%[(.-)%]|h")
    if not itemID or not name then return nil end
    local qty = tonumber(msg:match("|h|r%s*[xX]%s*(%d+)")) or tonumber(msg:match("|h|r%s*95i%s*(%d+)")) or 1
    local quality = tonumber(msg:match("|cnIQ(%d)"))
    if not quality then
        local hex = msg:match("|c%x%x(%x%x%x%x%x%x)")
        quality = hex and QUALITY_BY_HEX[hex:lower()] or nil
    end
    if not quality and C_Item and C_Item.GetItemQualityByID then
        local ok, q = pcall(C_Item.GetItemQualityByID, itemID)
        if ok and type(q) == "number" then quality = q end
    end
    return itemID, name, qty, quality or 1
end

local lootEv = CreateFrame("Frame")
lootEv:RegisterEvent("CHAT_MSG_LOOT")
lootEv:SetScript("OnEvent", function(_, _, msg, ...)
    if issecretvalue and issecretvalue(msg) then return end
    local guid = select(11, ...)
    if guid and UnitGUID and not (issecretvalue and issecretvalue(guid)) then
        local ok, me = pcall(UnitGUID, "player")
        if ok and me and guid ~= me then return end
    end
    local ok, itemID, name, qty, quality = pcall(NS.ParseLootMessage, msg)
    if ok and itemID then showLoot(quality, qty, itemID, name) end
end)


-- ============================================================ 滑鼠拖曳移動
-- 色塊只有 8 像素高不好抓，解鎖時在兩排色塊外面加一個半透明框，拖框就是拖色塊。
local HANDLE_PAD = 6
local dragHandle = nil
local onDragMoved = nil   -- 拖完後通知 /eab 分頁更新輸入框

local function placeHandle()
    if not dragHandle then return end
    local cfg = identityCfg()
    local physToUi = NS.PhysToUi
    local left = cfg.x - HANDLE_PAD
    local top = cfg.y - CELL_H / 2 - HANDLE_PAD
    local w, h = physToUi(CELLS * CELL_W + HANDLE_PAD * 2, 40 + CELL_H + HANDLE_PAD * 2)
    local ux, uy = physToUi(left, top)
    dragHandle:SetSize(w, h)
    dragHandle:ClearAllPoints()
    dragHandle:SetPoint("TOPLEFT", UIParent, "TOPLEFT", ux, -uy)
end

local function ensureLootStripVisible()
    if not lootStrip then
        lootStrip = CreateFrame("Frame", "EAB_LootStrip", UIParent)
        lootStrip:SetFrameStrata("TOOLTIP")
        lootStrip:EnableMouse(false)
        for i = 1, CELLS do
            lootCells[i] = lootStrip:CreateTexture(nil, "OVERLAY")
            lootCells[i]:SetColorTexture(0.25, 0.25, 0.25, 1)   -- 還沒拾取過：灰色佔位，只為了看得到位置
        end
    end
    lootLayout()
    lootStrip:Show()
end

-- 兩排色塊（含上下各 2 像素緩衝）是否壓到其他色塊；回傳第一個重疊的名稱
function NS.IdentityStripOverlaps()
    if not NS.ListOccupiedRects then return nil end
    local cfg = identityCfg()
    local ax, ay = cfg.x - 2, cfg.y - CELL_H / 2 - 2
    local aw, ah = CELLS * CELL_W + 4, 40 + CELL_H + 4   -- 身分、拾取、傷害結算、遊戲警示、任務攻略五排
    for _, r in ipairs(NS.ListOccupiedRects()) do
        if ax < r.x + r.w and r.x < ax + aw and ay < r.y + r.h and r.y < ay + ah then
            return r.name
        end
    end
    return nil
end

-- 身分色塊和跟著它的每一排照現在的畫面比例重排
function NS.RelayoutStrips()
    NS.RefreshIdentityStrip(true)
    if lootStrip then lootLayout() end
    for _, name in ipairs({ "DamageStripLayout", "AlertStripLayout", "QuestStripLayout", "CastStripLayout" }) do
        if NS[name] then NS[name]() end
    end
    placeHandle()
end

function NS.SetIdentityStripPos(x, y)
    local cfg = identityCfg()
    cfg.x = math.max(0, math.min(3840, math.floor(x + 0.5)))
    cfg.y = math.max(0, math.min(2160, math.floor(y + 0.5)))
    NS.RelayoutStrips()
end

function NS.SetIdentityStripUnlocked(unlocked)
    if unlocked then
        if not NS.PhysToUi or not NS.UiToPhys then return false end
        NS.RefreshIdentityStrip(true)
        ensureLootStripVisible()
        if not dragHandle then
            dragHandle = CreateFrame("Frame", "EAB_IdentityDragHandle", UIParent)
            dragHandle:SetFrameStrata("TOOLTIP")
            dragHandle:SetFrameLevel(50)
            dragHandle:SetMovable(true)
            dragHandle:SetClampedToScreen(true)
            dragHandle:EnableMouse(true)
            dragHandle:RegisterForDrag("LeftButton")
            local bg = dragHandle:CreateTexture(nil, "BACKGROUND")
            bg:SetAllPoints(dragHandle)
            bg:SetColorTexture(0.22, 0.74, 0.97, 0.25)
            local border = dragHandle:CreateTexture(nil, "BORDER")
            border:SetPoint("TOPLEFT", -1, 1)
            border:SetPoint("BOTTOMRIGHT", 1, -1)
            border:SetColorTexture(0.22, 0.74, 0.97, 0.9)
            border:SetDrawLayer("BACKGROUND", -1)
            local tip = dragHandle:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
            tip:SetPoint("BOTTOMLEFT", dragHandle, "TOPLEFT", 0, 2)
            tip:SetText("|cff38bdf8拖曳移動身分／拾取色塊|r（完成後到 /eab 按「鎖定位置」）")
            dragHandle:SetScript("OnDragStart", function(self) self:StartMoving() end)
            dragHandle:SetScript("OnDragStop", function(self)
                self:StopMovingOrSizing()
                local left, top = self:GetLeft(), self:GetTop()
                if not left or not top then return end
                local px, py = NS.UiToPhys(left, UIParent:GetHeight() - top)
                NS.SetIdentityStripPos(px + HANDLE_PAD, py + HANDLE_PAD + CELL_H / 2)
                if onDragMoved then onDragMoved() end
                print(string.format("|cff38bdf8ESP32AssistBlocks:|r 身分／拾取色塊移到 (%d, %d)，鎖定後請 /reload 讓 Python 讀到新位置。",
                    identityCfg().x, identityCfg().y))
                local hit = NS.IdentityStripOverlaps()
                if hit then
                    print("|cffff5555ESP32AssistBlocks：身分／拾取色塊蓋到「" .. hit .. "」，兩邊都會讀錯！請再拖開一點。|r")
                end
            end)
        end
        placeHandle()
        dragHandle:Show()
    elseif dragHandle then
        dragHandle:Hide()
    end
    return true
end

-- ============================================================ /eab 第 5 分頁：身分／拾取色塊
local QUALITY_NAMES = { [0] = "粗糙", [1] = "普通", [2] = "優秀", [3] = "精良", [4] = "史詩", [5] = "傳說" }

function NS.BuildIdentityPanel(parent)
    local panel = CreateFrame("Frame", nil, parent)
    panel:SetPoint("TOPLEFT", parent, "TOPLEFT", 0, -56)
    panel:SetPoint("BOTTOMRIGHT", parent, "BOTTOMRIGHT", 0, 0)
    panel:Hide()

    -- 每一行都接在上一行下面，字型放大或換行時不會互相重疊
    local function line(anchor, text, font, gap, width)
        local fs = panel:CreateFontString(nil, "OVERLAY", font or "GameFontHighlightSmall")
        if anchor then
            fs:SetPoint("TOPLEFT", anchor, "BOTTOMLEFT", 0, -(gap or 6))
        else
            fs:SetPoint("TOPLEFT", panel, "TOPLEFT", 20, -8)
        end
        fs:SetWidth(width or 680)
        fs:SetJustifyH("LEFT")
        fs:SetText(text or "")
        return fs
    end

    local title = line(nil, "身分／拾取色塊（給 Python 讀取用）", "GameFontNormal")
    local desc = line(title, "上排「身分色塊」：職業、專精、英雄天賦、角色名稱 → Python 確認沒選錯職業，不符自動暫停送鍵。\n"
        .. "下排「拾取色塊」：拾取瞬間寫入物品名稱、數量、品質 → ESP32 釣魚畫面即時顯示。", "GameFontDisableSmall")

    local enableCb = CreateFrame("CheckButton", nil, panel, "UICheckButtonTemplate")
    enableCb:SetPoint("TOPLEFT", desc, "BOTTOMLEFT", -4, -8)
    local cbText = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    cbText:SetPoint("LEFT", enableCb, "RIGHT", 2, 0)
    cbText:SetText("顯示身分／拾取色塊")
    local cbWarn = line(enableCb, "關閉後 Python 職業比對與即時拾取都會失效。", "GameFontDisableSmall", 2)
    cbWarn:SetPoint("TOPLEFT", enableCb, "BOTTOMLEFT", 4, -2)

    local xLabel = line(cbWarn, "起點 X：", "GameFontHighlightSmall", 14, 60)
    local xBox = CreateFrame("EditBox", nil, panel, "InputBoxTemplate")
    xBox:SetSize(70, 20)
    xBox:SetPoint("LEFT", xLabel, "RIGHT", 6, 0)
    xBox:SetAutoFocus(false)
    xBox:SetNumeric(true)
    local yLabel = panel:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    yLabel:SetPoint("LEFT", xBox, "RIGHT", 24, 0)
    yLabel:SetText("Y：")
    local yBox = CreateFrame("EditBox", nil, panel, "InputBoxTemplate")
    yBox:SetSize(70, 20)
    yBox:SetPoint("LEFT", yLabel, "RIGHT", 6, 0)
    yBox:SetAutoFocus(false)
    yBox:SetNumeric(true)
    local xyHint = line(xLabel, "可直接輸入座標，或按「解鎖拖曳」用滑鼠拖。X＝第一格左緣，Y＝上排中線（下排在 Y+10），預設 412、166。", "GameFontDisableSmall", 10)

    local curTitle = line(xyHint, "目前寫入的內容：", "GameFontNormalSmall", 16)
    local idText = line(curTitle, "", "GameFontHighlightSmall", 6)
    local lootText = line(idText, "", "GameFontHighlightSmall", 4)
    local warnText = line(lootText, "", "GameFontHighlightSmall", 4)

    line(warnText, "改位置後請 /reload 一次：自動釣魚會自動換新座標；戰鬥監控請「停止監控 → 再開始」。\n"
        .. "Python 端單獨測試：在 python 資料夾執行 python identity_guard.py。", "GameFontDisableSmall", 16)

    local function refresh()
        local cfg = identityCfg()
        enableCb:SetChecked(cfg.enabled and true or false)
        xBox:SetText(tostring(cfg.x))
        yBox:SetText(tostring(cfg.y))
        local i = lastIdentity
        if i then
            idText:SetText(string.format("身分：%s  職業ID %d／專精ID %d／等級 %d／英雄天賦：%s",
                i.name ~= "" and i.name or "?", i.classID or 0, i.specID or 0, i.level or 0,
                (i.hero and i.hero ~= "") and i.hero or "無"))
        else
            idText:SetText("身分：尚未寫入")
        end
        local hit = NS.IdentityStripOverlaps and NS.IdentityStripOverlaps()
        if hit then
            warnText:SetText("|cffff5555⚠ 色塊壓到「" .. hit .. "」，兩邊都會讀錯，請拖到空白處或按「還原預設位置」。|r")
        else
            warnText:SetText("|cff34d399位置檢查：沒有壓到其他色塊。|r")
        end
        local l = lastLoot
        if l then
            lootText:SetText(string.format("拾取：%s ×%d（%s，物品ID %d，序號 %d）",
                l.name or "?", l.qty or 1, QUALITY_NAMES[l.quality or 1] or "?", l.itemID or 0, l.seq or 0))
        else
            lootText:SetText("拾取：這次登入還沒有拾取紀錄")
        end
    end

    enableCb:SetScript("OnClick", function(self)
        identityCfg().enabled = self:GetChecked() and true or false
        NS.RefreshIdentityStrip(true)
        if lootStrip then
            if identityCfg().enabled then lootLayout(); lootStrip:Show() else lootStrip:Hide() end
        end
        refresh()
    end)

    local function applyXY(x, y)
        NS.SetIdentityStripPos(x, y)
        refresh()
    end
    onDragMoved = refresh

    local unlocked = false
    local dragBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    dragBtn:SetSize(130, 22)
    dragBtn:SetPoint("LEFT", yBox, "RIGHT", 24, 0)
    dragBtn:SetText("解鎖拖曳")
    local function setUnlocked(v)
        unlocked = v and NS.SetIdentityStripUnlocked(true) or false
        if not unlocked then NS.SetIdentityStripUnlocked(false) end
        dragBtn:SetText(unlocked and "鎖定位置" or "解鎖拖曳")
    end
    dragBtn:SetScript("OnClick", function()
        setUnlocked(not unlocked)
        if not unlocked then
            print("|cff38bdf8ESP32AssistBlocks:|r 身分／拾取色塊位置已鎖定並儲存，請 /reload 讓 Python 讀到新位置。")
        end
    end)

    local saveBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    saveBtn:SetSize(140, 26)
    saveBtn:SetPoint("BOTTOMLEFT", panel, "BOTTOMLEFT", 20, 16)
    saveBtn:SetText("套用並儲存")
    saveBtn:SetScript("OnClick", function()
        applyXY(tonumber(xBox:GetText()) or DEFAULT_X, tonumber(yBox:GetText()) or DEFAULT_Y)
        print("|cff38bdf8ESP32AssistBlocks:|r 身分／拾取色塊位置已儲存，請 /reload 讓 Python 讀到新座標。")
    end)

    local resetBtn = CreateFrame("Button", nil, panel, "GameMenuButtonTemplate")
    resetBtn:SetSize(175, 26)
    resetBtn:SetPoint("LEFT", saveBtn, "RIGHT", 12, 0)
    resetBtn:SetText("還原預設位置")
    resetBtn:SetScript("OnClick", function()
        applyXY(DEFAULT_X, DEFAULT_Y)
        print(string.format("|cff38bdf8ESP32AssistBlocks:|r 身分／拾取色塊已還原到 (%d, %d)。", DEFAULT_X, DEFAULT_Y))
    end)

    panel:SetScript("OnShow", function()
        NS.RefreshIdentityStrip(false)
        refresh()
    end)
    -- 關掉 /eab 或切到別的分頁時自動鎖定，避免拖曳框一直留在畫面上
    panel:SetScript("OnHide", function()
        if unlocked then setUnlocked(false) end
    end)
    local acc = 0
    panel:SetScript("OnUpdate", function(_, elapsed)
        acc = acc + elapsed
        if acc >= 1 then acc = 0; refresh() end
    end)
    return panel
end

-- ============================================================ 傷害結算色塊（技能計算用，脫戰後）
-- 遊戲內建傷害統計 C_DamageMeter 戰鬥中是秘密值；脫戰約 1 秒後讀「本場」結算，畫在身分色塊下方第 3 排（y + 20）。
--   資料：序號(1) 頁碼(1：高 4 位第幾頁、低 4 位共幾頁) 旗標(1：bit0 讀得到) 總傷害(5) 戰鬥時間 0.1 秒(2)
--         ＋ 最多 3 個技能：技能ID(3) 傷害(5)
-- 技能依傷害排序，最多 4 頁 12 個，每 0.4 秒換一頁輪播到下一場戰鬥開始。讀不到（秘密值）時旗標為 0，Python 改用戰鬥紀錄檔。
local dmgStrip, dmgCells, dmgSeq, dmgPages, dmgPage, dmgTicker = nil, {}, 0, nil, 1, nil
local DMG_PER_PAGE, DMG_MAX_PAGES = 3, 4

local function bytesOf(v, n)
    local out = {}
    v = math.max(0, math.floor(tonumber(v) or 0))
    for i = n - 1, 0, -1 do
        out[#out + 1] = math.floor(v / (256 ^ i)) % 256
    end
    return out
end

function NS.DamageBuildCells(seq, page, pages, readable, total, duration, spells)
    local payload = { seq % 256, (page - 1) * 16 + pages, readable and 1 or 0 }
    for _, b in ipairs(bytesOf(total, 5)) do payload[#payload + 1] = b end
    for _, b in ipairs(bytesOf(math.min(65535, (duration or 0) * 10), 2)) do payload[#payload + 1] = b end
    for i = (page - 1) * DMG_PER_PAGE + 1, math.min(#spells, page * DMG_PER_PAGE) do
        for _, b in ipairs(bytesOf(spells[i].id, 3)) do payload[#payload + 1] = b end
        for _, b in ipairs(bytesOf(spells[i].amount, 5)) do payload[#payload + 1] = b end
    end
    return NS.StripFrameToCells(0x44, payload)
end

-- 讀本場結算：回傳 readable, total, duration, spells（依傷害排序）
function NS.ReadDamageSummary()
    if not (C_DamageMeter and C_DamageMeter.GetCombatSessionSourceFromType and Enum
            and Enum.DamageMeterSessionType and Enum.DamageMeterType) then
        return false, 0, 0, {}
    end
    local isSecret = NS.IsSecret or function() return false end
    local guid = UnitGUID and UnitGUID("player")
    local ok, src = pcall(C_DamageMeter.GetCombatSessionSourceFromType,
        Enum.DamageMeterSessionType.Current, Enum.DamageMeterType.DamageDone, guid)
    if not ok or src == nil or isSecret(src) then return false, 0, 0, {} end
    local total = src.totalAmount
    if total == nil or isSecret(total) then return false, 0, 0, {} end
    local duration = 0
    if C_DamageMeter.GetSessionDurationSeconds then
        local okD, d = pcall(C_DamageMeter.GetSessionDurationSeconds, Enum.DamageMeterSessionType.Current)
        if okD and type(d) == "number" and not isSecret(d) then duration = d end
    end
    local spells = {}
    if type(src.combatSpells) == "table" and not isSecret(src.combatSpells) then
        for _, sp in ipairs(src.combatSpells) do
            if type(sp) == "table" and not isSecret(sp.spellID) and not isSecret(sp.totalAmount)
                and type(sp.spellID) == "number" and type(sp.totalAmount) == "number" then
                spells[#spells + 1] = { id = sp.spellID, amount = sp.totalAmount }
            end
        end
    end
    table.sort(spells, function(a, b) return a.amount > b.amount end)
    while #spells > DMG_PER_PAGE * DMG_MAX_PAGES do table.remove(spells) end
    return true, tonumber(total) or 0, duration, spells
end

local function dmgLayout()
    local cfg = identityCfg()
    local physToUi = NS.PhysToUi
    local w, h = physToUi(CELLS * CELL_W, CELL_H)
    local ux, uy = physToUi(cfg.x, cfg.y + 20 - CELL_H / 2)
    dmgStrip:SetSize(w, h)
    dmgStrip:ClearAllPoints()
    dmgStrip:SetPoint("TOPLEFT", UIParent, "TOPLEFT", ux, -uy)
    for i = 1, CELLS do
        local cx = physToUi((i - 1) * CELL_W, 0)
        local cw, ch = physToUi(CELL_W, CELL_H)
        dmgCells[i]:ClearAllPoints()
        dmgCells[i]:SetPoint("TOPLEFT", dmgStrip, "TOPLEFT", cx, 0)
        dmgCells[i]:SetSize(cw, ch)
    end
end
NS.DamageStripLayout = function() if dmgStrip then dmgLayout() end end

local function drawDamagePage()
    if not dmgStrip or not dmgPages then return end
    local p = dmgPages
    local data = NS.DamageBuildCells(p.seq, dmgPage, p.pages, p.readable, p.total, p.duration, p.spells)
    for i = 1, CELLS do
        local c = data[i]
        dmgCells[i]:SetColorTexture(c[1] / 3, c[2] / 3, c[3] / 3, 1)
    end
    dmgPage = (dmgPage % p.pages) + 1
end

function NS.ShowDamageSummary()
    if not NS.PhysToUi then return end
    local cfg = identityCfg()
    if not cfg.enabled then return end
    local readable, total, duration, spells = NS.ReadDamageSummary()
    if not dmgStrip then
        dmgStrip = CreateFrame("Frame", "EAB_DamageStrip", UIParent)
        dmgStrip:SetFrameStrata("TOOLTIP")
        dmgStrip:EnableMouse(false)
        for i = 1, CELLS do dmgCells[i] = dmgStrip:CreateTexture(nil, "OVERLAY") end
    end
    dmgSeq = (dmgSeq + 1) % 256
    local pages = math.max(1, math.min(DMG_MAX_PAGES, math.ceil(#spells / DMG_PER_PAGE)))
    dmgPages = { seq = dmgSeq, pages = pages, readable = readable, total = total, duration = duration, spells = spells }
    dmgPage = 1
    dmgLayout()
    drawDamagePage()
    dmgStrip:Show()
    if dmgTicker then dmgTicker:Cancel() end
    if C_Timer and C_Timer.NewTicker and pages > 1 then
        dmgTicker = C_Timer.NewTicker(0.4, drawDamagePage)
    end
end

local dmgEv = CreateFrame("Frame")
dmgEv:RegisterEvent("PLAYER_REGEN_ENABLED")
dmgEv:RegisterEvent("PLAYER_REGEN_DISABLED")
dmgEv:SetScript("OnEvent", function(_, event)
    if event == "PLAYER_REGEN_DISABLED" then
        if dmgTicker then dmgTicker:Cancel(); dmgTicker = nil end
        return
    end
    -- 脫戰後等 1.2 秒讓本場結算完成再讀
    if C_Timer and C_Timer.After then
        C_Timer.After(1.2, NS.ShowDamageSummary)
    else
        NS.ShowDamageSummary()
    end
end)
