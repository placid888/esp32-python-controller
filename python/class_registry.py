"""Data-only registry. Register a ClassDefinition to add GUI choices, not rotations."""
from dataclasses import dataclass, field
from typing import Any


@dataclass(frozen=True)
class SpecDefinition:
    """單一職業專精定義，包含定位與建議小隊支援策略（純資料）。"""
    id: str
    name: str
    role: str = 'dps'  # 'healer' | 'tank' | 'dps'
    default_party_strategy: str | None = None
    party_support_hint: str = ''
    preset_group: str | None = None


@dataclass(frozen=True)
class ClassDefinition:
    id: str
    name: str
    specs: tuple[SpecDefinition, ...]
    default_spec: str
    classic_available: bool = True


@dataclass(frozen=True)
class ActionDefinition:
    kind: str  # future target / ability / sequence; NOT executed in this release
    target: str | None = None
    ability: str | None = None
    sequence: tuple = ()
    metadata: dict[str, Any] = field(default_factory=dict)


CLASSES: dict[str, ClassDefinition] = {}


def register(definition: ClassDefinition):
    if definition.id in CLASSES:
        raise ValueError('Duplicate class ID')
    ids = [s.id for s in definition.specs]
    if not ids or len(ids) != len(set(ids)) or definition.default_spec not in ids:
        raise ValueError('Invalid spec registry')
    CLASSES[definition.id] = definition


