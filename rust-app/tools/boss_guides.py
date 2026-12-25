#!/usr/bin/env python3
"""把本機的副本首領資料整理成主控台讀的格式（boss_data.rs）。

    python boss_guides.py [資料夾]      預設 D:/WoW-Quest-Guides

只讀 wow_boss_guides.sqlite 與 sources/wago_zhtw_journal/Spell.csv，結果寫到 s31/boss/。
自己補的重點放 s31/boss_extra.json（有就讀）：{"首領編號": {"tip": "…", "tank": ["…"], "heal": [], "dps": [], "all": []}}，寫了的欄位會取代原本的。
資料在使用者自己的電腦，不放進專案。原始資料更新後重跑一次即可。
"""
import collections
import csv
import json
import re
import shutil
import sqlite3
import sys
from pathlib import Path

HAN = re.compile("[\u4e00-\u9fff]")
# 遊戲會換成數字的代碼：$123s1、$d、${...}、$/10;s1
NUM = r"\$(?:%?\{[^}]*\}(?:\.\d)?|[/*]\d+;\d*[a-zA-Z]\d*|%?\d*[a-zA-Z]+\d*(?:%)?)"
ROLE = {"坦克": "tank", "Tank": "tank", "治療者": "heal", "Healers": "heal", "傷害輸出": "dps", "Damage Dealers": "dps"}
WHOLE = {"概況說明", "概覽", "Overview", ""}
NOTE_ROLE = {"tank": "tank", "healer": "heal", "dps": "dps"}


def cleaner(desc):
    def clean(t, depth=0):
        t = t.replace("\r", "")
        t = re.sub(r"\$@spelldesc(\d+)", lambda m: clean(desc.get(m[1], ""), depth + 1) if depth < 3 else "", t)
        t = re.sub(r"\$@\w+", "", t)
        t = re.sub(r"\|c[0-9a-fA-F]{8}|\|r|\|T[^|]*\|t|\|A[^|]*\|a", "", t)
        t = re.sub(r"\|H[^|]*\|h(.*?)\|h", r"\1", t)
        t = re.sub(r"\$bullet;?", "・", t, flags=re.I)
        # 難度條件 $?diff1|diff2[甲][乙]：留字多的那一段。技能名稱也用 []，先換掉
        old = None
        while old != t:
            old = t
            t = re.sub(r"(\$\?[^\[\]]*|\])\[([^\[\]$]{1,16})\](?=[^\[\]]*\])", lambda m: m[0] if m[1] != "]" else m[0], t)
            t = re.sub(r"\$\?[^\[\]。，]*\[([^\[\]]*)\](?:\?[^\[\]]*\[([^\[\]]*)\])*(?:\[([^\[\]]*)\])?", lambda m: max((g or "" for g in m.groups()), key=len), t)
            t = re.sub(r"(\$\?(?:[^\[\]]|\[[^\[\]]*\])*?)?\[([^\[\]。，：；\n]{1,16})\]", lambda m: (m[1] or "") + "「" + m[2] + "」" if not (m[1] or "").endswith(("|", "?")) else m[0], t) if "$?" not in t else re.sub(r"(?<=[\u4e00-\u9fff，。、])\[([^\[\]。，：；\n$]{2,16})\]", r"「\1」", t)
        t = re.sub(r"\$\?\S*?(?=\[)|\$\[\S*|\$\]", "", t)
        t = re.sub(r"[\[\]]", "", t)
        for a, b in [
            (r"每隔?" + NUM + r"\s*(?:秒)?", "每隔幾秒"),
            (r"在?" + NUM + r"\s*(?:秒)?(?:後|之後)", "幾秒後"),
            (r"在" + NUM + r"\s*(?:秒)?內", "在幾秒內"),
            (r"[，,]?(?:總共|共)?(?:持續|為期|維持)" + NUM + r"\s*秒?", ""),
            (r"(?:半徑)?" + NUM + r"\s*碼(?:範圍)?(?:之?內|以內)?的?", "附近的"),
            (r"半徑" + NUM + "範圍內", "附近"),
            (NUM + r"\s*點", ""),
            (r"[，,]?(?:最多)?(?:可以?)?堆疊(?:最多)?" + NUM + "[次層]", "，可以疊加"),
            (r"(提高|降低|減少|增加|縮短|延長|回復|恢復)" + NUM + r"\s*%?", r"\1"),
            (NUM + r"\s*%的?", "一部分"),
            (NUM + "([名個位隻])", r"數\1"),
            (NUM + "([次層發道波])", r"數\1"),
            (NUM, ""),
            (r"[A-Za-z]+>%", "一部分"),
            (r"\$\S?", ""),
            (r"\|\d?[^|;]*;?", ""),
            ("附近的(?:附近的)+", "附近的"),
            ("附近的(?:附近)?(?=[，。、；]|$)", "附近"),
            ("附近的附近", "附近"),
            (r"。+[，、；]", "，"),
            ("「「([^「」]*)」([^「」]*)」", r"「\1\2」"),
            (r"，(?=[，。；、])", ""),
            (r"。+", "。"),
            (r"[ \t]+", " "),
            (r"(?<=[\u4e00-\u9fff，。、」]) (?=[\u4e00-\u9fff「])", ""),
            (r"\n\s*\n+", "\n"),
        ]:
            t = re.sub(a, b, t)
        # 同一句重複的、整句還是英文的不要
        rows = [x.strip() for x in t.split("\n")]
        return "\n".join(x for x in dict.fromkeys(rows) if x and len(re.findall("[A-Za-z]", x)) <= 2 * len(HAN.findall(x)))

    return clean


