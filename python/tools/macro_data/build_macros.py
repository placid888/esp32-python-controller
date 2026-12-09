"""產生 wow-addon/ESP32AssistBlocks/ESP32AssistBlocks_MacrosData.lua。

用法（需 wago.tools 12.1.7 DB2 CSV：SpellName、SpellName_enUS…，目錄由 WOW_DB2_DIR 指定）：
    python tools/macro_data/build_macros.py
巨集原始資料在 macros_src.py；{English Name} 會換成台服技能名稱，查不到直接報錯。
"""
import re
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'talent_data'))
sys.path.insert(0, str(HERE))

import db  # noqa: E402
import macros_src as src  # noqa: E402

OUT = HERE.parents[2] / 'wow-addon' / 'ESP32AssistBlocks' / 'ESP32AssistBlocks_MacrosData.lua'
TOKEN = re.compile(r'\{([^{}]+)\}')

EN_IDS = {}
for _sid, _n in db.EN.items():
    EN_IDS.setdefault(_n.lower(), []).append(_sid)

# 寵物／雕像等不在職業技能池的名稱：用全資料庫最常見的台服譯名
GLOBAL_OK = {'Claw', 'Bite', 'Smack', 'Spell Lock', 'Axe Toss', 'Leap', 'Black Ox Statue', 'Black Attunement',
             'Bronze Attunement', 'Demonic Circle: Teleport', 'Transcendence: Transfer'}

# 標題／介紹裡常見的「非台服」技能叫法 → 英文名，產生時換成台服正式名稱
FIX_TEXT = {
    'mage': {'閃光術': 'Shimmer', '閃現術': 'Blink', '稜光屏障': 'Prismatic Barrier', '熾焰屏障': 'Blazing Barrier',
             '燃燒': 'Combustion', '隕石術': 'Meteor', '移除詛咒': 'Remove Curse', '冰霜之環': 'Ring of Frost'},
    'hunter': {'反制射擊': 'Counter Shot', '口套': 'Muzzle', '殺戮命令': 'Kill Command', '倒刺射擊': 'Barbed Shot',
               '亂射': 'Volley', '焦油陷阱': 'Tar Trap', '束縛射擊': 'Binding Shot'},
    'warrior': {'天神下凡': 'Avatar', '援護': 'Intervene', '風暴之錘': 'Storm Bolt'},
    'paladin': {'法術護衛祝福': 'Blessing of Spellwarding'},
    'rogue': {'死亡印記': 'Deathmark', '抓鉤': 'Grappling Hook', '毒刃': 'Shiv'},
    'warlock': {'斧頭投擲': 'Axe Toss', '痛苦災厄': 'Agony', '惡魔傳送門': 'Demonic Gateway', '靈魂燃燒': 'Soulburn',
                '燃燒衝刺': 'Burning Rush'},
    'druid': {'迎頭痛擊': 'Skull Bash', '日光術': 'Solar Beam', '自然治癒': "Nature's Cure", '移除腐化': 'Remove Corruption',
              '百花齊放': 'Efflorescence', '厄索克之旋': "Ursol's Vortex", '群體纏繞': 'Mass Entanglement',
              '蠻力猛擊': 'Mighty Bash', '天體連線': 'Celestial Alignment', '群星殞落': 'Starfall'},
    'priest': {'淨化疾病': 'Purify Disease', '淨化術': 'Purify', '能量灌注': 'Power Infusion', '聖言術：聖化': 'Holy Word: Sanctify',
               '聖言術：寧靜': 'Holy Word: Serenity', '消散': 'Fade', '群體驅散': 'Mass Dispel'},
    'shaman': {'電能圖騰': 'Capacitor Totem', '疾風圖騰': 'Wind Rush Totem', '地握圖騰': 'Earthgrab Totem',
               '地握': 'Earthgrab Totem', '治療之雨': 'Healing Rain', '淨化之魂': 'Cleanse Spirit', '熔岩爆擊': 'Lava Lash',
               '治療之湧': 'Healing Surge', '淨化術（敵方增益）': 'Purge'},
    'death_knight': {'黑暗命令': 'Dark Command', '反魔法領域': 'Anti-Magic Zone', '窒息（': 'Asphyxiate',
                     '冰龍之怒': "Frostwyrm's Fury", '爆發（穢邪）': 'Outbreak', '靈魂收割': 'Soul Reaper',
                     '黑暗變形': 'Dark Transformation'},
    'monk': {'癱瘓': 'Paralysis', '平心之環': 'Ring of Peace', '化毒': 'Detox', '猛虎之欲': "Tiger's Lust", '活血術': 'Vivify',
             '復甦之霧': 'Renewing Mist', '碎玉閃電': 'Crackling Jade Lightning', '猛虎掌': 'Tiger Palm',
             '蒼龍拳': 'Fists of Fury', '旭日東昇踢': 'Rising Sun Kick'},
    'demon_hunter': {'瓦解': 'Disrupt', '禁錮': 'Imprison', '疾影': 'Blur', '獵殺': 'The Hunt', '烈焰符印': 'Sigil of Flame',
                     '悲苦符印': 'Sigil of Misery', '煉獄打擊': 'Infernal Strike', '烈火烙印': 'Fiery Brand',
                     '虛空射線': 'Void Ray'},
    'evoker': {'鎮壓': 'Quell', '燒灼之焰': 'Cauterizing Flame', '深度呼吸': 'Deep Breath', '裂解': 'Disintegrate',
               '翡翠綻放': 'Emerald Blossom', '青翠擁抱': 'Verdant Embrace', '時光螺旋': 'Time Spiral', '龍怒': 'Dragonrage',
               '先知': 'Prescience', '黑色調和': 'Black Attunement', '青銅調和': 'Bronze Attunement',
               '活化烈焰': 'Living Flame', '噴發': 'Eruption'},
}


