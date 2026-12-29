"""把任務順序整理成「這個種族、職業從幾級到幾級照什麼順序解哪些任務」，給主控台與手機的「升級路線」用。

用法：python -I tools/quest_routes.py <任務資料夾> <輸出的 quest_routes.json>

任務資料夾要自己準備（WoW-Pro 的指南、BtWQuests、整理好的 sqlite），不在專案裡；
產生的檔案也只放自己的電腦，不要提交。

每個任務分三種：
- 一定要接（2）：地區主線、開新功能或新種族，以及做到這些之前必須先做完的。
- 照順序接（1）：指南排在升級路上的。
- 建議不接（0）：指南自己標成次要的、只是帶路的、孤立沒有後續的，而且後面沒有主線靠它。
這是用資料推的，不是官方說法。
"""
import collections
import glob
import json
import os
import re
import sqlite3
import sys

MUST, GO, SKIP = 2, 1, 0
CLASSES = {"warrior": "Warrior", "paladin": "Paladin", "hunter": "Hunter", "rogue": "Rogue", "priest": "Priest", "death_knight": "DeathKnight",
           "shaman": "Shaman", "mage": "Mage", "warlock": "Warlock", "monk": "Monk", "druid": "Druid", "demon_hunter": "DemonHunter", "evoker": "Evoker"}
