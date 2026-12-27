"""把遊戲的配方資料整理成「幾級到幾級做什麼、要哪些材料」，給主控台的「練專業」用。

用法：python -I tools/trade_routes.py <放 CSV 的資料夾> <輸出的 trades.json>

CSV 是遊戲資料表（SkillLine、SkillLineAbility、SpellReagents…），自己準備，不在專案裡；
產生的檔案也只放自己的電腦，不要提交。

怎麼算：
- 每個配方有「變黃」「變灰」兩個等級，變黃之前每做一個必升，之後越來越難升，變灰就不會升。
- 遊戲資料沒有寫訓練師幾級才教。照古典與新資料片的規律估：變黃的等級減 25，或減去黃到灰的距離，取小的那個。
  靠圖紙學的，圖紙上寫的等級比較高就用圖紙的。
- 每一級挑材料最省的配方，但換配方要多算一點成本，免得路線太碎；要圖紙、要特殊材料的盡量不用。
數字都是估計。
"""
import collections
import csv
import json
import math
import re
import sys

CRAFT = [171, 164, 333, 202, 773, 755, 165, 197, 185]
GATHER = [182, 186, 393, 356]
# 暗影之境各專業的上限不一樣（鍛造、製皮、珠寶 100 以上要靠傳說裝備的底材，不列）
CAPS = {4: 300, 5: 75, 6: 75, 7: 75, 8: 75, 9: 100, 10: 100, 11: 175, 13: 100, 14: 100, 15: 100}
CAPS_SL = {171: 175, 164: 100, 333: 115, 202: 100, 773: 100, 755: 100, 165: 100, 197: 100, 185: 75, 182: 150, 186: 150, 393: 150, 356: 200}
# 商人就買得到、很便宜的
VENDOR = re.compile(r"線$|瓶$|染料|漂白液|羊皮紙|助熔劑|香料|木柴|^煤$|溶劑$|鹽$")
QUALITY = {0: 1.0, 1: 1.0, 2: 6.0, 3: 30.0, 4: 150.0}
# 只能靠任務鏈拿到、不是拿來練等的
SKIP = re.compile("過往聖物")
# 蓋房子的家具配方要另外解鎖；後兩樣是每週有限量的專業點數
DECOR = re.compile("木材$|^工匠精神$|^工匠之敏銳$")
YELLOW, GREEN = 0.75, 0.32
LOTS = 80                                               # 一個就要這麼多材料的是坐騎之類的收藏品，不是拿來練等的
DAY = 3600 * 1000                                       # 冷卻超過一小時的不拿來練等


