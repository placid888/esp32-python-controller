"""全職業（13 職業 × 40 專精，含盜賊 Lv.1~9 新手期）WoW 12.1 Midnight 循環邏輯預設與 /eab 色塊規則產生器。

設計原則：
1. 技能名稱與解鎖等級完全對齊 wow_spellbook.py（已通過 wago.tools DB2 12.1.7.71319 驗證，絕不使用過時技能）。
2. 每個職業／專精只宣告自己真正用到的控制項（如連擊點、聖能、靈魂碎片、真氣、精華、怒氣、集中值、觸發發光、潛行起手、斬殺血量、防連發），
   介面依 (class_id, spec_id, level) 動態渲染，完全不混入其他職業或專精的設定。
3. 產出的規則直接對應遊戲插件 ESP32AssistBlocks_ActionBar.lua 的 specRules 欄位，並可輸出成 ESP32AssistBlocks_Pending.lua
   供遊戲內 /reload 一鍵同步快捷列與 /eab 色塊條件。
"""

from __future__ import annotations

import copy
import json
import re
import time
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any

import class_registry
import eab_sync
import game_bindings
import profile_store as store
import reflex_guard
import settings_backup
import wow_spellbook
from skill_model import SKILL_PRIORITY, TACTICAL_SKILL_SLOTS, format_skill_priority, skill_command


# 各職業在分頁標題顯示的簡潔圖示
CLASS_ICONS: dict[str, str] = {
    'rogue': '🗡️',
    'hunter': '🏹',
    'warrior': '⚔️',
    'mage': '❄️',
    'paladin': '🛡️',
    'warlock': '🔥',
    'druid': '🌿',
    'priest': '✨',
    'shaman': '⚡',
    'death_knight': '💀',
    'monk': '🥋',
    'demon_hunter': '😈',
    'evoker': '🐉',
}

# 盜賊 Lv.1~9 尚未選專精時的 12.1.7 DB2 驗證新手配鍵（鍵 2 伏擊、鍵 3 剔骨、鍵 6 邪惡攻擊）
ROGUE_STARTER_SLOTS: tuple[dict[str, Any], ...] = (
    {'key': '2', 'name': '伏擊', 'id': 8676, 'unlock_level': 4, 'role': 'stealth_opener'},
    {'key': '3', 'name': '剔骨', 'id': 196819, 'unlock_level': 2, 'role': 'finisher'},
    {'key': '6', 'name': '邪惡攻擊', 'id': 1752, 'unlock_level': 1, 'role': 'builder'},
)

# 每個專精的預設控制項定義：
# kind: 'int' (spinbox) | 'bool' (checkbutton) | 'choice' (combobox)
@dataclass(frozen=True)
class LogicKnob:
    """單一專精專屬的循環調整項目（純資料描述）。"""
    key: str
    label: str
    kind: str  # 'int' | 'bool' | 'choice'
    default: Any
    min_val: int = 0
    max_val: int = 100
    unit: str = ''
    hint: str = ''
    choices: tuple[tuple[str, str], ...] = ()


@dataclass(frozen=True)
class SpecLogicDefinition:
    """單一專精的循環摘要、可調參數與 1~0 格規則對照。"""
    summary: str
    knobs: tuple[LogicKnob, ...] = ()
    # 每個槽位（1..10）的規則工廠描述：key 為 '1'..'9','0'，value 為規則模板字典
    # 支援動態參照 knob 值（例如 {'secMin': '@finisher_cp'}）
    slot_templates: dict[str, dict[str, Any]] = field(default_factory=dict)
    # 建議排除於一般輸出燈號外的鍵（例如斷法、保命、藥瓶），對應 exclude_utility_keys=True
    utility_keys: tuple[str, ...] = ()
    # 是否顯示獵人既有「鋒銳射擊」／「獵人印記」區塊
    show_hunter_barbed: bool = False
    show_hunter_mark: bool = False
    # 預設開戰模式（None 表示維持使用者設定）
    default_combat_mode: str | None = None
    # 補師放在 1~6 的治療技能（技能名稱）：單刷時亮燈就按會浪費在滿血自己身上，
    # 預設不參與一般輸出（knob exclude_heal_keys），小隊補血由「AoE 與小隊補血」頁的 7~0 負責
    heal_keys: tuple[str, ...] = ()


def _cp_knob(default: int = 4, label: str = '終結技最低連擊點') -> LogicKnob:
    return LogicKnob('finisher_cp', label, 'int', default, 1, 6, '星', '存滿此星數才亮綠燈施放終結技')


def _pwr_knob(key: str, label: str, default: int, max_val: int = 100, unit: str = '') -> LogicKnob:
    return LogicKnob(key, label, 'int', default, 0, max_val, unit)


def _sec_knob(key: str, label: str, default: int, max_val: int = 6, unit: str = '') -> LogicKnob:
    return LogicKnob(key, label, 'int', default, 1, max_val, unit)


def _exec_knob(default: int = 20) -> LogicKnob:
    return LogicKnob('execute_hp', '斬殺目標血量門檻', 'int', default, 10, 35, '%', '目標血量低於此值才亮斬殺燈')


def _bool_knob(key: str, label: str, default: bool = True, hint: str = '') -> LogicKnob:
    return LogicKnob(key, label, 'bool', default, hint=hint)


def _choice_knob(
    key: str,
    label: str,
    default: str,
    choices: tuple[tuple[str, str], ...],
    hint: str = '',
) -> LogicKnob:
    return LogicKnob(key, label, 'choice', default, hint=hint, choices=choices)