# 編號、中文、陣營（A 聯盟 H 部落 N 都可以）、指南裡的寫法、新手區
RACES = [
    ("human", "人類", "A", "Human", ["INTRO_Human"]),
    ("dwarf", "矮人", "A", "Dwarf", ["INTRO_Dwarf", "INTRO_Dwarf_Gnome_Part2"]),
    ("night_elf", "夜精靈", "A", "NightElf", ["INTRO_Night_Elf"]),
    ("gnome", "地精", "A", "Gnome", ["INTRO_Gnome", "INTRO_Dwarf_Gnome_Part2"]),
    ("draenei", "德萊尼", "A", "Draenei", ["INTRO_Draenei"]),
    ("worgen", "狼人", "A", "Worgen", ["INTRO_Worgen"]),
    ("void_elf", "虛無精靈", "A", "VoidElf", ["INTRO_VoidElf"]),
    ("lightforged", "光鑄德萊尼", "A", "LightforgedDraenei", ["INTRO_Lightforged_Draenei"]),
    ("dark_iron", "黑鐵矮人", "A", "DarkIronDwarf", ["INTRO_Dark_Iron_Dwarf"]),
    ("kul_tiran", "庫爾提拉斯人", "A", "KulTiran", ["INTRO_Kul_Tiran"]),
    ("mechagnome", "機械地精", "A", "Mechagnome", ["INTRO_Mechagnome"]),
    ("orc", "獸人", "H", "Orc", ["INTRO_Orc", "INTRO_Orc_Troll_Part2"]),
    ("undead", "不死族", "H", "Scourge", ["INTRO_Forsaken"]),
    ("tauren", "牛頭人", "H", "Tauren", ["INTRO_Tauren"]),
    ("troll", "食人妖", "H", "Troll", ["INTRO_Troll", "INTRO_Orc_Troll_Part2"]),
    ("blood_elf", "血精靈", "H", "BloodElf", ["INTRO_Blood_Elf"]),
    ("goblin", "哥布林", "H", "Goblin", ["INTRO_Goblin"]),
    ("nightborne", "夜裔精靈", "H", "Nightborne", ["INTRO_Nightborne"]),
    ("highmountain", "高嶺牛頭人", "H", "HighmountainTauren", ["INTRO_Highmountain_Tauren"]),
    ("maghar", "瑪格哈獸人", "H", "MagharOrc", ["INTRO_Maghar_Orc"]),
    ("zandalari", "贊達拉食人妖", "H", "ZandalariTroll", ["INTRO_Zandalari_Troll"]),
    ("vulpera", "狐狸人", "H", "Vulpera", ["INTRO_Vulpera"]),
    ("pandaren", "熊貓人", "N", "Pandaren", ["INTRO_Pandaren"]),
    ("dracthyr", "半龍人", "N", "Dracthyr", ["INTRO_Dracthyr"]),
    ("earthen", "土靈", "N", "EarthenDwarf", ["INTRO_Earthen"]),
    ("haranir", "哈拉尼爾", "N", "Haranir", ["INTRO_Haranir"]),
]
# 一出生就 10 級左右、沒有 1～10 級新手區的
ALLIED = {"void_elf", "lightforged", "dark_iron", "kul_tiran", "mechagnome", "nightborne", "highmountain", "maghar", "zandalari", "vulpera", "earthen", "haranir"}
# 職業自己的開頭，不走種族新手區
CLASS_START = {"death_knight": ["INTRO_DeathKnight"], "demon_hunter": ["INTRO_Demon_Hunter"], "evoker": ["INTRO_Dracthyr"]}
HALL = {"demon_hunter": "DH", "death_knight": "DK", **{k: v for k, v in CLASSES.items() if k not in ("demon_hunter", "death_knight")}}
# 10～70 級挑一個就好。「A/x」只有聯盟、「H/x」只有部落
ERAS = [
    ("df", "巨龍崛起", "推薦：任務順、飛龍好趕路，指南也最完整", ["DF_Intro", "DF_Waking_Shores", "DF_Ohnahran_Plains", "DF_Azure_Span", "DF_Thaldraszus"]),
    ("legion", "軍臨天下", "有自己職業的職業大廳任務", ["A/LEGION_Legion_Intro", "H/LEGION_Legion_Intro", "HALL", "LEGION_Azsuna", "LEGION_Valsharah", "LEGION_Highmountain", "A/LEGION_Stormheim", "H/LEGION_Stormheim", "LEGION_Suramar"]),
    ("bfa", "決戰艾澤拉斯", "聯盟和部落是不同的地區", ["A/BFA_INTRO", "A/BFA_Tiragarde_Sound", "A/BFA_Drustvar", "A/BFA_Stormsong_Valley", "H/BFA_Intro", "H/BFA_Zuldazar", "H/BFA_Nazmir", "H/BFA_Voldun"]),
    ("sl", "暗影之境", "第一次要照順序做完四個地區", ["SL_Maw_Intro", "SL_Bastion", "SL_Maldraxxus", "SL_Ardenweald", "SL_Revendreth"]),
    ("wod", "德拉諾之霸", "任務密集，打怪多", ["WOD_DarkPortal_Intro", "H/WOD_FrostFire", "A/WOD_Shadowmoon", "A/WOD_Gorgrond", "H/WOD_Gorgrond", "A/WOD_Talador", "H/WOD_Talador", "WOD_Spires_of_Arak", "A/WOD_Nagrand", "H/WOD_Nagrand"]),
    ("mop", "潘達利亞之謎", "風景好、步調慢", ["A/MOP_Jade_Forest", "H/MOP_JadeForest", "MOP_Valley_of_the_Four_Winds", "A/MOP_Krasarang_Wilds", "H/MOP_Krasarang_Wilds", "MOP_KunLai_Summit", "MOP_Townlong_Steppes", "MOP_Dread_Wastes"]),
    ("wotlk", "巫妖王之怒", "看巫妖王的故事", ["A/WOTLK_Intro", "H/WOTLK_Intro", "A/WOTLK_Borean_Tundra", "H/WOTLK_Borean_Tundra", "A/WOTLK_Howling_Fjord", "H/WOTLK_Howling_Fjord", "A/WOTLK_Dragonblight", "H/WOTLK_Dragonblight", "A/WOTLK_Grizzly_Hills", "H/WOTLK_Grizzly_Hills", "WOTLK_ZulDrak", "WOTLK_Sholazar_Basin", "A/WOTLK_Storm_Peaks", "H/WOTLK_The_Storm_Peaks", "A/WOTLK_Icecrown", "H/WOTLK_Icecrown"]),
    ("bc", "燃燒的遠征", "比較舊，跑路多", ["A/BC_Hellfire", "H/BC_Hellfire_Peninsula", "A/BC_Zangarmarsh", "H/BC_Zangarmarsh", "A/BC_Terokkar", "H/BC_Terokkar_Forest", "A/BC_Nagrand", "H/BC_Nagrand", "A/BC_Blades_Edge_Mountains", "H/BC_Blades_Edge", "BC_Netherstorm", "A/BC_Shadowmoon", "H/BC_Shadowmoon"]),
    ("cata", "艾澤拉斯舊世界", "從新手區附近一路走，地區很多，不用全做", None),
]
TWW = ["TWW_Intro", "TWW_Dorn", "TWW_TRD", "TWW_Hallowfall", "TWW_AzjKahet"]
MN = ["MN_Midnight_Intro", "MN_Eversong_Woods", "MN_ZulAman", "MN_Harandar", "MN_VoidStorm", "MN_Arators_Journey"]
# 滿級以後
LATER = ["MN_War_LS", "MN_CoU", "TWW_MaxCampaign", "TWW_SirenIsle", "TWW_Undermine", "TWW_K'aresh", "TWW_FotKT", "TWW_Visions_of_a_Shadowed_Sun", "TWW_Rise_of_the_Red_Dawn",
         "DF_Campaign", "DF_The_Forbidden_Reach", "DF_EoN", "DF_The_Coalition_of_Flames", "DF_Call_of_the_Dream", "DF_Harbinger", "DF_Misfit_Dragons", "DF_Reclaiming_Gilneas",
         "A/BFA_WarCampaign", "H/BFA_War_Campaign", "A/BFA_Nazjatar", "H/BFA_Nazjatar", "BFA_Mechagon", "A/BFA_Endgame_Story", "H/BFA_Endgame_Story", "BFA_BlackEmpire_Outro",
         "SL_Covenant", "SL_Chains_of_Domination", "SL_Zereth_Mortis", "LEGION_Broken_Shore", "LEGION_Argus"]
