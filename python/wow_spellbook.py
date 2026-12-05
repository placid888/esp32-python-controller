"""Level-based WoW leveling spellbook, 12.1 presets & custom override persistence."""
from skill_model import SKILL_REACTION_DELAY_MS
from dataclasses import dataclass
import json
import os
from pathlib import Path
import tempfile

GAME_VERSIONS = {
    'retail': {'name': '正式服 (Retail 12.1)', 'max_level': 90},
    'classic': {'name': '經典服 (Classic)', 'max_level': 60},
}

# 全職業通用安全區座標：ESP32AssistBlocks v4.0 第二排快捷欄 1..0 純綠燈 (24..276, Y=194)
DEFAULT_ACTION_BAR_SLOTS: dict[str, dict] = {
    f'Skill_{key}': {
        'x': 24 + idx * 28,
        'y': 194,
        'threshold': 175,
        'min_delay': SKILL_REACTION_DELAY_MS[0],
        'max_delay': SKILL_REACTION_DELAY_MS[1],
        'mode': 'color',
        'r': 0,
        'g': 255,
        'b': 0,
        'tolerance': 25,
        'sample_mode': '3x3',
        'match_ratio': 0.30,
    }
    for idx, key in enumerate('1234567890')
}


@dataclass(frozen=True)
class SpellEntry:
    unlock_level: int
    key: str          # Recommended hotbar key '1'..'6'
    name: str         # Traditional Chinese spell name
    role: str         # Short beginner explanation
    priority: int     # Smaller number = higher cast priority


