#!/usr/bin/env python3
"""任務攻略：把本機的攻略資料庫整理成主控台讀的小檔，並管理分批翻譯。

資料放在使用者自己的電腦（預設 D:\\WoW-Quest-Guides，可用環境變數 WOW_QUEST_GUIDES 改），
不放進專案。產生的檔案都在它底下的 s31 資料夾：

  en/78.json     編號 78000–78999 的攻略（build 產生，可以隨時重做）
  zh/78.json     {"英文原句": "中文"}（翻譯成果，重做 en 也不會動到）
  after.json     {"任務編號": [[下一個任務, "只有誰能接"], …]}（after 產生，可以隨時重做）
  addon/         遊戲裡指路用的資料插件 ESP32QuestData（after 產生），整個資料夾複製到魔獸的 Interface/AddOns
  wanted.txt     使用者點過、還有英文的任務（主控台寫的，最優先翻）
  work/          領走還沒交的批次；done/ 是交回來的

用法：
  quest_guides.py build                       從 wow_quests_all.sqlite 重做 en
  quest_guides.py after                       做「交完這個任務，接下來做什麼」的對照（build 之後跑一次）
  quest_guides.py auto                        固定句型用官方譯名直接翻（build 之後跑一次）
  quest_guides.py status                      看進度，並更新 進度.md
  quest_guides.py next --who 名字 [--n 25] [--quest 編號 ...] [--min 80000] [--max 99999] [--steps-only] [--main-only]
  quest_guides.py put work/某一批.json        檢查並收下翻譯
"""

import argparse
import contextlib
import datetime as dt
import json
import os
import re
import sqlite3
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
if HERE.name == "s31":  # build 會把這支程式也放一份到資料旁邊
    ROOT = HERE.parent
else:
    ROOT = Path(os.environ.get("WOW_QUEST_GUIDES") or r"D:\WoW-Quest-Guides")
OUT = ROOT / "s31"
CJK = re.compile(r"[\u4e00-\u9fff]")


def simplified(c: str) -> bool:
    """只有簡體才用的字：GB2312 有、Big5 沒有"""
    def has(enc: str) -> bool:
        try:
            return bool(c.encode(enc))
        except UnicodeEncodeError:
            return False

    return bool(CJK.match(c)) and has("gb2312") and not has("cp950")


def tidy(s: str) -> str:
    return re.sub(r"\s+", " ", s).strip()


def write_json(path: Path, value) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(value, ensure_ascii=False, indent=0 if path.parent.name == "zh" else None), encoding="utf-8")
    tmp.replace(path)


def read_json(path: Path, default):
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else default


# ---------- 整理 WoW-Pro 步驟 ----------

# 版本越接近正式服現況越前面
RANKS = [
    (0, "WoWPro_Leveling/Standard"),
    (1, "Standard"),
    (1, "WoWPro_Achievements"),
    (1, "WoWPro_Dailies/Dragonflight"),
    (2, "WoWPro_Archive"),
]
OLD_RANK = 3  # 經典版、熊貓人經典版：位置可能和現在不同
KEEP = {"A", "a", "T", "t", "C", "K", "l", "U", "N", "R", "F", "P", "b", "B"}
PLACE = {"R": "go", "F": "fly", "P": "portal", "b": "boat"}


def rank(guide: str) -> int:
    if any(f"/{v}" in guide for v in ("Mists", "Vanilla", "TBC", "Forever", "Classic_MoP")):
        return OLD_RANK
    return next((r for r, key in RANKS if key in guide), 1)


def step_lines(note: str) -> list[str]:
    s = note.replace("\\n", "\n")
    s = re.sub(r"\[/?color[^\]]*\]", "", s, flags=re.I)
    s = re.sub(r"\[(?:item|spell|ability)=[^\]/]*/([^\]]+)\]", r"\1", s)
    s = re.sub(r"\[(?:item|spell|ability)=[^\]]*\]|\[Coords\]|\[[PG]\]", "", s)
    s = re.sub(r"\(?\s*(?:manually )?check (?:this|it) (?:step )?off[^.)]*[.)]*", "", s, flags=re.I)
    s = re.sub(r"\[ach=[^\]/]*/([^\]]+)\]", r"\1", s)
    return [t for t in map(tidy, s.split("\n")) if re.search(r"\w", t)]


def first_coord(s: str) -> str:
    m = re.match(r"\s*(\d+(?:\.\d+)?),\s*(\d+(?:\.\d+)?)", s or "")
    return f"{float(m[1]):.1f}, {float(m[2]):.1f}" if m and (float(m[1]) or float(m[2])) else ""


def zone_name(z: str) -> str:
    """"2024; The Azure Span!Dragon Isles" → The Azure Span"""
    return re.split(r"[!@]", z.split(";")[-1])[0].strip()


WHO = re.compile(r"^(From|To) ((?:[^.\[\]]|(?<=Dr)\.|(?<=Mr)\.){2,60}?)(?:,? (?:in|at|on|near|standing|inside|outside) [^.]*)?\.?$")
GENERIC = re.compile(r"^(?:quests?\.?|kill (?:the )?mobs?\.?|[(<]?ui(?: alert)?[)>]?\.?|bind on pickup\.?|materials|(?:from|to) (?:the )?ui(?: alert)?\.?|see (?:note|map)\.?)$", re.I)