TITLES = {"INTRO_Exiles_Reach": "放逐之境", "WOTLK_Intro": "前往北裂境", "LEGION_Legion_Intro": "軍臨天下開場", "SL_Maw_Intro": "暗影之境開場", "SL_Covenant": "誓盟戰役",
          "BFA_INTRO": "前往庫爾提拉斯", "BFA_Intro": "前往贊達拉", "BFA_WarCampaign": "聯盟戰爭戰役", "BFA_War_Campaign": "部落戰爭戰役", "BFA_Endgame_Story": "決戰滿級故事", "BFA_BlackEmpire_Outro": "黑暗帝國",
          "DF_Intro": "前往巨龍群島", "DF_Campaign": "巨龍群島滿級主線", "DF_The_Coalition_of_Flames": "烈焰聯盟", "DF_Harbinger": "先驅者", "DF_Misfit_Dragons": "格格不入的龍", "DF_Reclaiming_Gilneas": "收復吉爾尼斯",
          "TWW_Intro": "多恩諾加開場", "TWW_MaxCampaign": "地心滿級主線", "TWW_FotKT": "祈倫托的故事", "TWW_Visions_of_a_Shadowed_Sun": "蔽日幻象", "TWW_Rise_of_the_Red_Dawn": "赤色黎明",
          "MN_Midnight_Intro": "午夜開場", "MN_Arators_Journey": "阿拉特的旅程", "MN_War_LS": "光與影之戰", "MN_CoU": "烏拉特克的詛咒"}
RACE_START = {"INTRO_Dwarf_Gnome_Part2": "丹莫洛", "INTRO_Orc_Troll_Part2": "杜洛塔", "INTRO_Worgen": "吉爾尼斯", "INTRO_Forsaken": "喪鐘鎮", "INTRO_Goblin": "哥布林新手區", "INTRO_Tauren": "納拉其營地",
              "INTRO_DeathKnight": "死亡騎士開場", "INTRO_Demon_Hunter": "惡魔獵人開場", "INTRO_Pandaren": "迷蹤島", "INTRO_Blood_Elf": "血精靈新手區", "INTRO_Night_Elf": "幽影谷",
              **{f"INTRO_{x}": "同盟種族開場" for x in ("VoidElf", "Lightforged_Draenei", "Dark_Iron_Dwarf", "Kul_Tiran", "Mechagnome", "Nightborne", "Highmountain_Tauren", "Maghar_Orc", "Zandalari_Troll", "Vulpera")}}