# Structure: SPELLBOOK[version][class_id][spec_id] -> list[SpellEntry]
# Specs not explicitly listed fall back to '_default' under that class_id.
SPELLBOOK: dict[str, dict[str, dict[str, list[SpellEntry]]]] = {
    'retail': {
        'hunter': {
            'beast_mastery': [
                SpellEntry(1, '2', '眼鏡蛇射擊', '12.1 填充耗集中值', 3),
                SpellEntry(10, '1', '殺戮命令', '核心高傷主攻（CD到就放）', 1),
                SpellEntry(10, '3', '倒刺射擊', '維持寵物狂亂層數／回集中', 2),
                SpellEntry(14, '4', '多重射擊', '群怪觸發野獸順劈', 4),
                SpellEntry(20, '5', '狂野怒火', '核心爆發（12.1 搭配頂尖天賦）', 0),
                SpellEntry(28, '6', '奪命射擊 / 黑蝕箭', '低血量斬殺／黑暗遊俠觸發', 1),
            ],
            'marksmanship': [
                SpellEntry(1, '2', '穩固射擊', '回復集中值填充（讀條）', 4),
                SpellEntry(3, '1', '秘法射擊', '消耗集中值瞬發', 3),
                SpellEntry(10, '3', '瞄準射擊', '核心高傷主攻（讀條）', 1),
                SpellEntry(12, '4', '急速射擊', '引導高傷＋回集中', 2),
                SpellEntry(20, '5', '百發百中', '核心爆發冷卻', 0),
                SpellEntry(28, '6', '奪命射擊 / 黑蝕箭', '低血量斬殺／黑暗遊俠觸發', 1),
            ],
            'survival': [
                SpellEntry(1, '2', '猛禽一擊 / 貓鼬撕咬', '消耗集中值近戰主攻', 3),
                SpellEntry(10, '1', '殺戮命令', '回集中＋刷新觸發', 1),
                SpellEntry(12, '3', '野火炸彈', '範圍持續高傷（CD到就放）', 2),
                SpellEntry(18, '4', '魚叉猛刺', '快速突進近身', 4),
                SpellEntry(24, '5', '協同進攻', '與寵物同步爆發', 0),
                SpellEntry(28, '6', '奪命射擊', '低血量斬殺', 1),
            ],
        },
        'rogue': {
            'assassination': [
                SpellEntry(1, '1', '毀傷 / 影襲', '核心攢連擊點（1~4星按）', 3),
                SpellEntry(2, '3', '毒化 / 剔骨', '滿 4~5 星爆發終結技', 1),
                SpellEntry(10, '2', '鎖喉', '流血起手＋沉默（保持流血）', 2),
                SpellEntry(12, '4', '割裂', '滿星流血終結技（保持不斷）', 1),
                SpellEntry(16, '5', '刀扇', '群怪範圍攢星＋上毒', 4),
                SpellEntry(22, '6', '腳踢', '打斷敵人施法', 5),
            ],
            'outlaw': [
                SpellEntry(1, '1', '影襲', '核心攢連擊點', 3),
                SpellEntry(2, '3', '斬擊 / 剔骨', '滿星主要終結技', 2),
                SpellEntry(10, '2', '手槍射擊', '觸發免費高亮時優先按', 1),
                SpellEntry(12, '4', '正中眉心', '高暴擊終結技（CD到就放）', 1),
                SpellEntry(15, '5', '劍刃亂舞', '群怪開啟順劈', 0),
                SpellEntry(22, '6', '能量刺激', '大爆發回能加速', 0),
            ],
            'subtlety': [
                SpellEntry(1, '1', '背刺', '基礎攢連擊點', 3),
                SpellEntry(2, '3', '剔骨', '滿星主力終結技', 1),
                SpellEntry(10, '2', '暗影打擊', '潛行／暗影之舞高傷攢星', 1),
                SpellEntry(12, '4', '割裂', '流血終結技', 2),
                SpellEntry(18, '5', '暗影之舞', '核心爆發窗口', 0),
                SpellEntry(22, '6', '手裡劍風暴', '群怪範圍攢星', 4),
            ],
        },
        'warrior': {
            'arms': [
                SpellEntry(1, '1', '致死打擊 / 猛擊', '核心高傷主攻', 1),
                SpellEntry(4, '2', '壓制', '增幅下一次致死打擊', 2),
                SpellEntry(8, '3', '衝鋒', '起手突進＋怒氣', 4),
                SpellEntry(10, '4', '斬殺', '低血量／觸發猝死立刻按', 0),
                SpellEntry(14, '5', '旋風斬', '群怪範圍輸出', 3),
                SpellEntry(22, '6', '巨人打擊', '核心破甲增傷爆發', 1),
            ],
            'fury': [
                SpellEntry(1, '1', '嗜血', '回血＋攢怒氣主攻', 2),
                SpellEntry(10, '2', '怒擊', '雙持高傷攢怒', 2),
                SpellEntry(10, '3', '暴怒', '滿怒氣立刻洩怒（觸發激怒）', 1),
                SpellEntry(12, '4', '旋風斬', '群怪順劈前置', 3),
                SpellEntry(14, '5', '斬殺', '低血量斬殺', 1),
                SpellEntry(24, '6', '魯莽', '核心暴擊大爆發', 0),
            ],
            'protection': [
                SpellEntry(1, '1', '盾牌猛擊', '最高仇恨與傷害（CD到就按）', 1),
                SpellEntry(10, '2', '雷霆一擊', '群怪拉怪＋緩速', 2),
                SpellEntry(12, '3', '復仇', '觸發免費時優先按', 3),
                SpellEntry(14, '4', '盾牌格擋', '核心物理減傷', 0),
                SpellEntry(18, '5', '無視苦痛', '吸收盾保命', 4),
                SpellEntry(24, '6', '天神下凡', '坦克增傷減傷爆發', 0),
            ],
        },
        'mage': {
            'frost': [
                SpellEntry(1, '1', '寒冰箭', '主力讀條＋觸發冰指／冰冷智慧', 3),
                SpellEntry(4, '2', '冰槍術', '觸發「冰霜之指」亮燈立刻按', 1),
                SpellEntry(10, '3', '冰霜風暴', '觸發「冰冷智慧」亮燈立刻按', 1),
                SpellEntry(14, '4', '寒冰寶珠', '群怪高傷＋大量冰指', 2),
                SpellEntry(18, '5', '暴風雪', '範圍減速群攻', 4),
                SpellEntry(24, '6', '冰寒脈動', '核心加速爆發', 0),
            ],
            'fire': [
                SpellEntry(1, '1', '火球術', '主力讀條積累暴擊', 3),
                SpellEntry(10, '2', '火焰衝擊', '必暴瞬發（補出連擊）', 2),
                SpellEntry(10, '3', '炎爆術', '「焦炎之痕」亮燈立刻瞬發', 1),
                SpellEntry(14, '4', '鳳凰之焰', '補必暴瞬發', 2),
                SpellEntry(18, '5', '烈焰風暴', '群怪範圍爆發', 4),
                SpellEntry(24, '6', '燃燒', '核心 100% 暴擊大爆發', 0),
            ],
            'arcane': [
                SpellEntry(1, '1', '秘法衝擊', '疊加秘法充能主攻', 2),
                SpellEntry(8, '2', '秘法飛彈', '觸發「節能施法」亮燈優先按', 1),
                SpellEntry(10, '3', '秘法彈幕', '滿 4 層消層／移動瞬發', 3),
                SpellEntry(14, '4', '魔爆術', '近身群怪疊層', 4),
                SpellEntry(20, '5', '喚醒', '快速回魔', 5),
                SpellEntry(24, '6', '秘法湧動', '核心大爆發', 0),
            ],
        },
        'paladin': {
            'retribution': [
                SpellEntry(1, '1', '十字軍聖擊', '基礎產聖能', 3),
                SpellEntry(3, '2', '審判', '遠程產聖能＋增傷易傷', 2),
                SpellEntry(10, '3', '公正之劍', '高效產 2 點聖能', 2),
                SpellEntry(10, '4', '聖殿騎士之裁決', '滿 3+ 聖能主力終結技', 1),
                SpellEntry(14, '5', '神聖風暴', '群怪聖能終結技', 4),
                SpellEntry(22, '6', '復仇之怒', '翅膀大爆發', 0),
            ],
            'protection': [
                SpellEntry(1, '1', '審判', '遠程拉怪產聖能', 2),
                SpellEntry(10, '2', '復仇之盾', '飛盾群拉＋打斷', 1),
                SpellEntry(10, '3', '公正之鎚', '產聖能主攻', 3),
                SpellEntry(12, '4', '正義之盾', '消耗聖能加護甲＋傷害', 1),
                SpellEntry(14, '5', '奉獻', '腳下群傷＋減傷區', 2),
                SpellEntry(20, '6', '榮耀聖言', '瞬發大口自補', 0),
            ],
            'holy': [
                SpellEntry(1, '1', '十字軍聖擊', '近戰打怪產聖能', 3),
                SpellEntry(3, '2', '審判', '輔助輸出', 2),
                SpellEntry(10, '3', '神聖震擊', '瞬發治療／傷害核心', 1),
                SpellEntry(12, '4', '聖光閃現', '快速單補', 4),
                SpellEntry(14, '5', '榮耀聖言', '消耗聖能強補', 2),
                SpellEntry(20, '6', '奉獻', '範圍輔助傷害', 5),
            ],
        },
        'warlock': {
            'destruction': [
                SpellEntry(1, '1', '燒盡', '主力讀條攢靈魂裂片', 3),
                SpellEntry(4, '2', '獻祭', '保持火焰持續傷害', 2),
                SpellEntry(10, '3', '焚燒', '瞬發高傷＋加速讀條', 1),
                SpellEntry(10, '4', '混沌箭', '滿 2+ 裂片超高傷爆發', 1),
                SpellEntry(16, '5', '火焰之雨', '群怪範圍輸出', 4),
                SpellEntry(24, '6', '召喚地獄火', '大爆發冷卻', 0),
            ],
            'affliction': [
                SpellEntry(1, '1', '痛苦災厄', '核心疊層 DoT（保持不斷）', 1),
                SpellEntry(3, '2', '腐蝕術', '基礎持續傷害', 2),
                SpellEntry(10, '3', '痛苦動盪', '高傷 DoT', 2),
                SpellEntry(12, '4', '災厄狂喜', '引爆所有 DoT 傷害', 1),
                SpellEntry(14, '5', '吸取靈魂 / 暗影箭', '填充技', 3),
                SpellEntry(22, '6', '腐蝕之種', '群怪上毒爆發', 4),
            ],
            'demonology': [
                SpellEntry(1, '1', '暗影箭', '讀條產裂片', 3),
                SpellEntry(10, '2', '古爾丹之手', '消耗裂片召喚野生小鬼', 1),
                SpellEntry(10, '3', '召喚恐懼獵犬', '高傷雙犬（CD到就放）', 1),
                SpellEntry(12, '4', '惡魔箭', '觸發「惡魔之核」亮燈瞬發', 1),
                SpellEntry(16, '5', '內爆', '引爆小鬼群傷', 4),
                SpellEntry(24, '6', '召喚惡魔暴君', '延長所有惡魔大爆發', 0),
            ],
        },
        'druid': {
            'feral': [
                SpellEntry(1, '1', '撕碎', '獵豹核心攢星技', 3),
                SpellEntry(4, '2', '斜掠', '保持流血＋攢星', 2),
                SpellEntry(10, '3', '兇猛撕咬', '滿 5 星高傷終結技', 1),
                SpellEntry(12, '4', '割裂', '滿星流血終結技', 1),
                SpellEntry(14, '5', '揮擊', '群怪範圍攢星', 4),
                SpellEntry(22, '6', '狂暴', '核心大爆發', 0),
            ],
            'balance': [
                SpellEntry(1, '1', '憤怒', '日光讀條攢能量', 3),
                SpellEntry(4, '2', '月火術', '瞬發奧術 DoT', 2),
                SpellEntry(10, '3', '陽炎術', '群體自然 DoT', 2),
                SpellEntry(10, '4', '星湧術', '消耗星能高傷爆發', 1),
                SpellEntry(12, '5', '星火術', '月光範圍讀條', 3),
                SpellEntry(22, '6', '星殞術', '群怪範圍星能技', 4),
            ],
            'guardian': [
                SpellEntry(1, '1', '割碎', '熊坦高怒核心技', 1),
                SpellEntry(10, '2', '痛擊', '群拉流血（CD到就放）', 1),
                SpellEntry(10, '3', '橫掃', '範圍填充', 3),
                SpellEntry(12, '4', '鋼鐵毛皮', '消耗怒氣疊護甲', 0),
                SpellEntry(14, '5', '狂暴恢復', '自補回血', 2),
                SpellEntry(18, '6', '月火術', '遠程開怪拉仇恨', 4),
            ],
            'restoration': [
                SpellEntry(1, '1', '回春術', '基礎持續治療', 1),
                SpellEntry(4, '2', '癒合', '快速讀條補血', 2),
                SpellEntry(10, '3', '迅癒', '緊急瞬發大補', 1),
                SpellEntry(12, '4', '野性痊癒', '群體治療', 2),
                SpellEntry(14, '5', '月火術', '空檔輔助輸出', 4),
                SpellEntry(16, '6', '憤怒', '空檔填充輸出', 5),
            ],
        },
        'priest': {
            'shadow': [
                SpellEntry(1, '1', '暗言術：痛', '瞬發 DoT（點【悲慘】後由吸血之觸自動上痛，可免放）', 2),
                SpellEntry(4, '2', '心靈震爆', '高傷產狂亂值（CD 到就打）', 1),
                SpellEntry(10, '3', '吸血之觸', '核心 DoT＋回血（點【悲慘】會同時上痛）', 2),
                SpellEntry(10, '4', '暗言術：瘋', '滿狂亂值主力爆發（舊稱噬靈瘟疫）', 1),
                SpellEntry(12, '5', '精神鞭笞', '無冷卻引導填充技（放最後）', 3),
                SpellEntry(22, '6', '暗言術：死', '低血量斬殺技', 1),
            ],
            'discipline': [
                SpellEntry(1, '1', '懲擊', '主力輸出＋贖罪全隊回血', 3),
                SpellEntry(4, '2', '暗言術：痛', '持續傷害＋持續贖罪回血', 2),
                SpellEntry(10, '3', '懺悟', '高傷／高補核心引導（CD 到就打）', 1),
                SpellEntry(16, '4', '心靈震爆', '爆發傷害＋強化贖罪', 1),
                SpellEntry(10, '5', '真言術：盾', '套盾＋鋪贖罪（補血建議放鍵 7）', 2),
                SpellEntry(3, '6', '快速治療', '緊急單補（補血建議放鍵 8）', 4),
            ],
            'holy': [
                SpellEntry(1, '1', '懲擊', '單刷填充輸出', 3),
                SpellEntry(4, '2', '神聖之火', '高傷起手技（CD 到就打）', 1),
                SpellEntry(16, '3', '神聖新星', '近身群攻＋小幅群補', 2),
                SpellEntry(3, '4', '快速治療', '快速單補（5人本建議放鍵 8/9）', 2),
                SpellEntry(12, '5', '聖言術：寧', '瞬發超高單補（5人本建議放鍵 8）', 1),
                SpellEntry(10, '6', '回復', '持續治療（5人本建議放鍵 7）', 4),
            ],
        },
        'shaman': {
            'enhancement': [
                SpellEntry(1, '1', '風暴打擊', '核心高傷主攻（亮燈必按）', 1),
                SpellEntry(4, '2', '熔岩爆擊', '副手火傷高傷技', 2),
                SpellEntry(10, '3', '閃電箭', '疊滿 5 層氣漩武器瞬發', 1),
                SpellEntry(12, '4', '烈焰震擊', '保持火 DoT', 3),
                SpellEntry(14, '5', '毀滅閃電', '群怪順劈前置', 3),
                SpellEntry(22, '6', '野性之魂', '召喚幽靈狼大爆發', 0),
            ],
            'elemental': [
                SpellEntry(1, '1', '閃電箭', '主力讀條攢元能', 3),
                SpellEntry(4, '2', '烈焰震擊', '必上火 DoT（讓熔岩必暴）', 2),
                SpellEntry(10, '3', '熔岩爆發', 'CD到／亮燈立刻按', 1),
                SpellEntry(10, '4', '大地震擊', '滿元能高傷爆發', 1),
                SpellEntry(14, '5', '閃電鏈', '群怪範圍輸出', 3),
                SpellEntry(22, '6', '火元素', '核心爆發召喚', 0),
            ],
            'restoration': [
                SpellEntry(1, '1', '激流', '瞬發基礎治療', 1),
                SpellEntry(4, '2', '治療湧動', '快速單補', 2),
                SpellEntry(10, '3', '烈焰震擊', '輔助輸出', 3),
                SpellEntry(12, '4', '熔岩爆發', '亮燈瞬發輸出', 2),
                SpellEntry(14, '5', '閃電箭', '空檔填充', 4),
                SpellEntry(18, '6', '治療鏈', '群體彈跳治療', 3),
            ],
        },
        'death_knight': {
            'frost': [
                SpellEntry(8, '1', '滅寂', '核心高傷（殺戮酷刑亮燈必按）', 1),
                SpellEntry(8, '2', '凜風衝擊', '掛冰疫＋白霜亮燈免費按', 2),
                SpellEntry(10, '3', '冰霜打擊', '消耗符能主攻', 2),
                SpellEntry(14, '4', '冷酷嚴冬', '自身周圍群傷', 3),
                SpellEntry(18, '5', '死亡打擊', '殘血自補保命', 4),
                SpellEntry(22, '6', '冰霜之柱', '核心力量爆發', 0),
            ],
            'unholy': [
                SpellEntry(8, '1', '膿瘡打擊', '上潰瘍傷口', 2),
                SpellEntry(8, '2', '天譴打擊', '引爆傷口高傷', 1),
                SpellEntry(10, '3', '死亡纏繞', '消耗符能遠程技', 2),
                SpellEntry(12, '4', '疫病爆發', '群體掛毒疫', 1),
                SpellEntry(16, '5', '死亡凋零', '地板群傷＋順劈', 3),
                SpellEntry(22, '6', '黑暗變形', '強化食屍鬼爆發', 0),
            ],
            'blood': [
                SpellEntry(8, '1', '骨髓分裂', '疊加骸骨之盾減傷', 1),
                SpellEntry(8, '2', '沸血術', '群拉上病（CD到就按）', 1),
                SpellEntry(10, '3', '死亡打擊', '消耗符能大口回血', 1),
                SpellEntry(12, '4', '心臟打擊', '順劈攢符能', 3),
                SpellEntry(14, '5', '死亡凋零', '地板群傷', 2),
                SpellEntry(20, '6', '血族之裔', '提高血量與治療量', 0),
            ],
        },
        'monk': {
            'windwalker': [
                SpellEntry(1, '1', '猛虎掌', '產真氣主攻（勿連按同招）', 3),
                SpellEntry(3, '2', '滅寂腿', '消耗 1 真氣核心技', 2),
                SpellEntry(10, '3', '翔陽腳', '高傷主攻（CD到就按）', 1),
                SpellEntry(12, '4', '狂拳連打', '核心引導爆發', 1),
                SpellEntry(16, '5', '鶴旋踢', '群怪範圍技', 4),
                SpellEntry(22, '6', '絕命掌', '低血量瞬間秒殺', 0),
            ],
            'brewmaster': [
                SpellEntry(1, '1', '酒桶重擊', '群拉核心高傷', 1),
                SpellEntry(10, '2', '火焰吐息', '前方噴火減傷', 2),
                SpellEntry(10, '3', '滅寂腿', '低冷卻主力', 2),
                SpellEntry(12, '4', '猛虎掌', '消耗能量填充', 3),
                SpellEntry(14, '5', '活血酒', '消除醉拳延遲傷害', 0),
                SpellEntry(18, '6', '鶴旋踢', '群怪填充', 4),
            ],
            'mistweaver': [
                SpellEntry(1, '1', '猛虎掌', '近戰輸出疊層', 3),
                SpellEntry(4, '2', '滅寂腿', '近戰觸發回血', 2),
                SpellEntry(10, '3', '翔陽腳', '近戰高傷＋延長 HoT', 1),
                SpellEntry(12, '4', '回生迷霧', '核心持續治療', 1),
                SpellEntry(14, '5', '生氣勃勃', '快速單補', 2),
                SpellEntry(18, '6', '鶴旋踢', '群傷兼輔助', 4),
            ],
        },
        'demon_hunter': {
            'havoc': [
                SpellEntry(8, '1', '惡魔之咬', '產魔怒基礎技', 3),
                SpellEntry(8, '2', '渾沌打擊', '消耗魔怒核心高傷', 2),
                SpellEntry(10, '3', '刃舞', '高傷順劈（CD到就放）', 1),
                SpellEntry(10, '4', '眼稜', '必暴前方雷射大爆發', 1),
                SpellEntry(12, '5', '獻祭光環', '自身周圍群傷＋產怒', 2),
                SpellEntry(20, '6', '惡魔化身', '變身大爆發', 0),
            ],
            'vengeance': [
                SpellEntry(8, '1', '裂魂 / 削斬', '產怒＋產靈魂殘片', 3),
                SpellEntry(8, '2', '靈魂裂劈', '消耗魔怒＋吃魂回血', 1),
                SpellEntry(10, '3', '獻祭光環', '群拉產怒', 1),
                SpellEntry(10, '4', '惡魔尖刺', '常駐物理減傷', 0),
                SpellEntry(12, '5', '烈焰符印', '範圍群拉點燃', 2),
                SpellEntry(18, '6', '烈火烙印', '單體強減傷', 4),
            ],
            'devourer': [
                SpellEntry(8, '1', '吞噬', '12.1 中距離虛無主攻產能', 3),
                SpellEntry(8, '2', '虛無之刃', '虛無斬擊＋機動位移', 2),
                SpellEntry(10, '3', '收割', '引爆虛無墜落層數高傷', 1),
                SpellEntry(10, '4', '虛無射線', '中距離高傷引導爆發', 1),
                SpellEntry(14, '5', '瓦解', '打斷目標施法（中距離）', 4),
                SpellEntry(20, '6', '虛無變身', '12.1 核心虛無大爆發', 0),
            ],
        },
        'evoker': {
            'devastation': [
                SpellEntry(10, '1', '活體烈焰', '基礎讀條輸出／自補', 3),
                SpellEntry(10, '2', '裂解', '消耗精華引導高傷', 1),
                SpellEntry(10, '3', '碧藍打擊', '瞬發雙目標填充', 3),
                SpellEntry(12, '4', '火焰吐息', '蓄力前方範圍 DoT', 1),
                SpellEntry(14, '5', '永恆湧流', '蓄力高傷爆發', 2),
                SpellEntry(20, '6', '狂龍之怒', '核心大爆發', 0),
            ],
            'augmentation': [
                SpellEntry(10, '1', '活體烈焰', '基礎填充', 3),
                SpellEntry(10, '2', '黑檀之力', '核心團隊增傷（保持覆蓋）', 0),
                SpellEntry(12, '3', '噴發', '延長黑檀之力主攻', 1),
                SpellEntry(14, '4', '火焰吐息', '蓄力範圍技', 2),
                SpellEntry(16, '5', '地殼隆起', '蓄力群傷', 2),
                SpellEntry(20, '6', '先知之眼', '增益暴擊', 1),
            ],
            'preservation': [
                SpellEntry(10, '1', '活體烈焰', '輸出或單補', 3),
                SpellEntry(10, '2', '翡翠之花', '範圍延遲治療', 2),
                SpellEntry(12, '3', '夢境吐息', '前方群補 HoT', 1),
                SpellEntry(14, '4', '迴響', '複製下次治療', 1),
                SpellEntry(16, '5', '碧藍打擊', '輔助輸出', 4),
                SpellEntry(18, '6', '靈魂綻放', '蓄力強補', 2),
            ],
        },
    },

    'classic': {
        'hunter': {
            '_default': [
                SpellEntry(1, '1', '自動射擊 / 猛禽一擊', '起手普攻／近身補刀', 3),
                SpellEntry(4, '2', '毒蛇釘刺', '持續自然傷害（維持）', 2),
                SpellEntry(6, '3', '秘法射擊', '瞬發高傷（CD到就放）', 1),
                SpellEntry(8, '4', '震盪射擊', '減速風箏敵人', 4),
                SpellEntry(18, '5', '多重射擊', '高傷／群怪核心', 1),
                SpellEntry(20, '6', '瞄準射擊 / 狂野怒火', '專精核心爆發', 0),
            ],
        },
        'rogue': {
            '_default': [
                SpellEntry(1, '1', '邪惡攻擊', '經典服最穩攢星技', 2),
                SpellEntry(1, '2', '剔骨', '滿 4~5 星爆發終結技', 1),
                SpellEntry(10, '3', '切割', '保持攻速大幅提升（練級神技）', 1),
                SpellEntry(12, '4', '腳踢', '打斷敵人法術', 4),
                SpellEntry(14, '5', '鑿擊', '控制回能／調整站位', 5),
                SpellEntry(20, '6', '割裂 / 劍刃亂舞', '流血或雙目標爆發', 3),
            ],
        },
        'warrior': {
            '_default': [
                SpellEntry(1, '1', '英勇打擊', '怒氣溢出時使用', 3),
                SpellEntry(4, '2', '衝鋒', '起手突進＋獲得怒氣', 1),
                SpellEntry(4, '3', '撕裂', '低等好用流血 DoT', 2),
                SpellEntry(12, '4', '壓制', '敵人閃躲亮燈立刻按', 1),
                SpellEntry(24, '5', '斬殺', '20% 血以下強力斬殺', 0),
                SpellEntry(36, '6', '旋風斬 / 致死打擊', '高傷主力技', 1),
            ],
        },
        'mage': {
            '_default': [
                SpellEntry(1, '1', '火球術', '前期高傷主攻', 2),
                SpellEntry(4, '2', '寒冰箭', '減速風箏主力（4級起常用）', 1),
                SpellEntry(6, '3', '火焰衝擊', '瞬發收尾補刀', 2),
                SpellEntry(10, '4', '冰霜新星', '近身冰環拉開距離', 4),
                SpellEntry(20, '5', '暴風雪', '範圍 AOE 刷怪', 3),
                SpellEntry(26, '6', '冰錐術', '前方瞬發冰傷＋緩速', 3),
            ],
        },
        'paladin': {
            '_default': [
                SpellEntry(1, '1', '正義聖印', '開啟武器附加神聖傷害', 1),
                SpellEntry(4, '2', '審判', '引爆聖印造成傷害（CD到就按）', 1),
                SpellEntry(6, '3', '聖光術', '血量偏低時補血', 3),
                SpellEntry(8, '4', '制裁之鎚', '昏迷控制敵人', 4),
                SpellEntry(20, '5', '奉獻 / 命令聖印', '群傷或懲戒爆發聖印', 2),
                SpellEntry(44, '6', '憤怒之鎚', '低血量遠程斬殺', 1),
            ],
        },
        'warlock': {
            '_default': [
                SpellEntry(1, '1', '暗影箭', '基礎法術輸出', 3),
                SpellEntry(1, '2', '獻祭', '起手火焰 DoT', 2),
                SpellEntry(4, '3', '腐蝕術', '瞬發暗影 DoT', 1),
                SpellEntry(8, '4', '痛苦詛咒', '遞增暗影 DoT', 1),
                SpellEntry(14, '5', '吸取生命', '邊打邊回血續航', 2),
                SpellEntry(10, '6', '吸取靈魂', '殘血收尾拿靈魂碎片', 4),
            ],
        },
        'druid': {
            '_default': [
                SpellEntry(1, '1', '憤怒', '1~19 級遠程主力', 2),
                SpellEntry(4, '2', '月火術', '瞬發 DoT 補刀', 1),
                SpellEntry(10, '3', '槌擊（熊） / 爪擊（貓）', '變身後主力攢星技', 2),
                SpellEntry(20, '4', '兇猛撕咬 / 割裂', '獵豹形態滿星終結技', 1),
                SpellEntry(24, '5', '斜掠', '獵豹流血技', 2),
                SpellEntry(12, '6', '回春術 / 治療之觸', '戰後回血續航', 4),
            ],
        },
        'priest': {
            '_default': [
                SpellEntry(1, '1', '懲擊', '前期主力法術', 3),
                SpellEntry(4, '2', '暗言術：痛', '必掛持續傷害', 1),
                SpellEntry(6, '3', '真言術：盾', '開怪前套盾防打斷', 0),
                SpellEntry(10, '4', '心靈震爆', '高傷起手技', 1),
                SpellEntry(20, '5', '精神鞭笞', '暗牧引導輸出', 2),
                SpellEntry(5, '6', '魔杖射擊', '省魔收尾神器', 4),
            ],
        },
        'shaman': {
            '_default': [
                SpellEntry(1, '1', '閃電箭', '遠程開怪主力', 2),
                SpellEntry(4, '2', '大地震擊', '瞬發高傷＋打斷施法', 1),
                SpellEntry(10, '3', '烈焰震擊', '持續火傷', 2),
                SpellEntry(10, '4', '灼熱圖騰', '插火圖騰自動幫打', 1),
                SpellEntry(8, '5', '閃電之盾', '被打反傷（常駐）', 0),
                SpellEntry(40, '6', '風暴打擊', '增強薩核心爆發', 1),
            ],
        },
    },
}