# ===== 全 13 職業 × 40 專精 12.1 Midnight 邏輯定義表 =====
SPEC_LOGIC: dict[tuple[str, str], SpecLogicDefinition] = {
    # ---------------- 盜賊 (Rogue) ----------------
    ('rogue', 'outlaw'): SpecLogicDefinition(
        summary='暴徒循環：鍵 6 邪惡攻擊存星 → 滿星打鍵 4 正中眉心／鍵 5 抹殺(剔骨)；鍵 3 手槍射擊只在免費發光時搶按；鍵 1 劍刃亂舞內建防連發。',
        knobs=(
            _cp_knob(4),
            _bool_knob('proc_glow_only', '手槍射擊限「機會」發光才按', True),
            _bool_knob('dot_lock_enable', '劍刃亂舞啟用 10 秒防連發', True),
            _bool_knob('exclude_utility_keys', '鍵 7/9/0 保命與斷法不參與一般輸出', True),
        ),
        slot_templates={
            '劍刃亂舞': {'dotLockSec': '@dot_lock_10'},
            '手槍射擊': {'requireGlow': '@proc_glow_only'},
            '正中眉心': {'secMin': '@finisher_cp'},
            '抹殺': {'secMin': '@finisher_cp'},
        },
        utility_keys=('7', '9', '0'),
        default_combat_mode='manual_first_hit',
    ),
    ('rogue', 'assassination'): SpecLogicDefinition(
        summary='刺殺循環：鍵 3 絞喉起手掛流血 → 鍵 4 截肢存星 → 滿星先掛鍵 2 割裂、再打鍵 1 毒化(剔骨)；鍵 6 死印與第二排王禍 CD 到就開。',
        knobs=(
            _cp_knob(4),
            _bool_knob('dot_lock_enable', '割裂(16秒)與絞喉(12秒)啟用防連發', True),
            _bool_knob('exclude_utility_keys', '鍵 7 腳踢與鍵 9/0 保命不參與一般輸出', True),
        ),
        slot_templates={
            '毒化': {'secMin': '@finisher_cp'},
            '割裂': {'secMin': '@finisher_cp', 'dotLockSec': '@dot_lock_16'},
            '絞喉': {'dotLockSec': '@dot_lock_12'},
        },
        utility_keys=('7', '9', '0'),
        default_combat_mode='manual_first_hit',
    ),
    ('rogue', 'subtlety'): SpecLogicDefinition(
        summary='敏銳循環：潛行／鍵 1 暗影之舞期間用鍵 2 暗影打擊高傷集星，平時鍵 5 背刺存星 → 滿星打鍵 4 幻影秘技／鍵 3 剔骨。',
        knobs=(
            _cp_knob(4),
            _bool_knob('stealth_only_opener', '暗影打擊限潛行／暗影之舞才亮燈', True),
            _bool_knob('exclude_utility_keys', '鍵 7/9/0 保命與斷法不參與一般輸出', True),
        ),
        slot_templates={
            '暗影打擊': {'stealthOnly': '@stealth_only_opener'},
            '剔骨': {'secMin': '@finisher_cp'},
            '幻影秘技': {'secMin': '@finisher_cp'},
        },
        utility_keys=('7', '9', '0'),
        default_combat_mode='manual_first_hit',
    ),

    # ---------------- 獵人 (Hunter) ----------------
    ('hunter', 'beast_mastery'): SpecLogicDefinition(
        summary='野獸控制（12.1）：狂野怒火爆發 → 擊殺命令 → 黑蝕箭發光 → 鋒銳射擊維持狂亂 → 眼鏡蛇射擊保留集中值。',
        knobs=(
            _pwr_knob('spender_pwr_min', '眼鏡蛇射擊最低集中值', 50, 120, '集中'),
            _bool_knob('proc_glow_only', '黑蝕箭限觸發發光優先按', False),
        ),
        slot_templates={
            '黑蝕箭': {'requireGlow': '@proc_glow_only'},
            '眼鏡蛇射擊': {'pwrMin': '@spender_pwr_min'},
        },
        show_hunter_barbed=True,
        show_hunter_mark=True,
    ),
    ('hunter', 'marksmanship'): SpecLogicDefinition(
        summary='射擊（12.1）：強擊爆發 → 瞄準射擊主力 → 擊殺射擊／黑蝕箭斬殺 → 急速射擊回能 → 秘法射擊保留集中值。',
        knobs=(
            _pwr_knob('spender_pwr_min', '秘法射擊最低集中值', 45, 120, '集中'),
            _exec_knob(20),
        ),
        slot_templates={
            '擊殺射擊': {'tgtHpBelow': '@execute_hp'},
            '秘法射擊': {'pwrMin': '@spender_pwr_min'},
        },
        show_hunter_barbed=False,
        show_hunter_mark=True,
    ),
    ('hunter', 'survival'): SpecLogicDefinition(
        summary='生存（12.1）：擊倒同步爆發 → 擊殺命令回能 → 火槍／野火炸彈 CD 到就放 → 猛禽一擊保留集中值。',
        knobs=(
            _pwr_knob('spender_pwr_min', '猛禽一擊最低集中值', 40, 120, '集中'),
        ),
        slot_templates={
            '猛禽一擊': {'pwrMin': '@spender_pwr_min'},
        },
        show_hunter_barbed=False,
        show_hunter_mark=True,
    ),

    # ---------------- 戰士 (Warrior) ----------------
    ('warrior', 'arms'): SpecLogicDefinition(
        summary='武器戰（12.1）：低血量鍵 1 斬殺優先 → 鍵 3 千鈞潰擊破甲 → 鍵 2 致死打擊 → 鍵 4 壓制增傷。',
        knobs=(
            _exec_knob(20),
            _pwr_knob('spender_pwr_min', '旋風斬最低怒氣門檻', 40, 100, '怒氣'),
        ),
        slot_templates={
            '斬殺': {'tgtHpBelow': '@execute_hp'},
            '旋風斬': {'pwrMin': '@spender_pwr_min'},
        },
    ),
    ('warrior', 'fury'): SpecLogicDefinition(
        summary='狂怒戰（12.1）：鍵 1 魯莽爆發 → 怒氣滿立刻按鍵 2 暴怒觸發激怒 → 低血量鍵 3 斬殺 → 嗜血／狂怒之擊集怒。',
        knobs=(
            _pwr_knob('spender_pwr_min', '暴怒最低怒氣門檻', 80, 100, '怒氣'),
            _exec_knob(20),
        ),
        slot_templates={
            '暴怒': {'pwrMin': '@spender_pwr_min'},
            '斬殺': {'tgtHpBelow': '@execute_hp'},
        },
    ),
    ('warrior', 'protection'): SpecLogicDefinition(
        summary='防護戰（12.1）：優先維持鍵 1 盾牌格擋與鍵 6 無視苦痛減傷 → 鍵 3 盾牌猛擊／鍵 4 雷霆一擊拉怪 → 鍵 5 復仇發光免費按。',
        knobs=(
            _pwr_knob('spender_pwr_min', '無視苦痛最低怒氣', 40, 100, '怒氣'),
            _bool_knob('proc_glow_only', '復仇限免費發光才按', True),
        ),
        slot_templates={
            '復仇': {'requireGlow': '@proc_glow_only'},
            '無視苦痛': {'pwrMin': '@spender_pwr_min'},
        },
    ),

    # ---------------- 法師 (Mage) ----------------
    ('mage', 'frost'): SpecLogicDefinition(
        summary='冰霜法（12.1）：鍵 5 寒冰箭讀條觸發 → 鍵 2 冰霜長矛(冰指)／鍵 3 冰雪紛飛(腦部凍結)限發光立刻搶按。',
        knobs=(
            _bool_knob('proc_glow_only', '冰霜長矛與冰雪紛飛限觸發發光才按', True),
        ),
        slot_templates={
            '冰霜長矛': {'requireGlow': '@proc_glow_only'},
            '冰雪紛飛': {'requireGlow': '@proc_glow_only'},
        },
    ),
    ('mage', 'fire'): SpecLogicDefinition(
        summary='火焰法（12.1）：鍵 1 燃灼期間傾瀉瞬發 → 鍵 2 炎爆術限「焦炎之痕」發光瞬發，避免硬讀炎爆。',
        knobs=(
            _bool_knob('proc_glow_only', '炎爆術限「焦炎之痕」發光才按', True),
        ),
        slot_templates={
            '炎爆術': {'requireGlow': '@proc_glow_only'},
        },
    ),
    ('mage', 'arcane'): SpecLogicDefinition(
        summary='秘法法（12.1）：鍵 2 秘法飛彈限節能施法發光 → 鍵 3 秘法衝擊疊層 → 鍵 4 秘法彈幕達充能門檻消層。',
        knobs=(
            _bool_knob('proc_glow_only', '秘法飛彈限「節能施法」發光才按', True),
            _sec_knob('arcane_charges', '秘法彈幕最低秘法充能', 4, 4, '層'),
        ),
        slot_templates={
            '秘法飛彈': {'requireGlow': '@proc_glow_only'},
            '秘法彈幕': {'secMin': '@arcane_charges'},
        },
    ),

    # ---------------- 聖騎士 (Paladin) ----------------
    ('paladin', 'retribution'): SpecLogicDefinition(
        summary='懲戒騎（12.1）：審判／正義之刃／十字軍聖擊產聖能 → 滿聖能施放鍵 2 聖殿騎士之裁決（AoE 用鍵 6 神性風暴）。',
        knobs=(
            _sec_knob('holy_power_min', '終結技最低聖能', 3, 5, '聖能'),
        ),
        slot_templates={
            '聖殿騎士之裁決': {'secMin': '@holy_power_min'},
            '神性風暴': {'secMin': '@holy_power_min'},
        },
    ),
    ('paladin', 'protection'): SpecLogicDefinition(
        summary='防護騎（12.1）：復仇之盾／審判／奉獻拉怪產聖能 → 滿聖能常駐鍵 3 公正之盾加護甲，低血量鍵 1 榮耀聖言自補。',
        knobs=(
            _sec_knob('holy_power_min', '公正之盾最低聖能', 3, 5, '聖能'),
            _bool_knob('exclude_utility_keys', '鍵 1 榮耀聖言交給低血量反射層（不搶輸出）', True),
        ),
        slot_templates={
            '公正之盾': {'secMin': '@holy_power_min'},
        },
        utility_keys=('榮耀聖言',),
    ),
    ('paladin', 'holy'): SpecLogicDefinition(
        summary='神聖騎（12.1）：神聖震擊／十字軍聖擊產聖能，小隊補血請在「AoE 與小隊補血」頁設定；單刷時鍵 3 榮耀聖言依聖能門檻施放。',
        knobs=(
            _sec_knob('holy_power_min', '榮耀聖言最低聖能', 3, 5, '聖能'),
        ),
        slot_templates={
            '榮耀聖言': {'secMin': '@holy_power_min'},
        },
        heal_keys=('聖光閃現',),
    ),

    # ---------------- 術士 (Warlock) ----------------
    ('warlock', 'affliction'): SpecLogicDefinition(
        summary='痛苦術（12.1）：維持痛苦／腐蝕術 DoT（自動防連發）→ 碎片夠了再打痛苦動盪／邪惡狂喜，腐蝕種子群怪。',
        knobs=(
            _bool_knob('dot_lock_enable', '痛苦(13秒)與腐蝕術(10秒)啟用防連發', True),
            _sec_knob('shards_min', '碎片消耗技最低靈魂碎片', 2, 5, '碎片'),
        ),
        slot_templates={
            '痛苦': {'dotLockSec': '@dot_lock_13'},
            '腐蝕術': {'dotLockSec': '@dot_lock_10'},
            '痛苦動盪': {'secMin': '@shards_min'},
            '邪惡狂喜': {'secMin': '@shards_min'},
        },
    ),
    ('warlock', 'demonology'): SpecLogicDefinition(
        summary='惡魔術（12.1）：暗影箭／惡魔箭產碎片 → 碎片夠了施放古爾丹之手召喚小鬼，召喚恐懼潛獵犬需 2 碎片。',
        knobs=(
            _sec_knob('shards_min', '古爾丹之手最低靈魂碎片', 3, 5, '碎片'),
        ),
        slot_templates={
            '古爾丹之手': {'secMin': '@shards_min'},
            '召喚恐懼潛獵犬': {'secMin': 2},
        },
    ),
    ('warlock', 'destruction'): SpecLogicDefinition(
        summary='毀滅術（12.1）：維持獻祭 DoT（防連發）→ 焚燒／燒盡產碎片 → 碎片夠了施放混沌箭爆發。',
        knobs=(
            _sec_knob('shards_min', '混沌箭最低靈魂碎片', 2, 5, '碎片'),
            _bool_knob('dot_lock_enable', '獻祭啟用 13 秒防連發', True),
        ),
        slot_templates={
            '混沌箭': {'secMin': '@shards_min'},
            '獻祭': {'dotLockSec': '@dot_lock_13'},
        },
    ),

    # ---------------- 德魯伊 (Druid) ----------------
    ('druid', 'feral'): SpecLogicDefinition(
        summary='野性德（12.1）：撕碎／掃擊存連擊點（掃擊流血防連發）→ 滿星掛撕扯（防連發）與兇猛撕咬終結。',
        knobs=(
            _cp_knob(5),
            _bool_knob('dot_lock_enable', '撕扯(16秒)與掃擊(12秒)啟用防連發', True),
        ),
        slot_templates={
            '兇猛撕咬': {'secMin': '@finisher_cp'},
            '撕扯': {'secMin': '@finisher_cp', 'dotLockSec': '@dot_lock_16'},
            '掃擊': {'dotLockSec': '@dot_lock_12'},
        },
    ),
    ('druid', 'balance'): SpecLogicDefinition(
        summary='平衡德（12.1）：維持月火術／日炎術 DoT（防連發）→ 憤怒／星火術攢星能 → 達門檻施放星湧術。',
        knobs=(
            _pwr_knob('spender_pwr_min', '星湧術最低星能', 40, 100, '星能'),
            _bool_knob('dot_lock_enable', '月火(12秒)與日炎(10秒)啟用防連發', True),
        ),
        slot_templates={
            '星湧術': {'pwrMin': '@spender_pwr_min'},
            '月火術': {'dotLockSec': '@dot_lock_12'},
            '日炎術': {'dotLockSec': '@dot_lock_10'},
        },
    ),
    ('druid', 'guardian'): SpecLogicDefinition(
        summary='守護德（12.1）：割碎／痛擊拉怪產怒氣 → 達怒氣門檻常駐鋼鐵毛皮護甲。',
        knobs=(
            _pwr_knob('spender_pwr_min', '鋼鐵毛皮最低怒氣', 40, 100, '怒氣'),
        ),
        slot_templates={
            '鋼鐵毛皮': {'pwrMin': '@spender_pwr_min'},
        },
    ),
    ('druid', 'restoration'): SpecLogicDefinition(
        summary='恢復德（12.1）：小隊預鋪 HoT 請在「AoE 與小隊補血」頁設定；單刷輸出鍵 5 月火術自動啟用防連發。',
        knobs=(
            _bool_knob('dot_lock_enable', '月火術啟用 12 秒防連發', True),
        ),
        slot_templates={
            '月火術': {'dotLockSec': '@dot_lock_12'},
        },
        heal_keys=('回春術', '迅癒', '癒合', '野性痊癒'),
    ),

    # ---------------- 牧師 (Priest) ----------------
    ('priest', 'shadow'): SpecLogicDefinition(
        summary='暗影牧（12.1）：吸血之觸＋暗言術：痛常駐（防連發）→ 心靈震爆產狂亂值 → 狂亂值夠了打暗言術：瘋，精神鞭笞填充。',
        knobs=(
            _pwr_knob('spender_pwr_min', '暗言術：瘋最低狂亂值', 50, 100, '狂亂'),
            _bool_knob('dot_lock_enable', '吸血之觸(16秒)與暗言術：痛(12秒)啟用防連發', True),
            LogicKnob('swd_execute', '暗言術：死目標血量門檻', 'int', 20, 0, 35, '%', '目標血量低於此值才按（0＝不限，CD 到就按）'),
        ),
        slot_templates={
            '暗言術：瘋': {'pwrMin': '@spender_pwr_min'},
            '吸血之觸': {'dotLockSec': '@dot_lock_16'},
            '暗言術：痛': {'dotLockSec': '@dot_lock_12'},
            '暗言術：死': {'tgtHpBelow': '@swd_execute'},
        },
    ),
    ('priest', 'discipline'): SpecLogicDefinition(
        summary='戒律牧（12.1）：套盾鋪贖罪後打懺悟／心靈震爆／懲擊轉化治療；鍵 3 暗言術：痛自動啟用防連發。',
        knobs=(
            _bool_knob('dot_lock_enable', '暗言術：痛啟用 12 秒防連發', True),
        ),
        slot_templates={
            '暗言術：痛': {'dotLockSec': '@dot_lock_12'},
        },
        heal_keys=('快速治療',),
    ),
    ('priest', 'holy'): SpecLogicDefinition(
        summary='神聖牧（12.1）：副本補血請在「AoE 與小隊補血」頁設定；單刷時鍵 1 神聖之火 CD 到就放、鍵 3 神聖新星群怪、鍵 5 懲擊填充。',
        knobs=(),
        slot_templates={},
        heal_keys=('聖言術：寧', '快速治療', '癒合禱言'),
    ),

    # ---------------- 薩滿 (Shaman) ----------------
    ('shaman', 'enhancement'): SpecLogicDefinition(
        summary='增強薩（12.1）：鍵 2 風暴打擊亮燈必按 → 鍵 3 閃電箭限氣漩武器發光瞬發 → 鍵 5 烈焰震擊防連發。',
        knobs=(
            _bool_knob('proc_glow_only', '閃電箭限氣漩武器發光才瞬發', True),
            _bool_knob('dot_lock_enable', '烈焰震擊啟用 12 秒防連發', True),
        ),
        slot_templates={
            '閃電箭': {'requireGlow': '@proc_glow_only'},
            '烈焰震擊': {'dotLockSec': '@dot_lock_12'},
        },
    ),
    ('shaman', 'elemental'): SpecLogicDefinition(
        summary='元素薩（12.1）：鍵 4 烈焰震擊掛火（防連發）→ 鍵 2 熔岩爆發 → 滿元能打鍵 3 大地震擊。',
        knobs=(
            _pwr_knob('spender_pwr_min', '大地震擊最低元能', 60, 100, '元能'),
            _bool_knob('dot_lock_enable', '烈焰震擊啟用 12 秒防連發', True),
        ),
        slot_templates={
            '大地震擊': {'pwrMin': '@spender_pwr_min'},
            '烈焰震擊': {'dotLockSec': '@dot_lock_12'},
        },
    ),
    ('shaman', 'restoration'): SpecLogicDefinition(
        summary='恢復薩（12.1）：副本補血請在「AoE 與小隊補血」頁設定；輔助輸出鍵 4 烈焰震擊自動啟用防連發。',
        knobs=(
            _bool_knob('dot_lock_enable', '烈焰震擊啟用 12 秒防連發', True),
        ),
        slot_templates={
            '烈焰震擊': {'dotLockSec': '@dot_lock_12'},
        },
        heal_keys=('激流', '洶湧治療', '治療鍊'),
    ),

    # ---------------- 死亡騎士 (Death Knight) ----------------
    ('death_knight', 'frost'): SpecLogicDefinition(
        summary='冰霜死騎（12.1）：鍵 1 冰霜之柱爆發 → 鍵 2 滅寂主力 → 鍵 3 凜風衝擊（白霜發光免費）→ 鍵 4 冰霜打擊洩符能。',
        knobs=(
            _pwr_knob('spender_pwr_min', '冰霜打擊最低符能', 35, 100, '符能'),
            _bool_knob('proc_glow_only', '凜風衝擊限「白霜」發光才按', False),
            _bool_knob('exclude_utility_keys', '鍵 6 死亡打擊留給低血量保命（不搶輸出）', True),
        ),
        slot_templates={
            '凜風衝擊': {'requireGlow': '@proc_glow_only'},
            '冰霜打擊': {'pwrMin': '@spender_pwr_min'},
        },
        utility_keys=('死亡打擊',),
    ),
    ('death_knight', 'unholy'): SpecLogicDefinition(
        summary='穢邪死騎（12.1）：鍵 3 疫病爆發上毒（防連發）→ 鍵 4 膿瘡潰擊上傷口 → 鍵 2 天譴打擊引爆 → 鍵 5 死亡纏繞洩符能。',
        knobs=(
            _pwr_knob('spender_pwr_min', '死亡纏繞最低符能', 40, 100, '符能'),
            _bool_knob('dot_lock_enable', '疫病爆發啟用 14 秒防連發', True),
        ),
        slot_templates={
            '疫病爆發': {'dotLockSec': '@dot_lock_14'},
            '死亡纏繞': {'pwrMin': '@spender_pwr_min'},
        },
    ),
    ('death_knight', 'blood'): SpecLogicDefinition(
        summary='血魄死騎（12.1）：撕骨裂髓維持骸骨之盾 → 沸血術／碎心打擊產符能 → 保留符能給鍵 4 死亡打擊大口回血。',
        knobs=(
            _pwr_knob('spender_pwr_min', '死亡打擊最低符能', 45, 100, '符能'),
        ),
        slot_templates={
            '死亡打擊': {'pwrMin': '@spender_pwr_min'},
        },
    ),

    # ---------------- 武僧 (Monk) ----------------
    ('monk', 'windwalker'): SpecLogicDefinition(
        summary='御風武僧（12.1）：鍵 5 虎掌產真氣 → 鍵 2 翔陽腳／鍵 3 狂拳連打／鍵 4 滅寂腿依真氣門檻施放；低血量鍵 1 幽冥掌秒殺。',
        knobs=(
            _sec_knob('chi_min', '狂拳連打最低真氣', 3, 5, '真氣'),
            _exec_knob(15),
        ),
        slot_templates={
            '幽冥掌': {'tgtHpBelow': '@execute_hp'},
            '翔陽腳': {'secMin': 2},
            '狂拳連打': {'secMin': '@chi_min'},
            '滅寂腿': {'secMin': 1},
        },
    ),
    ('monk', 'brewmaster'): SpecLogicDefinition(
        summary='釀酒武僧（12.1）：酒罈破／火焰吐息／滅寂腿核心減傷拉怪 → 鍵 5 虎掌保留能量不卡資源。',
        knobs=(
            _pwr_knob('spender_pwr_min', '虎掌最低能量保留', 55, 100, '能量'),
        ),
        slot_templates={
            '虎掌': {'pwrMin': '@spender_pwr_min'},
        },
    ),
    ('monk', 'mistweaver'): SpecLogicDefinition(
        summary='織霧武僧（12.1）：近戰虎掌／滅寂腿／翔陽腳觸發轉化治療；小隊補血請在「AoE 與小隊補血」頁設定。',
        knobs=(),
        slot_templates={},
        heal_keys=('回生迷霧', '生氣勃勃'),
    ),

    # ---------------- 惡魔獵人 (Demon Hunter) ----------------
    ('demon_hunter', 'havoc'): SpecLogicDefinition(
        summary='災虐惡魔獵人（12.1）：惡魔化身／魔眼光束大爆發 → 劍刃之舞 CD 到就放 → 混沌之擊依魔怒門檻洩怒。',
        knobs=(
            _pwr_knob('spender_pwr_min', '混沌之擊最低魔怒', 40, 120, '魔怒'),
        ),
        slot_templates={
            '混沌之擊': {'pwrMin': '@spender_pwr_min'},
        },
    ),
    ('demon_hunter', 'vengeance'): SpecLogicDefinition(
        summary='復仇惡魔獵人（12.1）：惡魔尖刺常駐減傷 → 獻祭光環／火焰符印拉怪 → 破魂斬依魔怒門檻吃魂回血。',
        knobs=(
            _pwr_knob('spender_pwr_min', '破魂斬最低魔怒', 35, 120, '魔怒'),
        ),
        slot_templates={
            '破魂斬': {'pwrMin': '@spender_pwr_min'},
        },
    ),
    ('demon_hunter', 'devourer'): SpecLogicDefinition(
        summary='噬滅惡魔獵人（12.1 新專精）：虛無惡魔化身爆發 → 鍵 5 吞噬／鍵 4 虛無之刃產能 → 鍵 2 收割／鍵 3 虛無射線傾瀉；鍵 6 干擾為斷法不參與輸出。',
        knobs=(
            _pwr_knob('spender_pwr_min', '虛無射線最低能量門檻', 40, 100, '能量'),
            _bool_knob('exclude_utility_keys', '鍵 6 干擾（斷法）不參與一般輸出', True),
        ),
        slot_templates={
            '虛無射線': {'pwrMin': '@spender_pwr_min'},
        },
        utility_keys=('干擾',),
    ),

    # ---------------- 喚能師 (Evoker) ----------------
    ('evoker', 'devastation'): SpecLogicDefinition(
        summary='破滅喚能師（12.1）：龍之怒爆發 → 火焰之息／永恆奔騰蓄力 → 鍵 2 崩解達精華門檻施放。',
        knobs=(
            _sec_knob('essence_min', '崩解最低精華', 3, 6, '精華'),
        ),
        slot_templates={
            '崩解': {'secMin': '@essence_min'},
        },
    ),
    ('evoker', 'augmentation'): SpecLogicDefinition(
        summary='強化喚能師（12.1）：鍵 1 黯黑力量維持團隊增傷（防連發）→ 鍵 2 爆發延長覆蓋（依精華門檻）。',
        knobs=(
            _sec_knob('essence_min', '爆發最低精華', 2, 6, '精華'),
            _bool_knob('dot_lock_enable', '黯黑力量啟用 20 秒防連發', True),
        ),
        slot_templates={
            '黯黑力量': {'dotLockSec': '@dot_lock_20'},
            '爆發': {'secMin': '@essence_min'},
        },
    ),
    ('evoker', 'preservation'): SpecLogicDefinition(
        summary='護存喚能師（12.1）：小隊補血請在「AoE 與小隊補血」頁設定；翡翠之花依精華門檻施放。',
        knobs=(
            _sec_knob('essence_min', '翡翠之花最低精華', 3, 6, '精華'),
        ),
        slot_templates={
            '翡翠之花': {'secMin': '@essence_min'},
        },
        heal_keys=('夢境之息', '回音', '翡翠之花', '靈魂綻放'),
    ),
}