# 要特別提醒的
TIPS = {"SL_Covenant": "四個誓盟只能選一個，做自己選的那個就好", "LEGION_Suramar": "很長，想開夜裔精靈才需要做完", "LEGION_Order_Hall": "神兵武器的任務只做自己專精的那一把",
        "INTRO_Exiles_Reach": "帳號的第一個角色只能從這裡開始", "ALLY": "滿級以後慢慢做；先看想玩哪一個種族"}
# 整個指南都是在開盟友種族的
UNLOCK_DIR = "WoWPro_Achievements/Allied Races"
# 主線成就：做完會往下找
STORY = [7520, 16585, 20596, 62110, 42045, 42117, 62297, 63519, 14961, 15259]
SIDE = re.compile(r"Sojourner|hidden copy|World Quest", re.I)
GROUP = {"Dungeon", "Raid", "Group", "Heroic"}
REPEAT = re.compile("Daily|Weekly|World Quest|Calling")

WHY = ["", "地區主線", "做完才能接主線「%」", "開新的盟友種族要做", "做完才能開盟友種族「%」", "照指南順序接，經驗和裝備都順路",
       "支線，指南標成可以跳過，後面沒有主線要靠它", "只是帶你去下一個地方，直接走過去也行", "單獨一個任務，後面沒有接續", "要進副本或找人組隊，一個人先不要接",
       "每天或每週重複的，升級時不用做", "要有這個專業才接", "職業自己的主線"]
W = {k: i for i, k in enumerate(["", "story", "pre", "ally", "preally", "go", "side", "lead", "lone", "group", "repeat", "prof", "class"])}


def tag(line, name):
    m = re.search(r"\|%s\|([^|]*)" % re.escape(name), line)
    return m[1].strip() if m else None


def read_guide(path):
    """指南裡的任務，照第一次出現的順序"""
    text = open(path, encoding="utf-8", errors="replace").read()
    quests, maps = collections.OrderedDict(), collections.Counter()
    ranked = False
    for line in text.split("\n"):
        m = re.match(r"([ACTt]) (.*?)\|", line)
        if not m or not tag(line, "QID"):
            continue
        if z := re.match(r"(\d+)", tag(line, "Z") or ""):
            maps[int(z[1])] += 1
        ranked |= tag(line, "RANK") is not None
        ids = re.findall(r"\d+", tag(line, "QID"))
        for q in ids:
            r = quests.setdefault(int(q), {"alt": 0, "side": "", "rank": None, "cls": None, "race": None, "prof": None, "pre": [], "lead": False})
            # 「甲^乙」是同一個任務的不同版本，接到哪個就做哪個
            if q != ids[0] and not r["alt"] and not quests[int(ids[0])]["alt"]:
                r["alt"] = int(ids[0])
            if not r["side"]:
                r["side"] = {"alliance": "A", "horde": "H"}.get((tag(line, "FACTION") or "").lower(), "")
            if m[1] == "A" and r["rank"] is None:
                r["rank"] = int(tag(line, "RANK") or 1)
                r["cls"], r["race"] = tag(line, "C"), tag(line, "R")
                r["prof"] = (tag(line, "P") or "").split(";")[0] or None
                r["lead"] = tag(line, "LEAD") is not None
                r["pre"] = [[int(x) for x in re.findall(r"(?<!-)\b\d+", g)] for g in (tag(line, "PRE") or "").split("&") if g]
    levels = re.search(r"GuideLevels\(guide,\s*(\d+)\s*,\s*(\d+)", text)
    nxt = re.search(r"GuideNextGuide\(guide,\s*['\"](.*?)['\"]\)", text)
    ident = re.search(r"""RegisterGuide\(\s*(['"])(.*?)\1\s*,\s*(['"]).*?\3\s*,\s*(['"])(.*?)\4""", text)
    name = re.search(r"""GuideName\(guide,\s*(['"])(.*?)\1\)""", text)
    return {"q": quests, "map": maps, "lv": [int(levels[1]), int(levels[2])] if levels else None, "ranked": ranked, "next": nxt[1] if nxt else "", "id": ident[2] if ident else "",
            "names": [x for x in (name and name[2], ident and ident[5]) if x]}