# 全 13 職業／專精 AoE 白名單預設（嚴格對應上方 SPELLBOOK 建議鍵位，並刻意排除衝鋒、魚叉等易誤引遠方怪的突進／遠程開怪技）
AOE_PRIORITY_PRESETS: dict[str, dict[str, dict[str, tuple[str, ...]]]] = {
    'retail': {
        'hunter': {
            'beast_mastery': ('5', '4', '3', '1', '6', '2'),
            'marksmanship': ('5', '4', '3', '6', '1', '2'),
            'survival': ('5', '3', '1', '6', '2'),          # 排除鍵 4 魚叉猛刺，避免多怪時突進偏離怪堆
        },
        'rogue': {
            'assassination': ('5', '4', '3', '2', '1'),     # 刀扇優先，排除鍵 6 單純斷法
            'outlaw': ('5', '6', '4', '2', '3', '1'),
            'subtlety': ('5', '6', '3', '4', '2', '1'),
        },
        'warrior': {
            'arms': ('5', '6', '4', '2', '1'),              # 旋風斬優先，徹底排除鍵 3 衝鋒防換目標衝出怪堆
            'fury': ('6', '4', '3', '5', '1', '2'),         # 魯莽→旋風斬順劈前置
            'protection': ('4', '6', '2', '3', '1', '5'),   # 盾牌格擋→天神→雷霆一擊→復仇
        },
        'mage': {
            'frost': ('6', '4', '5', '2', '3', '1'),
            'fire': ('6', '5', '2', '4', '3', '1'),
            'arcane': ('6', '4', '3', '2', '1', '5'),
        },
        'paladin': {
            'retribution': ('6', '5', '3', '2', '1', '4'),
            'protection': ('6', '2', '5', '4', '1', '3'),
            'holy': ('6', '3', '2', '1', '5'),
        },
        'warlock': {
            'destruction': ('6', '5', '3', '2', '1', '4'),
            'affliction': ('6', '4', '1', '2', '3', '5'),
            'demonology': ('6', '5', '3', '2', '4', '1'),
        },
        'druid': {
            'feral': ('6', '5', '4', '3', '2', '1'),
            'balance': ('6', '3', '5', '2', '4', '1'),
            'guardian': ('4', '2', '3', '1', '5'),          # 排除鍵 6 遠程月火術，避免誤引外圍怪物
            'restoration': ('4', '3', '1', '2', '5', '6'),
        },
        'priest': {
            'shadow': ('4', '3', '1', '2', '6', '5'),
            'discipline': ('4', '3', '2', '5', '1', '6'),
            'holy': ('5', '4', '2', '3', '1'),
        },
        'shaman': {
            'enhancement': ('6', '5', '1', '2', '3', '4'),
            'elemental': ('6', '5', '4', '3', '2'),         # 群怪以閃電鏈 5 取代單體閃電箭 1
            'restoration': ('6', '1', '2', '4', '3', '5'),
        },
        'death_knight': {
            'frost': ('6', '4', '2', '1', '3', '5'),
            'unholy': ('6', '5', '4', '2', '1', '3'),
            'blood': ('6', '5', '2', '3', '1', '4'),
        },
        'monk': {
            'windwalker': ('6', '4', '5', '3', '2', '1'),
            'brewmaster': ('5', '1', '2', '6', '3', '4'),
            'mistweaver': ('6', '3', '2', '1', '4', '5'),
        },
        'demon_hunter': {
            'havoc': ('6', '4', '5', '3', '2', '1'),
            'vengeance': ('4', '3', '5', '2', '1', '6'),
            'devourer': ('6', '4', '3', '1'),               # 排除位移鍵 2 與純斷法鍵 5
        },
        'evoker': {
            'devastation': ('6', '4', '5', '3', '2', '1'),
            'augmentation': ('2', '4', '5', '3', '6', '1'),
            'preservation': ('3', '2', '6', '4', '5', '1'),
        },
    },
    'classic': {
        'hunter': {'_default': ('6', '5', '3', '2', '1')},
        'rogue': {'_default': ('6', '3', '2', '1')},
        'warrior': {'_default': ('5', '6', '4', '3', '1')}, # 經典服戰士排除鍵 2 衝鋒
        'mage': {'_default': ('5', '6', '4', '3', '2', '1')},
        'paladin': {'_default': ('5', '2', '1', '6', '3')},
        'warlock': {'_default': ('3', '4', '2', '5', '1')},
        'druid': {'_default': ('3', '4', '5', '2', '1')},
        'priest': {'_default': ('3', '2', '4', '5', '1')},
        'shaman': {'_default': ('5', '4', '6', '2', '3', '1')},
    },
}