# 盜賊 Lv.1~9 新手專屬邏輯定義（尚未選專精）
ROGUE_STARTER_LOGIC = SpecLogicDefinition(
    summary='盜賊新手期（Lv.1~9 未選專精）：鍵 6 邪惡攻擊存星 → 滿星打鍵 3 剔骨；鍵 2 伏擊只在潛行時亮燈；鍵 7/9/0 不參與一般輸出。',
    knobs=(
        _cp_knob(4, '剔骨最低連擊點'),
        _bool_knob('stealth_only_opener', '伏擊（Lv.4 解鎖）限潛行起手亮燈', True),
        _bool_knob('exclude_utility_keys', '鍵 7/9/0（含種族技／保命）不參與一般輸出', True),
    ),
    slot_templates={
        '2': {'stealthOnly': '@stealth_only_opener'},
        '3': {'secMin': '@finisher_cp'},
    },
    utility_keys=('7', '9', '0'),
    default_combat_mode='manual_first_hit',
)


def is_rogue_starter(class_id: str, level: int) -> bool:
    """盜賊 Lv.1~9 尚未解鎖專精時，切換至新手精簡循環。"""
    return str(class_id) == 'rogue' and int(level or 1) < 10


# 全職業第二行戰術格（S1~S6，邏輯槽位 11..16，對應遊戲 Dominos 第二排 Shift+1~Shift+6）
# 預設關閉，勾選「啟用智能目標情境切換」後才會啟用第二排色塊與自動情境判定：
#   - targetMode='control'：敵對玩家（PvP）或野外精英／高血量怪自動控場，一般小怪與副本王不浪費
#   - targetMode='group_ot'：組隊／團本中仇恨過高（UnitThreatSituation>=2）主動消仇恨，單刷不觸發
TACTICAL_TARGET_MODE_LABELS: dict[str, str] = {
    'control': '野外精英/PvP控場',
    'boss': '限王爆發',
    'pvp': 'PvP專用',
    'group_ot': '組隊防OT',
    'self_lowhp': '低血緊急自補',
    'self_cc': '被控/暈眩解控',
    'self_dispel_magic': '驅自身魔法',
    'self_dispel_poison': '解除中毒',
    'self_dispel_disease': '解除疾病',
    'self_dispel_curse': '解除詛咒',
    'self_dispel_pd': '解毒/解疾病',
    'self_dispel_pc': '解毒/解詛咒',
    'self_dispel_pdc': '解毒/病/詛咒',
    'multi_cc_focus': '多怪專注控場',
    'multi_cc_auto': '多怪自動控場',
}

# 術士魅魔「多怪自動魅惑副目標」選項與自動巨集定義（同步後由插件自動建立 EAB_魅惑 巨集並拖到 S2）
WARLOCK_MULTI_CC_CHOICES: tuple[tuple[str, str], ...] = (
    ('off', '關閉（不自動控副目標）'),
    ('focus', '做法 A：專注目標（精準魅惑指定怪，不切主目標）'),
    ('auto_tab', '做法 B：自動切目標再切回（免設專注，2 隻怪自動魅惑）'),
    ('hybrid', 'A+B 二合一（有設專注控專注，沒設自動切隔壁）'),
)

_WARLOCK_SEDUCE_MACROS: dict[str, tuple[str, str, str]] = {
    'focus': (
        'multi_cc_focus',
        '#showtooltip 魅惑\n/cast [@focus,exists,harm,nodead] 魅惑',
        '2 隻以上怪且有設專注目標時，魅魔自動魅惑專注怪',
    ),
    'auto_tab': (
        'multi_cc_auto',
        '#showtooltip 魅惑\n/targetenemy\n/cast 魅惑\n/targetlasttarget',
        '2 隻以上怪時自動切到隔壁人型怪魅惑並立刻切回主目標',
    ),
    'hybrid': (
        'multi_cc_auto',
        '#showtooltip 魅惑\n/cast [@focus,exists,harm,nodead] 魅惑\n/stopmacro [@focus,exists,harm,nodead]\n/targetenemy\n/cast 魅惑\n/targetlasttarget',
        '有專注控專注，沒專注自動切隔壁魅惑再切回',
    ),
}


def warlock_multi_cc_slot(mode: str) -> dict[str, Any] | None:
    """回傳術士 S7（控場區）自動魅惑巨集槽位定義；mode='off' 或無效時回傳 None。"""
    entry = _WARLOCK_SEDUCE_MACROS.get(str(mode or 'off'))
    if not entry:
        return None
    tmode, body, note = entry
    return {
        'key': 'S7',
        'slot': 17,
        'name': '魅惑(自動巨集)',
        'id': 6358,
        'unlock_level': 10,
        'macroName': 'EAB_魅惑',
        'macroBody': body,
        'rule': {'targetMode': tmode, 'dotLockSec': 20, 'checkRange': False},
        'note': note,
    }