def fix_text(class_id, text):
    """把介紹文字裡的非正式名稱換成台服名稱；括號類 key（例如「窒息（」）保留括號。"""
    for wrong in sorted(FIX_TEXT.get(class_id, {}), key=len, reverse=True):
        if wrong in text:
            tw, _ = resolve(class_id, FIX_TEXT[class_id][wrong])
            keep = '（' if wrong.endswith('（') else ''
            if wrong.endswith('）'):
                keep = wrong[wrong.index('（'):]
            text = text.replace(wrong, tw + keep)
    return text


def resolve(class_id, en):
    """英文技能名 → (台服名稱, spell ID)。"""
    ids = EN_IDS.get(en.lower(), [])
    pool = db.class_spell_pool(class_id)
    inpool = [i for i in ids if i in pool and db.TW.get(i)]
    if inpool:
        # 同名多個 ID：優先有學習等級（玩家技能）的，再取台服名稱最常見的
        tw = Counter(db.TW[i] for i in inpool).most_common(1)[0][0]
        best = sorted((i for i in inpool if db.TW[i] == tw), key=lambda i: (i not in db.BASE_LEVEL, i))[0]
        return tw, best
    if en in GLOBAL_OK:
        named = [i for i in ids if db.TW.get(i)]
        if named:
            tw = Counter(db.TW[i] for i in named).most_common(1)[0][0]
            return tw, min(i for i in named if db.TW[i] == tw)
    raise KeyError(f'{class_id}: 找不到技能「{en}」')


def utf8_len(s):
    return len(s.encode('utf-8'))


def build_entry(class_id, m, spec_names):
    first_id = None

    def sub(mt):
        nonlocal first_id
        tw, sid = resolve(class_id, mt.group(1))
        if first_id is None:
            first_id = sid
        return tw

    body = TOKEN.sub(sub, m['body']) if class_id else m['body']
    if utf8_len(body) > 255:
        raise ValueError(f'{m["name"]} 巨集內容 {utf8_len(body)} bytes 超過 255')
    if utf8_len(m['name']) > 16:
        raise ValueError(f'{m["name"]} 名稱超過 16 bytes')
    spec = '全專精' if not m['spec'] else '、'.join(spec_names[i] for i in m['spec'])
    title, desc = (fix_text(class_id, m['title']), fix_text(class_id, m['desc'])) if class_id else (m['title'], m['desc'])
    return {
        'name': m['name'], 'title': title, 'desc': desc, 'body': body, 'spec': spec,
        'specIdx': [i + 1 for i in (m['spec'] or [])], 'src': m['src'], 'spellId': m['spell'] or first_id,
    }