def main():
    root = Path(sys.argv[1] if len(sys.argv) > 1 else "D:/WoW-Quest-Guides")
    csv.field_size_limit(10**8)
    with open(root / "sources/wago_zhtw_journal/Spell.csv", encoding="utf-8-sig", newline="") as f:
        clean = cleaner({r["ID"]: r["Description_lang"] for r in csv.DictReader(f)})
    mine = root / "s31" / "boss_extra.json"
    mine = json.loads(mine.read_text(encoding="utf-8-sig")) if mine.exists() else {}
    db = sqlite3.connect(f"file:{(root / 'wow_boss_guides.sqlite').as_posix()}?mode=ro", uri=True)
    db.row_factory = sqlite3.Row

    def q(s):
        return [dict(r) for r in db.execute(s)]

    tables = {r["name"] for r in q("select name from sqlite_master")}
    extra = {r["encounter_id"]: r for r in q("select * from boss_tactics_supplement")} if "boss_tactics_supplement" in tables else {}
    tips = {r["encounter_id"]: r for r in q("select * from boss_quick_tips")} if "boss_quick_tips" in tables else {}
    sections = collections.defaultdict(list)
    for s in q("select * from encounter_sections order by encounter_id,order_index,id"):
        sections[s["encounter_id"]].append(s)
    bosses = collections.defaultdict(list)
    for e in q("select * from encounters order by order_index,id"):
        bosses[e["instance_id"]].append(e)

    stat = collections.Counter()

    def lines(body):
        out = [clean(x).lstrip("・•- ").strip() for x in re.split(r"\n|\$bullet;?|・", body)]
        return [x for x in out if HAN.search(x)]

    def boss(e):
        b = {"id": e["id"], "n": e["name"], "tip": "", "o": "", "tank": [], "heal": [], "dps": [], "all": [], "skills": [], "auto": False, "from": []}
        i = e["id"]
        seen = set()
        for s in sections[i]:
            if s["type"] == 3:
                role = ROLE.get(s["title"])
                if role:
                    b[role] += lines(s["body"])
                elif s["title"] in WHOLE and not b["o"]:
                    b["o"] = "\n".join(lines(s["body"]))
                continue
            title, body = clean(s["title"]), clean(s["body"])
            if not HAN.search(body):
                body = ""
            if not HAN.search(title) or (title, body) in seen or (not body and s["type"] != 0):
                continue
            seen.add((title, body))
            b["skills"].append([title, json.loads(s["tags_json"]), body])
        if b["skills"] or b["o"]:
            b["from"].append("遊戲內建地城導覽手冊")
        # 名稱一樣的技能只留說明最長的
        best = {}
        for s in b["skills"]:
            if s[2] and len(s[2]) > len(best.get(s[0], ["", [], ""])[2]):
                best[s[0]] = s
        b["skills"] = [s for s in b["skills"] if s[2] and best[s[0]] is s]

        if i in extra and not (b["tank"] or b["heal"] or b["dps"]):
            x = extra[i]
            b["o"] = x["overview"].strip() or b["o"]
            for k, f in (("tank", "tank_json"), ("heal", "healer_json"), ("dps", "dps_json"), ("all", "general_json")):
                b[k] = [str(t).strip() for t in json.loads(x[f]) if str(t).strip()]
            b["from"].append("Warcraft Wiki 整理")
        if i in tips:
            b["tip"] = tips[i]["summary_zh"].strip()
            b["from"].append(tips[i]["source"].split("/")[0])
            if not (b["tank"] or b["heal"] or b["dps"]):
                for n in json.loads(tips[i]["notes_json"]):
                    if HAN.search(n.get("text", "")):
                        b[NOTE_ROLE.get(n.get("role"), "all")].append(("打斷：" if n.get("role") == "interrupt" else "") + n["text"].strip())
        if str(i) in mine:
            b.update({k: v for k, v in mine[str(i)].items() if k in ("tip", "o", "tank", "heal", "dps", "all")})
            b["from"].append("自行補充")
        if not (b["tip"] or b["tank"] or b["heal"] or b["dps"] or b["all"]):
            named = lambda t: "、".join(f"「{s[0]}」" for s in b["skills"] if t in s[1])
            for t, k, say in (("致命", "all", "最危險的技能：{}"), ("可中斷", "all", "看到要打斷：{}"), ("坦克", "tank", "注意：{}"), ("治療", "heal", "準備補血：{}"), ("輸出", "dps", "注意：{}"), ("重要", "all", "重要技能：{}")):
                if named(t):
                    b[k].append(say.format(named(t)))
                    b["auto"] = True
        stat["自動整理" if b["auto"] else "有重點" if b["tip"] or b["dps"] or b["all"] else "只有技能"] += 1
        stat["完全沒內容"] += not (b["skills"] or b["o"] or b["tip"] or b["dps"])
        return b

    def score(b):
        return bool(b["dps"]), len(b["skills"])

    out = root / "s31" / "boss"
    tmp = root / "s31" / "boss.tmp"
    shutil.rmtree(tmp, ignore_errors=True)
    tmp.mkdir(parents=True)
    index = {"tiers": [], "inst": {}, "enc": collections.defaultdict(list)}
    for inst in q("select * from instances"):
        rows = bosses[inst["id"]]
        # 同一個副本裡現代版（1 一般、2 英雄）和舊版（0）混在一起時，舊版排後面並註明
        mixed = any(e["difficulty_mask"] in (1, 2, 3) for e in rows)
        old = lambda e: mixed and e["difficulty_mask"] == 0
        done, order = {}, []
        for e in sorted(rows, key=lambda e: (old(e), e["order_index"], e["id"])):
            b = boss(e)
            if old(e):
                b["n"] += "（舊版）"
                stat["舊版：" + inst["name"]] += 1
            enc = [e["dungeon_encounter_id"]] if e["dungeon_encounter_id"] > 0 else []
            if e["name"] in done and not old(e):         # 一般與英雄各一份：合成一個
                p = done[e["name"]]
                p["enc"] += [x for x in enc if x not in p["enc"]]
                if score(b) > score(p):
                    p.update({k: v for k, v in b.items() if k != "id"})
                continue
            b["enc"] = enc
            done[b["n"]] = b
            order.append(b)
        if not order:
            continue
        # 野外首領沒有固定的地圖，不自動顯示
        world = inst["flags"] & 2 or inst["map_id"] <= 0 or inst["name"] == "德拉諾"
        index["inst"][inst["id"]] = {"n": inst["name"], "t": inst["instance_type_label"], "map": 0 if world else inst["map_id"], "b": [[b["id"], b["n"]] for b in order]}
        for b in order:
            for x in b.pop("enc"):
                index["enc"][x].append(b["id"])
        (tmp / f"{inst['id']}.json").write_text(json.dumps(order, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    for t in q("select * from tiers order by expansion=9000 desc,expansion,id"):
        ids = [r["instance_id"] for r in q(f"select instance_id from tier_instances x join instances i on i.id=x.instance_id where tier_id={t['id']} order by i.instance_type<>1,x.order_index,i.id")]
        ids = [i for i in dict.fromkeys(ids) if i in index["inst"]]
        if ids:
            index["tiers"].append([t["name"], ids])
    (tmp / "index.json").write_text(json.dumps(index, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    shutil.rmtree(out, ignore_errors=True)
    tmp.rename(out)
    print(len(index["inst"]), "個副本", sum(len(v["b"]) for v in index["inst"].values()), "個首領", dict(stat))


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