def main(src, out):
    csv.field_size_limit(10**9)

    def table(name):
        with open(f"{src}/{name}.csv", encoding="utf-8-sig", newline="") as f:
            yield from csv.DictReader(f)

    lines = {}                                          # 資料片的那一段 → (專業, 第幾個資料片, 名稱)
    skill_name = {}
    for r in table("SkillLine"):
        i, parent = int(r["ID"]), int(r["ParentSkillLineID"])
        if i in CRAFT + GATHER:
            skill_name[i] = r["DisplayName_lang"]
        if parent in CRAFT + GATHER and int(r["ParentTierIndex"]) >= 4:
            lines[i] = (parent, int(r["ParentTierIndex"]), r["DisplayName_lang"])

    cats = {int(r["ID"]): (int(r["ParentTradeSkillCategoryID"]), int(r["SkillLineID"])) for r in table("TradeSkillCategory")}

    def line_of(c):
        for _ in range(9):
            if c not in cats:
                return 0
            if cats[c][1] in lines:
                return cats[c][1]
            c = cats[c][0]
        return 0

    recipes = {}
    for r in table("SkillLineAbility"):
        if int(r["SkillLine"]) not in CRAFT:
            continue
        ln = int(r["SkillupSkillLineID"]) or line_of(int(r["TradeSkillCategoryID"]))
        low, high, ups = int(r["TrivialSkillLineRankLow"]), int(r["TrivialSkillLineRankHigh"]), int(r["NumSkillUps"])
        # 第二、三級的配方要先有前一級；不會升級的只拿來做中間材料
        if ln not in lines or int(r["SupercedesSpell"]):
            continue
        recipes[int(r["Spell"])] = {"line": ln, "low": low, "high": high, "ups": ups, "auto": r["AcquireMethod"] == "1", "min": int(r["MinSkillLineRank"]),
                                    "limited": any(int(r[k]) not in (0, -1) for k in ("ClassMask", "RaceMasks_0", "RaceMasks_1")), "mats": [], "special": high <= 1 or ups <= 0, "slow": False}

    # ---- 材料：固定的，加上可以選品質的插槽
    for r in table("SpellReagents"):
        x = recipes.get(int(r["SpellID"]))
        if x:
            x["mats"] = [[int(r[f"Reagent_{k}"]), int(r[f"ReagentCount_{k}"])] for k in range(8) if int(r[f"Reagent_{k}"]) and int(r[f"ReagentCount_{k}"])]
    slots = {int(r["ID"]): r for r in table("ModifiedCraftingReagentSlot")}
    slot_cats = collections.defaultdict(list)
    for r in table("MCRSlotXMCRCategory"):
        slot_cats[int(r["ModifiedCraftingReagentSlotID"])].append((int(r["_Order"]), int(r["ModifiedCraftingCategoryID"])))
    in_cat = collections.defaultdict(set)
    for r in table("ModifiedCraftingReagentItem"):
        in_cat[int(r["ModifiedCraftingCategoryID"])].add(int(r["ID"]))
    by_reagent = collections.defaultdict(set)
    kind = {}
    for r in table("Item"):
        kind[int(r["ID"])] = int(r["ClassID"])
        if int(r["ModifiedCraftingReagentItemID"]):
            by_reagent[int(r["ModifiedCraftingReagentItemID"])].add(int(r["ID"]))
    for r in table("ModifiedCraftingItem"):
        by_reagent[int(r["ModifiedCraftingReagentItemID"])].add(int(r["ItemID"]))

    def slot_items(slot):
        return sorted({i for _, c in slot_cats[slot] for m in in_cat[c] for i in by_reagent[m]})

    choices = {}                                        # 插槽的第一個候選 → 全部候選
    for r in table("ModifiedCraftingSpellSlot"):
        x, s = recipes.get(int(r["SpellID"])), slots.get(int(r["ModifiedCraftingReagentSlotID"]))
        if not x or not s:
            continue
        n = int(r["ReagentCount"])
        if s["ReagentType"] == "1" and n:
            maybe = slot_items(int(s["ID"]))
            if maybe:
                choices[maybe[0]] = maybe
                x["mats"].append([maybe[0], n])
            else:
                x["special"] = True
        elif "火花" in s["Name_lang"]:
            x["special"] = True

    # ---- 做出來的東西、要不要圖紙
    crafted = {int(r["ID"]): int(r["CraftedItemID"]) for r in table("CraftingData")}
    for r in table("CraftingDataItemQuality"):
        d, i = int(r["CraftingDataID"]), int(r["ItemID"])
        if d in crafted and not crafted[d] and i:
            crafted[d] = i
    learn = collections.defaultdict(set)
    for r in table("SpellEffect"):
        spell, effect = int(r["SpellID"]), int(r["Effect"])
        if effect == 36:
            learn[spell].add(int(r["EffectTriggerSpell"]))
        x = recipes.get(spell)
        if x and effect in (24, 157, 288):
            item = int(r["EffectItemType"]) if effect != 288 else crafted.get(int(r["EffectMiscValue_0"]), 0)
            if item:
                x["makes"] = [item, max(1, round(float(r["EffectBasePointsF"])))]
    spell_of = {int(r["ID"]): int(r["SpellID"]) for r in table("ItemEffect")}
    pattern = collections.defaultdict(set)
    for r in table("ItemXItemEffect"):
        item, spell = int(r["ItemID"]), spell_of.get(int(r["ItemEffectID"]), 0)
        if kind.get(item) == 9:
            for s in {spell} | learn.get(spell, set()):
                if s in recipes:
                    pattern[s].add(item)

    # ---- 每天只能做一次的
    slow = {int(r["ID"]) for r in table("SpellCategory") if int(r["ChargeRecoveryTime"]) > DAY}
    for r in table("SpellCategories"):
        if int(r["SpellID"]) in recipes and int(r["ChargeCategory"]) in slow:
            recipes[int(r["SpellID"])].update(special=True, slow=True)
    for r in table("SpellCooldowns"):
        if int(r["SpellID"]) in recipes and max(int(r["RecoveryTime"]), int(r["CategoryRecoveryTime"])) > DAY:
            recipes[int(r["SpellID"])].update(special=True, slow=True)

    wanted = {i for x in recipes.values() for i, _ in x["mats"]} | {x["makes"][0] for x in recipes.values() if "makes" in x} | {i for v in pattern.values() for i in v} | {i for v in choices.values() for i in v}
    items = {}
    for r in table("ItemSparse"):
        i = int(r["ID"])
        if i in wanted:
            items[i] = {"name": r["Display_lang"], "q": int(r["OverallQualityID"]), "bond": int(r["Bonding"]), "rank": int(r["RequiredSkillRank"]), "level": int(r["ItemLevel"]), "gear": kind.get(i) in (2, 4)}
    # 同一種材料的不同品質算同一種
    first = {}
    for i in sorted(items):
        if items[i]["name"]:
            first.setdefault(items[i]["name"], i)
    same = {i: first[v["name"]] for i, v in items.items() if v["name"]}
    # 有的候選沒有名稱（沒推出的），換成有名稱的那一個
    for i, maybe in choices.items():
        if i not in same:
            same[i] = next((same[m] for m in maybe if m in same), i)
    for x in recipes.values():
        merged = {}
        for i, n in x["mats"]:
            merged[same.get(i, i)] = merged.get(same.get(i, i), 0) + n
        x["mats"] = [[i, n] for i, n in merged.items()]
        if "makes" in x:
            x["makes"][0] = same.get(x["makes"][0], x["makes"][0])
    names = {}
    for r in table("SpellName"):
        if int(r["ID"]) in recipes:
            names[int(r["ID"])] = r["Name_lang"]

    # ---- 能用的配方，和每個材料的成本
    by_line = collections.defaultdict(dict)
    for s, x in recipes.items():
        x["name"] = names.get(s, "")
        if not x["name"] or not x["mats"] or SKIP.search(x["name"]) or any(i not in items or not items[i]["name"] for i, _ in x["mats"]):
            continue
        x["pattern"] = min((items[i]["rank"], i) for i in pattern[s] if i in items) if any(i in items for i in pattern[s]) else None
        x["special"] = x["special"] or any(DECOR.search(items[i]["name"]) or n >= LOTS for i, n in x["mats"])
        spread = x["high"] - x["low"]
        guess = 1 if x["auto"] and x["low"] <= 60 else max(1, x["low"] - min(25, max(spread, 5)))
        x["learn"] = max(guess, x["min"], x["pattern"][0] if x["pattern"] else 1)
        by_line[x["line"]][s] = x

    skills = []
    for p in CRAFT + GATHER:
        parts = []
        for ln, (parent, tier, name) in sorted(lines.items(), key=lambda v: v[1][1]):
            if parent != p:
                continue
            cap = CAPS_SL[p] if tier == 12 else CAPS[tier]
            steps = route(by_line[ln], items, min(cap, max((x["high"] for x in by_line[ln].values() if not x["special"]), default=0)), tier, p) if p in CRAFT else []
            used = {i for st in steps for i, _ in st["mats"]}
            parts.append({"id": ln, "tier": tier, "name": name, "max": cap, "steps": steps, "make": makers(by_line[ln], used, items, p)})
        skills.append({"id": p, "name": skill_name[p], "lines": parts})
    keep = {str(i) for s in skills for x in s["lines"] for st in x["steps"] for i, _ in st["mats"]} | {str(i) for s in skills for x in s["lines"] for m in x["make"] for i, _ in m["mats"]}
    keep |= {str(m["item"]) for s in skills for x in s["lines"] for m in x["make"]}
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"skills": skills, "items": {k: items[int(k)]["name"] for k in sorted(keep, key=int)}}, f, ensure_ascii=False, separators=(",", ":"))
    return skills, items