def available_classes(version: str, all_classes: dict) -> list:
    if version == 'classic':
        return [c for c in all_classes.values() if getattr(c, 'classic_available', True)]
    return list(all_classes.values())


def max_level_for(version: str) -> int:
    return GAME_VERSIONS.get(version, GAME_VERSIONS['retail'])['max_level']


def custom_spellbook_path(config_path=None) -> Path:
    base = Path(config_path).resolve().parent if config_path else Path(__file__).resolve().parent
    return base / 'custom_spellbook.json'


def _validate_entry(entry: SpellEntry, max_lv: int) -> SpellEntry:
    if type(entry.unlock_level) is not int or not 1 <= entry.unlock_level <= max_lv:
        raise ValueError(f'解鎖等級必須為 1..{max_lv} 的整數')
    if not isinstance(entry.key, str) or len(entry.key) != 1 or entry.key not in '1234567890':
        raise ValueError('按鍵必須為單一數字 1..0')
    name = (entry.name or '').strip()
    if not name or len(name) > 40:
        raise ValueError('技能名稱不可為空且最多 40 字')
    if type(entry.priority) is not int or not 0 <= entry.priority <= 99:
        raise ValueError('優先順序必須為 0..99 的整數（越小越優先）')
    role = (entry.role or '').strip()[:60]
    return SpellEntry(entry.unlock_level, entry.key, name, role, entry.priority)