def wowpro_steps(rows, zh_zone, home: str) -> list[dict]:
    out, seen = [], set()
    for action, title, coords, zone, note in rows:
        if action not in KEEP:
            continue
        lines = step_lines(note or "")
        kind = {"a": "A", "t": "T"}.get(action, action)
        step = {"k": kind}
        if kind in "AT":
            m = WHO.match(lines[0]) if lines else None
            if m:
                who, _, extra = m[2].partition(" (")
                if not GENERIC.match(who):
                    step["who"] = who
                lines[0] = "" if len(lines[0]) <= len(who) + 6 or extra else lines[0]
                lines = [x for x in lines if x]
        elif action in PLACE or action in "KlB":
            step["name"] = tidy(title or "")
        if at := first_coord(coords):
            step["at"] = at
        z = zone_name(zone or "")
        if at and z and z != home and "Dungeon" not in (zone or ""):
            step["z"] = zh_zone.get(z, z)
        lines = [x for x in lines if not GENERIC.match(x)]
        if lines:
            step["t"] = lines
        if kind in "CUN" and not lines:
            continue
        if kind in "AT" and not ({"who", "at"} & step.keys() or lines):
            continue
        key = (kind, step.get("who"), step.get("name"), tuple(lines))
        if key in seen:
            continue
        seen.add(key)
        out.append(step)
    # 接、交各留一個人就好：同一份攻略會替不同情況重複寫
    for k in "AT":
        plain = [s for s in out if s["k"] == k]
        for s in plain[2:]:
            out.remove(s)
    order = {"A": 0, "T": 2}
    out.sort(key=lambda s: order.get(s["k"], 1))
    return out[:14]


# ---------- 整理 Warcraft Wiki 的注意事項 ----------

SPEECH = {"text", "gossip", "dialogue", "dialogue-child", "book", "#ev", "quote", "main", "reflist", "clear", "cleanup-section", "stub-section",
          "rfb-section", "rfg-section", "rfa-section", "rfptr-section", "questchain", "sic", "ref web", "plainlist", "classicon", "raceicon",
          "raidicon", "gossip icon", "factionicon", "proglan", "zone map", "classic only-section", "title", "verify", "columns"}


def template(body: str) -> str:
    args = [a.strip() for a in body.split("|")]
    name, plain = args[0].lower(), [a for a in args[1:] if "=" not in a and a]
    if name.split(":")[0] in SPEECH:
        return ""
    if name in ("co", "coords", "zone map note") and len(plain) >= 2:
        label = f"{plain[3]} " if name == "zone map note" and len(plain) > 3 else ""
        return f"{label}({plain[0]}, {plain[1]})"
    if name in ("npc", "mob"):
        return plain[-1] if plain else ""
    return plain[0] if plain else ("" if len(name) > 12 else name.title())


TRIVIA = re.compile(r"reference to|references? the|prior to patch|during (?:the )?(?:alpha|development|ptr)|different gossip|criterion|requirement for|missing many|needs? to be added|rewards progress on|says? (?:one|1) of|before patch|in patch \d|this quest was|trivia|the name of this quest|voiced by|pre-rendered|cutscene plays|"
                    r"awarded reputation|hotfix|datamin|beta|Blizzard|Expac|Easter egg|the quest text|the quest is named|cutscene [\"“]|completing this quest awards|"
                    r"(?:has|have) (?:a |the same |some |something |more |this )?(?:to say|gossip|dialogue)|^same gossip", re.I)
CUE = re.compile(r"^(?:up)?on (?:accept|complet|turn)|^accepting|^after (?:accept|complet|turn)|^arriving|^approaching|^or$|^alliance$|^horde$|^(?:up)?on approach|^new gossip|^after filling|^upon filling", re.I)