def chance(x, rank):
    if rank < x["low"]:
        return 1.0
    if rank < (x["low"] + x["high"]) / 2:
        return YELLOW
    return GREEN if rank < x["high"] else 0.0


def swaps(x, skill):
    """小塊皮合成大塊、粉塵換精華、元素互轉：東西本來就能直接拿到，不用自己換"""
    return x["name"].startswith("轉化") or x["name"].startswith("大量") or skill in (165, 333) and len(x["mats"]) == 1


def makers(line, used, items, skill):
    """路線上用得到、同一個專業自己做得出來的材料（布卷、錠…），以及做它要的材料"""
    out, todo, seen = [], list(used), set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        own = [x for x in line.values() if x.get("makes", [0])[0] == i and not x["pattern"] and not swaps(x, skill) and all(m != i for m, _ in x["mats"])]
        if own:
            x = min(own, key=lambda x: (len(x["mats"]), sum(n for _, n in x["mats"])))
            out.append({"item": i, "name": items[i]["name"], "n": x["makes"][1], "learn": x["learn"], "slow": x["slow"], "mats": x["mats"]})
            todo += [m for m, _ in x["mats"]]
    return sorted(out, key=lambda m: m["learn"])


def route(line, items, cap, tier, skill):
    """每一級挑一個配方，總成本最低；回傳合併好的每一段"""
    maker = {}
    for x in line.values():
        if "makes" in x and not x["pattern"] and not swaps(x, skill):
            maker.setdefault(x["makes"][0], x)

    def price(i, depth=0):
        it = items[i]
        x = maker.get(i)
        if x and depth < 4 and all(m != i for m, _ in x["mats"]):
            return sum(n * price(m, depth + 1) for m, n in x["mats"]) / x["makes"][1]
        if VENDOR.search(it["name"]) and it["q"] <= 1:
            return 0.2
        c = QUALITY.get(it["q"], 500.0)
        if tier == 4:
            c *= 1 + it["level"] / 25
        return c * (20 if it["gear"] and it["q"] > 1 else 1) * (60 if it["bond"] == 1 else 200 if it["bond"] == 4 else 1)

    feeds = {i for x in line.values() for i, _ in x["mats"]}
    pool = []
    for s, x in line.items():
        # 打碎水晶會升級，但水晶比粉塵貴得多，不拿來練
        if x["special"] or skill == 333 and "makes" in x and swaps(x, skill) and items[x["mats"][0][0]]["q"] >= 3:
            continue
        c = sum(n * price(i) for i, n in x["mats"])
        # 做出來的東西後面還用得到，等於只花一點工
        if "makes" in x and x["makes"][0] in feeds and not x["pattern"]:
            c *= 0.35
        pool.append((s, x, c * (1.4 if x["limited"] else 1.0)))
    if not pool or cap < 2:
        return []
    mid = sorted(c for *_, c in pool)[len(pool) // 2]
    swap, paper = mid * 5, mid * 60
    best, back = [0.0] * len(pool), []
    for rank in range(1, cap):
        cost = []
        for s, x, c in pool:
            p = chance(x, rank)
            v = (c + mid * 0.15) / (p * x["ups"]) if p else math.inf
            if x["learn"] > rank:
                v += mid * 400 * (x["learn"] - rank)
            cost.append(v)
        enter = min(range(len(pool)), key=lambda k: best[k] + (paper if pool[k][1]["pattern"] else 0))
        new, frm = [], []
        for k in range(len(pool)):
            jump = best[enter] + swap + (paper if pool[k][1]["pattern"] else 0)
            stay = best[k] if rank > 1 else (paper if pool[k][1]["pattern"] else 0)
            new.append(min(stay, jump) + cost[k])
            frm.append(k if stay <= jump else enter)
        # 後面沒有能升級的配方了，路線到這裡為止
        if all(math.isinf(v) for v in new):
            break
        back.append(frm)
        best = new
    k = min(range(len(pool)), key=lambda k: best[k]) if back and not all(math.isinf(v) for v in best) else None
    if k is None:
        return []
    picks = []
    for frm in reversed(back):
        picks.append(k)
        k = frm[k]
    picks.reverse()
    steps = []
    for rank, k in enumerate(picks, 1):
        s, x, _ = pool[k]
        if not steps or steps[-1]["spell"] != s:
            st = {"spell": s, "name": x["name"], "from": rank, "to": rank + 1, "low": x["low"], "high": x["high"], "ups": x["ups"], "learn": x["learn"], "mats": x["mats"]}
            if "makes" in x:
                st["makes"] = x["makes"]
            if x["pattern"]:
                st["paper"] = items[x["pattern"][1]]["name"]
            steps.append(st)
        steps[-1]["to"] = rank + 1
    return steps


if __name__ == "__main__":
    got, all_items = main(sys.argv[1], sys.argv[2])
    if len(sys.argv) > 3:
        for sk in got:
            for part in sk["lines"]:
                if sys.argv[3] not in (part["name"], str(part["tier"]), sk["name"], "all"):
                    continue
                print("==", part["name"], part["max"])
                for st in part["steps"]:
                    n = sum(1 / (chance(st, r) * st["ups"]) for r in range(st["from"], st["to"]))
                    print(f"  {st['from']}-{st['to']} {st['name']} 約 {math.ceil(n)} 個", [(all_items[i]["name"], c) for i, c in st["mats"]], "圖紙" if "paper" in st else "", f"學{st['learn']}" if st["learn"] > st["from"] else "")
                print("   自己做：", [(all_items[m["item"]]["name"], m["n"], m["learn"], "慢" if m["slow"] else "", [(all_items[i]["name"], c) for i, c in m["mats"]]) for m in part["make"]])