# --- 經典服與正式服共通 9 大職業 ---
register(ClassDefinition(
    'hunter', '獵人',
    (
        SpecDefinition('beast_mastery', '獸王', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可將輔助鍵設為誤導，指定 P1 主坦定期支援；危急鍵留空或設靈魂治療', preset_group='hunter_barbed'),
        SpecDefinition('marksmanship', '射擊', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可將輔助鍵設為誤導，指定 P1 主坦定期支援', preset_group='hunter_barbed'),
        SpecDefinition('survival', '生存', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可將輔助鍵設為誤導，指定 P1 主坦定期支援'),
    ),
    'beast_mastery', classic_available=True,
))
register(ClassDefinition(
    'rogue', '盜賊',
    (
        SpecDefinition('assassination', '刺殺', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可將輔助鍵設為偷天換日，指定 P1 主坦定期轉移仇恨'),
        SpecDefinition('outlaw', '暴徒 / 戰鬥', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可將輔助鍵設為偷天換日，指定 P1 主坦定期轉移仇恨'),
        SpecDefinition('subtlety', '敏銳', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可將輔助鍵設為偷天換日，指定 P1 主坦定期轉移仇恨'),
    ),
    'assassination', classic_available=True,
))
register(ClassDefinition(
    'warrior', '戰士',
    (
        SpecDefinition('arms', '武器', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可於隊友危急時自動援護或施放集結吶喊'),
        SpecDefinition('fury', '狂怒', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可於隊友危急時自動援護或施放集結吶喊'),
        SpecDefinition('protection', '防護', role='tank', default_party_strategy='ally_utility',
                       party_support_hint='危急時自動援護低血量隊友'),
    ),
    'arms', classic_available=True,
))
register(ClassDefinition(
    'mage', '法師',
    (
        SpecDefinition('frost', '冰霜', role='dps'),
        SpecDefinition('fire', '火焰', role='dps'),
        SpecDefinition('arcane', '秘法', role='dps'),
    ),
    'frost', classic_available=True,
))
register(ClassDefinition(
    'paladin', '聖騎士',
    (
        SpecDefinition('retribution', '懲戒', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友自動聖療／保護／榮耀聖言'),
        SpecDefinition('protection', '防護', role='tank', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友自動聖療／保護／犧牲／榮耀聖言'),
        SpecDefinition('holy', '神聖', role='healer', default_party_strategy='direct_heal',
                       party_support_hint='神聖直補：危急聖療/震擊 → 群補黎明曙光 → 單補聖光閃現'),
    ),
    'retribution', classic_available=True,
))
register(ClassDefinition(
    'warlock', '術士',
    (
        SpecDefinition('affliction', '痛苦', role='dps'),
        SpecDefinition('demonology', '惡魔', role='dps'),
        SpecDefinition('destruction', '毀滅', role='dps'),
    ),
    'destruction', classic_available=True,
))
register(ClassDefinition(
    'druid', '德魯伊',
    (
        SpecDefinition('feral', '野性', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友施放瞬發癒合／復生'),
        SpecDefinition('balance', '平衡', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友施放啟動／癒合／復生'),
        SpecDefinition('guardian', '守護', role='tank', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友施放狂暴回復／復生'),
        SpecDefinition('restoration', '恢復', role='healer', default_party_strategy='preventive_heal',
                       party_support_hint='預鋪 HoT 補血：危急迅癒/癒合 → 群補野性痊癒 → 單人預鋪回春鎖定'),
    ),
    'feral', classic_available=True,
))
register(ClassDefinition(
    'priest', '牧師',
    (
        SpecDefinition('shadow', '暗影', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友施放吸血鬼擁抱／真言術：盾'),
        SpecDefinition('discipline', '戒律', role='healer', default_party_strategy='discipline',
                       party_support_hint='戒律救贖：危急硬拉 → 群體真言術：耀鎖定 → 單人真言術：盾鎖定 → 打怪'),
        SpecDefinition('holy', '神聖', role='healer', default_party_strategy='holy',
                       party_support_hint='神聖直補：危急聖言術/大補 → 群補治療禱言 → 單補快速治療'),
    ),
    'shadow', classic_available=True,
))
register(ClassDefinition(
    'shaman', '薩滿',
    (
        SpecDefinition('enhancement', '增強', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='危急時可用氣漩武器瞬發治療之湧救援低血隊友'),
        SpecDefinition('elemental', '元素', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='危急時可用治療之湧救援低血隊友'),
        SpecDefinition('restoration', '恢復', role='healer', default_party_strategy='direct_heal',
                       party_support_hint='神聖直補：危急激流/大波 → 群補治療鍊 → 單補治療之湧'),
    ),
    'enhancement', classic_available=True,
))

# --- 正式服專屬 4 大職業 ---
register(ClassDefinition(
    'death_knight', '死亡騎士',
    (
        SpecDefinition('frost', '冰霜', role='dps'),
        SpecDefinition('unholy', '邪惡', role='dps'),
        SpecDefinition('blood', '血魄', role='tank'),
    ),
    'frost', classic_available=False,
))
register(ClassDefinition(
    'monk', '武僧',
    (
        SpecDefinition('windwalker', '御風', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友施放作繭縛命或活血術'),
        SpecDefinition('brewmaster', '釀酒', role='tank', default_party_strategy='ally_utility',
                       party_support_hint='危急時可對低血隊友施放活血術／驅毒'),
        SpecDefinition('mistweaver', '織霧', role='healer', default_party_strategy='direct_heal',
                       party_support_hint='直覺補血：危急氣繭/氤氳 → 群補復甦之霧/翠玉 → 單補活血術'),
    ),
    'windwalker', classic_available=False,
))
register(ClassDefinition(
    'demon_hunter', '惡魔獵人',
    (
        SpecDefinition('havoc', '災虐', role='dps'),
        SpecDefinition('vengeance', '復仇', role='tank'),
        SpecDefinition('devourer', '吞噬', role='dps'),
    ),
    'havoc', classic_available=False,
))
register(ClassDefinition(
    'evoker', '喚能師',
    (
        SpecDefinition('devastation', '破滅', role='dps'),
        SpecDefinition('augmentation', '增輝', role='dps', default_party_strategy='ally_utility',
                       party_support_hint='可將輔助鍵設為黑檀之威／先知先覺，自動對隊友施放增益'),
        SpecDefinition('preservation', '護存', role='healer', default_party_strategy='direct_heal',
                       party_support_hint='直覺補血：危急翡翠共融/翠綠擁抱 → 群補夢境吐息 → 單補活化烈焰'),
    ),
    'devastation', classic_available=False,
))

MIGRATION_CLASS = 'hunter'
MIGRATION_SPEC = 'marksmanship'


def definition(class_id: str) -> ClassDefinition:
    return CLASSES[class_id]


def spec_definition(class_id: str, spec_id: str) -> SpecDefinition:
    return next(s for s in definition(class_id).specs if s.id == spec_id)


def recommended_party_strategy(class_id: str, spec_id: str) -> str:
    """回傳指定職業專精的建議小隊支援策略名稱。"""
    spec = spec_definition(class_id, spec_id)
    if spec.default_party_strategy:
        return spec.default_party_strategy
    if spec.role == 'healer':
        return 'direct_heal'
    return 'ally_utility'