def load_custom_spellbook(path=None) -> dict:
    p = Path(path) if path else custom_spellbook_path()
    if not p.is_file():
        return {}
    try:
        data = json.loads(p.read_text(encoding='utf-8'))
        return data if isinstance(data, dict) else {}
    except Exception:
        return {}


def _write_custom_spellbook(data: dict, path=None):
    p = Path(path) if path else custom_spellbook_path()
    p.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix=p.name + '.', suffix='.tmp', dir=p.parent)
    try:
        with os.fdopen(fd, 'w', encoding='utf-8') as f:
            json.dump(data, f, ensure_ascii=False, indent=2)
            f.write('\n')
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, p)
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)


def save_custom_spec_spells(version: str, class_id: str, spec_id: str, entries: list[SpellEntry], path=None):
    if version not in GAME_VERSIONS:
        raise ValueError('未知遊戲版本')
    if not entries:
        raise ValueError('至少需保留 1 個技能')
    max_lv = max_level_for(version)
    clean = [_validate_entry(e, max_lv) for e in entries]
    data = load_custom_spellbook(path)
    data.setdefault(version, {}).setdefault(class_id, {})[spec_id] = [
        {
            'unlock_level': e.unlock_level,
            'key': e.key,
            'name': e.name,
            'role': e.role,
            'priority': e.priority,
        }
        for e in clean
    ]
    _write_custom_spellbook(data, path)
    return clean


def reset_custom_spec_spells(version: str, class_id: str, spec_id: str, path=None) -> bool:
    data = load_custom_spellbook(path)
    cls_map = data.get(version, {}).get(class_id, {})
    if spec_id not in cls_map:
        return False
    del cls_map[spec_id]
    if not cls_map:
        data.get(version, {}).pop(class_id, None)
    if not data.get(version):
        data.pop(version, None)
    _write_custom_spellbook(data, path)
    return True