TACTICAL_ROW2_PRESETS: dict[str, tuple[dict[str, Any], ...]] = {
    'rogue': (
        {'key': 'S1', 'slot': 11, 'name': '偷襲', 'id': 1833, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'stealthOnly': True}, 'note': '潛行起手 4 秒昏迷'},
        {'key': 'S2', 'slot': 12, 'name': '腎擊', 'id': 408, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'secMin': 4, 'stunGapSec': 3}, 'note': '滿星接暈（偷襲後隔 3 秒防重疊）'},
        {'key': 'S3', 'slot': 13, 'name': '偷天換日', 'id': 57934, 'unlock_level': 10,
         'rule': {'targetMode': 'group_ot'}, 'note': '組隊 OT 轉嫁仇恨'},
        {'key': 'S4', 'slot': 14, 'name': '佯攻', 'id': 1966, 'unlock_level': 10,
         'rule': {'targetMode': 'group_ot', 'checkRange': False}, 'note': '組隊 OT 減傷降威脅'},
        {'key': 'S5', 'slot': 15, 'name': '消失', 'id': 1856, 'unlock_level': 10,
         'rule': {'targetMode': 'group_ot', 'checkRange': False}, 'note': '組隊嚴重 OT 清仇恨（單刷不觸發）'},
        {'key': 'S6', 'slot': 16, 'name': '赤紅藥瓶', 'id': 185311, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 50, 'checkRange': False}, 'note': '血量<=50% 自動喝藥回血'},
        {'key': 'S7', 'slot': 17, 'name': '暗影斗篷', 'id': 31224, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_magic', 'checkRange': False}, 'note': '身上有魔法負面時自動解魔免疫'},
        {'key': 'S8', 'slot': 18, 'name': '閃避', 'id': 5277, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 35, 'checkRange': False}, 'note': '血量<=35% 緊急開閃避保命'},
    ),
    'hunter': (
        {'key': 'S1', 'slot': 11, 'name': '脅迫', 'id': 19577, 'unlock_level': 10,
         'rule': {'targetMode': 'control'}, 'note': '寵物昏迷控場'},
        {'key': 'S2', 'slot': 12, 'name': '誤導', 'id': 34477, 'unlock_level': 10,
         'rule': {'targetMode': 'group_ot'}, 'note': '組隊 OT 轉嫁仇恨'},
        {'key': 'S3', 'slot': 13, 'name': '假死', 'id': 5384, 'unlock_level': 10,
         'rule': {'targetMode': 'group_ot', 'checkRange': False}, 'note': '組隊 OT 清仇恨（單刷不觸發）'},
        {'key': 'S6', 'slot': 16, 'name': '意氣風發', 'id': 109304, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 45, 'checkRange': False}, 'note': '血量<=45% 緊急自補'},
        {'key': 'S7', 'slot': 17, 'name': '靈龜守護', 'id': 186265, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 25, 'checkRange': False}, 'note': '血量<=25% 開龜殼免疫保命'},
    ),
    'mage': (
        {'key': 'S1', 'slot': 11, 'name': '冰霜新星', 'id': 122, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'checkRange': False}, 'note': '定身控場拉開距離'},
        {'key': 'S2', 'slot': 12, 'name': '隱形術', 'id': 66, 'unlock_level': 10,
         'rule': {'targetMode': 'group_ot', 'checkRange': False}, 'note': '組隊 OT 清仇恨'},
        {'key': 'S6', 'slot': 16, 'name': '寒冰屏障', 'id': 45438, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 25, 'checkRange': False}, 'note': '血量<=25% 冰箱保命並清負面'},
        {'key': 'S7', 'slot': 17, 'name': '閃現術', 'id': 1953, 'unlock_level': 10,
         'rule': {'targetMode': 'self_cc', 'checkRange': False}, 'note': '被暈眩／定身時自動閃現解控'},
        {'key': 'S8', 'slot': 18, 'name': '解除詛咒', 'id': 475, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_curse', 'checkRange': False}, 'note': '自動解除自身詛咒'},
    ),
    'priest': (
        {'key': 'S1', 'slot': 11, 'name': '心靈尖嘯', 'id': 8122, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'checkRange': False}, 'note': '恐懼控場'},
        {'key': 'S2', 'slot': 12, 'name': '漸隱術', 'id': 586, 'unlock_level': 10,
         'rule': {'targetMode': 'group_ot', 'checkRange': False}, 'note': '組隊 OT 降低威脅'},
        {'key': 'S6', 'slot': 16, 'name': '絕望禱言', 'id': 19236, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 40, 'checkRange': False}, 'note': '血量<=40% 瞬發緊急自補'},
        {'key': 'S8', 'slot': 18, 'name': '淨化疾病', 'id': 213634, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_disease', 'checkRange': False}, 'note': '自動解除自身疾病'},
    ),
    'paladin': (
        {'key': 'S1', 'slot': 11, 'name': '制裁之錘', 'id': 853, 'unlock_level': 10,
         'rule': {'targetMode': 'control'}, 'note': '昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '聖療術', 'id': 633, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 25, 'checkRange': False}, 'note': '血量<=25% 緊急滿血'},
        {'key': 'S7', 'slot': 17, 'name': '聖盾術', 'id': 642, 'unlock_level': 10,
         'rule': {'targetMode': 'self_cc', 'checkRange': False}, 'note': '被控失控時開無敵解暈'},
        {'key': 'S8', 'slot': 18, 'name': '淨化毒素', 'id': 213644, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_pd', 'checkRange': False}, 'note': '自動解除自身中毒／疾病'},
    ),
    'warrior': (
        {'key': 'S1', 'slot': 11, 'name': '暴風箭', 'id': 107570, 'unlock_level': 10,
         'rule': {'targetMode': 'control'}, 'note': '遠程昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '勝利在望', 'id': 34428, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 50}, 'note': '血量<=50% 順劈回血'},
        {'key': 'S7', 'slot': 17, 'name': '狂暴之怒', 'id': 18499, 'unlock_level': 10,
         'rule': {'targetMode': 'self_cc', 'checkRange': False}, 'note': '被恐懼／癱瘓時自動解控'},
    ),
    'monk': (
        {'key': 'S1', 'slot': 11, 'name': '掃堂腿', 'id': 119381, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'checkRange': False}, 'note': '範圍昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '移花接木', 'id': 115072, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 50, 'checkRange': False}, 'note': '血量<=50% 瞬發自補'},
        {'key': 'S8', 'slot': 18, 'name': '清創生血', 'id': 218164, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_pd', 'checkRange': False}, 'note': '自動解除自身中毒／疾病'},
    ),
    'death_knight': (
        {'key': 'S1', 'slot': 11, 'name': '窒息', 'id': 221562, 'unlock_level': 10,
         'rule': {'targetMode': 'control'}, 'note': '昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '死亡打擊', 'id': 49998, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 45}, 'note': '血量<=45% 緊急吸血'},
        {'key': 'S7', 'slot': 17, 'name': '冰錮堅韌', 'id': 48792, 'unlock_level': 10,
         'rule': {'targetMode': 'self_cc', 'checkRange': False}, 'note': '被昏迷時自動解暈並減傷'},
    ),
    'shaman': (
        {'key': 'S1', 'slot': 11, 'name': '電容圖騰', 'id': 192058, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'checkRange': False}, 'note': '範圍昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '星界轉移', 'id': 108271, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 40, 'checkRange': False}, 'note': '血量<=40% 開減傷保命'},
        {'key': 'S8', 'slot': 18, 'name': '淨化靈魂', 'id': 51886, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_curse', 'checkRange': False}, 'note': '自動解除自身詛咒'},
    ),
    'warlock': (
        {'key': 'S1', 'slot': 11, 'name': '暗影之怒', 'id': 30283, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'checkRange': False}, 'note': '範圍昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '黑暗契約', 'id': 108416, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 45, 'checkRange': False}, 'note': '血量<=45% 開盾保命'},
    ),
    'druid': (
        {'key': 'S1', 'slot': 11, 'name': '蠻力猛擊', 'id': 5211, 'unlock_level': 10,
         'rule': {'targetMode': 'control'}, 'note': '昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '新生', 'id': 108238, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 45, 'checkRange': False}, 'note': '血量<=45% 瞬發自補'},
        {'key': 'S8', 'slot': 18, 'name': '清除腐化', 'id': 2782, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_pc', 'checkRange': False}, 'note': '自動解除自身中毒／詛咒'},
    ),
    'demon_hunter': (
        {'key': 'S1', 'slot': 11, 'name': '混沌新星', 'id': 179057, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'checkRange': False}, 'note': '範圍昏迷控場'},
        {'key': 'S6', 'slot': 16, 'name': '疾影', 'id': 198589, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 40, 'checkRange': False}, 'note': '血量<=40% 閃避減傷保命'},
    ),
    'evoker': (
        {'key': 'S1', 'slot': 11, 'name': '掃尾', 'id': 368970, 'unlock_level': 10,
         'rule': {'targetMode': 'control', 'checkRange': False}, 'note': '擊飛斷招控場'},
        {'key': 'S6', 'slot': 16, 'name': '新生烈焰', 'id': 374348, 'unlock_level': 10,
         'rule': {'targetMode': 'self_lowhp', 'selfHpBelow': 45, 'checkRange': False}, 'note': '血量<=45% 緊急自補'},
        {'key': 'S8', 'slot': 18, 'name': '灼燒之焰', 'id': 374251, 'unlock_level': 10,
         'rule': {'targetMode': 'self_dispel_pdc', 'checkRange': False}, 'note': '自動解除自身中毒／疾病／詛咒'},
    ),
}


def tactical_row2_slots(class_id: str, spec_id: str = '', level: int = 90) -> list[dict[str, Any]]:
    """第二排戰術格（統一分區：S6 驅散、S7 控場、S8 機動／第二保命）；盜賊新手期（Lv.1~9）不啟用。"""
    if is_rogue_starter(class_id, level):
        return []
    if not spec_id:
        reg = class_registry.CLASSES.get(str(class_id or '').lower())
        spec_id = reg.specs[0].id if reg and reg.specs else ''
    return [x for x in row2_zone_slots(class_id, spec_id, level) if x['zone'] == 'tactical']


# 第二排「輸出擴充」：1~6 放不下、但 Icy Veins 12.1.7 循環裡的核心主動技能（多為大招／短 CD 核心技）。
# 只收天賦資料確認是主動技能、名稱與 ID 對得上 12.1 台服 DB2 的項目；排除被動／觸發效果、
# 需要滑鼠點地面的技能（箭雨、毀壞：程式按下去會卡在選位置）、以及需要判斷時機才能按的技能
# （狂徒命運之骰要看階段、邪惡敗壞要在黑暗變身期間）與補師大型治療冷卻。
# 自動放在該職業戰術格沒用到的 S 格；第二排有啟用的鍵在決策時排在第一排之前（亮燈＝CD 好了就先放）。
ROTATION_EXT_PRESETS: dict[tuple[str, str], tuple[dict[str, Any], ...]] = {
    ('rogue', 'assassination'): (
        {'name': '死印', 'id': 360194, 'unlock_level': 25, 'note': '複製流血大招'},
        {'name': '王禍', 'id': 385627, 'unlock_level': 45, 'note': '對齊死印的毒爆大招'},
    ),
    ('rogue', 'outlaw'): (
        {'name': '狂舞殘殺', 'id': 51690, 'unlock_level': 45, 'rule': {'secMin': 6}, 'note': '6 星以上爆發終結'},
    ),
    ('rogue', 'subtlety'): (
        {'name': '暗影之刃', 'id': 121471, 'unlock_level': 35, 'note': '暗影之舞爆發大招'},
    ),
    ('paladin', 'retribution'): (
        {'name': '神聖鳴響', 'id': 375576, 'unlock_level': 26, 'note': '聖能爆發'},
        {'name': '死刑宣判', 'id': 343527, 'unlock_level': 61, 'note': '延遲爆發傷害'},
    ),
    ('paladin', 'protection'): (
        {'name': '神聖鳴響', 'id': 375576, 'unlock_level': 26, 'note': '群體聖能／傷害'},
    ),
    ('death_knight', 'frost'): (
        {'name': '強力符文武器', 'id': 47568, 'unlock_level': 17, 'note': '符文／符能爆發'},
    ),
    ('death_knight', 'blood'): (
        {'name': '奪魂印記', 'id': 439843, 'unlock_level': 71, 'note': '死亡使者英雄天賦（沒點就不放）'},
    ),
    ('monk', 'windwalker'): (
        {'name': '迴龍升天破', 'id': 152175, 'unlock_level': 33, 'note': '旭日／怒雷 CD 中才可用的高傷技'},
    ),
    ('druid', 'feral'): (
        {'name': '野性狂亂', 'id': 274837, 'unlock_level': 59, 'note': '一次集滿星的短 CD 技'},
    ),
    ('druid', 'guardian'): (
        {'name': '月之光', 'id': 204066, 'unlock_level': 33, 'note': '減傷／增傷光柱'},
        {'name': '化身：厄索克守護者', 'id': 102558, 'unlock_level': 51, 'note': '坦克大招'},
    ),
    ('warrior', 'arms'): (
        {'name': '巨像化身', 'id': 107574, 'unlock_level': 69, 'note': '爆發大招'},
    ),
    ('warrior', 'protection'): (
        {'name': '盾牌衝鋒', 'id': 385952, 'unlock_level': 55, 'note': '衝鋒傷害＋怒氣'},
    ),
    ('warlock', 'affliction'): (
        {'name': '蝕魂術', 'id': 48181, 'unlock_level': 17, 'rule': {'noMove': True}, 'note': '增傷減益（讀條，CD 到就放）'},
    ),
    ('shaman', 'elemental'): (
        {'name': '卓越術', 'id': 114050, 'unlock_level': 51, 'note': '爆發大招'},
    ),
    ('evoker', 'augmentation'): (
        {'name': '攪亂均勢', 'id': 370553, 'unlock_level': 26, 'note': '蓄力技（程式點按＝1 級）'},
    ),
}


def rotation_ext_slots(class_id: str, spec_id: str, level: int = 90) -> list[dict[str, Any]]:
    """核心擴充技能（依統一分區先補 1~6 空格，其餘放 S4~S5），已在 1~0 的技能不重複放。"""
    if is_rogue_starter(class_id, level):
        return []
    return [x for x in zone_plan(class_id, spec_id, level) if x.get('rotation_ext')]


def get_spec_logic(class_id: str, spec_id: str, level: int = 90) -> SpecLogicDefinition:
    """取得指定職業＋專精（含盜賊 Lv.1~9）的循環邏輯定義。"""
    if is_rogue_starter(class_id, level):
        return ROGUE_STARTER_LOGIC
    found = SPEC_LOGIC.get((str(class_id), str(spec_id)))
    if found is None:
        found = SpecLogicDefinition(summary='此專精使用基礎 1~0 優先順序與遊戲 /eab 同步即可。')
    extra: list[LogicKnob] = []
    if found.heal_keys:
        extra.append(_bool_knob(
            'exclude_heal_keys', f'治療技能（{"、".join(found.heal_keys)}）不參與單刷輸出', True,
            '亮燈就按會在滿血時浪費在自己身上；副本補隊友交給「AoE 與小隊補血」頁的 7~0',
        ))
    if utility_hotkeys(class_id, spec_id):
        extra.append(_bool_knob(
            'include_utility_bar', '鍵 7~0 一起放上快捷列並設定（斷法／爆發／保命，補師為補血鍵）', True,
            '斷法與保命交給反射守護、補師補血鍵交給小隊補血，都不參與一般輸出燈',
        ))
    casters = [n for n, info in cast_kinds(class_id, spec_id).items() if info['kind'] in ('cast', 'channel')]
    if casters:
        extra.append(_bool_knob(
            'no_cast_while_moving', f'移動中不放讀條／引導技（{"、".join(casters[:4])}{"…" if len(casters) > 4 else ""}；觸發瞬發時照放）', True,
            '移動時讀條會被打斷，按了也是白按；觸發成瞬發（發光）時移動也會放',
        ))
    row2 = tactical_row2_slots(class_id, spec_id, level)
    if row2:
        preview = '、'.join(f"{r['key']} {r['name']}" for r in row2[:4])
        extra.append(_bool_knob(
            'tactical_row2_enable',
            f'自動按驅散／控場／機動（第二排 S6~S8：{preview}）',
            False,
            '依目標情境自動按：野外精英／敵對玩家優先控場、自身低血量保命、組隊 OT 消仇恨。'
            '統一分區：S1~S3 群怪區、S4~S5 核心擴充、S6 驅散、S7 控場、S8 機動、S9~S0 巨集（手動用）',
        ))
    ext = rotation_ext_slots(class_id, spec_id, level)
    if ext:
        preview = '、'.join(f"{r['key']} {r['name']}" for r in ext)
        extra.append(_bool_knob(
            'rotation_ext_enable',
            f'核心擴充技能（{preview}）：先補 1~6 空格，其餘放第二排 S4~S5',
            True,
            'CD 好了亮燈就優先放；天賦沒點的技能那格會清空、不會亂按。第二排需要動作條綁 Shift+1~0',
        ))
    if str(class_id or '').lower() == 'warlock':
        extra.append(_choice_knob(
            'multi_cc_mode',
            '多怪副目標控場（S2 自動建魅魔「EAB_魅惑」巨集並拖上快捷列）',
            'off',
            WARLOCK_MULTI_CC_CHOICES,
            '1 隻怪魅魔幫忙打，2 隻以上自動魅惑另一隻人型怪；切換後按同步，遊戲會自動更新巨集並放到 S2',
        ))
    extra.append(_bool_knob(
        'use_eab_macros', '技能推薦優先使用 /eab 內建巨集版本（滑鼠指向／專注／飾品連動等）', True,
        '巨集裡施放的是同一個技能，亮燈與冷卻照常判斷；同步後遊戲會自動建立巨集並放上快捷列，沒有對應巨集的格子維持原技能',
    ))
    return replace(found, knobs=tuple(found.knobs) + tuple(extra))


def utility_hotkeys(class_id: str, spec_id: str) -> list[dict[str, Any]]:
    """天賦頁資料的鍵 7~0（每格含 key／skill／spell_id／unlock_level／utility）。

    utility=True：斷法、保命、驅散激怒（交給反射守護），或補師的補血鍵（交給小隊補血），都不參與一般輸出燈。
    """
    data = _talent_data(class_id)
    spec = (data.get('specs') or {}).get(spec_id) or {}
    try:
        healer = class_registry.spec_definition(class_id, spec_id).role == 'healer'
    except Exception:
        healer = False
    out: list[dict[str, Any]] = []
    for hk in spec.get('hotkeys', []):
        key = str(hk.get('key', ''))
        if key not in ('7', '8', '9', '0'):
            continue
        block = str(hk.get('required_block') or '')
        out.append({
            'key': key,
            'skill': str(hk.get('skill', '')),
            'name': _base_name(hk.get('skill', '')),
            'spell_id': hk.get('spell_id'),
            'unlock_level': int(hk.get('unlock_level') or 10),
            'category': str(hk.get('category', '')),
            'required_block': block,
            'utility': healer or block in ('interrupt', 'lowhp', 'target_enrage'),
        })
    return out


def default_knob_values(class_id: str, spec_id: str, level: int = 90) -> dict[str, Any]:
    """回傳該專精所有控制項的預設值字典。"""
    defn = get_spec_logic(class_id, spec_id, level)
    return {k.key: k.default for k in defn.knobs}


def validate_knob_values(class_id: str, spec_id: str, raw: dict | None, level: int = 90) -> dict[str, Any]:
    """驗證並夾限使用者輸入的專精參數，防止非法字串或越界數值。"""
    defn = get_spec_logic(class_id, spec_id, level)
    src = raw if isinstance(raw, dict) else {}
    out: dict[str, Any] = {}
    for knob in defn.knobs:
        val = src.get(knob.key, knob.default)
        if knob.kind == 'bool':
            out[knob.key] = bool(val)
        elif knob.kind == 'choice':
            valid_vals = {c[0] for c in knob.choices}
            sval = str(val) if val is not None else str(knob.default)
            out[knob.key] = sval if sval in valid_vals else str(knob.default)
        else:
            try:
                iv = int(val)
            except (TypeError, ValueError):
                iv = int(knob.default)
            out[knob.key] = max(knob.min_val, min(knob.max_val, iv))
    return out


def _resolve_template_value(val: Any, knobs: dict[str, Any]) -> Any:
    """解析規則模板中的動態參數（如 '@finisher_cp'、'@dot_lock_10'）。"""
    if not isinstance(val, str) or not val.startswith('@'):
        return val
    token = val[1:]
    if token.startswith('dot_lock_'):
        if not knobs.get('dot_lock_enable', True):
            return 0
        try:
            return int(token.split('_')[-1])
        except ValueError:
            return 0
    return knobs.get(token)


def _base_name(name: Any) -> str:
    return re.split(r'\s*[/／]\s*', str(name))[0].split('（')[0].strip()


def slot_key_map(class_id: str, spec_id: str, level: int = 90, version: str = 'retail',
                 knobs: dict[str, Any] | None = None) -> dict[str, str]:
    """技能名稱 → 目前實際鍵位（'1'..'0' 或第二排 'S1'..'S0'，依統一分區）。

    規則模板用技能名稱綁定，套用時才換算成鍵位，避免「門檻掛到別的技能」。完整名稱與第一個名稱都能查；
    沒排上快捷列的技能退回技能頁原始鍵位。
    """
    if is_rogue_starter(class_id, level):
        return {str(s['name']): str(s['key']) for s in ROGUE_STARTER_SLOTS}
    out: dict[str, str] = {}
    for item in zone_plan(class_id, spec_id, level, version, knobs):
        if item.get('zone') == 'macro':
            continue
        for n in (item.get('full_name'), item.get('name')):
            if n:
                out.setdefault(str(n), str(item['key']))
                out.setdefault(_base_name(str(n)), str(item['key']))
    guide = wow_spellbook.get_spells(version, class_id, spec_id, int(level or 90))
    for entry in guide.get('all_levels', []):
        k = str(getattr(entry, 'key', '')).strip()
        if k and k in '1234567890':
            out.setdefault(str(entry.name), k)
            out.setdefault(_base_name(entry.name), k)
    return out


def resolve_slot(token: str, keymap: dict[str, str]) -> int | None:
    """模板的鍵：'1'..'0' 直接是格號；其他字串當技能名稱查目前鍵位，查不到回傳 None（該條規則略過）。"""
    t = str(token)
    key = t if (len(t) == 1 and t in '1234567890') else keymap.get(t) or keymap.get(_base_name(t))
    if not key:
        return None
    return zone_slot_number(key)


def summary_text(class_id: str, spec_id: str, level: int = 90, version: str = 'retail') -> str:
    """循環說明文字：把「鍵 N 技能名」的 N 換成目前實際鍵位（自訂技能書或優先度改變後文字不會對錯格）。"""
    defn = get_spec_logic(class_id, spec_id, level)
    try:
        keymap = slot_key_map(class_id, spec_id, level, version)
    except Exception:
        return defn.summary

    def fix(m: re.Match) -> str:
        name = m.group(2)
        for cand in sorted(keymap, key=len, reverse=True):
            if name.startswith(cand):
                return f'鍵 {keymap[cand]} {name}'
        return m.group(0)
    return re.sub(r'鍵 ?([0-9]) ?([^\s，、→／()（）。：；]+)', fix, defn.summary)


def build_slot_rules(class_id: str, spec_id: str, level: int, raw_knobs: dict | None = None,
                     version: str = 'retail') -> dict[int, dict[str, Any]]:
    """依職業、專精、等級與使用者參數，產出 1..10 格的 /eab specRules 字典。"""
    defn = get_spec_logic(class_id, spec_id, level)
    knobs = validate_knob_values(class_id, spec_id, raw_knobs, level)
    rules: dict[int, dict[str, Any]] = {}
    keymap = slot_key_map(class_id, spec_id, level, version, knobs)

    for key_str, tpl in defn.slot_templates.items():
        slot = resolve_slot(key_str, keymap)
        if slot is None:
            continue
        resolved: dict[str, Any] = {}
        for rk, rv in tpl.items():
            v = _resolve_template_value(rv, knobs)
            if isinstance(v, bool):
                if v:
                    resolved[rk] = True
            elif isinstance(v, (int, float)):
                if v > 0:
                    resolved[rk] = int(v)
            elif v is not None:
                resolved[rk] = v
        if resolved:
            rules[slot] = resolved

    if knobs.get('exclude_utility_keys', False):
        for uk in defn.utility_keys:
            slot = resolve_slot(uk, keymap)
            if slot is not None:
                rules[slot] = {'enabled': False}

    if knobs.get('exclude_heal_keys', False):
        for name in defn.heal_keys:
            slot = resolve_slot(name, keymap)
            if slot is not None:
                rules[slot] = {'enabled': False}

    if knobs.get('include_utility_bar', False) and not is_rogue_starter(class_id, level):
        for hk in utility_hotkeys(class_id, spec_id):
            slot = 10 if hk['key'] == '0' else int(hk['key'])
            if hk['utility']:
                rules[slot] = {'enabled': False}

    if knobs.get('no_cast_while_moving', False) and not is_rogue_starter(class_id, level):
        for name, info in cast_kinds(class_id, spec_id, level, version).items():
            if info['kind'] not in ('cast', 'channel'):
                continue
            slot = resolve_slot(name, keymap)
            if slot is None:
                hk = next((h for h in utility_hotkeys(class_id, spec_id) if h['name'] == name), None)
                slot = (10 if hk['key'] == '0' else int(hk['key'])) if hk else None
            if slot is None or rules.get(slot, {}).get('enabled') is False:
                continue
            rules.setdefault(slot, {})['noMove'] = True

    if knobs.get('tactical_row2_enable', False):
        for item in tactical_row2_slots(class_id, spec_id, level):
            slot = int(item['slot'])
            rule = copy.deepcopy(item.get('rule') or {})
            if rule:
                rules[slot] = rule

    if knobs.get('rotation_ext_enable', False):
        for item in [x for x in zone_plan(class_id, spec_id, level, version, knobs) if x.get('rotation_ext')]:
            rule = {k: _resolve_template_value(v, knobs) for k, v in (item.get('rule') or {}).items()}
            rules[int(item['slot'])] = rule or {'targetMode': 'any'}

    if str(class_id or '').lower() == 'warlock':
        mcc_slot = warlock_multi_cc_slot(knobs.get('multi_cc_mode', 'off'))
        if mcc_slot:
            rules[int(mcc_slot['slot'])] = copy.deepcopy(mcc_slot['rule'])

    return rules


_SPELL_INFO = None


def spell_info_table() -> dict[str, dict]:
    """data/spell_info_12_1.json：技能 ID → 施法類型、讀條／引導秒數、傷害係數（DB2）。"""
    global _SPELL_INFO
    if _SPELL_INFO is None:
        try:
            _SPELL_INFO = json.loads((_TALENT_DATA_DIR / 'spell_info_12_1.json').read_text(encoding='utf-8'))['spells']
        except (OSError, ValueError, KeyError):
            _SPELL_INFO = {}
    return _SPELL_INFO


def cast_kinds(class_id: str, spec_id: str, level: int = 90, version: str = 'retail') -> dict[str, dict]:
    """這個專精 1~0 各技能的施法資料：{技能名稱: {'kind','cast','channel','coef','spell_id'}}（查不到的不列）。"""
    if is_rogue_starter(class_id, level):
        return {}
    table = spell_info_table()
    ids = talent_spell_ids(class_id, spec_id)
    names = list(slot_key_map(class_id, spec_id, level, version)) + [h['name'] for h in utility_hotkeys(class_id, spec_id)]
    out = {}
    for name in names:
        sid = ids.get(_base_name(name))
        info = table.get(str(sid)) if sid else None
        if info and _base_name(name) not in out:
            out[_base_name(name)] = dict(info, spell_id=sid)
    return out


_TALENT_DATA_DIR = Path(__file__).parent / 'data'


def _talent_data(class_id: str) -> dict:
    path = _TALENT_DATA_DIR / f'{class_id}_talents.json'
    try:
        return json.loads(path.read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return {}


def talent_spell_ids(class_id: str, spec_id: str) -> dict[str, int]:
    """從天賦頁資料（data/<職業>_talents.json，名稱都經 DB2 驗證）取技能名稱 → spell ID。

    快捷列套用時插件先用 ID 拿技能，ID 拿不到才用台服名稱；沒有資料或沒有 ID 時回傳空字典。
    """
    spec = (_talent_data(class_id).get('specs') or {}).get(spec_id) or {}
    out: dict[str, int] = {}
    for hk in spec.get('hotkeys', []):
        sid = hk.get('spell_id')
        if isinstance(sid, int) and sid > 0:
            out.setdefault(_base_name(hk.get('skill', '')), sid)
    # 天賦資料沒有的（例如盜賊舊資料）改查 12.1 技能名稱參考表（同名多個 ID 時取最小的）
    for sid_txt, name in sorted(_spell_reference_ids(class_id).items(), key=lambda kv: int(kv[0])):
        out.setdefault(str(name), int(sid_txt))
    return out


def _spell_reference_ids(class_id: str) -> dict[str, str]:
    try:
        ref = json.loads((_TALENT_DATA_DIR / 'spell_reference_12_1.json').read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return {}
    return ((ref.get('classes') or {}).get(class_id) or {}).get('ids') or {}


def spec_wow_id(class_id: str, spec_id: str) -> int:
    """遊戲的專精 ID（GetSpecializationInfo）；查不到回傳 0（插件端視為不檢查專精）。"""
    try:
        return int((_talent_data(class_id).get('spec_ids') or {}).get(spec_id) or 0)
    except (TypeError, ValueError):
        return 0


# ---------------------------------------------------------------- /eab 內建巨集庫自動帶入推薦技能條
_MACRO_LIB_CACHE: dict[str, Any] = {}
_TOOLTIP_RE = re.compile(r'#showtooltip[ \t]+([^\n]+)')
_CAST_RE = re.compile(r'/cast[ \t]+(?:\[[^\]]*\][ \t]*)*([^\n;\[]+)')


def _builtin_macro_library() -> dict[str, list[dict[str, Any]]]:
    """讀取最新的 ESP32AssistBlocks_MacrosData.lua（依檔案修改時間快取，避免每次推薦都重新解析）。"""
    import eab_macros_parser as mp
    path = mp.locate_latest_macros_lua()
    if path is None:
        return {}
    try:
        st = path.stat()
    except OSError:
        return {}
    stamp = (str(path), st.st_mtime_ns, st.st_size)
    if _MACRO_LIB_CACHE.get('stamp') != stamp:
        try:
            lib = mp.parse_builtin_macros_lua(path.read_text(encoding='utf-8', errors='replace'))
        except Exception:
            lib = {}
        _MACRO_LIB_CACHE.update(stamp=stamp, lib=lib)
    return _MACRO_LIB_CACHE.get('lib') or {}


def macro_primary_spell(body: str) -> str:
    """巨集主要施放的技能名：優先取 #showtooltip，沒有就取第一個 /cast。"""
    m = _TOOLTIP_RE.search(str(body or '')) or _CAST_RE.search(str(body or ''))
    return m.group(1).strip() if m else ''


def find_library_macro(class_id: str, name: str, spell_id: Any = None,
                       library: dict[str, list[dict[str, Any]]] | None = None,
                       slot: dict[str, Any] | None = None) -> dict[str, Any] | None:
    """在本職業（優先）與通用 /eab 內建巨集中，找施放同一個技能的巨集。

    比對順序：本職業 spell_id 相同 → 本職業 #showtooltip 名稱相同 → 通用巨集同樣兩種比對。
    有 slot 時只考慮適合放在該格的巨集（見 macro_fits_slot）。
    """
    lib = _builtin_macro_library() if library is None else library
    wow_cls = eab_sync.CLASS_ID_TO_WOW.get(str(class_id or '').lower(), str(class_id or '').upper())
    base = _base_name(name or '')
    best: tuple[tuple[int, int], dict[str, Any]] | None = None
    for rank, cat in enumerate((wow_cls, 'COMMON')):
        for macro in lib.get(cat, []) or []:
            body = str(macro.get('body') or '')
            mname = str(macro.get('name') or '')
            if not body or not mname:
                continue
            if slot is not None and not macro_fits_slot(body, slot):
                continue
            if spell_id and macro.get('spell_id') == spell_id:
                score = (rank, 0)
            elif base and _base_name(macro_primary_spell(body)) == base:
                score = (rank, 1)
            else:
                continue
            if best is None or score < best[0]:
                best = (score, macro)
    return best[1] if best else None


_COND_GROUP_RE = re.compile(r'\[([^\]]*)\]')
_UNIT_RE = re.compile(r'(?:@|\btarget=)([a-z0-9]+)', re.I)


def macro_retarget_kind(body: str) -> str | None:
    """巨集是否把技能放到「目前目標／自己」以外的單位。

    回傳 None（不改對象）、'help'（只改成友方，例如誤導給坦克）或 'harm'（改打其他敵方，如 @focus／@mouseover）。
    """
    kind = None
    for group in _COND_GROUP_RE.findall(str(body or '')):
        units = [u.lower() for u in _UNIT_RE.findall(group)]
        if not units or all(u in ('player', 'target') for u in units):
            continue
        conds = {c.strip().lower() for c in group.split(',')}
        if 'help' in conds:
            kind = kind or 'help'
        else:
            return 'harm'
    return kind


def macro_safe_for_auto_press(body: str) -> bool:
    """程式會重複自動按同一顆鍵，兩種巨集不適合：
    1. 開關型（/cancelaura 自己施放的技能，例如秒解龜殼）：低血量時再按一次會把無敵取消；
    2. 施放後馬上 /stopcasting 或 /cqs：會把剛開始的讀條／引導自己打斷。"""
    text = str(body or '')
    main = _base_name(macro_primary_spell(text))
    lines = [ln.strip() for ln in text.splitlines() if ln.strip()]
    cast_seen = False
    for ln in lines:
        low = ln.lower()
        if low.startswith('/cancelaura') and main and _base_name(ln.split(None, 1)[1] if ' ' in ln else '') == main:
            return False
        if low.startswith(('/cast', '/use', '/castsequence')):
            cast_seen = True
        elif cast_seen and (low.startswith('/stopcasting') or low.startswith('/cqs') or low.startswith('/cancelqueuedspell')):
            return False
    return True


def macro_fits_slot(body: str, item: dict[str, Any]) -> bool:
    """自動送鍵是依「目前目標」判斷的，巨集不能把技能打到別的敵人身上；
    改成友方的巨集（誤導、偷天換日給坦克）只放第二排戰術格，補血鍵與輸出鍵都不放。"""
    if not macro_safe_for_auto_press(body):
        return False
    kind = macro_retarget_kind(body)
    if kind is None:
        return True
    return kind == 'help' and str(item.get('key', '')).upper().startswith('S')


def attach_library_macros(class_id: str, slots: list[dict[str, Any]],
                          library: dict[str, list[dict[str, Any]]] | None = None) -> list[dict[str, Any]]:
    """推薦技能條的每一格：有施放同技能的 /eab 內建巨集就改放巨集（技能名稱與 id 不變，亮燈照常）。

    已經指定巨集的格子（例如術士 EAB_魅惑）不動。回傳新清單，不修改傳入的資料。
    """
    out: list[dict[str, Any]] = []
    for item in slots:
        entry = dict(item)
        if not entry.get('macroName'):
            macro = find_library_macro(class_id, str(entry.get('name') or ''),
                                       entry.get('id') or entry.get('spell_id'), library, slot=entry)
            if macro:
                entry['macroName'] = str(macro['name'])
                entry['macroBody'] = str(macro['body'])
                entry['macroTitle'] = str(macro.get('title') or macro['name'])
        out.append(entry)
    return out


def _raw_spec_slots(class_id: str, spec_id: str, level: int, version: str = 'retail',
                    include_utility: bool = False) -> list[dict[str, Any]]:
    """技能頁／天賦資料原始的 1~0 技能清單（分區前）；實際快捷列擺位請用 zone_plan()／build_spec_slots()。"""
    if is_rogue_starter(class_id, level):
        return [dict(item) for item in ROGUE_STARTER_SLOTS]

    guide = wow_spellbook.get_spells(version, class_id, spec_id, int(level or 90))
    ids = talent_spell_ids(class_id, spec_id)
    seen_keys: set[str] = set()
    slots: list[dict[str, Any]] = []
    # 全部等級的技能都列出（原本只取已解鎖＋接下來 3 個，低等級時後面的鍵不會放上快捷列）；
    # 還沒學會的由遊戲端 BarApply 跳過，Python 端只啟用已解鎖的
    for entry in list(guide.get('unlocked', [])) + list(guide.get('all_levels', [])):
        k = str(getattr(entry, 'key', '')).strip()
        if not k or k not in '1234567890' or k in seen_keys:
            continue
        seen_keys.add(k)
        base_name = _base_name(entry.name)
        item = {
            'key': k,
            'name': base_name,
            'full_name': str(entry.name),
            'unlock_level': int(entry.unlock_level),
            'role': str(entry.role),
        }
        if ids.get(base_name):
            item['id'] = ids[base_name]
        slots.append(item)
    if include_utility:
        for hk in utility_hotkeys(class_id, spec_id):
            if hk['key'] in seen_keys:
                continue
            seen_keys.add(hk['key'])
            item = {'key': hk['key'], 'name': hk['name'], 'full_name': hk['skill'],
                    'unlock_level': hk['unlock_level'], 'role': hk['category'], 'utility': hk['utility']}
            sid = hk.get('spell_id') if isinstance(hk.get('spell_id'), int) else ids.get(hk['name'])
            if sid:
                item['id'] = sid
            slots.append(item)
    slots.sort(key=lambda s: 10 if s['key'] == '0' else int(s['key']))
    return slots


# ============================================================ 統一快捷列分區
# 所有職業同一套位置，看格子就知道是什麼技能：
#   第一排 1~6 單體循環（補師 1~4 輸出、5~6 補血）｜7 斷法｜8 爆發｜9 自我治療｜0 減傷保命（補師 7~0 小隊補血鍵）
#   第二排 S1~S3 AoE 區（只在群怪模式按）｜S4~S5 核心擴充｜S6 驅散｜S7 控場｜S8 機動／第二保命｜S9~S0 巨集區（手動用）
AOE_ZONE_KEYS = ('S1', 'S2', 'S3')
EXT_ZONE_KEYS = ('S4', 'S5')
DISPEL_ZONE_KEY = 'S6'
CC_ZONE_KEY = 'S7'
MOBILITY_ZONE_KEY = 'S8'
MACRO_ZONE_KEYS = ('S9', 'S0')

# 各專精「只在群怪才有用」的技能（單體時按了是浪費），分區時移到 S1~S3。
# 單體也會用的範圍技（守護揮擊填充、血魄死亡凋零、防戰雷霆一擊、防騎奉獻、浩劫獻祭光環…）留在 1~6。
AOE_ONLY_SPELLS: dict[tuple[str, str], tuple[str, ...]] = {
    ('rogue', 'assassination'): ('飛舞刀刃',),
    ('rogue', 'outlaw'): ('劍刃亂舞',),
    ('rogue', 'subtlety'): ('手裏劍風暴',),
    ('warrior', 'arms'): ('旋風斬',),
    ('warrior', 'fury'): ('旋風斬',),
    ('mage', 'frost'): ('暴風雪',),
    ('mage', 'fire'): ('烈焰風暴',),
    ('mage', 'arcane'): ('魔爆術',),
    ('paladin', 'retribution'): ('神性風暴',),
    ('paladin', 'holy'): ('奉獻',),
    ('warlock', 'affliction'): ('腐蝕種子',),
    ('warlock', 'demonology'): ('小鬼爆破',),
    ('warlock', 'destruction'): ('火焰之雨',),
    ('druid', 'feral'): ('揮擊',),
    ('druid', 'balance'): ('星殞術',),
    ('shaman', 'elemental'): ('閃電鏈',),
    ('shaman', 'enhancement'): ('閃電轟擊',),
    ('death_knight', 'unholy'): ('死亡凋零',),
    ('monk', 'windwalker'): ('鶴旋踢',),
    ('monk', 'brewmaster'): ('鶴旋踢',),
    ('monk', 'mistweaver'): ('鶴旋踢',),
    ('evoker', 'devastation'): ('蒼藍打擊',),
    ('evoker', 'preservation'): ('蒼藍打擊',),
}
DISPEL_SPELLS = frozenset({'解除詛咒', '淨化疾病', '淨化毒素', '清除腐化', '淨化靈魂', '清創生血', '灼燒之焰'})


def zone_slot_number(key: str) -> int:
    """'1'..'9' → 1..9、'0' → 10、'S1'..'S9' → 11..19、'S0' → 20。"""
    k = str(key)
    if k.upper().startswith('S'):
        d = k[1:]
        return 20 if d == '0' else 10 + int(d)
    return 10 if k == '0' else int(k)


def _is_healer(class_id: str, spec_id: str) -> bool:
    try:
        return class_registry.spec_definition(class_id, spec_id).role == 'healer'
    except Exception:
        return False


def _with_key(item: dict[str, Any], key: str, zone: str) -> dict[str, Any]:
    out = dict(item)
    out['key'] = key
    out['slot'] = zone_slot_number(key)
    out['zone'] = zone
    return out


def zone_plan(class_id: str, spec_id: str, level: int, version: str = 'retail',
              knobs: dict[str, Any] | None = None) -> list[dict[str, Any]]:
    """依統一分區規則排出 20 格（1~0、S1~S0）的技能／巨集；每格附 zone：
    single 單體｜dps 補師輸出｜heal 補血｜utility 7~0 功能鍵｜aoe｜ext 核心擴充｜tactical 驅散控場機動｜macro 巨集。

    knobs 只看 rotation_ext_enable（預設開）與 multi_cc_mode（術士 S7 自動魅惑巨集）。
    """
    raw = _raw_spec_slots(class_id, spec_id, level, version, include_utility=True)
    if is_rogue_starter(class_id, level):
        return [_with_key(x, x['key'], 'single') for x in raw]
    knobs = knobs or {}
    cid, sid = str(class_id or '').lower(), str(spec_id or '')
    healer = _is_healer(cid, sid)
    rot = [x for x in raw if x['key'] in '123456']
    util = [x for x in raw if x['key'] in '7890']
    plan: list[dict[str, Any]] = [_with_key(x, x['key'], 'heal' if healer else 'utility') for x in util]

    aoe_names = AOE_ONLY_SPELLS.get((cid, sid), ())
    aoe_items = [x for x in rot if x['name'] in aoe_names][:len(AOE_ZONE_KEYS)]
    rest = [x for x in rot if x not in aoe_items]
    overflow: list[dict[str, Any]] = []
    if healer:
        defn = SPEC_LOGIC.get((cid, sid))
        # 補血技能：專精邏輯列的治療技能＋補師 7~0 小隊補血鍵用到的技能（例如戒律的真言術：盾）
        heal_names = (set(defn.heal_keys) if defn else set()) | {x['name'] for x in util}
        dps = [x for x in rest if x['name'] not in heal_names]
        # 7~0 已經有的補血技能不在 1~6 重複放（同一招佔兩格沒有意義）
        util_names = {x['name'] for x in util}
        heals = [x for x in rest if x['name'] in heal_names and x['name'] not in util_names]
        first = dps[:4]
        overflow = dps[4:]
        while len(first) < 4 and heals:
            first.append(heals.pop(0))
        plan += [_with_key(x, str(i), 'dps') for i, x in enumerate(first, start=1)]
        plan += [_with_key(x, str(i), 'heal') for i, x in enumerate(heals[:2], start=len(first) + 1)]
        used_row1 = len(first) + len(heals[:2])
    else:
        plan += [_with_key(x, str(i), 'single') for i, x in enumerate(rest[:6], start=1)]
        overflow = rest[6:]
        used_row1 = len(rest[:6])
    plan += [_with_key(x, k, 'aoe') for x, k in zip(aoe_items, AOE_ZONE_KEYS)]

    # 核心擴充：先補 1~6 的空格（單體循環優先順序最低），再放 S4~S5
    on_bar = {x['name'] for x in plan}
    ext_pool: list[dict[str, Any]] = []
    if knobs.get('rotation_ext_enable', True):
        for item in ROTATION_EXT_PRESETS.get((cid, sid), ()):
            if _base_name(item['name']) in on_bar:
                continue
            ext_pool.append({
                'name': item['name'], 'full_name': item['name'], 'id': item['id'],
                'unlock_level': int(item['unlock_level']), 'role': item.get('note', ''),
                'rule': copy.deepcopy(item.get('rule') or {}), 'note': item.get('note', ''),
                'rotation_ext': True, 'clearIfMissing': True,
            })
    ext_pool = overflow + ext_pool
    if not healer:
        free_row1 = [str(i) for i in range(used_row1 + 1, 7)]
        while free_row1 and ext_pool:
            plan.append(_with_key(ext_pool.pop(0), free_row1.pop(0), 'ext'))
    plan += [_with_key(x, k, 'ext') for x, k in zip(ext_pool, EXT_ZONE_KEYS)]

    # 驅散／控場／機動：從職業戰術清單挑，和 1~0 重複的不放
    on_bar = {x['name'] for x in plan}
    tactical = [x for x in TACTICAL_ROW2_PRESETS.get(cid, ()) if x['name'] not in on_bar]
    picked: set[str] = set()

    def take(pred):
        for x in tactical:
            if x['name'] not in picked and pred(x):
                picked.add(x['name'])
                return x
        return None

    dispel = take(lambda x: x['name'] in DISPEL_SPELLS)
    mcc = warlock_multi_cc_slot(knobs.get('multi_cc_mode', 'off')) if cid == 'warlock' else None
    cc = None if mcc else take(lambda x: x['key'] == 'S1')
    # 機動／第二保命：優先挑職業清單裡原本就是保命／位移的格子（S7、S6），沒有才用其他功能技
    mobility = take(lambda x: x['key'] in ('S7', 'S6')) or take(lambda x: True)
    for item, key in ((dispel, DISPEL_ZONE_KEY), (mcc or cc, CC_ZONE_KEY), (mobility, MOBILITY_ZONE_KEY)):
        if item:
            plan.append(_with_key(copy.deepcopy(item), key, 'tactical'))

    # 巨集區（手動用，程式不會自動按）：S9 戰鬥安全換怪、S0 本職業斷法巨集（專注／滑鼠指向）
    macros: list[dict[str, Any]] = [{
        'name': '戰鬥換怪', 'full_name': '戰鬥換怪', 'unlock_level': 1,
        'macroName': '戰鬥換怪', 'macroBody': '/targetenemy [combat,noexists][combat,dead][combat,help]',
    }]
    kick = next((x for x in util if x['key'] == '7'), None)
    if kick and not healer:
        m = find_library_macro(cid, kick['name'], kick.get('id'))
        if m:
            macros.append({'name': kick['name'], 'full_name': m['name'], 'unlock_level': int(kick.get('unlock_level') or 1),
                           'id': kick.get('id'), 'macroName': m['name'], 'macroBody': m['body']})
    plan += [_with_key(x, k, 'macro') for x, k in zip(macros, MACRO_ZONE_KEYS)]
    plan.sort(key=lambda x: x['slot'])
    return plan


def build_spec_slots(class_id: str, spec_id: str, level: int, version: str = 'retail',
                     include_utility: bool = False, knobs: dict[str, Any] | None = None) -> list[dict[str, Any]]:
    """快捷列第一排 1~0（依統一分區排好；include_utility=False 時只回傳 1~6）。"""
    keys = '1234567890' if include_utility else '123456'
    return [x for x in zone_plan(class_id, spec_id, level, version, knobs) if x['key'] in keys]


def row2_zone_slots(class_id: str, spec_id: str, level: int, version: str = 'retail',
                    knobs: dict[str, Any] | None = None) -> list[dict[str, Any]]:
    """快捷列第二排 S1~S0（AoE 區、核心擴充、驅散控場機動、巨集區）。"""
    return [x for x in zone_plan(class_id, spec_id, level, version, knobs) if str(x['key']).startswith('S')]


def _lua_str(text: Any) -> str:
    return '"' + str(text).replace('\\', '\\\\').replace('"', '\\"').replace('\n', ' ') + '"'


def _lua_multiline_str(text: Any) -> str:
    """保留換行符號（轉為 \\n）的 Lua 字串，供自動建立多行魔獸巨集使用。"""
    s = str(text).replace('\\', '\\\\').replace('"', '\\"').replace('\r\n', '\n').replace('\r', '\n').replace('\n', '\\n')
    return '"' + s + '"'


def _lua_rule_table(rule: dict[str, Any]) -> str:
    parts: list[str] = []
    for k in sorted(rule.keys()):
        v = rule[k]
        if isinstance(v, bool):
            parts.append(f'{k} = {"true" if v else "false"}')
        elif isinstance(v, (int, float)):
            parts.append(f'{k} = {int(v)}')
        else:
            parts.append(f'{k} = {_lua_str(v)}')
    return '{ ' + ', '.join(parts) + ' }'


def render_pending_bar_lua(
    class_id: str,
    spec_id: str,
    level: int,
    slots: list[dict[str, Any]],
    rules: dict[int, dict[str, Any]],
    title: str,
    token: str,
    spec_wow_id: int = 0,
    row2_enabled: bool = False,
    bindings: list[dict[str, Any]] | None = None,
    eab_blocks: list[dict[str, Any]] | None = None,
) -> str:
    """產生 ESP32AssistBlocks_Pending.lua（同時包含 1~0 與選用 S1~S6 技能擺位與 /eab specRules 色塊規則）。

    bindings：Python 送鍵需要的遊戲按鍵綁定（見 game_bindings.required_bindings），插件套用時一併綁上。
    """
    wow_class = eab_sync.CLASS_ID_TO_WOW.get(str(class_id), str(class_id).upper())
    lines = [
        '-- 由 Python 職業邏輯／天賦頁自動產生，請勿手動修改。',
        'local _, NS = ...',
        'NS.PendingBarLayout = {',
        f'    token = {_lua_str(token)},',
        f'    class = {_lua_str(wow_class)},',
        f'    specID = {int(spec_wow_id or 0)},',
        f'    title = {_lua_str(title)},',
        f'    row2Enabled = {"true" if row2_enabled else "false"},',
        '    slots = {',
    ]
    for item in slots:
        key_str = str(item['key'])
        if 'slot' in item:
            slot = int(item['slot'])
        elif key_str.upper().startswith('S') and key_str[1:].isdigit():
            s_num = int(key_str[1:])
            slot = 20 if s_num == 0 else (10 + s_num)
        else:
            slot = 10 if key_str == '0' else int(key_str)
        name = re.split(r'\s*[/／]\s*', str(item.get('name', '')))[0].split('（')[0].strip()
        sid = item.get('id') or item.get('spell_id')
        id_part = f'id = {int(sid)}, ' if sid else ''
        macro_part = ''
        if item.get('macroName') and item.get('macroBody'):
            macro_part = (
                f', macroName = {_lua_str(item["macroName"])}, '
                f'macroBody = {_lua_multiline_str(item["macroBody"])}'
            )
        clear_part = ', clearIfMissing = true' if item.get('clearIfMissing') else ''
        lines.append(f'        [{slot}] = {{ {id_part}name = {_lua_str(name)}{macro_part}{clear_part} }},')
    lines.append('    },')
    if rules:
        lines.append('    rules = {')
        for slot in sorted(rules.keys()):
            lines.append(f'        [{int(slot)}] = {_lua_rule_table(rules[slot])},')
        lines.append('    },')
    if eab_blocks:
        lines.append('    eabBlocks = {')
        for b in eab_blocks:
            parts = [f'key = {_lua_str(b["key"])}', f'logicKey = {_lua_str(b["logicKey"])}',
                     'enabled = ' + ('true' if b.get('enabled') else 'false')]
            if b.get('pct') is not None:
                parts.append(f'pct = {int(b["pct"])}')
            if b.get('customName'):
                parts.append(f'customName = {_lua_str(b["customName"])}')
            lines.append('        { ' + ', '.join(parts) + ' },')
        lines.append('    },')
    if bindings:
        lines.append('    bindings = {')
        for b in bindings:
            parts = [f'key = {_lua_str(b["key"])}', f'label = {_lua_str(b.get("label", ""))}']
            if b.get('command'):
                parts.append(f'command = {_lua_str(b["command"])}')
            else:
                parts.append(f'macroName = {_lua_str(b["macroName"])}')
                parts.append(f'macroBody = {_lua_multiline_str(b["macroBody"])}')
            lines.append('        { ' + ', '.join(parts) + ' },')
        lines.append('    },')
    lines += ['}', '']
    return '\n'.join(lines)


# 專案內最新版插件（INSTALL_WOW_ADDON.cmd 的來源）；同步到遊戲時自動把有變更的檔案複製過去
PROJECT_ADDON_DIR = Path(__file__).resolve().parents[1] / 'wow-addon' / 'ESP32AssistBlocks'
_ADDON_SYNC_SUFFIXES = ('.lua', '.toc', '.xml')
_ADDON_SYNC_SKIP = {'ESP32AssistBlocks_Pending.lua'}   # Python 每次同步自己寫的配置，不從專案複製
LAST_ADDON_SYNC: dict[str, Any] = {'updated': [], 'backup': None, 'needs_restart': False, 'error': None}


def sync_addon_files(game_addon_dir: Path, source_dir: Path | None = None,
                     backup_root: Path | None = None) -> dict[str, Any]:
    """把專案版插件中「和遊戲裡不同」的檔案複製到遊戲插件資料夾（先備份被覆蓋的舊檔）。

    只處理 .lua／.toc／.xml，不刪除遊戲裡多出來的檔案，也不動 Pending.lua 與 SavedVariables。
    回傳 {'updated': [檔名], 'backup': 備份資料夾或 None, 'needs_restart': .toc 或新檔案（/reload 不會讀，要重開遊戲）}。
    """
    import shutil
    src = Path(source_dir) if source_dir is not None else PROJECT_ADDON_DIR
    dst = Path(game_addon_dir)
    result: dict[str, Any] = {'updated': [], 'backup': None, 'needs_restart': False, 'error': None}
    if not src.is_dir() or not dst.is_dir():
        return result
    changed: list[Path] = []
    for f in sorted(src.iterdir()):
        if not f.is_file() or f.suffix.lower() not in _ADDON_SYNC_SUFFIXES or f.name in _ADDON_SYNC_SKIP:
            continue
        target = dst / f.name
        if not target.is_file() or target.read_bytes() != f.read_bytes():
            changed.append(f)
    if not changed:
        return result
    root = Path(backup_root) if backup_root is not None else src.parent / 'backups'
    backup = root / ('ESP32AssistBlocks_' + time.strftime('%Y%m%d_%H%M%S') + '_auto')
    for f in changed:
        target = dst / f.name
        if target.is_file():
            backup.mkdir(parents=True, exist_ok=True)
            shutil.copy2(target, backup / f.name)
            result['backup'] = backup
        else:
            result['needs_restart'] = True        # 新檔案：遊戲要重開才會依 .toc 載入
        if f.suffix.lower() == '.toc':
            result['needs_restart'] = True
        shutil.copy2(f, target)
        result['updated'].append(f.name)
    return result


def write_pending_lua_file(lua_text: str) -> Path:
    """寫入 ESP32AssistBlocks_Pending.lua 至魔獸插件資料夾；找不到時拋出清楚錯誤。

    寫入前先把專案裡較新的插件檔案同步進遊戲（結果記在 LAST_ADDON_SYNC），不用另外執行 INSTALL_WOW_ADDON.cmd。
    """
    sv = eab_sync.find_saved_variables()
    if sv is None:
        raise RuntimeError('找不到魔獸的 SavedVariables，無法定位插件資料夾。')
    addon = Path(sv).parents[4] / 'Interface' / 'AddOns' / 'ESP32AssistBlocks'
    LAST_ADDON_SYNC.update({'updated': [], 'backup': None, 'needs_restart': False, 'error': None})
    try:
        LAST_ADDON_SYNC.update(sync_addon_files(addon))
    except OSError as exc:
        LAST_ADDON_SYNC['error'] = f'自動更新插件失敗：{exc}（可改用 INSTALL_WOW_ADDON.cmd）'
    if not (addon / 'ESP32AssistBlocks_BarApply.lua').is_file():
        raise RuntimeError(f'遊戲裡的插件版本太舊（{addon} 沒有快捷列套用功能），請先執行 INSTALL_WOW_ADDON.cmd 更新插件。')
    target = addon / 'ESP32AssistBlocks_Pending.lua'
    text = lua_text
    if 'NS.PendingCombatLog' not in text and target.is_file():
        for ln in target.read_text(encoding='utf-8', errors='replace').splitlines():
            if 'NS.PendingCombatLog' in ln:
                text = text.rstrip() + '\n' + ln.strip() + '\n'
                break
    target.write_text(text, encoding='utf-8')
    return target


def aoe_zone_priority(class_id: str, spec_id: str, level: int, version: str = 'retail',
                      knobs: dict[str, Any] | None = None, enabled_keys=None) -> list[str]:
    """群怪模式白名單：AoE 區 S1~S3 → 專精推薦 AoE 順序裡的第一排技能（換成分區後的新鍵位）。

    enabled_keys 有給時只列出 Python 有啟用的鍵。白名單外的技能會由 aoe_mode 自動接在後面。
    """
    plan = zone_plan(class_id, spec_id, level, version, knobs)
    allowed = {str(k) for k in enabled_keys} if enabled_keys is not None else None
    out: list[str] = []

    def add(key: str) -> None:
        name = f'Skill_{key}'
        if name not in out and (allowed is None or key in allowed):
            out.append(name)

    for item in plan:
        if item.get('zone') == 'aoe':
            add(str(item['key']))
    by_name: dict[str, str] = {}
    for item in plan:          # plan 依格號排序：同名技能優先對應第一排 1~6
        if str(item['key']) in '1234567890':
            by_name.setdefault(item['name'], str(item['key']))
    raw_keys = {str(e.key): _base_name(e.name)
                for e in wow_spellbook.get_spells(version, class_id, spec_id, int(level or 90)).get('all_levels', [])}
    rec = wow_spellbook.get_spells(version, class_id, spec_id, int(level or 90)).get('recommended_aoe_priority', '')
    for k in [t for t in str(rec).split(',') if t]:
        key = by_name.get(raw_keys.get(k, ''))
        if key:
            add(key)
    return out


def apply_class_logic_and_sync(
    app,
    class_id: str,
    spec_id: str,
    level: int,
    raw_knobs: dict[str, Any] | None = None,
    version: str = 'retail',
) -> dict[str, Any]:
    """一鍵聯動：更新 Python Profile（只啟用已解鎖輸出鍵＋保存專精參數）並寫入遊戲 ESP32AssistBlocks_Pending.lua。"""
    if getattr(app, 'is_running', False):
        raise RuntimeError('請先停止視覺監控，再套用職業循環與 /eab 色塊同步。')

    lv = max(1, min(90, int(level or 1)))
    defn = get_spec_logic(class_id, spec_id, lv)
    knobs = validate_knob_values(class_id, spec_id, raw_knobs, lv)
    include_utility = bool(knobs.get('include_utility_bar', False)) and not is_rogue_starter(class_id, lv)
    # 統一分區：第一排 1~0＋第二排 S1~S0（AoE／核心擴充／驅散控場機動／巨集）
    slots = build_spec_slots(class_id, spec_id, lv, version=version, include_utility=include_utility, knobs=knobs)
    row2_items = [] if is_rogue_starter(class_id, lv) else row2_zone_slots(class_id, spec_id, lv, version, knobs)
    tactical_row2 = bool(row2_items)
    if row2_items:
        slots = list(slots) + row2_items
    if knobs.get('use_eab_macros', True):
        slots = attach_library_macros(class_id, slots)
    rules = build_slot_rules(class_id, spec_id, lv, knobs, version=version)

    config_path = Path(app.app_config_path)
    backup_path = settings_backup.create_backup(config_path, config_path.parent / 'backups')
    active = store.active(config_path)
    nodes = copy.deepcopy(active['nodes'])

    # 決定哪些 1~0 鍵應在 Python 端啟用：僅啟用「目前等級已解鎖」且未被規則標為 enabled=False 的輸出鍵
    slot_by_key = {str(s['key']): s for s in slots}
    enabled_keys: list[str] = []
    for key_ch in '1234567890':
        node_name = f'Skill_{key_ch}'
        if node_name not in nodes:
            continue
        slot_num = 10 if key_ch == '0' else int(key_ch)
        rule = rules.get(slot_num) or {}
        item = slot_by_key.get(key_ch)
        if item and lv >= int(item.get('unlock_level', 1)) and rule.get('enabled') is not False:
            nodes[node_name]['enabled'] = True
            nodes[node_name]['post_dispatch_cooldown_ms'] = 1200 if rule.get('dotLockSec') else 220
            nodes[node_name]['draft_skill_name'] = item['name']
            enabled_keys.append(key_ch)
        else:
            nodes[node_name]['enabled'] = False

    # 第二行戰術格（Skill_S1~Skill_S6）：啟用智能目標情境切換時同步建立／開啟，關閉時停用
    base_s1 = nodes.get('Skill_1') or {}
    base_s2 = nodes.get('Skill_2') or {}
    row1_x = int(base_s1.get('x', 24))
    row1_y = int(base_s1.get('y', 194))
    step_x = int(base_s2.get('x', row1_x + 28)) - row1_x if base_s2 else 28
    if step_x <= 0:
        step_x = 28
    row2_by_key = {str(item['key']): item for item in row2_items}

    def row2_auto(item: dict[str, Any]) -> bool:
        # 哪些第二排格子由 Python 自動按：AoE 區（只在群怪模式）、核心擴充（開關）、
        # 驅散控場機動（智能目標情境切換開關；術士自動魅惑巨集一律）；巨集區只給手動用
        zone = item.get('zone')
        if zone == 'aoe':
            return True
        if zone == 'ext':
            return bool(knobs.get('rotation_ext_enable', False)) or not item.get('rotation_ext')
        if zone == 'tactical':
            return bool(knobs.get('tactical_row2_enable', False)) or bool(item.get('macroName'))
        return False

    for idx, node_name in enumerate(TACTICAL_SKILL_SLOTS, start=1):
        key_label = node_name.removeprefix('Skill_')
        item = row2_by_key.get(key_label)
        if tactical_row2 and item and row2_auto(item) and lv >= int(item.get('unlock_level', 10)) \
                and (rules.get(zone_slot_number(key_label)) or {}).get('enabled') is not False:
            existing = copy.deepcopy(nodes.get(node_name) or {})
            existing.setdefault('mode', 'color')
            existing.setdefault('r', 0)
            existing.setdefault('g', 255)
            existing.setdefault('b', 0)
            existing.setdefault('tolerance', 25)
            existing.setdefault('sample_mode', '3x3')
            existing.setdefault('threshold', 175)
            existing.setdefault('min_delay', 25)
            existing.setdefault('max_delay', 60)
            existing['x'] = row1_x + (idx - 1) * step_x
            existing['y'] = row1_y + 26
            existing['enabled'] = True
            existing['post_dispatch_cooldown_ms'] = 400
            existing['draft_skill_name'] = item['name']
            existing['command'] = skill_command(node_name)
            nodes[node_name] = existing
            enabled_keys.append(key_label)
        elif node_name in nodes:
            nodes[node_name]['enabled'] = False

    # 儲存專精專屬邏輯參數（依 class.spec 分開存，互不污染）；套用專精循環時清除舊的視覺化自訂覆寫
    logic_store = copy.deepcopy(active.get('class_logic') or {})
    store_key = f'{class_id}.starter' if is_rogue_starter(class_id, lv) else f'{class_id}.{spec_id}'
    logic_store[store_key] = knobs
    if isinstance(logic_store.get('_custom_bars'), dict):
        logic_store['_custom_bars'].pop(store_key, None)

    update: dict[str, Any] = {
        'nodes': nodes,
        'skill_priority': list(SKILL_PRIORITY),
        'class_logic': logic_store,
    }
    # 群怪模式的優先順序：先 AoE 區（S1~S3），再依專精推薦把第一排的群怪相關技能排前面；
    # 其他技能由 aoe_mode 自動接在後面（AoE 技能都在冷卻時照單體循環打，不會卡住）
    if not is_rogue_starter(class_id, lv):
        aoe_cfg = copy.deepcopy(active.get('aoe_mode') or {})
        aoe_cfg['skill_priority'] = aoe_zone_priority(class_id, spec_id, lv, version, knobs, enabled_keys)
        update['aoe_mode'] = aoe_cfg
    if defn.default_combat_mode:
        update['combat_mode'] = defn.default_combat_mode
    if not defn.show_hunter_mark:
        update['hunter_mark_mode'] = 'off'

    # 鍵 7~0 一起放上快捷列時，反射守護的斷法／保命鍵對齊天賦資料建議（非補師：斷法 7、保命 9）
    reflex_keys: dict[str, str] = {}
    if include_utility:
        draft = ((_talent_data(class_id).get('draft') or {}).get(spec_id)) or {}
        for k in ('lowhp_key', 'interrupt_key'):
            if draft.get(k):
                reflex_keys[k] = str(draft[k])
        if reflex_keys:
            rg_cfg = reflex_guard.validate(active.get('reflex_guard'))
            rg_cfg.update(reflex_keys)
            update['reflex_guard'] = rg_cfg

    store.update_active(config_path, update)

    if hasattr(app, 'load_config_into_entries'):
        app.load_config_into_entries(show_log=False)
    if hasattr(app, 'skill_priority_var'):
        app.skill_priority_var.set(format_skill_priority(SKILL_PRIORITY))

    cdef = class_registry.definition(class_id)
    sdef = class_registry.spec_definition(class_id, spec_id)
    spec_label = '新手期' if is_rogue_starter(class_id, lv) else sdef.name
    title = f'{cdef.name}・{spec_label}（Lv.{lv}）'
    token = time.strftime('%Y%m%d%H%M%S')
    # 盜賊新手期還沒有專精，不檢查專精；其他帶專精 ID，插件在專精不同時不套用（避免規則寫進別的專精）
    wow_spec = 0 if is_rogue_starter(class_id, lv) else spec_wow_id(class_id, spec_id)
    active_profile = store.active(config_path)
    bindings, binding_notes = game_bindings.required_bindings(active_profile)
    eab_blocks, block_notes = game_bindings.required_blocks(active_profile, class_id)
    lua_text = render_pending_bar_lua(
        class_id, spec_id, lv, slots, rules, title, token,
        spec_wow_id=wow_spec, row2_enabled=tactical_row2, bindings=bindings, eab_blocks=eab_blocks,
    )

    pending_path = None
    pending_error = None
    try:
        pending_path = write_pending_lua_file(lua_text)
    except Exception as exc:
        pending_error = str(exc)

    return {
        'backup_path': backup_path,
        'pending_path': pending_path,
        'pending_error': pending_error,
        'enabled_keys': enabled_keys,
        'reflex_keys': reflex_keys,
        'rule_count': len(rules),
        'title': title,
        'knobs': knobs,
        'bindings': bindings,
        'binding_notes': binding_notes,
        'eab_blocks': eab_blocks,
        'block_notes': block_notes,
        'addon_sync': dict(LAST_ADDON_SYNC) if pending_path else None,
    }