def main(src, out):
    pro = f"{src}/sources/github_guides/WoW-Pro-Guides"
    db = sqlite3.connect(f"file:{src}/wow_quests_all.sqlite?mode=ro", uri=True)
    zh_map = dict(db.execute("select map_id,name_zhtw from zhtw_maps"))
    zh_zone = {}
    for i, n in db.execute("select id,name from maps where flavor='retail' order by id"):
        if zh_map.get(i):
            zh_zone.setdefault(n.lower(), zh_map[i])
    zh_quest = dict(db.execute("select quest_id,name_zhtw from zhtw_quests"))
    kind = {i: (t or "", n) for i, t, n in db.execute("select id,type,name from quests where flavor='retail'")}
    known = {int(i): q.get("zh") or q.get("en") for f in glob.glob(f"{src}/s31/en/*.json") for i, q in json.load(open(f, encoding="utf-8")).items()}

    guides = {}
    for f in sorted(glob.glob(f"{pro}/WoWPro_Leveling/Standard/*/*.lua")):
        side, name = f.replace("\\", "/").split("/")[-2:]
        g = read_guide(f)
        if g["q"]:
            guides[("" if side == "Neutral" else side[0] + "/") + name[:-4]] = g
    allies = collections.OrderedDict()
    for f in sorted(glob.glob(f"{pro}/{UNLOCK_DIR}/*.lua")):
        allies.update(read_guide(f)["q"])

    # ---- 前置
    before = collections.defaultdict(lambda: collections.defaultdict(list))
    for q, p, how, grp in db.execute("select quest_id,prereq_id,class,grp from quest_prereqs where flavor='retail'"):
        if how == "required":
            before[q][grp or 0].append(p)
    after = collections.Counter(p for g in before.values() for l in g.values() for p in l)
    after.update(p for (p,) in db.execute("select quest_id from quest_next where flavor='retail'"))
    pro_pre = collections.defaultdict(list)
    for g in [*guides.values(), {"q": allies}]:
        for q, r in g["q"].items():
            pro_pre[q].extend(r["pre"])
            after.update(p for l in r["pre"] for p in l)

    # ---- 主線的起點
    story, race_ach = set(), set()
    crit = collections.defaultdict(list)
    for a, t, asset, q in db.execute("select ach_id,type,asset,quest_id from achievement_criteria where flavor='retail'"):
        crit[a].append((t, asset, q))
    ach = dict(db.execute("select id,name from achievements where flavor='retail'"))

    def walk(a, into, seen):
        if a in seen or SIDE.search(ach.get(a, "")):
            return
        seen.add(a)
        for t, asset, q in crit[a]:
            if t == 27 and q:
                into.add(q)
            elif t == 8 and asset:
                walk(asset, into, seen)

    seen = set()
    for a in STORY:
        walk(a, story, seen)
    seen = set()
    for a, n in ach.items():
        if n.startswith("Allied Race"):
            walk(a, race_ach, seen)
    major = set()
    for f in glob.glob(f"{src}/sources/btwquests/*/*.lua"):
        for chunk in re.split(r"\nDatabase:AddChain\(|\nBtWQuestsDatabase:AddChain\(", open(f, encoding="utf-8", errors="replace").read())[1:]:
            if not re.search(r"\n    major = true", chunk):
                continue
            chunk = chunk.split("\n    items = {", 1)[-1].split("\n})", 1)[0]
            major.update(int(x) for x in re.findall(r'type = "quest",\s*id = (\d+)', chunk))
            major.update(int(x) for l in re.findall(r'type = "quest",\s*ids = \{([^}]*)\}', chunk) for x in re.findall(r"\d+", l))
    for f in glob.glob(f"{src}/sources/github_guides/EverythingQuests/Data/QuestChains/_Overlays_Campaign.lua"):
        major.update(int(x) for x in re.findall(r"\n            \[(\d+)\] = \{ x", open(f, encoding="utf-8").read()))

    bound = {q for g in guides.values() for q, r in g["q"].items() if r["cls"] or r["race"]}

    def close(seeds, inside):
        """做到 seeds 之前要先做完的；記住是為了哪一個。好幾個擇一時只算指南走的那個"""
        need, todo = {q: 0 for q in seeds if q in inside}, [q for q in seeds if q in inside]
        while todo:
            q = todo.pop()
            for l in [*before[q].values(), *pro_pre[q]]:
                got = [p for p in l if p in inside]
                if not got or any(p in need for p in got):
                    continue
                # 先挑大家都能接的；只有各職業、種族自己的版本時全部都要
                free = [p for p in got if p not in bound]
                for p in free[:1] or got:
                    need[p] = need[q] or q
                    todo.append(p)
        return need

    # 兩邊的版本編號不同，分開算才不會挑到對方陣營的
    main_need, ally_need = {}, {}
    for other in ("H/", "A/"):
        inside = {q for k, g in guides.items() if not k.startswith(other) for q in g["q"]}
        main_need |= close(story | major, inside)
        ally_need |= close(race_ach | set(allies), inside | set(allies))

    only, only_at = [], {}
    pro_name = {v: k for k, v in CLASSES.items()}
    race_name = {r[3].lower(): r[0] for r in RACES} | {"undead": "undead", "earthen": "earthen", "harronir": "haranir"}

    def limit(r):
        """只有哪些職業、種族、哪一邊能接"""
        def names(text, table, every):
            if not text:
                return []
            minus = "-" in text
            got = [table[k] for k in (re.sub(r"[^a-z]", "", x.lower()) for x in re.split(r"[,/;&]", text)) if k in table]
            return [x for x in every if x not in got] if minus and got else got
        key = (tuple(names(r["cls"], {k.lower(): v for k, v in pro_name.items()}, CLASSES)), tuple(names(r["race"], race_name, [x[0] for x in RACES])), r["side"])
        if not any(key):
            return 0
        if key not in only_at:
            only.append({"c": key[0], "r": key[1], **({"s": key[2]} if key[2] else {})})
            only_at[key] = len(only)
        return only_at[key]

    count, names = collections.Counter(), {}

    def name(q):
        # 和攻略頁同一個名稱
        names[q] = known.get(q) or zh_quest.get(q) or kind.get(q, ("", ""))[1] or f"任務 {q}"

    done = {}

    def judge(q, r, ranked, hall):
        t = kind.get(q, ("", ""))[0]
        if q in main_need:
            return (MUST, W["pre"], main_need[q]) if main_need[q] else (MUST, W["story"], 0)
        if q in ally_need:
            return (MUST, W["preally"], ally_need[q]) if ally_need[q] else (MUST, W["ally"], 0)
        if REPEAT.search(t):
            return SKIP, W["repeat"], 0
        if t in GROUP:
            return SKIP, W["group"], 0
        if r["prof"]:
            return SKIP, W["prof"], 0
        if (r["rank"] or 1) > 1:
            return SKIP, W["side"], 0
        if hall:
            return MUST, W["class"], 0
        if r["lead"] and not after[q]:
            return SKIP, W["lead"], 0
        if not ranked and not after[q] and not before[q] and not r["pre"]:
            return SKIP, W["lone"], 0
        return GO, W["go"], 0

    def title(k, g):
        base = k.split("/")[-1]
        if base in RACE_START:
            return RACE_START[base]
        if base in TITLES:
            return TITLES[base]
        if base.startswith("LEGION_Order_Hall"):
            return "職業大廳"
        for n in g["names"]:
            n = re.sub(r"[!@#(].*", "", n).strip().lower()
            if n in zh_zone and n not in ("stormwind city", "orgrimmar"):
                return zh_zone[n]
        for m, _ in g["map"].most_common(4):
            if zh_map.get(m):
                return zh_map[m]
        return base

    def use(k):
        if k in done or k not in guides:
            return k if k in done else None
        g = guides[k]
        hall = k.startswith("LEGION_Order_Hall")
        rows = []
        for q, r in g["q"].items():
            if q not in kind and q not in known:
                continue
            what, why, ref = judge(q, r, g["ranked"], hall)
            count[what] += 1
            rows.append([q, what, why, ref, limit(r)])
            for x in (q, ref):
                if x:
                    name(x)
        tip = next((v for x, v in TIPS.items() if k.split("/")[-1].startswith(x)), "")
        shown = {r[0] for r in rows}
        alt = {str(q): r["alt"] for q, r in g["q"].items() if r["alt"] in shown and q in shown}
        done[k] = {"n": title(k, g), "lv": g["lv"], "tip": tip, "q": rows, **({"alt": alt} if alt else {})}
        return k

    def pick(l, side, cls=None):
        got = []
        for k in l:
            if k == "HALL":
                k = f"LEGION_Order_Hall_{HALL.get(cls, '')}" if cls else ""
            if k[:2] in ("A/", "H/") and k[0] != side:
                continue
            if use(k):
                got.append(k)
        return got

    # 舊世界照指南的「下一本」接下去
    by_id = {}
    for k, g in guides.items():
        by_id.setdefault(g["id"], k)
        by_id.setdefault(k.split("_", 1)[-1].replace("_", " "), k)

    def old_world(side):
        head = [k for k in guides if "CATA_" in k and "Hub" not in k and (k[:2] == f"{side}/" or "/" not in k)]
        nexts = {k: by_id.get(guides[k]["next"].split("|")[0]) for k in head}
        led = {v for v in nexts.values() if v}
        order = []
        def low(k):
            m = re.search(r"(\d\d)\d\d$", guides[k]["id"])
            return int(m[1]) if m else 40
        for k in sorted(head, key=lambda k: (low(k), k in led, k)):
            while k in head and k not in order:
                order.append(k)
                k = nexts.get(k)
        return pick(order, side)

    def path(side, intro):
        return [k if k in guides else f"{side}/{k}" for k in intro]

    races = [{"id": i, "n": n, "s": s, "intro": {x: pick(path(x, intro), x) for x in ("AH" if s == "N" else s)}, "ten": i in ALLIED or i == "dracthyr"} for i, n, s, _, intro in RACES]
    classes = {c: pick(l, "N") for c, l in CLASS_START.items()}
    eras = [{"id": i, "n": n, "tip": tip, **{s: old_world(s) if l is None else pick([k for k in l if k != "HALL"], s) for s in "AH"}} for i, n, tip, l in ERAS]
    halls = {c: use(f"LEGION_Order_Hall_{HALL[c]}") for c in CLASSES}
    ally_rows = [[q, MUST, W["ally"], 0, limit(r)] for q, r in allies.items() if q in kind or q in known]
    for q in allies:
        name(q)
    done["ALLY"] = {"n": "開盟友種族", "lv": None, "tip": TIPS["ALLY"], "q": ally_rows}
    data = {
        "v": 1, "why": WHY, "only": only, "races": races, "start": classes, "exile": {s: pick([f"{s}/INTRO_Exiles_Reach"], s) for s in "AH"}, "eras": eras, "halls": halls,
        "tww": pick(TWW, "N"), "mn": pick(MN, "N"), "later": {s: pick(LATER, s) for s in "AH"}, "guides": done, "names": {str(k): v for k, v in sorted(names.items())},
    }
    text = json.dumps(data, ensure_ascii=False, separators=(",", ":"))
    with open(out + ".tmp", "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(out + ".tmp", out)
    total = sum(count.values())
    print(f"{len(done)} 段、{total} 個任務：一定要接 {count[MUST]}、照順序接 {count[GO]}、建議不接 {count[SKIP]}；{len(text) / 1e6:.1f} MB，缺攻略的 {sum(q not in known for q in names)} 個")
    for k, g in done.items():
        c = collections.Counter(r[1] for r in g["q"])
        print(f"{k:42}{g['n']:12} 共 {len(g['q']):4}  必接 {c[MUST]:4}  順路 {c[GO]:4}  不接 {c[SKIP]:4}")


if __name__ == "__main__":
    main(*sys.argv[1:3])