def wiki_tips(text: str, limit: int = 1100) -> list[str]:
    s = re.sub(r"<!--.*?-->|<ref[^>]*/>|<ref.*?</ref>|<blockquote>.*?</blockquote>|<gallery.*?</gallery>|\{\|.*?\|\}", "", text, flags=re.S | re.I)
    s = re.sub(r"\[\[(?:File|Image):[^\[\]]*(?:\[\[[^\]]*\]\][^\[\]]*)*\]\]", "", s, flags=re.I)
    s = re.sub(r"\[\[(?:[^|\]]+\|)?([^\]]+)\]\]", r"\1", s)
    talk = re.search(r"\{\{\s*(?:text|gossip|dialogue)", s, re.I)
    for _ in range(8):  # 樣板會一層包一層，從最裡面拆
        s, n = re.subn(r"\{\{([^{}]*)\}\}", lambda m: template(m[1]), s)
        if not n:
            break
    s = re.sub(r"\{\{.*|\}\}", "", s)
    s = re.sub(r"<br ?/?>", "\n", s, flags=re.I)
    s = re.sub(r"</?(?:small|big|i|b|u|sup|sub|span|div|center|nowiki|code|s|font|p)\b[^>]*>", "", s, flags=re.I)
    s = re.sub(r"\[https?://\S+ ?([^\]]*)\]|https?://\S+", r"\1", s)
    s = s.replace("'''", "").replace("''", "").replace("&nbsp;", " ").replace("&mdash;", "—").replace("&ndash;", "–")
    out = []
    for raw in s.split("\n"):
        l = raw.strip()
        # 有對話時，縮排的行是旁白（誰走到哪裡），不是攻略
        if not l or (talk and l.startswith(":")) or re.match(r"(?:thumb|right|left|frame|\d+px)\b.*\||^\||^!|^__|^File:|^Category:", l, re.I):
            continue
        title = l.startswith(";") or bool(re.match(r"^=+.*=+$", l))
        bullet = "・" if l.startswith(("*", "#")) else ""
        l = tidy(l.strip("=").lstrip("*#:;. "))
        # 後面接的對話已經拿掉
        l = re.sub(r"(?:^|(?<=[.!?] ))(?:Up)?on (?:accept|complet)[^.!?]*:$", "", l, flags=re.I).strip()
        if l.startswith("<") or (talk and re.search(r"\(quest\)$|^Speak(?:ing)? (?:with|to) [^.]{2,40}:$|^Talk(?:ing)? (?:with|to) [^.]{2,40}:$", l)):
            continue
        l = re.sub(r" ?\(quest\)", "", l)
        if talk and l.endswith(":") and len(l) > 45:
            l = l[:-1] + "."
        if len(re.findall(r"[A-Za-z]{2,}", l)) < (2 if bullet else 1) or TRIVIA.search(l):
            continue
        if title or l.endswith(":") or CUE.match(l) and len(l) < 45:
            out.append((True, l))
        elif not bullet and not re.search(r"[.!?)]$", l) and len(l) < 30:
            continue
        else:
            out.append((False, bullet + l))
    # 後面沒有內容的小標題
    out = [l for i, (h, l) in enumerate(out) if not h or (l.endswith((":", ".")) and len(l) > 45) or (i + 1 < len(out) and not out[i + 1][0] and not CUE.match(l))]
    kept, size = [], 0
    for l in out:
        size += len(l)
        if kept and size > limit:
            break
        kept.append(l)
    return kept


# ---------- 官方譯名 ----------

LUA_STR = r"""(?:"((?:\\.|[^"\\])*)"|'((?:\\.|[^'\\])*)')"""


def lua_names(path: Path) -> dict[int, str]:
    """讀 [編號] = "名字"、G[編號]='名字' 或 [編號] = { name = "名字" """
    if not path.is_file():
        return {}
    text = path.read_text(encoding="utf-8", errors="replace")
    found = re.finditer(r"\[(\d+)\]\s*=\s*(?:\{\s*name\s*=\s*)?" + LUA_STR, text)
    return {int(m[1]): re.sub(r"\\(.)", r"\1", m[2] or m[3] or "").strip() for m in found}


def official_names() -> dict[str, str]:
    """英文 → 官方中文（NPC、物件、物品）。

    只用「同一個來源、同一個編號」的英中名稱配對。資料庫裡的 NPC 編號有些是錯的
    （索爾配到霜狼戰士），所以同名用多數決，一個中文名明顯屬於別人時就不用。
    """
    src = ROOT / "sources"
    pf, grail = src / "github_guides/pfQuest/db", src / "github_guides/Grail/Grail/NPCs/Names"
    pairs = [(pf / "enUS" / f"{k}{v}.lua", pf / "zhTW" / f"{k}{v}.lua") for k in ("units", "objects", "items") for v in ("", "-tbc")]
    pairs += [(grail / f"Grail-NPCs-{v}-enUS.lua", grail / f"Grail-NPCs-{v}-zhTW.lua") for v in ("_retail_", "_classic_")]
    pairs += [(d / "Database" / f"{k}.lua", d / "Database" / f"{k}.zhTW.lua") for d in sorted((src / "btwquests").iterdir()) for k in ("NPCs", "Objects")]
    votes: dict[str, Counter] = defaultdict(Counter)
    for en, zh in pairs:
        table = lua_names(en)
        for i, z in lua_names(zh).items():
            if CJK.search(z) and len(table.get(i, "")) > 1:
                votes[table[i]][z.replace("‧", "·")] += 1
    owner: dict[str, Counter] = defaultdict(Counter)
    for en, c in votes.items():
        for z, n in c.items():
            owner[z][en] += n
    out = {}
    for en, c in votes.items():
        (z, n), *rest = c.most_common(2)
        if rest and rest[0][1] == n:
            continue
        top, m = owner[z].most_common(1)[0]
        if top != en and m >= n and len(c) == 1 and top.split()[0] != en.split()[0] and top.split()[-1] != en.split()[-1]:
            continue
        out[en] = z
    return out


def quest_names(q) -> tuple[dict[int, str], dict[int, str]]:
    base = ROOT / "sources/github_guides/Grail/Grail/Quests/Names"
    en = lua_names(base / "Grail-Quests-_retail_-enUS.lua") | dict(q("SELECT id, name FROM quests WHERE flavor='retail' AND name != ''"))
    zh = dict(q("SELECT quest_id, name_zhtw FROM zhtw_quests")) | lua_names(base / "Grail-Quests-_retail_-zhTW.lua")
    return en, {i: n for i, n in zh.items() if CJK.search(n)}


# ---------- build ----------