def get_raw_entries(version: str, class_id: str, spec_id: str, custom_path=None) -> tuple[list[SpellEntry], bool]:
    """Return (entries, is_custom) for the requested (version, class_id, spec_id)."""
    v = version if version in SPELLBOOK else 'retail'
    custom = load_custom_spellbook(custom_path)
    saved = custom.get(v, {}).get(class_id, {}).get(spec_id)
    if isinstance(saved, list) and saved:
        max_lv = max_level_for(v)
        parsed = []
        for item in saved:
            if not isinstance(item, dict):
                continue
            try:
                parsed.append(_validate_entry(SpellEntry(
                    int(item['unlock_level']),
                    str(item['key']),
                    str(item['name']),
                    str(item.get('role', '')),
                    int(item['priority']),
                ), max_lv))
            except Exception:
                continue
        if parsed:
            return parsed, True
    class_book = SPELLBOOK[v].get(class_id)
    if not class_book:
        class_book = SPELLBOOK['retail'].get(class_id, {})
    entries = class_book.get(spec_id) or class_book.get('_default') or next(iter(class_book.values()), [])
    return list(entries), False


def _resolve_aoe_priority(
    version: str,
    class_id: str,
    spec_id: str,
    unlocked_keys: list[str],
    fallback_keys: list[str],
) -> str:
    """依版本、職業、專精與目前已解鎖技能篩選出合法且不含誤引技的 AoE 白名單順序。"""
    v = version if version in AOE_PRIORITY_PRESETS else 'retail'
    class_presets = AOE_PRIORITY_PRESETS[v].get(class_id)
    if not class_presets:
        class_presets = AOE_PRIORITY_PRESETS['retail'].get(class_id, {})
    raw_order = class_presets.get(spec_id) or class_presets.get('_default') or ()

    unlocked_set = set(unlocked_keys)
    filtered: list[str] = []
    seen: set[str] = set()
    # 只納入當前等級已學會的鍵位並去重，若自訂技能表完全無交集則安全退回單體順位
    for key in raw_order:
        if key in unlocked_set and key not in seen:
            seen.add(key)
            filtered.append(key)

    if filtered:
        return ','.join(filtered)
    return ','.join(fallback_keys) if fallback_keys else '1,2,3'


# 全 7 大補師專精「5人本小隊補血」專用鍵位對照（對應 Python 小隊補血 鍵 7/8/9/0）
HEALER_KEY_GUIDES: dict[tuple[str, str], list[tuple[str, str, str]]] = {
    ('priest', 'discipline'): [
        ('7', '護盾／鋪贖罪', '真言術：盾（每人自動鎖 7.5 秒不重複按）'),
        ('8', '危急大補 (<45%)', '快速治療（隊友危急立刻硬拉）'),
        ('9', '常規單補 (<80%)', '快速治療 / 懺悟'),
        ('0', '群體補血 (3人+)', '真言術：耀（全隊鋪贖罪，自動鎖 10 秒）'),
    ],
    ('priest', 'holy'): [
        ('7', 'HoT／輔助', '回復 / 癒合禱言（CD 到就掛給坦克）'),
        ('8', '危急大補 (<45%)', '聖言術：寧（瞬發超高單補，未學先放快速治療）'),
        ('9', '常規單補 (<80%)', '快速治療 / 治療術'),
        ('0', '群體補血 (2人+)', '治療禱言 / 聖言術：庇'),
    ],
    ('paladin', 'holy'): [
        ('7', '坦標／輔助', '聖光信標 / 榮耀聖言'),
        ('8', '危急大補 (<45%)', '神聖震擊 / 聖療術 / 榮耀聖言'),
        ('9', '常規單補 (<80%)', '聖光閃現 / 聖光術'),
        ('0', '群體補血 (2人+)', '黎明曙光 / 聖光稜鏡'),
    ],
    ('druid', 'restoration'): [
        ('7', 'HoT 預鋪', '回春術 / 生命之花（常駐主坦，鎖 7.5 秒）'),
        ('8', '危急大補 (<45%)', '迅捷治癒 / 癒合'),
        ('9', '常規單補 (<80%)', '癒合（觸發節能施法優先）'),
        ('0', '群體補血 (2人+)', '野性痊癒（鎖 10 秒）'),
    ],
    ('shaman', 'restoration'): [
        ('7', 'HoT／圖騰', '激流（保持在坦克與掉血隊友身上）'),
        ('8', '危急大補 (<45%)', '治療之湧（快速急救單補）'),
        ('9', '常規單補 (<80%)', '治療波（省魔常規單補）'),
        ('0', '群體補血 (2人+)', '治療鍊 / 治療之雨'),
    ],
    ('monk', 'mistweaver'): [
        ('7', 'HoT 擴散', '回生迷霧（CD 到就掛，觸發瞬發活血）'),
        ('8', '危急大補 (<45%)', '氣繭護體 / 氤氳之霧 / 活血術'),
        ('9', '常規單補 (<80%)', '活血術（配旭日東昇踢近戰織霧）'),
        ('0', '群體補血 (2人+)', '精華之泉 / 還魂術'),
    ],
    ('evoker', 'preservation'): [
        ('7', 'HoT／回響', '逆轉 / 回響（先鋪回響再放大補）'),
        ('8', '危急大補 (<45%)', '青翠擁抱 / 活化烈焰'),
        ('9', '常規單補 (<80%)', '活化烈焰'),
        ('0', '群體補血 (2人+)', '翡翠之花 / 夢境吐息'),
    ],
}