def lua_str(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n') + '"'


def lua_entry(e):
    lines = ['        {']
    for k in ('name', 'title', 'spec', 'src', 'desc', 'body'):
        lines.append(f'            {k} = {lua_str(e[k])},')
    if e['specIdx']:
        lines.append('            specIdx = { ' + ', '.join(map(str, e['specIdx'])) + ' },')
    if e['spellId']:
        lines.append(f'            spellId = {e["spellId"]},')
    lines.append('        },')
    return lines


LABELS = [('COMMON', '全職業通用'), ('MAGE', '法師'), ('HUNTER', '獵人'), ('WARRIOR', '戰士'), ('PALADIN', '聖騎士'),
          ('ROGUE', '盜賊'), ('WARLOCK', '術士'), ('DRUID', '德魯伊'), ('PRIEST', '牧師'), ('SHAMAN', '薩滿'),
          ('DEATHKNIGHT', '死亡騎士'), ('MONK', '武僧'), ('DEMONHUNTER', '惡魔獵人'), ('EVOKER', '喚能師')]
SRC_LABEL = {'method': 'Method.gg 12.1.7 指南', 'wowhead': 'Wowhead（12.0.7 新語法）', 'eab': 'ESP32AssistBlocks 整理'}


def build():
    data = {'COMMON': [build_entry(None, m, {}) for m in src.COMMON]}
    for key, (class_id, items) in src.CLASSES.items():
        specs = {oi: n for oi, (_sid, n) in db.SPECS_BY_CLASS[db.CLASS_WOWID[class_id]].items()}
        entries = [build_entry(class_id, m, specs) for m in items]
        names = [e['name'] for e in entries]
        dup = [n for n, c in Counter(names).items() if c > 1]
        if dup:
            raise ValueError(f'{key} 巨集名稱重複：{dup}')
        data[key] = entries
    return data


def render(data):
    total = sum(len(v) for k, v in data.items() if k != 'COMMON')
    out = ['-- ESP32AssistBlocks_MacrosData.lua',
           '-- 由 python/tools/macro_data/build_macros.py 產生，請改 macros_src.py 後重新產生，不要手改本檔。',
           f'-- 內建巨集：通用 {len(data["COMMON"])} 個＋13 職業 {total} 個（Midnight 12.1.7，技能名稱取自台服 DB2）',
           'local _, NS = ...', '', 'NS.CLASS_LABELS = {']
    out += [f'    {k} = {lua_str(v)},' for k, v in LABELS]
    out += ['}', '', 'NS.CLASS_ORDER = {', '    ' + ', '.join(lua_str(k) for k, _ in LABELS) + ',', '}', '',
            'NS.MACRO_SOURCES = {']
    out += [f'    {k} = {lua_str(v)},' for k, v in SRC_LABEL.items()]
    out += ['}', '',
            '-- 欄位：name 快捷列名稱（≤16 bytes）、title 標題、spec 適用專精、specIdx 專精序號（空 = 全專精）、',
            '-- src 來源、desc 介紹、body 巨集內容（≤255 bytes）、spellId 圖示用技能 ID',
            'NS.BUILTIN_MACROS = {']
    for k, _ in LABELS:
        out.append(f'    {k} = {{')
        for e in data[k]:
            out += lua_entry(e)
        out.append('    },')
    out.append('}')
    return '\n'.join(out) + '\n'


def main():
    data = build()
    OUT.write_bytes(render(data).encode('utf-8'))
    print(f'寫入 {OUT}（通用 {len(data["COMMON"])}，職業 {sum(len(v) for k, v in data.items() if k != "COMMON")}）')


if __name__ == '__main__':
    main()