def build() -> None:
    db = sqlite3.connect(f"file:{(ROOT / 'wow_quests_all.sqlite').as_posix()}?mode=ro", uri=True)
    q = lambda sql, *a: db.execute(sql, a)
    zh_map = dict(q("SELECT map_id, name_zhtw FROM zhtw_maps"))
    en_map = dict(q("SELECT id, name FROM maps WHERE flavor='retail'"))
    places: dict[str, Counter] = defaultdict(Counter)
    for i, name in en_map.items():
        if CJK.search(zh_map.get(i, "")):
            places[name][zh_map[i]] += 1
    zh_zone = {n: c.most_common(1)[0][0] for n, c in places.items()}
    for n, z in list(zh_zone.items()):
        zh_zone.setdefault(n.removeprefix("The "), z)
    en_quest, zh_quest = quest_names(q)
    names = official_names()
    quest_terms = {en_quest[i]: z for i, z in zh_quest.items() if len(en_quest.get(i, "")) > 3}
    terms = names | zh_zone

    steps = defaultdict(lambda: defaultdict(list))
    # Vendors 是商人販賣清單，不是任務步驟
    for qid, guide, *rest in q("SELECT quest_id, guide_file, action, step_title, coords, zone, note FROM wowpro_steps WHERE guide_file NOT LIKE '%/Vendors/%' ORDER BY id"):
        steps[qid][guide].append(rest)
    ends = defaultdict(list)
    for qid, role, name, kind, m, x, y in q(
        "SELECT quest_id, role, name, kind, map, x, y FROM quest_endpoints WHERE flavor='retail' AND name IS NOT NULL AND kind IN ('npc','object','item') ORDER BY quest_id, role DESC, idx"
    ):
        ends[qid].append((role, name, kind, m, x, y))

    in_line = {r[0] for r in q("SELECT DISTINCT quest_id FROM zhtw_questline_quests")}
    shards, seen = defaultdict(dict), Counter()
    rows = q("SELECT q.id, q.name, q.zone_map, g.walkthrough, g.notes FROM quests q LEFT JOIN quest_wiki_guides g ON g.wiki_page=q.wiki_page WHERE q.flavor='retail'").fetchall()
    known = {r[0] for r in rows}
    rows += [(i, en_quest.get(i), None, None, None) for i in steps if i not in known]
    for qid, name, zone, walk, notes in rows:
        rec: dict = {}
        guides = steps.get(qid)
        if guides:
            built = [(rank(g), -sum(1 + 2 * len(s.get("t", [])) for s in r), g, r) for g, v in guides.items() if (r := wowpro_steps(v, zh_zone, en_map.get(zone, "")))]
            if built:
                r, _, _, rec["s"] = min(built, key=lambda b: b[:3])
                rec["from"] = "WoW-Pro"
                if r == OLD_RANK:
                    # 只在懷舊版攻略出現、正式服沒有的任務用不到
                    if qid not in known:
                        continue
                    rec["old"] = True
        if "s" not in rec:
            got, s = set(), []
            for role, who, kind, m, x, y in ends.get(qid, []):
                if role in got:
                    continue
                got.add(role)
                step = {"k": "A" if role == "start" else "T", "who": who}
                if x:
                    step["at"] = f"{x:.1f}, {y:.1f}"
                    if m and m != zone:
                        step["z"] = zh_map.get(m) or en_map.get(m, "")
                s.append(step)
            if s:
                rec["s"] = sorted(s, key=lambda s: s["k"])
                rec["from"] = "Warcraft Wiki"
        for s in rec.get("s", []):
            for k in ("who", "name"):
                if s.get(k) in terms:
                    s[k] = terms[s[k]]
        if tips := wiki_tips("\n".join(x for x in (walk, notes) if x)):
            rec["n"] = tips
        if not rec:
            continue
        rec["en"] = name or ""
        if qid in in_line:
            rec["main"] = 1
        if qid in zh_quest:
            rec["zh"] = zh_quest[qid]
        if zh_map.get(zone):
            rec["zone"] = zh_map[zone]
        shards[qid // 1000][str(qid)] = rec
        seen["任務"] += 1
        seen["有步驟說明"] += any("t" in s for s in rec.get("s", []))
        seen["有注意事項"] += "n" in rec
        seen["只有舊版步驟"] += "old" in rec
    for old in (OUT / "en").glob("*.json"):
        if int(old.stem) not in shards:
            old.unlink()
    for n, v in shards.items():
        write_json(OUT / "en" / f"{n}.json", v)
    write_json(OUT / "terms.json", terms)
    write_json(OUT / "terms_quests.json", quest_terms)
    me = OUT / "quest_guides.py"
    if me.resolve() != Path(__file__).resolve():
        me.write_bytes(Path(__file__).read_bytes())
    print(dict(seen))
    status()


# ---------- 接下來做什麼 ----------

SIDES = {"Alliance": "聯盟", "Horde": "部落"}
NEXT_MAX = 5


def follow_ups(steps: list[tuple[str, int]]) -> dict[int, list[int]]:
    """一份攻略裡，交掉每個任務之後馬上要接的任務；中間要先去做別的就不算"""
    out = {}
    for i, (action, qid) in enumerate(steps):
        if action not in "Tt":
            continue
        got: list[int] = []
        for act, other in steps[i + 1:]:
            if act in "Aa":
                if other != qid and other not in got:
                    got.append(other)
            elif act in "CKUlB" or (got and act in "Tt"):
                break
        out[qid] = got  # 分好幾次交的看最後一次
    return out


def whereabouts(q) -> dict[int, tuple[int, float, float]]:
    """去哪裡接：任務編號 → 遊戲地圖編號與座標"""
    name_of = dict(q("SELECT id, name FROM maps WHERE flavor='retail'"))
    by_name = defaultdict(list)
    for i, n in name_of.items():
        by_name[n].append(i)
    home = {i: m for i, m in q("SELECT id, zone_map FROM quests WHERE flavor='retail'") if m in name_of}
    sure, guess = {}, {}
    for qid, coords, zone, guide in q("SELECT quest_id, coords, zone, guide_file FROM wowpro_steps WHERE action IN ('A','a') AND coords<>'' ORDER BY id"):
        m = re.match(r"\s*(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)", coords)
        if not m or qid in sure or rank(guide) >= OLD_RANK:
            continue
        at, zone = (float(m[1]), float(m[2])), (zone or "").strip()
        if number := re.match(r"\d+", zone):  # 例如「2437; Zul'Aman」；經典版的地圖編號不能用
            if int(number[0]) in name_of:
                sure[qid] = (int(number[0]), *at)
        elif zone:
            same = by_name.get(re.split(r"[@!;]", zone)[0].strip(), [])
            if home.get(qid) in same or len(same) == 1:
                sure[qid] = (home[qid] if home.get(qid) in same else same[0], *at)
        elif qid in home:  # 沒寫地區就是任務所屬的地區；和維基座標對得上的有 95% 正確
            guess.setdefault(qid, (home[qid], *at))
    wiki = {}
    for qid, m, x, y in q("SELECT quest_id, map, x, y FROM quest_endpoints WHERE flavor='retail' AND role='start' AND x IS NOT NULL ORDER BY idx"):
        if m in name_of:
            wiki.setdefault(qid, (m, x, y))
    return {k: v for k, v in (guess | wiki | sure).items() if 0 < v[1] < 100 and 0 < v[2] < 100}


def write_addon(q, follow: dict[str, list]) -> int:
    """遊戲讀不到外面的檔案，所以做成插件；每 1000 個編號併成一串，才不會佔太多記憶體"""
    places, nexts = defaultdict(list), defaultdict(list)
    spots = whereabouts(q)
    clean = lambda s: re.sub(r'[;"\\\r\n]', " ", s)
    for n in shard_numbers():
        for k, v in sorted(shard("en", n).items(), key=lambda kv: int(kv[0])):
            if at := spots.get(int(k)):
                who = next((s.get("who", "") for s in v.get("s", []) if s["k"] == "A"), "")
                places[n].append(f"{k};{at[0]};{at[1]:.1f};{at[2]:.1f};{clean(who)};{clean(v.get('zh') or v.get('en') or '')}")
    for k, v in follow.items():
        nexts[int(k) // 1000].append(f"{k};" + ",".join(f"{i}{ {'聯盟': 'A', '部落': 'H'}.get(side, '') }" for i, side in v))
    table = lambda t: "{\n" + "".join(f'[{n}]="\\n' + "\\n".join(rows) + '\\n",\n' for n, rows in sorted(t.items())) + "}"
    out = OUT / "addon" / "ESP32QuestData"
    out.mkdir(parents=True, exist_ok=True)
    (out / "ESP32QuestData.toc").write_text(
        "## Interface: 120107, 120105, 120100\n## Title: |cff38bdf8ESP32 任務位置資料|r\n## Notes: 給 ESP32AssistBlocks 指路用，需要時才載入\n"
        "## LoadOnDemand: 1\n## Version: 1\n\nData.lua\n", encoding="utf-8")
    (out / "Data.lua").write_text(f"ESP32QuestData = {{\nat = {table(places)},\nafter = {table(nexts)},\n}}\n", encoding="utf-8", newline="\n")
    return sum(map(len, places.values()))


def after() -> None:
    db = sqlite3.connect(f"file:{(ROOT / 'wow_quests_all.sqlite').as_posix()}?mode=ro", uri=True)
    info = {i: (f, c or "", t or "") for i, f, c, t in db.execute("SELECT id, faction, classes, type FROM quests WHERE flavor='retail'")}
    named = {int(k) for n in shard_numbers() for k, v in shard("en", n).items() if v.get("zh") or v.get("en")}
    # 分數高的先列：任務資料寫明的、升級攻略的順序、官方任務線的順序
    votes: dict[int, Counter] = defaultdict(Counter)
    for qid, n in db.execute("SELECT quest_id, next_id FROM quest_next WHERE flavor='retail' ORDER BY rowid"):
        votes[qid][n] += 4
    guides = defaultdict(list)
    for guide, action, qid in db.execute("SELECT guide_file, action, quest_id FROM wowpro_steps WHERE guide_file NOT LIKE '%/Vendors/%' ORDER BY id"):
        if len(action) == 1 and rank(guide) < OLD_RANK:
            guides[guide].append((action, qid))
    pro: dict[int, set] = defaultdict(set)
    for steps in guides.values():
        for qid, got in follow_ups(steps).items():
            for n in got:
                if n not in pro[qid]:
                    pro[qid].add(n)
                    votes[qid][n] += 3
    lines = defaultdict(list)
    for line, qid in db.execute("SELECT questline_id, quest_id FROM zhtw_questline_quests ORDER BY questline_id, order_index, quest_id"):
        lines[line].append(qid)
    sure = set(votes)
    for ids in lines.values():
        for qid, n in zip(ids, ids[1:]):
            if qid not in sure or n in votes[qid]:
                votes[qid][n] += 1

    out = {}
    for qid, c in votes.items():
        side, classes, _ = info.get(qid, ("Both", "", ""))
        got = []
        for n, _ in c.most_common():  # 同分照出現的順序
            if n == qid or n not in named or n not in info:
                continue
            f, only, kind = info[n]
            if (side in SIDES and f in SIDES and f != side) or (only and only != classes) or "World Quest" in kind or kind == "Bonus Objective":
                continue
            got.append([n, "" if f == side else SIDES.get(f, "")])
        if got:
            out[str(qid)] = got[:NEXT_MAX]
    write_json(OUT / "after.json", out)
    n = write_addon(lambda sql: db.execute(sql), out)
    print(f"遊戲插件資料：{n} 個任務有位置，{(OUT / 'addon/ESP32QuestData/Data.lua').stat().st_size // 1024} KB")
    print(f"{len(out)} 個任務查得到下一個，{(OUT / 'after.json').stat().st_size // 1024} KB")


# ---------- 翻譯 ----------

def lines_of(rec: dict, tips: bool = True) -> list[str]:
    out = [t for s in rec.get("s", []) for t in s.get("t", [])]
    return out + (rec.get("n", []) if tips else [])


def shard_numbers() -> list[int]:
    return sorted((int(p.stem) for p in (OUT / "en").glob("*.json")), reverse=True)


GROUPS = [(80000, 99999, "地心之戰、至暗之夜"), (65000, 79999, "巨龍崛起"), (56000, 64999, "暗影之境"), (46000, 55999, "決戰艾澤拉斯"), (1, 45999, "更早的資料片")]


def status() -> None:
    have = defaultdict(lambda: [0, 0, 0, 0, 0])
    for n in shard_numbers():
        zh = read_json(OUT / "zh" / f"{n}.json", {})
        for qid, rec in read_json(OUT / "en" / f"{n}.json", {}).items():
            g = next((x[2] for x in GROUPS if x[0] <= int(qid) <= x[1]), "其他")
            lines = lines_of(rec)
            done = [l for l in lines if l in zh]
            h = have[g]
            h[0] += bool(lines)
            h[1] += bool(lines) and len(done) == len(lines)
            h[2] += len(lines)
            h[3] += len(done)
            h[4] += sum(len(l) for l in lines if l not in zh)
    rows = [(g, *have[g]) for *_, g in GROUPS if g in have]
    rows.append(("合計", *[sum(r[i] for r in rows) for i in range(1, 6)]))
    text = ["# 翻譯進度", "", f"更新時間：{dt.datetime.now():%Y-%m-%d %H:%M}（由 `quest_guides.py status` 產生，不要手改）", "",
            "| 範圍 | 有英文的任務 | 已全部翻好 | 句子 | 已翻 | 還剩英文字元 |", "| :-- | --: | --: | --: | --: | --: |"]
    text += [f"| {g} | {a:,} | {b:,} | {c:,} | {d:,} | {e:,} |" for g, a, b, c, d, e in rows]
    work = sorted((OUT / "work").glob("*.json"))
    text += ["", "## 領走還沒交的批次", ""] + ([f"- {p.name}（{dt.datetime.fromtimestamp(p.stat().st_mtime):%m-%d %H:%M}）" for p in work] or ["沒有"])
    wanted = [i for i in wanted_ids() if todo(i)]
    text += ["", "## 使用者點過、還有英文的任務（優先翻）", "", "、".join(map(str, wanted)) or "沒有"]
    (OUT / "進度.md").write_text("\n".join(text) + "\n", encoding="utf-8")
    print("\n".join(text))


def wanted_ids() -> list[int]:
    p = OUT / "wanted.txt"
    return list(dict.fromkeys(int(l) for l in p.read_text(encoding="utf-8").split() if l.isdigit())) if p.is_file() else []


_cache: dict = {}


def shard(kind: str, n: int) -> dict:
    if (kind, n) not in _cache:
        _cache[kind, n] = read_json(OUT / kind / f"{n}.json", {})
    return _cache[kind, n]


def todo(qid: int, tips: bool = True) -> list[str]:
    rec = shard("en", qid // 1000).get(str(qid))
    zh = shard("zh", qid // 1000)
    return list(dict.fromkeys(l for l in lines_of(rec, tips) if l not in zh)) if rec else []


@contextlib.contextmanager
def lock():
    """兩個 AI 同時領或交時排隊"""
    p = OUT / "lock"
    for _ in range(300):
        try:
            os.close(os.open(p, os.O_CREAT | os.O_EXCL))
            break
        except (FileExistsError, PermissionError):
            with contextlib.suppress(OSError):
                if time.time() - p.stat().st_mtime > 60:
                    p.unlink()
            time.sleep(0.1)
    else:
        sys.exit("另一個程式一直佔著 lock，稍後再試")
    try:
        yield
    finally:
        p.unlink(missing_ok=True)


_parts: dict = defaultdict(list)
_in_quest: dict = defaultdict(list)


def terms_in(text: str, terms: dict, quests: dict) -> dict:
    words = re.findall(r"[^\s]+", text)
    out = {}
    for i in range(len(words)):
        for n in range(1, 7):
            w = " ".join(words[i:i + n]).strip(".,;:!?()\"・").removesuffix("'s")
            if w[:1].isupper() and w in terms:
                out[w] = terms[w]
    # 只寫了名字的最後一段（Rommath → Grand Magister Rommath）
    if not _parts:
        for t in terms:
            if " " in t and len(t) < 40:
                _parts[t.split()[-1]].append(t)
    covered = {w for t in out for w in t.split()}
    for w in words:
        w = w.strip(".,;:!?()\"・").removesuffix("'s")
        if len(w) > 4 and w[0].isupper() and w not in covered and len(_parts.get(w, ())) == 1:
            t = _parts[w][0]
            out[t] = terms[t]
    for i in range(len(words)):
        for n in range(2, 8):
            w = " ".join(words[i:i + n]).strip(".,;:!?()\"・")
            if w in quests:
                out[w] = f"任務「{quests[w]}」"
    # 還是沒有的名字，從任務名找線索（Talanji → Talanji's Mercy）
    if not _in_quest:
        for t in quests:
            for w in set(re.findall(r"[A-Z][\w'’]{4,}", t)):
                _in_quest[w.removesuffix("'s")].append(t)
    covered = {w.removesuffix("'s") for t in out for w in t.split()}
    for w in re.findall(r"(?<=[a-z,] )[A-Z][\w'’]{4,}", text):
        w = w.removesuffix("'s")
        if w not in covered and 0 < len(_in_quest.get(w, ())) <= 15:
            t = min(_in_quest[w], key=len)
            covered.add(w)
            out[t] = f"任務「{quests[t]}」"
    return out


SAY = {
    "Kill": "殺掉{}。", "Kill the": "殺掉{}。", "Slay": "殺掉{}。", "Slay the": "殺掉{}。", "Defeat": "打敗{}。", "Defeat the": "打敗{}。", "Fight": "和{}戰鬥。",
    "Talk to": "和{}說話。", "Talk with": "和{}說話。", "Speak to": "和{}說話。", "Speak with": "和{}說話。", "Speaking with": "和{}說話。", "Speaking to": "和{}說話。",
    "Chat with": "和{}說話。", "Check in with": "找{}談談。", "Listen to": "聽{}說完。", "Meet": "和{}會合。", "Meet with": "和{}會合。", "Follow": "跟著{}走。",
    "Find": "找到{}。", "Find the": "找到{}。", "Rescue": "救出{}。", "Return to": "回到{}那裡。", "Report to": "向{}回報。", "Turn in to": "交任務給{}。",
    "Turn into": "交任務給{}。", "From": "找{}接。", "To": "交給{}。",
}
GO = {k: "前往{}。" for k in ("Go to", "Go to the", "Head to", "Head to the", "Travel to", "Travel to the", "Run to", "Run to the")} | {
    "Fly to": "飛往{}。", "Fly to the": "飛往{}。", "Return to": "回到{}。", "Return to the": "回到{}。", "Head back to": "回到{}。", "Fly back to": "飛回{}。",
    "Back to": "回到{}。", "Enter": "進入{}。", "Enter the": "進入{}。", "At": "在{}。", "Location:": "地點：{}。", "Arrive at": "到達{}。", "Arrive in": "到達{}。"}


def auto() -> None:
    """固定句型、而且名字查得到官方譯名的句子，不用 AI 就能翻"""
    db = sqlite3.connect(f"file:{(ROOT / 'wow_quests_all.sqlite').as_posix()}?mode=ro", uri=True)
    terms = read_json(OUT / "terms.json", {})
    zones = {n for (n,) in db.execute("SELECT name FROM maps WHERE flavor='retail'")}
    zones |= {z.removeprefix("The ") for z in zones}
    verbs = sorted(SAY.keys() | GO.keys(), key=len, reverse=True)

    def translate(line: str) -> str:
        dot = "・" if line.startswith("・") else ""
        body = re.sub(r"[.:]$", "", line.removeprefix("・"))
        verb = next((v for v in verbs if body.startswith(v + " ")), None)
        if not verb:
            return ""
        what = [x for x in re.split(r", and | and |, ", body[len(verb) + 1:]) if x]
        if not what or any(x not in terms for x in what):
            return ""
        table = GO if all(x in zones for x in what) else SAY if not any(x in zones for x in what) else {}
        # 一般名詞（Guard、Prisoner）配到的多半是同名的別種東西
        if table is SAY and any(" " not in x and "'" not in x and x.lower() in common for x in what):
            return ""
        return dot + table[verb].format("、".join(terms[x] for x in what)) if verb in table else ""

    common = Counter(w for n in shard_numbers() for rec in shard("en", n).values() for l in lines_of(rec) for w in set(re.findall(r"(?<= )[a-z]+", l)))
    common = {w for w, c in common.items() if c > 2}
    total = 0
    with lock():
        for n in shard_numbers():
            zh = read_json(OUT / "zh" / f"{n}.json", {})
            new = {l: t for rec in shard("en", n).values() for l in lines_of(rec) if l not in zh and (t := translate(l))}
            total += len(new)
            if new:
                write_json(OUT / "zh" / f"{n}.json", zh | new)
    _cache.clear()
    print(f"固定句型自動翻好 {total:,} 句")


def next_batch(a) -> None:
    with lock():
        taken = {x["quest"] for p in (OUT / "work").glob("*.json") for x in read_json(p, {}).get("quests", [])}
        if a.quest:
            ids = a.quest
        else:
            # 屬於任務線的先翻；同一條任務線的編號多半相連，所以每 1000 個一組由小到大，內容前後連貫
            rest = [(not rec.get("main"), -n, int(i)) for n in shard_numbers() if a.min // 1000 <= n <= a.max // 1000
                    for i, rec in shard("en", n).items() if a.min <= int(i) <= a.max and (rec.get("main") or not a.main_only)]
            ids = wanted_ids() + [i for _, _, i in sorted(rest)]
        terms, quests = read_json(OUT / "terms.json", {}), read_json(OUT / "terms_quests.json", {})
        picked, size, listed = [], 0, set()
        for i in dict.fromkeys(ids):
            lines = [] if i in taken else [l for l in todo(i, not a.steps_only) if l not in listed]
            if not lines:
                continue
            listed.update(lines)
            rec = shard("en", i // 1000)[str(i)]
            picked.append({"quest": i, "name": rec.get("zh") or rec["en"], "name_en": rec["en"], "zone": rec.get("zone", ""),
                           "terms": terms_in(" . ".join(lines), terms, quests), "lines": [{"en": l, "zh": ""} for l in lines]})
            size += sum(map(len, lines))
            if len(picked) >= a.n or size > a.chars:
                break
        if not picked:
            sys.exit("這個範圍沒有要翻的了")
        who = re.sub(r"[^\w-]", "", a.who) or "ai"
        path = OUT / "work" / f"{dt.datetime.now():%m%d-%H%M%S}-{who}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps({"who": who, "quests": picked}, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"{path}\n{len(picked)} 個任務、{sum(len(p['lines']) for p in picked)} 句、{size:,} 個英文字元。把每一句的 zh 填好後執行 put")


def problem(en: str, zh: str) -> str:
    """翻譯明顯有問題就說原因"""
    if not CJK.search(zh):
        return "沒有中文"
    if bad := sorted(filter(simplified, set(zh))):
        return f"有簡體字：{''.join(bad)}"
    lost = Counter(re.findall(r"\d+(?:\.\d+)?", en.replace(",", ""))) - Counter(re.findall(r"\d+(?:\.\d+)?", zh.replace(",", "")))
    if lost:
        return f"少了數字：{'、'.join(lost)}"
    if len(zh) > len(en) * 1.5 + 20 or len(zh) < len(en) * 0.12:
        return "長度和原文差太多，可能漏翻或多寫"
    if "\n" in zh or "\t" in zh:
        return "不要換行"
    return ""


def put(path: Path) -> None:
    path = path if path.is_file() else OUT / path
    work = json.loads(path.read_text(encoding="utf-8-sig"))
    good, bad, empty = {}, [], 0
    for x in work["quests"]:
        n = int(x["quest"]) // 1000
        real = set(lines_of(shard("en", n).get(str(x["quest"]), {})))
        for l in x["lines"]:
            en, zh = l["en"], l["zh"].strip()
            if not zh:
                empty += 1
            elif en not in real:
                bad.append((x["quest"], "英文原句被改過，請不要動 en", en))
            elif why := problem(en, zh):
                bad.append((x["quest"], why, zh))
            else:
                good[en] = zh
    with lock():
        # 同一句在別的任務也有就一起套用
        for n in shard_numbers():
            if hit := {l for rec in shard("en", n).values() for l in lines_of(rec) if l in good}:
                write_json(OUT / "zh" / f"{n}.json", read_json(OUT / "zh" / f"{n}.json", {}) | {l: good[l] for l in sorted(hit)})
    _cache.clear()
    print(f"收下 {len(good)} 句，沒翻 {empty} 句，退回 {len(bad)} 句")
    for b in bad:
        print("  退回", *b)
    if bad or empty:
        print("把上面的改好再 put 一次（收下的不用重翻）；要放棄這一批就刪掉這個檔")
    elif path.parent == OUT / "work":
        (OUT / "done").mkdir(exist_ok=True)
        path.replace(OUT / "done" / path.name)


def main() -> None:
    for s in (sys.stdout, sys.stderr):
        s.reconfigure(encoding="utf-8")
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("build")
    sub.add_parser("after")
    sub.add_parser("status")
    sub.add_parser("auto")
    n = sub.add_parser("next")
    n.add_argument("--who", required=True)
    n.add_argument("--n", type=int, default=25)
    n.add_argument("--chars", type=int, default=12000, help="一批最多幾個英文字元")
    n.add_argument("--main-only", action="store_true", help="只拿屬於任務線的任務")
    n.add_argument("--quest", type=int, nargs="*")
    n.add_argument("--min", type=int, default=1)
    n.add_argument("--max", type=int, default=99999)
    n.add_argument("--steps-only", action="store_true", help="先只翻步驟，不翻注意事項")
    sub.add_parser("put").add_argument("file", type=Path)
    a = p.parse_args()
    if a.cmd == "build":
        build()
    elif a.cmd == "after":
        after()
    elif a.cmd == "status":
        status()
    elif a.cmd == "auto":
        auto()
    elif a.cmd == "next":
        next_batch(a)
    else:
        put(a.file)


if __name__ == "__main__":
    main()