# 全 13 職業主流天賦方向與核心循環口訣（參考 Wowhead / Icy Veins Midnight 12.1 指南）
SPEC_ROTATION_GUIDES: dict[tuple[str, str], dict[str, str]] = {
    ('priest', 'shadow'): {
        'talents': '主流天賦：必點【悲慘】（吸血之觸自動上暗言術：痛，免單獨按痛）；滿級英雄天賦推薦「虛無編織者」或「執政官」。',
        'rotation': '循環口訣：吸血之觸上雙DoT → 暗言術：瘋（滿狂亂必打）→ 心靈震爆（CD到就打）→ 暗言術：死（斬殺）→ 精神鞭笞填充。',
    },
    ('priest', 'discipline'): {
        'talents': '主流天賦：以「贖罪」為核心，用盾與耀鋪贖罪再打怪回血；英雄天賦推薦「虛無編織者」或「神諭者」。',
        'rotation': '循環口訣：先對掉血隊友放「盾(7)／耀(0)」鋪贖罪 → 切怪打「懺悟 → 心靈震爆 → 暗言術：痛 → 懲擊」全隊回血。',
    },
    ('priest', 'holy'): {
        'talents': '主流天賦：直覺反應純補，優先強化「癒合禱言」與「聖言術：寧／庇」；英雄天賦推薦「執政官」或「神諭者」。',
        'rotation': '循環口訣：隊友危急按「寧(8)」→ 多人掉血按「禱言(0)」→ 單人補「快速治療(9)」→ 全隊滿血時打神聖之火／懲擊。',
    },
    ('hunter', 'beast_mastery'): {
        'talents': '主流天賦：全職業最穩練等專精，寵物扛怪；點滿倒刺射擊狂亂與野獸順劈，英雄天賦「族群領袖／黑暗遊俠」。',
        'rotation': '循環口訣：狂野怒火爆發 → 殺戮命令（CD到必按）→ 維持倒刺射擊 3 層狂亂 → 群怪補多重射擊 → 眼鏡蛇射擊填充。',
    },
    ('hunter', 'marksmanship'): {
        'talents': '主流天賦：高爆發遠程讀條，強化瞄準射擊與急速射擊；英雄天賦推薦「哨兵」或「黑暗遊俠」。',
        'rotation': '循環口訣：百發百中爆發 → 瞄準射擊（防打斷保護）→ 急速射擊 → 秘法射擊消耗高亮 → 穩固射擊回集中。',
    },
    ('hunter', 'survival'): {
        'talents': '主流天賦：近戰與炸彈流，強化野火炸彈與殺戮命令重置；適合高機動練等。',
        'rotation': '循環口訣：協同進攻 → 殺戮命令回集中 → 野火炸彈（不溢層）→ 猛禽一擊／貓鼬撕咬耗集中。',
    },
    ('warrior', 'fury'): {
        'talents': '主流天賦：練等首選，嗜血自回超穩；英雄天賦「殺戮者」或「山丘領主」。',
        'rotation': '循環口訣：暴怒消耗怒氣保持狂怒 → 嗜血／怒擊產怒 → 斬殺（低血或觸發）→ 旋風斬維持順劈。',
    },
    ('warrior', 'arms'): {
        'talents': '主流天賦：高單發與斬殺爆發，強化致死打擊與壓制；英雄天賦「殺戮者／巨像」。',
        'rotation': '循環口訣：巨人打擊破甲 → 致死打擊（CD到必打）→ 壓制疊增傷 → 斬殺（20%以下）→ 猛擊填充。',
    },
    ('warrior', 'protection'): {
        'talents': '主流天賦：副本地城坦克首選，常駐盾牌格擋與無視苦痛；英雄天賦「山丘領主」。',
        'rotation': '循環口訣：盾牌猛擊（優先）→ 雷霆一擊上群拉 → 復仇耗免費觸發 → 怒氣開盾牌格擋／無視苦痛減傷。',
    },
    ('paladin', 'retribution'): {
        'talents': '主流天賦：高爆發且自保極強，聖能 3~5 點打終結技；英雄天賦「聖殿騎士」。',
        'rotation': '循環口訣：審判＋公正之劍攢聖能 → 3+聖能打聖殿騎士的裁決（群怪打神聖風暴）→ 憤怒之錘斬殺。',
    },
    ('paladin', 'protection'): {
        'talents': '主流天賦：斷法最多、最穩的 5 人本坦克，常駐奉獻與正義盾擊。',
        'rotation': '循環口訣：腳下保持奉獻 → 復仇之盾群拉＋斷法 → 審判／祝福之錘攢聖能 → 正義盾擊減傷。',
    },
    ('paladin', 'holy'): {
        'talents': '主流天賦：近戰織聖能補師，主坦常駐聖光信標；英雄天賦「光鑄師／太陽使者」。',
        'rotation': '循環口訣：神聖震擊（CD到必按）→ 十字軍打擊／審判攢聖能 → 3 聖能放榮耀聖言(8)或黎明曙光(0)。',
    },
    ('mage', 'frost'): {
        'talents': '主流天賦：練等最安全，冰緩風箏＋冰槍瞬發爆發；英雄天賦「霜火／疾咒師」。',
        'rotation': '循環口訣：冰霜射線／寒冰寶珠 → 觸發冰霜之指打冰槍術 → 觸發冰冷智慧打冰風暴 → 寒冰箭填充。',
    },
    ('mage', 'fire'): {
        'talents': '主流天賦：燃燒窗口高瞬發連擊，靠炎爆術瞬發爆發；英雄天賦「日怒／霜火」。',
        'rotation': '循環口訣：火球術讀條 → 出小括號補火焰衝擊變大括號 → 瞬發炎爆術 → 燃燒期間狂打瞬發炎爆。',
    },
    ('mage', 'arcane'): {
        'talents': '主流天賦：高爆發奧能管理，搭配大爆發循環；英雄天賦「日怒／疾咒師」。',
        'rotation': '循環口訣：奧術衝擊疊 4 層充能 → 觸發節能施法放奧術飛彈 → 魔力低時用奧術彈幕清層回魔。',
    },
    ('warlock', 'demonology'): {
        'talents': '主流天賦：練等最穩，藍胖／惡魔守衛扛怪＋大軍輸出；英雄天賦「惡魔使徒」。',
        'rotation': '循環口訣：召喚恐懼獵犬（CD到就召）→ 暗影箭／惡魔之箭攢靈魂裂片 → 古爾丹之手召小鬼。',
    },
    ('warlock', 'destruction'): {
        'talents': '主流天賦：直覺高爆發，混亂箭單體毀滅；英雄天賦「惡魔使徒／地獄召喚師」。',
        'rotation': '循環口訣：保持獻祭 DoT → 燃燒（CD到就按）→ 滿裂片打混亂之箭 → 燒盡填充。',
    },
    ('warlock', 'affliction'): {
        'talents': '主流天賦：多目標 DoT 專家，維持痛楚與腐蝕術；英雄天賦「靈魂收割者」。',
        'rotation': '循環口訣：保持痛楚＋腐蝕術＋痛苦無常 → 消耗裂片打災難狂喜 → 吸取靈魂／暗影箭填充。',
    },
    ('druid', 'balance'): {
        'talents': '主流天賦：遠程日月蝕循環＋星湧術爆發；英雄天賦「艾露恩的選民」。',
        'rotation': '循環口訣：維持月火術＋日炎術 → 憤怒／星火術進蝕 → 滿星能打星湧術（群怪打星辰墜落）。',
    },
    ('druid', 'feral'): {
        'talents': '主流天賦：近戰流血＋兇猛撕咬，潛行機動高；英雄天賦「荒野追獵者」。',
        'rotation': '循環口訣：保持斜掠＋割裂流血 → 撕碎攢 5 星 → 滿星打兇猛撕咬（群怪揮擊）。',
    },
    ('druid', 'guardian'): {
        'talents': '主流天賦：操作最簡單的坦克，硬扛高血量＋狂暴恢復自回。',
        'rotation': '循環口訣：痛擊（CD到必按）→ 割碎產怒 → 怒氣保持鐵鬃護甲，掉血開狂暴恢復。',
    },
    ('druid', 'restoration'): {
        'talents': '主流天賦：預鋪 HoT 治療，主坦常駐生命之花＋回春術；英雄天賦「林地守護者」。',
        'rotation': '循環口訣：先對坦與掉血隊友鋪「回春(7)」→ 群傷放「野性痊癒(0)」→ 危急「迅捷治癒／癒合(8)」。',
    },
    ('shaman', 'enhancement'): {
        'talents': '主流天賦：高速近戰打擊＋漩渦武器瞬發閃電箭；英雄天賦「風暴使者」。',
        'rotation': '循環口訣：風暴打擊（優先）→ 熔岩爆擊 → 疊滿 5+ 層漩渦打瞬發閃電箭（群怪閃電鍊）。',
    },
    ('shaman', 'elemental'): {
        'talents': '主流天賦：遠程烈焰震擊＋熔岩爆裂必爆；英雄天賦「風暴使者／先知」。',
        'rotation': '循環口訣：保持烈焰震擊 → 熔岩爆裂（觸發瞬發優先）→ 滿漩渦打大地震擊（群怪地震術）→ 閃電箭填充。',
    },
    ('shaman', 'restoration'): {
        'talents': '主流天賦：血越低補越多的精通，善用激流與治療鍊；英雄天賦「圖騰師／先知」。',
        'rotation': '循環口訣：激流(7)保持在坦身上 → 多人掉血放治療鍊(0)／治療之雨 → 危急治療之湧(8) → 常補治療波(9)。',
    },
    ('rogue', 'assassination'): {
        'talents': '主流天賦：雙流血＋毒藥爆發，單體與轉火極強；英雄天賦「命運使者」。',
        'rotation': '循環口訣：保持鎖喉＋割裂流血 → 毀傷攢 4~5 星 → 滿星打毒化維持毒藥增傷。',
    },
    ('rogue', 'outlaw'): {
        'talents': '主流天賦：5 人本群怪之王，常駐劍刃亂舞順劈。',
        'rotation': '循環口訣：開劍刃亂舞群打 → 影襲攢星 → 高亮手槍射擊必打 → 滿星打正中眉心／斬擊。',
    },
    ('rogue', 'subtlety'): {
        'talents': '主流天賦：暗影之舞窗口高爆發，潛行機動性頂尖。',
        'rotation': '循環口訣：開暗影之舞打暗影打擊攢星 → 維持割裂 → 滿星打剔骨爆發。',
    },
    ('death_knight', 'blood'): {
        'talents': '主流天賦：單刷不死神坦，靠死亡打擊大幅回血；英雄天賦「死亡使者／薩萊因」。',
        'rotation': '循環口訣：骨髓分裂維持白骨之盾 → 沸血術群拉上病 → 掉血立刻按死亡打擊回血。',
    },
    ('death_knight', 'frost'): {
        'talents': '主流天賦：滅絕高亮必爆，節奏爽快直覺。',
        'rotation': '循環口訣：冰霜之柱爆發 → 觸發殺戮機器必打湮滅 → 高亮凜風衝擊 → 符能打冰霜打擊。',
    },
    ('death_knight', 'unholy'): {
        'talents': '主流天賦：疾病＋膿瘡傷口引爆＋亡靈大軍。',
        'rotation': '循環口訣：爆發上病 → 膿瘡打擊疊傷口 → 天災打擊引爆傷口 → 符能打凋零纏繞。',
    },
    ('monk', 'windwalker'): {
        'talents': '主流天賦：精通要求「不要連續按同一招」，節奏流暢高機動。',
        'rotation': '循環口訣：旭日東昇踢 → 怒雷破 → 幻滅踢消耗真氣 → 猛虎掌產真氣（交替按不連發同招）。',
    },
    ('monk', 'brewmaster'): {
        'talents': '主流天賦：醉拳延遲傷害，平緩承傷極穩。',
        'rotation': '循環口訣：酒桶砸擊（CD到必按）→ 火焰吐息 → 幻滅踢 → 醉拳紅燈時喝活血酒消傷。',
    },
    ('monk', 'mistweaver'): {
        'talents': '主流天賦：近戰織霧流，打踢技自動幫隊友回血，5人本超強。',
        'rotation': '循環口訣：掛回生迷霧(7) → 打旭日東昇踢＋幻滅踢觸發古代教義回血 → 危急按活血術(8/9)。',
    },
    ('demon_hunter', 'havoc'): {
        'talents': '主流天賦：雙跳滑翔機動之王，眼稜變身超高爆發。',
        'rotation': '循環口訣：眼稜（CD到必放）→ 刃舞 → 混亂打擊耗魔怒 → 獻祭光環／惡魔之咬產魔怒。',
    },
    ('demon_hunter', 'vengeance'): {
        'talents': '主流天賦：群拉最快坦克，獻祭光環＋靈魂劈裂自回超強。',
        'rotation': '循環口訣：獻祭光環＋烈焰符印群拉 → 破裂產靈魂殘片 → 靈魂劈裂／幽魂炸彈回血＋群傷。',
    },
    ('evoker', 'devastation'): {
        'talents': '主流天賦：中距離龍焰爆發，善用懸空邊走邊施法。',
        'rotation': '循環口訣：火焰吐息／永恆湧動蓄力 → 滿精華打裂解（引導防打斷）→ 活化烈焰填充。',
    },
    ('evoker', 'preservation'): {
        'talents': '主流天賦：回響複製大補，善用夢境吐息與青翠擁抱。',
        'rotation': '循環口訣：先給隊友鋪逆轉／回響(7) → 危急青翠擁抱(8) → 群傷翡翠之花／夢境吐息(0)。',
    },
    ('evoker', 'augmentation'): {
        'talents': '主流天賦：團隊增傷輔助專精，常駐黑檀之力強化隊友。',
        'rotation': '循環口訣：黑檀之力（CD到必放）→ 蓄力技與噴發延長黑檀時間 → 活化烈焰填充。',
    },
}


