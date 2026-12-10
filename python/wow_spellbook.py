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
                SpellEntry(10, '1', '擊殺命令', '核心高傷主攻（CD到就放）', 1),
                SpellEntry(10, '3', '鋒銳射擊', '維持寵物狂亂層數／回集中', 2),
                SpellEntry(14, '4', '濺血', '寵物流血爆發（CD 到就放；12.1 野獸控制已無多重射擊，群怪由獸劈斬自動順劈）', 4),
                SpellEntry(20, '5', '狂野怒火', '核心爆發（12.1 搭配頂尖天賦）', 0),
                SpellEntry(28, '6', '黑蝕箭', '黑暗遊俠英雄天賦觸發時按（12.1 野獸控制已無擊殺射擊）', 1),
            ],
            'marksmanship': [
                SpellEntry(1, '2', '穩固射擊', '回復集中值填充（讀條）', 4),
                SpellEntry(3, '1', '秘法射擊', '消耗集中值瞬發', 3),
                SpellEntry(10, '3', '瞄準射擊', '核心高傷主攻（讀條）', 1),
                SpellEntry(12, '4', '急速射擊', '引導高傷＋回集中', 2),
                SpellEntry(20, '5', '強擊', '核心爆發冷卻', 0),
                SpellEntry(28, '6', '擊殺射擊 / 黑蝕箭', '低血量斬殺／黑暗遊俠觸發', 1),
            ],
            'survival': [
                SpellEntry(1, '2', '猛禽一擊', '消耗集中值近戰主攻', 3),
                SpellEntry(10, '1', '擊殺命令', '回集中＋刷新觸發', 1),
                SpellEntry(12, '3', '野火炸彈', '範圍持續高傷（CD到就放）', 2),
                SpellEntry(18, '4', '魚叉', '快速突進近身', 4),
                SpellEntry(24, '5', '擊倒', '與寵物同步爆發（12.1 取代協同進攻）', 0),
                SpellEntry(28, '6', '火槍', '高傷爆發射擊（CD 到就放；12.1 生存已無擊殺射擊）', 1),
            ],
        },
        'rogue': {
            'assassination': [
                SpellEntry(1, '1', '截肢 / 邪惡攻擊', '核心攢連擊點（1~4星按）', 3),
                SpellEntry(2, '3', '毒化 / 剔骨', '滿 4~5 星爆發終結技', 1),
                SpellEntry(10, '2', '絞喉', '流血起手＋沉默（保持流血）', 2),
                SpellEntry(12, '4', '割裂', '滿星流血終結技（保持不斷）', 1),
                SpellEntry(16, '5', '飛舞刀刃', '群怪範圍攢星＋上毒', 4),
                # 腳踢交給鍵 7（保命守護自動斷法），這格改放複製流血大招（與天賦頁鍵位資料一致）
                SpellEntry(25, '6', '死印', '複製流血大招（CD 到就開，對齊王禍）', 0),
            ],
            'outlaw': [
                SpellEntry(1, '1', '邪惡攻擊', '核心攢連擊點', 3),
                SpellEntry(2, '3', '抹殺 / 剔骨', '滿星主要終結技', 2),
                SpellEntry(10, '2', '手槍射擊', '觸發免費高亮時優先按', 1),
                SpellEntry(12, '4', '正中眉心', '高暴擊終結技（CD到就放）', 1),
                SpellEntry(15, '5', '劍刃亂舞', '群怪開啟順劈', 0),
                SpellEntry(22, '6', '能量刺激', '大爆發回能加速', 0),
            ],
            'subtlety': [
                SpellEntry(1, '1', '背刺', '基礎攢連擊點', 3),
                SpellEntry(2, '3', '剔骨', '滿星主力終結技', 1),
                SpellEntry(10, '2', '暗影打擊', '潛行／暗影之舞高傷攢星', 1),
                SpellEntry(12, '4', '幻影秘技', '高傷分身終結技（CD 到就放；12.1 敏銳已無割裂）', 2),
                SpellEntry(18, '5', '暗影之舞', '核心爆發窗口', 0),
                SpellEntry(22, '6', '手裏劍風暴', '群怪範圍攢星', 4),
            ],
        },
        'warrior': {
            'arms': [
                SpellEntry(1, '1', '致死打擊 / 猛擊', '核心高傷主攻', 1),
                SpellEntry(4, '2', '壓制', '增幅下一次致死打擊', 2),
                SpellEntry(8, '3', '衝鋒', '起手突進＋怒氣', 4),
                SpellEntry(10, '4', '斬殺', '低血量／觸發猝死立刻按', 0),
                SpellEntry(14, '5', '旋風斬', '群怪範圍輸出', 3),
                SpellEntry(22, '6', '千鈞潰擊', '核心破甲增傷爆發', 1),
            ],
            'fury': [
                SpellEntry(1, '1', '嗜血', '回血＋攢怒氣主攻', 2),
                SpellEntry(10, '2', '狂怒之擊', '雙持高傷攢怒', 2),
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
                SpellEntry(24, '6', '巨像化身', '坦克增傷減傷爆發', 0),
            ],
        },
        'mage': {
            'frost': [
                SpellEntry(1, '1', '寒冰箭', '主力讀條＋觸發冰霜之指／腦部凍結', 3),
                SpellEntry(4, '2', '冰霜長矛', '觸發「冰霜之指」亮燈立刻按', 1),
                SpellEntry(10, '3', '冰雪紛飛', '觸發「腦部凍結」亮燈立刻按', 1),
                SpellEntry(14, '4', '冰霜之球', '群怪高傷＋大量冰指', 2),
                SpellEntry(18, '5', '暴風雪', '範圍減速群攻', 4),
                SpellEntry(24, '6', '冰霜射線', '引導高傷（CD 到就放；12.1 已無冰寒脈動）', 0),
            ],
            'fire': [
                SpellEntry(1, '1', '火球術', '主力讀條積累暴擊', 3),
                SpellEntry(10, '2', '火焰衝擊', '必暴瞬發（補出連擊）', 2),
                SpellEntry(10, '3', '炎爆術', '「焦炎之痕」亮燈立刻瞬發', 1),
                SpellEntry(14, '4', '隕石', '群傷爆發（燃灼期間放；12.1 已無鳳凰之焰）', 2),
                SpellEntry(18, '5', '烈焰風暴', '群怪範圍爆發', 4),
                SpellEntry(24, '6', '燃灼', '核心 100% 暴擊大爆發', 0),
            ],
            'arcane': [
                SpellEntry(1, '1', '秘法衝擊', '疊加秘法充能主攻', 2),
                SpellEntry(8, '2', '秘法飛彈', '觸發「節能施法」亮燈優先按', 1),
                SpellEntry(10, '3', '秘法彈幕', '滿 4 層消層／移動瞬發', 3),
                SpellEntry(14, '4', '魔爆術', '近身群怪疊層', 4),
                SpellEntry(20, '5', '喚醒', '快速回魔', 5),
                SpellEntry(24, '6', '秘法奔騰', '核心大爆發', 0),
            ],
        },
        'paladin': {
            'retribution': [
                SpellEntry(1, '1', '十字軍聖擊', '基礎產聖能', 3),
                SpellEntry(3, '2', '審判', '遠程產聖能＋增傷易傷', 2),
                SpellEntry(10, '3', '正義之刃', '高效產 2 點聖能', 2),
                SpellEntry(10, '4', '聖殿騎士之裁決', '滿 3+ 聖能主力終結技', 1),
                SpellEntry(14, '5', '神性風暴', '群怪聖能終結技', 4),
                SpellEntry(22, '6', '復仇之怒', '翅膀大爆發', 0),
            ],
            'protection': [
                SpellEntry(1, '1', '審判', '遠程拉怪產聖能', 2),
                SpellEntry(10, '2', '復仇之盾', '飛盾群拉＋打斷', 1),
                SpellEntry(10, '3', '公正之錘', '產聖能主攻', 3),
                SpellEntry(12, '4', '公正之盾', '消耗聖能加護甲＋傷害', 1),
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
                SpellEntry(24, '6', '召喚煉獄火', '大爆發冷卻', 0),
            ],
            'affliction': [
                SpellEntry(1, '1', '痛苦', '核心疊層 DoT（保持不斷）', 1),
                SpellEntry(3, '2', '腐蝕術', '基礎持續傷害', 2),
                SpellEntry(10, '3', '痛苦動盪', '高傷 DoT', 2),
                SpellEntry(12, '4', '邪惡狂喜', '引爆所有 DoT 傷害', 1),
                SpellEntry(14, '5', '吸取靈魂 / 暗影箭', '填充技', 3),
                SpellEntry(22, '6', '腐蝕種子', '群怪上毒爆發', 4),
            ],
            'demonology': [
                SpellEntry(1, '1', '暗影箭', '讀條產裂片', 3),
                SpellEntry(10, '2', '古爾丹之手', '消耗裂片召喚野生小鬼', 1),
                SpellEntry(10, '3', '召喚恐懼潛獵犬', '高傷雙犬（CD到就放）', 1),
                SpellEntry(12, '4', '惡魔箭', '觸發「魔能之核」亮燈瞬發', 1),
                SpellEntry(16, '5', '小鬼爆破', '引爆小鬼群傷', 4),
                SpellEntry(24, '6', '召喚惡魔暴君', '延長所有惡魔大爆發', 0),
            ],
        },
        'druid': {
            'feral': [
                SpellEntry(1, '1', '撕碎', '獵豹核心攢星技', 3),
                SpellEntry(4, '2', '掃擊', '保持流血＋攢星', 2),
                SpellEntry(10, '3', '兇猛撕咬', '滿 5 星高傷終結技', 1),
                SpellEntry(12, '4', '撕扯', '滿星流血終結技', 1),
                SpellEntry(14, '5', '揮擊', '群怪範圍攢星', 4),
                SpellEntry(22, '6', '狂暴', '核心大爆發', 0),
            ],
            'balance': [
                SpellEntry(1, '1', '憤怒', '日光讀條攢能量', 3),
                SpellEntry(4, '2', '月火術', '瞬發秘法 DoT', 2),
                SpellEntry(10, '3', '日炎術', '群體自然 DoT', 2),
                SpellEntry(10, '4', '星湧術', '消耗星能高傷爆發', 1),
                SpellEntry(12, '5', '星火術', '月光範圍讀條', 3),
                SpellEntry(22, '6', '星殞術', '群怪範圍星能技', 4),
            ],
            'guardian': [
                SpellEntry(1, '1', '割碎', '熊坦高怒核心技', 1),
                SpellEntry(10, '2', '痛擊', '群拉流血（CD到就放）', 1),
                SpellEntry(10, '3', '揮擊', '範圍填充', 3),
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
                # 精神鞭笞已固定在鍵 0 當最後的填充技（天賦頁鍵位資料），這格改放觸手猛擊避免重複佔格
                SpellEntry(15, '5', '觸手猛擊', '上 DoT／群怪擴散（CD 到就放）', 3),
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
                SpellEntry(10, '6', '癒合禱言', '彈跳持續治療（5人本建議放鍵 7；12.1 已無恢復術）', 4),
            ],
        },
        'shaman': {
            'enhancement': [
                SpellEntry(1, '1', '風暴打擊', '核心高傷主攻（亮燈必按）', 1),
                SpellEntry(4, '2', '熔岩暴擊', '副手火傷高傷技', 2),
                SpellEntry(10, '3', '閃電箭', '疊滿 5 層氣漩武器瞬發', 1),
                SpellEntry(12, '4', '烈焰震擊', '保持火 DoT', 3),
                SpellEntry(14, '5', '閃電轟擊', '群怪順劈前置', 3),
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
                SpellEntry(4, '2', '洶湧治療', '快速單補', 2),
                SpellEntry(10, '3', '烈焰震擊', '輔助輸出', 3),
                SpellEntry(12, '4', '熔岩爆發', '亮燈瞬發輸出', 2),
                SpellEntry(14, '5', '閃電箭', '空檔填充', 4),
                SpellEntry(18, '6', '治療鍊', '群體彈跳治療', 3),
            ],
        },
        'death_knight': {
            'frost': [
                SpellEntry(8, '1', '滅寂', '核心高傷（殺戮酷刑亮燈必按）', 1),
                SpellEntry(8, '2', '凜風衝擊', '掛冰疫＋白霜亮燈免費按', 2),
                SpellEntry(10, '3', '冰霜打擊', '消耗符能主攻', 2),
                SpellEntry(14, '4', '冷酷凜冬', '自身周圍群傷', 3),
                SpellEntry(18, '5', '死亡打擊', '殘血自補保命', 4),
                SpellEntry(22, '6', '冰霜之柱', '核心力量爆發', 0),
            ],
            'unholy': [
                SpellEntry(8, '1', '膿瘡潰擊', '上潰瘍傷口', 2),
                SpellEntry(8, '2', '天譴打擊', '引爆傷口高傷', 1),
                SpellEntry(10, '3', '死亡纏繞', '消耗符能遠程技', 2),
                SpellEntry(12, '4', '疫病爆發', '群體掛毒疫', 1),
                SpellEntry(16, '5', '死亡凋零', '地板群傷＋順劈', 3),
                SpellEntry(22, '6', '黑暗變身', '強化食屍鬼爆發', 0),
            ],
            'blood': [
                SpellEntry(8, '1', '撕骨裂髓', '疊加骸骨之盾減傷', 1),
                SpellEntry(8, '2', '沸血術', '群拉上病（CD到就按）', 1),
                SpellEntry(10, '3', '死亡打擊', '消耗符能大口回血', 1),
                SpellEntry(12, '4', '碎心打擊', '順劈攢符能', 3),
                SpellEntry(14, '5', '死亡凋零', '地板群傷', 2),
                SpellEntry(20, '6', '血族之裔', '提高血量與治療量', 0),
            ],
        },
        'monk': {
            'windwalker': [
                SpellEntry(1, '1', '虎掌', '產真氣主攻（勿連按同招）', 3),
                SpellEntry(3, '2', '滅寂腿', '消耗 1 真氣核心技', 2),
                SpellEntry(10, '3', '翔陽腳', '高傷主攻（CD到就按）', 1),
                SpellEntry(12, '4', '狂拳連打', '核心引導爆發', 1),
                SpellEntry(16, '5', '鶴旋踢', '群怪範圍技', 4),
                SpellEntry(22, '6', '幽冥掌', '低血量瞬間秒殺', 0),
            ],
            'brewmaster': [
                SpellEntry(1, '1', '酒罈破', '群拉核心高傷', 1),
                SpellEntry(10, '2', '火焰吐息', '前方噴火減傷', 2),
                SpellEntry(10, '3', '滅寂腿', '低冷卻主力', 2),
                SpellEntry(12, '4', '虎掌', '消耗能量填充', 3),
                SpellEntry(14, '5', '清心絕釀', '消除醉拳延遲傷害', 0),
                SpellEntry(18, '6', '鶴旋踢', '群怪填充', 4),
            ],
            'mistweaver': [
                SpellEntry(1, '1', '虎掌', '近戰輸出疊層', 3),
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
                SpellEntry(8, '2', '混沌之擊', '消耗魔怒核心高傷', 2),
                SpellEntry(10, '3', '劍刃之舞', '高傷順劈（CD到就放）', 1),
                SpellEntry(10, '4', '魔眼光束', '必暴前方雷射大爆發', 1),
                SpellEntry(12, '5', '獻祭光環', '自身周圍群傷＋產怒', 2),
                SpellEntry(20, '6', '惡魔化身', '變身大爆發', 0),
            ],
            'vengeance': [
                SpellEntry(8, '1', '切裂 / 削斬', '產怒＋產靈魂殘片', 3),
                SpellEntry(8, '2', '破魂斬', '消耗魔怒＋吃魂回血', 1),
                SpellEntry(10, '3', '獻祭光環', '群拉產怒', 1),
                SpellEntry(10, '4', '惡魔尖刺', '常駐物理減傷', 0),
                SpellEntry(12, '5', '火焰符印', '範圍群拉點燃', 2),
                SpellEntry(18, '6', '熾炎烙印', '單體強減傷', 4),
            ],
            'devourer': [
                SpellEntry(8, '1', '吞噬', '12.1 中距離虛無主攻產能', 3),
                SpellEntry(8, '2', '虛無之刃', '虛無斬擊＋機動位移', 2),
                SpellEntry(10, '3', '收割', '引爆虛無墜落層數高傷', 1),
                SpellEntry(10, '4', '虛無射線', '中距離高傷引導爆發', 1),
                SpellEntry(14, '5', '干擾', '打斷目標施法（中距離）', 4),
                SpellEntry(20, '6', '虛無惡魔化身', '12.1 核心虛無大爆發', 0),
            ],
        },
        'evoker': {
            'devastation': [
                SpellEntry(10, '1', '生命烈焰', '基礎讀條輸出／自補', 3),
                SpellEntry(10, '2', '崩解', '消耗精華引導高傷', 1),
                SpellEntry(10, '3', '蒼藍打擊', '瞬發雙目標填充', 3),
                SpellEntry(12, '4', '火焰之息', '蓄力前方範圍 DoT', 1),
                SpellEntry(14, '5', '永恆奔騰', '蓄力高傷爆發', 2),
                SpellEntry(20, '6', '龍之怒', '核心大爆發', 0),
            ],
            'augmentation': [
                SpellEntry(10, '1', '生命烈焰', '基礎填充', 3),
                SpellEntry(10, '2', '黯黑力量', '核心團隊增傷（保持覆蓋）', 0),
                SpellEntry(12, '3', '爆發', '延長黯黑力量主攻', 1),
                SpellEntry(14, '4', '火焰之息', '蓄力範圍技', 2),
                SpellEntry(16, '5', '地裂崩引', '蓄力群傷', 2),
                SpellEntry(20, '6', '先見', '給隊友上暴擊增益', 1),
            ],
            'preservation': [
                SpellEntry(10, '1', '生命烈焰', '輸出或單補', 3),
                SpellEntry(10, '2', '翡翠之花', '範圍延遲治療', 2),
                SpellEntry(12, '3', '夢境之息', '前方群補 HoT', 1),
                SpellEntry(14, '4', '回音', '複製下次治療', 1),
                SpellEntry(16, '5', '蒼藍打擊', '輔助輸出', 4),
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
            'survival': ('5', '3', '1', '6', '2'),          # 排除鍵 4 魚叉，避免多怪時突進偏離怪堆
        },
        'rogue': {
            'assassination': ('5', '4', '3', '2', '1'),     # 飛舞刀刃優先，排除鍵 6 單純斷法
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


# 全 13 職業 39 專精：推薦英雄天賦、單體與群怪優先順序（依 Icy Veins 12.1.7 各專精 Rotation 頁，2026-11-30 更新）
# 名稱一律為 12.1 台服正式名稱；口訣是「由上往下找第一個能按的」優先順序，不是固定按鍵順序。
SPEC_ROTATION_SOURCE = 'Icy Veins 12.1.7 各專精 Rotation／Talent Builds 頁（2026-11-30 更新）'

SPEC_ROTATION_GUIDES: dict[tuple[str, str], dict[str, str]] = {
    # ---------------- 獵人
    ('hunter', 'beast_mastery'): {
        'talents': '英雄天賦：全內容「獸群領袖」（「黑暗遊俠」較耐打但傷害明顯落後）。核心：鋒銳射擊維持狂亂，狂野怒火期間塞滿擊殺命令。',
        'rotation': '單體：狂野怒火快好時先補鋒銳射擊 → 狂野怒火 CD 到就開 → 獸群領袖狂嚎就緒或有自然盟友時擊殺命令 → 眼鏡蛇尖牙 4 層打眼鏡蛇射擊 → 鋒銳射擊（快滿 2 充能或集中值 <75）→ 眼鏡蛇射擊填充。',
        'aoe': '群怪：狂野怒火後立刻狂野痛擊（獸劈斬斷掉時也補）→ 狂野怒火 → 擊殺命令（4 隻以上不必等自然盟友）→ 獸劈斬期間有眼鏡蛇尖牙打眼鏡蛇射擊 → 鋒銳射擊 → 眼鏡蛇射擊。',
    },
    ('hunter', 'marksmanship'): {
        'talents': '英雄天賦：全內容「哨兵」。核心：本季套裝圍繞箭雨與爆裂射擊，急速射擊產生、擊殺射擊消耗精準射擊。',
        'rotation': '單體：爆裂射擊（可連放 2 發）→ 箭雨 → 強擊（開前切到沒有哨兵印記的目標，最後一次留到百步穿楊 30 層）→ 強擊剩約 5 秒放月光戰輪 → 強擊期間沒精準射擊時瞄準射擊 → 急速射擊 → 有精準射擊或死亡一擊時擊殺射擊 → 穩固射擊填充。',
        'aoe': '群怪：爆裂射擊（分散兩個目標）→ 箭雨 → 強擊 → 多重射擊消耗精準射擊並維持花式射擊 → 花式射擊期間急速射擊、瞄準射擊（優先有哨兵印記的目標）→ 月光戰輪 → 穩固射擊。',
    },
    ('hunter', 'survival'): {
        'talents': '英雄天賦：全內容「哨兵」。核心：擊殺命令疊長矛之尖強化擊倒與猛禽一擊，野火炸彈不要溢出充能。',
        'rotation': '單體：開戰前 1 秒丟野火炸彈 → 擊殺命令疊長矛之尖（獸群領袖狂嚎就緒或擊倒快好時優先）→ 長矛之尖 2 層以上開擊倒 → 野火炸彈（快滿 2 充能時優先）→ 火槍 → 猛禽一擊（每兩下變猛禽揮擊，要帶長矛之尖）。',
        'aoe': '群怪：擊倒＋爆發藥水 → 野火炸彈 → 擊殺命令 → 火槍 → 野火炸彈用完充能 → 猛禽一擊／猛禽揮擊填充。',
    },
    # ---------------- 盜賊
    ('rogue', 'assassination'): {
        'talents': '英雄天賦：團本與一般 M+「命縛」，衝高層改「亡靈哨兵」。核心：絞喉＋割裂雙流血常駐，死印對齊王禍爆發。',
        'rotation': '單體：維持絞喉（死印前用消失接絞喉）→ 5 星以上維持割裂 → 死印 → 王禍（對齊死印）→ 5 星以上毒化 → 伏擊能用就用 → 截肢集星。亡靈哨兵：絞喉上印記、毒襲 CD 到就按，深沉暗夜觸發時湊到 7 星再毒化。',
        'aoe': '群怪：絞喉＋割裂上流血 → 用赤紅風暴當集星技把流血擴散到每隻怪，全部有流血後改飛舞刀刃 → 死印、王禍 → 5 星以上毒化 → 怪群還會活 20 秒以上時用消失重上強化絞喉。',
    },
    ('rogue', 'outlaw'): {
        'talents': '英雄天賦：全內容「欺詐者」（比「命縛」約高 5%，打法幾乎相同）。核心：正中眉心與狂舞殘殺都在 6 星以上打。',
        'rotation': '單體：命運之骰（未到第 2 階段就擲）→ 第 3 階段用骰個不停 → 低星時開能量刺激 → 劍刃猛攻當集星技 → 6 星以上正中眉心 → 備戰重置能量刺激／正中眉心／劍刃猛攻 → 6 星以上狂舞殘殺（要在超級充能器期間）→ 抹殺終結 → 大好機會 6 層（或 3 層且 1~3 星）打手槍射擊 → 邪惡攻擊集星。',
        'aoe': '群怪：打法和單體相同，只差有第二隻怪就開劍刃亂舞（低星時開，吃滿巧手慧心的連擊點數）；開怪從潛行先開劍刃亂舞。',
    },
    ('rogue', 'subtlety'): {
        'talents': '英雄天賦：團本與衝高層「亡靈哨兵」，一般 M+ 與探究「欺詐者」（剛上手建議先玩欺詐者）。核心：傷害集中在暗影之舞窗口。',
        'rotation': '單體：破喉之咬（其他大招前先放）→ 幻影秘技就緒或暗影之刃開著時，6 星以上（或 2 星以下）開暗影之舞 → 暗影之舞期間開暗影之刃 → 深沉暗夜觸發時 6 星以上剔骨 → 暗舞中 6 星幻影秘技 → 6 星憐憫之擊 → 6 星剔骨 → 暗影打擊能用就用，否則背刺。',
        'aoe': '群怪：同樣圍繞暗影之舞；集星改用手裏劍風暴，6 星以上改用黑火藥終結，幻影秘技會打整群怪，暗舞中優先。',
    },
    # ---------------- 戰士
    ('warrior', 'arms'): {
        'talents': '英雄天賦：全內容「殺戮者」（「巨像」為多目標替代）。核心：千鈞潰擊窗口內打毀壞與劍刃風暴，驟亡觸發的斬殺不要浪費。',
        'rotation': '單體：致死打擊 → 撕裂剩 <10 秒且千鈞潰擊快好時補撕裂 → 千鈞潰擊前放劫毀旋刃 → 巨像化身 → 千鈞潰擊 → 千鈞潰擊期間毀壞 → 英勇打擊 → 驟亡 2 層打斬殺。斬殺階段（20% 以下）：致死打擊維持撕裂 → 伺機而動 2 層打壓制 → 驟亡或 40 怒以上斬殺 → 壓制填充。',
        'aoe': '群怪：橫掃攻擊 → 順劈斬先上撕裂 → 劫毀旋刃 → 巨像化身＋千鈞潰擊 → 附加傷害 3 層打順劈斬 → 劍刃風暴 → 驟亡 2 層斬殺 → 順劈斬填充。',
    },
    ('warrior', 'fury'): {
        'talents': '英雄天賦：團本單體與多目標「殺戮者」，地城與探究「山脈族長」。核心：保持狂怒（暴怒觸發），浴血與碾擊是主要填充。',
        'rotation': '單體：魯莽＋巨像化身開爆發 → 怒氣 >100 或沒有狂怒時暴怒 → 雷霆暴擊（2 層或巨像化身快結束時）→ 浴血（套裝效果先連打兩次）→ 觸發時碾擊 → 暴怒 → 雷霆暴擊 → 碾擊 → 斬殺 → 沒事可做打雷霆一擊。',
        'aoe': '群怪：開怪歐丁之怒觸發狂怒、旋風斬上順劈 → 魯莽＋巨像化身 → 沒有狂怒就歐丁之怒／暴怒 → 雷霆暴擊 → 6 隻以上雷霆一擊 → 浴血 → 碾擊 → 暴怒 → 雷霆一擊填充。',
    },
    ('warrior', 'protection'): {
        'talents': '英雄天賦：團本單體「巨像」，M+ 與探究「山脈族長」。核心：盾牌猛擊是最重要的產怒＋傷害技，會被雷霆一擊、復仇、斬殺重置。',
        'rotation': '單體：巨像化身 → 挫志怒吼 → 勇士之矛 → 劫毀旋刃 → 毀壞 → 盾牌衝鋒 → 雷霆暴擊 2 層時先用 → 盾牌猛擊 CD 到就按 → 雷霆暴擊 → 不需要怒氣保命時斬殺 → 方陣沒開時雷霆一擊；怒氣拿去盾牌格擋／無視苦痛。',
        'aoe': '群怪：巨像化身 → 挫志怒吼 → 劫毀旋刃 → 勇士之矛 → 盾牌衝鋒 → 方陣開著時盾牌猛擊 → 雷霆暴擊 → 毀壞 → 盾牌猛擊 → 雷霆一擊 → 復仇（缺怒氣時改按雷霆一擊）。',
    },
    # ---------------- 法師
    ('mage', 'frost'): {
        'talents': '英雄天賦：團本「拋法者」，M+ 與探究「霜火」。核心：腦部凍結觸發冰雪紛飛、冰霜之指觸發冰霜長矛，凍結層數夠高也能打冰霜長矛。',
        'rotation': '單體：冰川長槍（有就放）→ 彗星風暴 → 腦部凍結時冰雪紛飛 → 冰霜之指 2 層打冰霜長矛 → 冰霜射線（拿到冰霜之指就中斷）→ 冰霜之球 → 冰霜之指或凍結層數高時冰霜長矛 → 沒觸發也用掉冰雪紛飛充能 → 寒冰箭（霜火天賦為霜火箭）填充。',
        'aoe': '群怪：彗星風暴 → 腦部凍結時冰雪紛飛 → 冰霜之球 → 暴風雪（凍結之雨觸發或 5 隻以上）→ 冰霜之指時冰霜長矛 → 冰川長槍 → 寒冰新星／冰錐術 → 冰雪紛飛 → 寒冰箭填充。',
    },
    ('mage', 'fire'): {
        'talents': '英雄天賦：全內容「日怒」（傷害全面高於「霜火」）。核心：火焰衝擊把升溫轉成焦炎之痕，燃灼期間瞬發炎爆術連發。',
        'rotation': '平時：隕石 CD 到就放（延遲超過 10 秒就留給燃灼）→ 焦炎之痕打炎爆術（接在火球術讀條後同時命中）→ 終極炎爆術觸發時讀條炎爆術 → 搖曳火光時灼燒 → 目標 30% 以下灼燒，否則火球術填充；燃灼在讀條快結束時開。燃灼期間：隕石（確保結束前落地）→ 焦炎之痕炎爆術 → 終極炎爆術讀條炎爆術 → 火焰衝擊把升溫變焦炎之痕 → 火球術／灼燒填充。',
        'aoe': '群怪：節奏完全相同，炎爆術全部換成烈焰風暴；燃灼期間焦炎之痕打烈焰風暴，灼燒當填充。',
    },
    ('mage', 'arcane'): {
        'talents': '英雄天賦：全內容「日怒」。核心：秘法飛彈只在節能施法時打，秘法齊射疊夠層數再用秘法彈幕清充能。',
        'rotation': '單體：稜光箭可用就放 → 4 層秘法充能且秘法齊射 20 層打秘法彈幕 → 節能施法且秘法齊射 <15 層打秘法飛彈 → 秘法靈魂期間秘法彈幕 → 秘法衝擊疊充能填充；爆發時秘法奔騰對齊魔導師之觸。',
        'aoe': '群怪：未滿 4 層充能時用秘法脈衝取代秘法衝擊 → 秘法齊射 12 層以上且秘法光球就緒或有節能施法時秘法彈幕 → 秘法光球 CD 到就放。',
    },
    # ---------------- 聖騎士
    ('paladin', 'retribution'): {
        'talents': '英雄天賦：團本與 M+「太陽先驅」，探究「聖殿騎士」。核心：先攢聖能再開爆發，5 聖能時優先終結避免浪費。',
        'rotation': '單體：復仇之怒 → 死刑宣判 → 灰燼甦醒後打聖光之錘 → 5 聖能最終裁決（有神性仲裁者觸發改打神性風暴）→ 灰燼甦醒 → 神聖鳴響 → 戰爭藝術 2 層打正義之刃 → 憤怒之錘 2 充能時用 → 最終裁決 → 憤怒之錘 → 正義之刃 → 審判 → 十字軍聖擊。',
        'aoe': '群怪（2 隻以上）：順序相同，終結改以神性風暴為主（5 聖能神性風暴，仲裁者觸發時改打最終裁決）。',
    },
    ('paladin', 'protection'): {
        'talents': '英雄天賦：團本與 M+「光鑄師」，探究「聖殿騎士」。核心：永遠站在奉獻裡，3~5 聖能打公正之盾。',
        'rotation': '單體：復仇之怒（沒開時用神聖武器）→ 神聖鳴響 → 聖光之錘 → 不在奉獻裡就補奉獻 → 守禦先鋒觸發時復仇之盾 → 3~5 聖能公正之盾 → 憤怒之錘／審判 → 祝福之錘 → 公正之錘 → 復仇之盾。',
        'aoe': '群怪：與單體相同，只是復仇之盾提前到憤怒之錘／審判之前（多目標彈跳）。',
    },
    ('paladin', 'holy'): {
        'talents': '英雄天賦：團本與 M+「太陽先驅」，M+ 也可用「光鑄師」。核心：聖能滿 5 前一定花掉，神聖鳴響、神聖稜石、神聖武裝盡量 CD 到就用。',
        'rotation': '補血：聖能快滿就花 → 神聖鳴響／神聖稜石／神聖武裝 CD 到就用 → 傷害來時放美德信標 → 聖光灌注觸發用聖光閃現（不需補就用審判）→ 神聖震擊盡量多按 → 聖能打永恆之火或榮耀聖言（會大量過量治療時改黎明曙光）→ 大傷害時聖光術 → 空檔審判輸出。',
        'aoe': '多人掉血：美德信標 → 神聖稜石 → 神聖鳴響 → 黎明曙光消耗聖能。',
    },
    # ---------------- 術士
    ('warlock', 'affliction'): {
        'talents': '英雄天賦：全內容「靈魂收割者」（「喚魔者」為 M+ 替代）。核心：痛苦＋腐蝕術（或枯萎）常駐，靈魂裂片不要溢出。',
        'rotation': '單體：維持痛苦與腐蝕術（點枯萎則維持枯萎）→ 裂片滿時痛苦動盪 → 蝕魂術 CD 到就放 → 惡意 CD 到就放 → 2 片以下時黑暗收割 → 免費痛苦動盪在時間內用掉 → 痛苦動盪防溢出 → 吸取靈魂（或暗影箭）填充；召喚暗凝當大爆發。',
        'aoe': '群怪：痛苦掛滿（最多 10~14 隻）→ 3 隻以上疊在一起用腐蝕種子上腐蝕術／枯萎 → 主目標蝕魂術 → 惡意 → 黑暗收割 → 5 片裂片時腐蝕種子。',
    },
    ('warlock', 'demonology'): {
        'talents': '英雄天賦：單體「靈魂收割者」，群怪「崇魔者」。核心：先召恐懼潛獵犬與小鬼，再用召喚惡魔暴君延長所有惡魔。',
        'rotation': '單體：魔典：小鬼領主 → 魔典：魔化劫毀者 → 召喚惡魔暴君 → 召喚末日守衛 → 魔能之核 ≤2 層且至少 2 隻野生小鬼時魔能虹吸 → 6 隻野生小鬼時小鬼爆破 → 召喚恐懼潛獵犬 → 4~5 片裂片古爾丹之手 → 魔能之核 2 層以上惡魔箭 → 2 片以下煉獄箭 → 暗影箭產裂片。',
        'aoe': '群怪：順序與單體相同；小鬼數量夠時用小鬼爆破換大量範圍傷害。',
    },
    ('warlock', 'destruction'): {
        'talents': '英雄天賦：單體「喚魔者」，群怪「崇魔者」。核心：獻祭（或枯萎）常駐，混沌箭避免靈魂裂片溢出。',
        'rotation': '單體：維持獻祭（點枯萎則維持枯萎）→ 召喚煉獄火 → 惡意 → 暗影灼燒 CD 到就放 → 4 片以下靈魂之火 → 快滿片時混沌箭 → 災變 → 4 片以下煉獄箭 → 引導惡魔火焰 → 焚燒 2 充能時用（可加速混沌箭讀條）→ 焚燒產裂片。',
        'aoe': '群怪：主目標獻祭、盡量多目標上枯萎 → 召喚煉獄火 → 惡意 → 焚燒主目標擴散 → 災變 → 惡意期間暗影灼燒 → 混沌箭／暗影灼燒觸發惡靈儀式 → 4 隻以上火焰之雨。',
    },
    # ---------------- 德魯伊
    ('druid', 'balance'): {
        'talents': '英雄天賦：團本與 M+「伊露恩之選」，探究「林地看守者」。核心：星能不要溢出，進蝕星蔽月或星穹連線前先上好 DoT。',
        'rotation': '單體：星能不要滿 → 維持日炎術、月火術（開爆發前重新上）→ 進蝕前放伊露恩之怒、自然之力 → 星穹連線 → 星穹連線中星能 <40 召集魂靈 → 進入日蝕（憤怒）→ 有觸發時星殞術 → 星湧術花星能。',
        'aoe': '群怪：先上月火術（自然之力會幫忙擴散）、日炎術 → 伊露恩之怒、自然之力 → 星穹連線 → 8 隻以下且星能 <40 召集魂靈 → 進入月蝕（星火術）→ 星殞術花星能 → 8 隻以下有觸發時星湧術。',
    },
    ('druid', 'feral'): {
        'talents': '英雄天賦：團本「野地潛獵者」，M+ 與探究「利爪德魯伊」。核心：撕扯、掃擊盡量在猛虎之怒期間上，兇猛撕咬要有 50 能量以上。',
        'rotation': '單體：猛虎之怒（5 星或能量離上限 50 時）→ 狂暴（一定和猛虎之怒一起）→ 野性狂亂（猛虎之怒期間）→ 狂上加狂 → 咬嚼 CD 到就用 → 至尊掠食者的渴望觸發時兇猛撕咬 → 5 星且撕扯沒上或快結束時撕扯 → 召集魂靈（對齊狂暴與猛虎之怒、低星時）→ 5 星兇猛撕咬 → 維持掃擊 → 撕碎集星。',
        'aoe': '群怪：猛虎之怒（能量離上限 70 以上）→ 觸發時兇猛撕咬／劫掠 → 狂暴 → 狂上加狂、野性狂亂 → 5 星原始憤怒把撕扯上到所有目標 → 召集魂靈 → 撕扯都在時 5 星兇猛撕咬 → 痛擊、揮擊集星。',
    },
    ('druid', 'guardian'): {
        'talents': '英雄天賦：單體「利爪德魯伊」，M+ 與探究「伊露恩之選」。核心：痛擊、割碎 CD 到就按，怒氣在抹除（輸出）與鋼鐵毛皮（減傷）之間分配。',
        'rotation': '坦怪：痛擊 → 割碎 → 月之光（盡量對齊紅月）→ 紅月 → 野性之心（貓形態）→ 化身：厄索克守護者 → 怒氣打抹除或鋼鐵毛皮 → 揮擊填充；掉血時狂暴恢復。',
        'aoe': '群怪：痛擊 → 割碎 → 月之光 → 野性之心（群怪時用梟獸形態）→ 怒氣以鋼鐵毛皮為主 → 揮擊。',
    },
    ('druid', 'restoration'): {
        'talents': '英雄天賦：團本與 M+「野地潛獵者」。核心：預鋪回春術與生命之花，傷害來時迅癒接癒合。',
        'rotation': '補血：主坦常駐生命之花 → 生命綻放放在人群腳下 → 預知傷害時對 DPS 預鋪回春術 → 單體危急用自然迅捷＋癒合，持續掉血先上 1~2 個回春術再癒合 → 多人掉血：迅癒 → 癒合（同時補 3 人）→ 野性痊癒 → 大型群傷寧靜。',
        'aoe': '危險群傷：傷害前確認生命之花、生命綻放都在 → 給 5 名隊員鋪回春術 → 傷害打下來時迅癒接癒合 → 持續癒合直到危險結束。',
    },
    # ---------------- 牧師
    ('priest', 'shadow'): {
        'talents': '英雄天賦：團本「御靈者」，M+ 與探究「虛織者」。核心：吸血之觸＋暗言術：痛常駐（點悲慘由吸血之觸一起上），暗言術：瘋維持不斷、狂亂不溢出。',
        'rotation': '單體：吸血之觸＋暗言術：痛常駐（可用觸手猛擊補）→ 輝環 → 虛無形態 → 注入能量 → 目標有吸收盾時暗言術：死 → 維持暗言術：瘋（快結束或狂亂快滿時刷新）→ 暗言術：瘋期間虛無衝擊 → 心靈震爆等短 CD 產狂亂 → 虛無洪流等長 CD → 精神鞭笞填充。',
        'aoe': '群怪：觸手猛擊上 DoT，盡量把吸血之觸上滿 → 輝環、虛無形態 → 選一個主目標維持暗言術：瘋 → 短 CD 產狂亂技 → 精神鞭笞填充。',
    },
    ('priest', 'discipline'): {
        'talents': '英雄天賦：團本「虛織者」，M+ 與探究「神諭者」。核心：先鋪贖罪（真言術：盾、真言術：輝），再打怪把傷害轉成治療。',
        'rotation': '佈道爆發：補暗言術：痛 → 真言術：盾 → 快速治療 → 佈道 → 真言術：輝 1~2 次 → 暗言術：死 → 心靈震爆 → 懺悟 → 虛無之盾 → 懺悟 → 暗言術：死 → 懲擊填充。終極懺罪爆發：真言術：盾、快速治療、真言術：輝 ×2 → 心靈震爆 → 終極懺罪 → 懺悟 → 虛無衝擊 ×3 → 懲擊。',
        'aoe': '平時：真言術：盾 CD 到就給要掉血的人 → 懺悟、心靈震爆、暗言術：死打怪回血 → 懲擊填充；危急直接快速治療。',
    },
    ('priest', 'holy'): {
        'talents': '英雄天賦：團本與 M+／探究「神諭者」（團本也可用「御靈者」）。核心：聖言術靠快速治療、治療禱言、懲擊縮短冷卻，神化期間冷卻縮短三倍。',
        'rotation': '補血：多人掉血聖言術：庇 → 單人掉血聖言術：寧 → 聖言術：譴（觸發神聖影像）→ 癒合禱言 CD 到就放（優先掉血者或近戰）→ 有光之澎湃時治療禱言／快速治療 → 祈福 → 織光師層數時治療禱言 → 治療禱言群補 → 快速治療救急。',
        'aoe': '大型群傷：神聖禮頌 → 神化（聖言術都沒充能時開）→ 聖言術：庇 → 輝環 → 治療禱言。',
    },
    # ---------------- 薩滿
    ('shaman', 'enhancement'): {
        'talents': '英雄天賦：團本與 M+「風暴使者」，探究「圖騰師」。核心：氣漩武器疊到 10 層再花，電流燃炎（本季套裝）盡量 CD 到就放。',
        'rotation': '單體：烈焰震擊沒上時電流燃炎 → 翻湧圖騰 → 裂地浩劫（每兩次對齊翻湧圖騰）→ 炙手期間熔岩暴擊 → 電流燃炎 → 末日之風 → 10 層氣漩武器打原初風暴／暴風雨（快結束時 5 層也可）→ 閃電轟擊 → 風暴打擊 → 10 層氣漩武器閃電箭；裂地浩劫對齊卓越術。',
        'aoe': '群怪：烈焰震擊沒上時電流燃炎 → 翻湧圖騰 → 裂地浩劫 → 閃電轟擊保持常駐 → 末日之風期間狂按閃電轟擊／風暴打擊 → 10 層氣漩武器打閃電鏈或暴風雨。',
    },
    ('shaman', 'elemental'): {
        'talents': '英雄天賦：全內容「先知」。核心：烈焰震擊讓熔岩爆發必定致命一擊，元素大師觸發後接閃電技。',
        'rotation': '單體：風暴守護者（卓越術快好時延到它前 1~2 個 GCD）→ 先祖迅捷 → 卓越術（對齊飾品、嗜血術）→ 烈焰震擊剩 6 秒內刷新（或用電流燃炎）→ 有套裝兩個增益時元素衝擊／大地震擊 → 不會溢出元能時熔岩爆發 → 元素大師時暴風雨或強化閃電箭 → 大地震擊／元素衝擊花元能 → 閃電箭填充。',
        'aoe': '群怪：風暴守護者 → 先祖迅捷 → 電流燃炎 → 卓越術 → 暴風雨 ≤1 層時地震術 → 風暴守護者強化閃電鏈 → 5 隻以下元素衝擊 → 地震術 → 暴風雨 → 閃電鏈填充。',
    },
    ('shaman', 'restoration'): {
        'talents': '英雄天賦：團本與 M+「圖騰師」（移動多的戰鬥更好用），探究「先知」。核心：激流 CD 到就放，治療鍊先跳有激流的人。',
        'rotation': '補血：治療之泉圖騰（暴風之流圖騰）緊急或充能滿時用 → 生命流溢＋先祖迅捷 → 自然迅捷用在治療鍊 → 多人站一起放治癒之雨 → 翻湧圖騰放在人與怪都打得到的位置 → 激流 CD 到就放 → 治療鍊群補 → 治療波補最危險的人 → 沒人危險就輸出。',
        'aoe': '大型群傷：療癒之潮圖騰／靈魂連結圖騰 → 治癒之雨 → 激流＋治療鍊連發。',
    },
    # ---------------- 死亡騎士
    ('death_knight', 'frost'): {
        'talents': '英雄天賦：全內容「死亡召喚者」，用雙持＋辛德拉苟莎之息流派。核心：殺戮酷刑必打滅寂、凝霜必打凜風衝擊。',
        'rotation': '單體：殺戮酷刑觸發時滅寂 → 冰剃 5 層打冰霜打擊／冰霜之禍 → 凝霜觸發時凜風衝擊 → 冰霜打擊消耗符能 → 強力符文武器（拿殺戮酷刑＋40 符能）→ 沒觸發的滅寂放最後；冰霜之柱與辛德拉苟莎之息對齊開。',
        'aoe': '群怪：殺戮酷刑觸發時滅寂／冰霜鐮刀 → 冰剃 5 層冰霜之禍 → 冷酷凜冬 → 凝霜時凜風衝擊 → 冰川突進 → 強力符文武器 → 沒觸發的滅寂／冰霜鐮刀。',
    },
    ('death_knight', 'unholy'): {
        'talents': '英雄天賦：團本「天啟騎士」（召喚物流），M+「煞婪」（寵物流）。核心：亡靈大軍與黑暗變身對齊，敗壞只在黑暗變身期間打。',
        'rotation': '單體：亡靈大軍、黑暗變身 CD 到就開 → 黑暗變身快結束前荒疫降臨接敗壞 → 疫病爆發維持疾病 → 膿瘡鐮刀增益快掉時補 → 目標 35% 以下靈魂收割者 → 黑暗變身期間敗壞 → 厄運驟臨觸發時死亡纏繞 → 沒有低階食屍鬼層數時膿瘡潰擊 → 有層數時天譴打擊 → 死亡纏繞。',
        'aoe': '群怪：亡靈大軍、黑暗變身 → 黑暗變身結束前荒疫降臨接敗壞 → 疫病爆發 → 3 隻以上死亡凋零 → 膿瘡鐮刀 → 靈魂收割者 → 觸發時疫情蔓延 → 敗壞 → 膿瘡潰擊／天譴打擊 → 疫情蔓延（4 隻以下改死亡纏繞）。',
    },
    ('death_knight', 'blood'): {
        'talents': '英雄天賦：團本與 M+「煞婪」，探究「死亡召喚者」。核心：死亡打擊在快死、符能 >70 或血流不止快掉時按。',
        'rotation': '坦怪：快死、70 符能以上或血流不止快結束時死亡打擊 → 消滅觸發快過期時撕骨裂髓 → 符文武器幻舞沒開時吞噬（強化 1 級）→ 奪魂印記 CD 到就用 → 符文武器幻舞 → 撕骨裂髓維持骸骨之盾 → 沸點觸發時沸血術 → 碎心打擊填充。',
        'aoe': '群怪：與單體相同，但消滅盡量在符文武器幻舞以外使用；沸血術群拉上病。',
    },
    # ---------------- 武僧
    ('monk', 'windwalker'): {
        'talents': '英雄天賦：團本「影潘」，M+ 與探究「天尊引導者」。核心：不要連續按同一招，大招對齊召喚白虎雪怒。',
        'rotation': '單體：迴龍升天破可用時放 → 真氣不足或登峰造極快結束時蒼穹踐踏 → 天尊導體 → 召喚白虎雪怒 → 狂拳連打 → 迴龍升天破 → 馭風打擊 → 翔陽腳 → 滅寂腿 → 真氣 <4 且能量快滿時虎掌（登峰造極期間不按）。',
        'aoe': '群怪：順序與單體相同，滅寂腿的位置改打鶴旋踢。',
    },
    ('monk', 'brewmaster'): {
        'talents': '英雄天賦：團本「和諧大師」，M+「影潘」。核心：滅寂腿觸發滅寂連打再接虎掌，酒罈破 CD 到就按。',
        'rotation': '坦怪：玄牛絕釀（不浪費資源時）→ 可用時幽冥掌 → 滅寂腿觸發滅寂連打 → 天尊絕釀（兩充能或需要時）→ 戰鬥 25 秒以上召喚玄牛怒兆 → 虎掌吃掉滅寂連打 → 酒罈破 → 火焰吐息 → 醉拳傷害高時清心絕釀。',
        'aoe': '群怪：玄牛怒兆期間火焰吐息、酒罈破重置火焰吐息 → 其餘與單體相同。',
    },
    ('monk', 'mistweaver'): {
        'talents': '英雄天賦：全內容「天尊引導者」。核心：回生迷霧滿 3 充能前用掉，聚雷茶強化回生迷霧。',
        'rotation': '補血：有人快死時生氣勃勃（更危急用氣繭護體）→ 回生迷霧 3 充能時用 → 法力茶 20 層時喝 → 疾風踢 → 有觸發層數時生氣勃勃 → 迷霧繚繞 → 聚雷茶（用在回生迷霧）→ 團隊大量掉血時生氣勃勃 → 沒人危險就輸出（虎掌接滅寂腿）。',
        'aoe': '大型群傷：五氣歸元／三花聚頂 → 回生迷霧鋪開後連打生氣勃勃。',
    },
    # ---------------- 惡魔獵人
    ('demon_hunter', 'havoc'): {
        'talents': '英雄天賦：團本與高層 M+「奧達奇劫奪者」，一般 M+ 與探究「魔痕」。核心：每次進入惡魔狀態打兩次死亡掃擊、一次殲滅。',
        'rotation': '單體：獵殺追擊（先用掉斬掠戰刃觸發）→ 魔眼光束與死亡掃擊都在冷卻時開惡魔化身 → 魔刃（沒有就魔化衝刺）→ 蠻恨撤離（對齊魔眼光束）→ 斬掠戰刃，接混沌之擊／殲滅上印記 → 魔眼光束 → 精華破斬窗口內塞死亡掃擊／劍刃之舞 → 混沌之擊花魔怒 → 惡魔之咬／獻祭光環產魔怒。',
        'aoe': '群怪：開怪前 1 秒獻祭光環 → 獵殺追擊 → 斬掠戰刃 → 獻祭光環 → 魔眼光束；魔痕在惡魔化身期間有巨量群傷，盡量把劍刃之舞／死亡掃擊塞滿。',
    },
    ('demon_hunter', 'vengeance'): {
        'talents': '英雄天賦：全內容「殲滅者」（「奧達奇劫奪者」為替代）。核心：熾炎烙印快滿 2 充能前用掉，切裂與破魂斬維持靈魂殘片循環。',
        'rotation': '坦怪：斬掠戰刃（不在戰刃連擊中時）→ 連擊第一下切裂、第二下破魂斬 → 沒有斬掠戰刃時忿恨符印 CD 到就用 → 熾炎烙印（快 2 充能或需要減傷時）→ 惡魔化身 → 獻祭光環、火焰符印 → 靈魂炸彈／破魂斬花魔怒 → 切裂產靈魂殘片；惡魔尖刺常駐減傷。',
        'aoe': '群怪：與單體相同；靈魂殘片多時優先靈魂炸彈。',
    },
    ('demon_hunter', 'devourer'): {
        'talents': '英雄天賦：單體與探究「虛無之痕」，群怪「殲滅者」。核心：盡量延長虛無惡魔化身時間。',
        'rotation': '化身外：靈魂驟發觸發時吞噬 → 4 個以上靈魂時收割 → 靈魂獻祭沒開時開 → 進化身前虛無之刃、獵殺追擊 → 靈魂足夠開虛無惡魔化身 → 飢渴斬擊 → 魔怒 100 以上虛無射線 → 吞噬產魔怒。化身中：觸發時吞噬 → 虛無射線 → 割取代價 → 穿透帷幕 → 獵殺者的覺醒 → 30 個靈魂打崩陷之星 → 天擇 → 吞噬。',
        'aoe': '群怪（殲滅者）：同樣圍繞虛無惡魔化身，每次化身盡量打出 4~5 個崩陷之星；化身結束時放靈魂獻祭。',
    },
    # ---------------- 喚能師
    ('evoker', 'devastation'): {
        'talents': '英雄天賦：全內容「龍隊指揮官」（「塑火者」只在純單體接近）。核心：火焰之息、永恆奔騰一律 1 級蓄力。',
        'rotation': '單體：深層吐息 CD 到就放（7~8 秒後放第二次）→ 火焰之息（1 級）→ 永恆奔騰（1 級）→ 崩解花精華 → 蒼藍掃擊 → 生命烈焰填充（移動中沒盤旋時蒼藍打擊）；龍之怒對齊爆發。',
        'aoe': '群怪：順序與單體相同，精華改用龍焰花在群怪身上。',
    },
    ('evoker', 'augmentation'): {
        'talents': '英雄天賦：全內容「時光看守者」（另一棵團本約落後 15%，不建議）。核心：黯黑力量盡量不斷，蓄力技與爆發用來延長它。',
        'rotation': '輔助循環：黯黑力量剩 4 秒內刷新（或 CD 到就放）→ 亙古吐息 → 深層吐息 → 先見（不要溢出充能）→ 攪亂均勢 → 火焰之息（最高等級）→ 地裂崩引 → 兩個蓄力技都在冷卻時時間跳躍 → 爆發延長黯黑力量 → 生命烈焰填充。',
        'aoe': '群怪：順序相同；地裂崩引與火焰之息盡量打到整群怪。',
    },
    ('evoker', 'preservation'): {
        'talents': '英雄天賦：團本與 M+「塑火者」（「時光看守者」爆發治療較強）。核心：回音複製大招，夢境之息 CD 到就用。',
        'rotation': '團本：靜滯配攪亂均勢 → 時空異象 CD 到就放 → 夢境之息 CD 到就用（觸發麥琳瑟拉的祝福）→ 龍能爆發用翡翠之花 → 精華夠就鋪回音 → 麥琳瑟拉的祝福吃掉回音 → 爆發後沒精華時翠綠之擁 → 空檔火焰之息觸發跳躍火焰。M+：先鋪回音 → 時空異象 → 隊友掛逆轉 → 夢境之息（大多 1 級）→ 翡翠之花群補 → 生命火花時生命烈焰點補 → 不需補時崩解輸出。',
        'aoe': '大型群傷：時光倒轉／靈魂綻放 → 夢境之息 → 翡翠之花。',
    },
}

# 全 7 大補師專精「5人本小隊補血」專用鍵位對照（對應 Python 小隊補血 鍵 7/8/9/0；依 Icy Veins 12.1.7 補師 Rotation 頁）
HEALER_KEY_GUIDES: dict[tuple[str, str], list[tuple[str, str, str]]] = {
    ('priest', 'discipline'): [
        ('7', '護盾／鋪贖罪', '真言術：盾（每人自動鎖 7.5 秒不重複按）'),
        ('8', '危急大補 (<45%)', '快速治療 / 懺悟（危急直接硬補）'),
        ('9', '常規單補 (<80%)', '快速治療'),
        ('0', '群體補血 (3人+)', '真言術：輝（全隊鋪贖罪後接佈道與打怪，自動鎖 10 秒）'),
    ],
    ('priest', 'holy'): [
        ('7', 'HoT／輔助', '癒合禱言（CD 到就掛，優先掉血者或近戰）'),
        ('8', '危急大補 (<45%)', '聖言術：寧 / 快速治療（瞬發超高單補，冷卻中改快速治療）'),
        ('9', '常規單補 (<80%)', '快速治療（有光之澎湃時優先）'),
        ('0', '群體補血 (2人+)', '聖言術：庇 / 治療禱言'),
    ],
    ('paladin', 'holy'): [
        ('7', '信標／輔助', '美德信標 / 聖光信標（傷害來時放美德信標）'),
        ('8', '危急大補 (<45%)', '神聖震擊 / 榮耀聖言 / 聖療術'),
        ('9', '常規單補 (<80%)', '聖光閃現 / 聖光術（聖光灌注觸發時優先聖光閃現）'),
        ('0', '群體補血 (2人+)', '黎明曙光 / 神聖稜石 / 神聖鳴響'),
    ],
    ('druid', 'restoration'): [
        ('7', 'HoT 預鋪', '回春術 / 生命之花（主坦常駐生命之花，鎖 7.5 秒）'),
        ('8', '危急大補 (<45%)', '迅癒 / 癒合（可接自然迅捷）'),
        ('9', '常規單補 (<80%)', '癒合'),
        ('0', '群體補血 (2人+)', '野性痊癒 / 生命綻放（鎖 10 秒）'),
    ],
    ('shaman', 'restoration'): [
        ('7', 'HoT／圖騰', '激流（CD 到就放，治療鍊先跳有激流的人）'),
        ('8', '危急大補 (<45%)', '洶湧治療 / 治療之泉圖騰'),
        ('9', '常規單補 (<80%)', '治療波'),
        ('0', '群體補血 (2人+)', '治療鍊 / 治癒之雨'),
    ],
    ('monk', 'mistweaver'): [
        ('7', 'HoT 擴散', '回生迷霧（3 充能前用掉，聚雷茶強化）'),
        ('8', '危急大補 (<45%)', '氣繭護體 / 迷霧繚繞 / 生氣勃勃'),
        ('9', '常規單補 (<80%)', '生氣勃勃（配疾風踢近戰織霧）'),
        ('0', '群體補血 (2人+)', '五氣歸元 / 三花聚頂'),
    ],
    ('evoker', 'preservation'): [
        ('7', 'HoT／回音', '回音 / 逆轉（先鋪回音再放大招）'),
        ('8', '危急大補 (<45%)', '翠綠之擁 / 生命烈焰（生命火花觸發時點補）'),
        ('9', '常規單補 (<80%)', '生命烈焰'),
        ('0', '群體補血 (2人+)', '夢境之息 / 翡翠之花'),
    ],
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
        'talents': '建議依目前等級點選主力輸出／生存被動天賦，滿級後參考 Icy Veins 12.1 英雄天賦。',
        'rotation': '單體：優先按有冷卻的高傷／爆發技能（鍵 1→2→3），無冷卻填充技放最後。',
        'aoe': '群怪：先開範圍技與爆發，再用單體循環補刀。',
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