def get_spells(version: str, class_id: str, spec_id: str, level: int, custom_path=None, player_snapshot=None) -> dict:
    """Return unlocked spells, upcoming spells, full level-by-level guide, healer keys, rotation guide, and real-game talent notes."""
    v = version if version in SPELLBOOK else 'retail'
    entries, is_custom = get_raw_entries(v, class_id, spec_id, custom_path=custom_path)

    lv = max(1, min(max_level_for(v), int(level)))
    key_order = '1234567890'

    # 偵測遊戲真實天賦連動規則（例如暗牧點了【悲慘】後，暗言術：痛由吸血之觸自動施加，免單獨放鍵）
    snapshot_notes: list[str] = []
    skip_spell_names: set[str] = set()
    if isinstance(player_snapshot, dict):
        passives = player_snapshot.get('known_passives') or {}
        passive_names = player_snapshot.get('known_passive_names') or set()
        has_misery = (238558 in passives) or any('悲慘' in n for n in passive_names)
        if class_id == 'priest' and spec_id == 'shadow' and has_misery:
            skip_spell_names.add('暗言術：痛')
            snapshot_notes.append('✨ 已從遊戲偵測到天賦【悲慘】：吸血之觸會自動同時上「暗言術：痛」，因此無需單獨把「暗言術：痛」放進輸出循環！')

    # 依各職業天賦的優先度順序，直接對應到「鍵 1 → 鍵 2 → 鍵 3…」，讓技能順序永遠維持 1~0 不混亂
    if not is_custom:
        active_entries = [s for s in entries if s.name not in skip_spell_names]
        skipped_entries = [s for s in entries if s.name in skip_spell_names]
        ranked_active = sorted(active_entries, key=lambda s: (s.priority, key_order.index(s.key) if s.key in key_order else 99, s.unlock_level))
        remapped_all: list[SpellEntry] = []
        old_to_new: dict[str, str] = {}
        for idx, s in enumerate(ranked_active):
            new_key = key_order[idx] if idx < len(key_order) else s.key
            if s.key not in old_to_new:
                old_to_new[s.key] = new_key
            remapped_all.append(SpellEntry(s.unlock_level, new_key, s.name, s.role, idx))
        for s in skipped_entries:
            remapped_all.append(SpellEntry(s.unlock_level, '-', s.name, '✅ 已由天賦【悲慘】自動施加（免放快捷鍵）', 99))
        entries = remapped_all
    else:
        old_to_new = {k: k for k in key_order}

    unlocked = [s for s in entries if s.unlock_level <= lv and s.key != '-']
    upcoming = sorted([s for s in entries if s.unlock_level > lv and s.key != '-'], key=lambda s: (s.unlock_level, key_order.index(s.key) if s.key in key_order else 99))

    unlocked_by_key = sorted(unlocked, key=lambda s: key_order.index(s.key) if s.key in key_order else 99)
    all_levels = sorted(entries, key=lambda s: (s.unlock_level, key_order.index(s.key) if s.key in key_order else 99))
    seen_keys = [s.key for s in unlocked_by_key if s.key in key_order]

    # AoE 白名單同步對應到新的順排鍵位
    raw_aoe = _resolve_aoe_priority(v, class_id, spec_id, list(old_to_new.keys()), list(old_to_new.keys()))
    aoe_mapped = []
    for k in raw_aoe.split(','):
        nk = old_to_new.get(k, k)
        if nk in seen_keys and nk not in aoe_mapped:
            aoe_mapped.append(nk)
    recommended_aoe = ','.join(aoe_mapped) if aoe_mapped else (','.join(seen_keys) if seen_keys else '1,2,3')

    healer_keys = HEALER_KEY_GUIDES.get((class_id, spec_id), [])
    rotation_guide = SPEC_ROTATION_GUIDES.get((class_id, spec_id), {
        'talents': '建議依目前等級點選主力輸出／生存被動天賦，滿級後參考 Wowhead 12.1 英雄天賦。',
        'rotation': '循環口訣：優先按有冷卻的高傷／爆發技能（鍵 1→2→3），無冷卻填充技放最後。',
    })

    return {
        'version': v,
        'level': lv,
        'unlocked': unlocked_by_key,
        'upcoming': upcoming[:3],
        'all_levels': all_levels,
        'recommended_priority': ','.join(seen_keys) if seen_keys else '1,2,3',
        'recommended_aoe_priority': recommended_aoe,
        'healer_keys': healer_keys,
        'rotation_guide': rotation_guide,
        'snapshot_notes': snapshot_notes,
        'is_custom': is_custom,
    }
