"""條件式插隊：同一個技能、同一個按鍵，依額外色塊決定要不要排到更前面。

範例（獸王獵鋒銳射擊雙優先）：
- 技能本身的節點看快捷欄 3 號綠燈（有充能、可施放），照原本順位出手；
- 插隊色塊看 WeakAuras「滿 2 層」青色方塊，亮起時把 Skill_3 移到最前面，避免充能溢出。

規則：
- 插隊色塊沒亮 → 完全不影響原本的順位。
- require_base=True（預設）時，技能本身的節點也必須成立才插隊（「青色＋技能可用」），
  技能在冷卻、沒目標或不在射程時不會因為插隊而亂按。
- before 留空 = 移到最前面；填 Skill_X = 移到 Skill_X 前面（Skill_X 不在目前順位清單時移到最前面）。
- 只重新排列目前生效的順位清單；AoE 白名單沒有的技能不會被加進去。
- 只決定「排序」，送鍵、防連發鎖定、閘門等全部沿用原本的決策引擎。

設定存在各專精的 priority_boosts（list，最多 MAX_RULES 條）。
"""
import copy

from skill_model import SKILL_PRIORITY

MAX_RULES = 5

DEFAULT_RULE = {
    'enabled': True,
    'skill': 'Skill_3',
    'x': 164,
    'y': 166,
    'r': 0,
    'g': 255,
    'b': 255,
    'tolerance': 25,
    'sample_mode': '3x3',
    'match_ratio': 0.6,
    'require_base': True,
    'before': '',
    'label': '',
}

_SAMPLE_MODES = ('single_pixel', '3x3', '5x5')


def validate_rule(raw):
    if not isinstance(raw, dict):
        raise ValueError('插隊規則必須是物件')
    unknown = set(raw) - set(DEFAULT_RULE)
    if unknown:
        raise ValueError('插隊規則有未知欄位：' + ', '.join(sorted(unknown)))
    rule = copy.deepcopy(DEFAULT_RULE)
    rule.update(copy.deepcopy(raw))
    for key in ('enabled', 'require_base'):
        if type(rule[key]) is not bool:
            raise ValueError(f'插隊規則 {key} 必須是 true 或 false')
    if rule['skill'] not in SKILL_PRIORITY:
        raise ValueError(f'插隊規則技能無效：{rule["skill"]}')
    if rule['before'] not in ('',) + SKILL_PRIORITY:
        raise ValueError(f'插隊規則 before 無效：{rule["before"]}')
    if rule['before'] == rule['skill']:
        raise ValueError('插隊規則不能排在自己前面')
    for key in ('x', 'y', 'r', 'g', 'b', 'tolerance'):
        if type(rule[key]) is not int:
            raise ValueError(f'插隊規則 {key} 必須是整數')
    if not -100000 <= rule['x'] <= 100000 or not -100000 <= rule['y'] <= 100000:
        raise ValueError('插隊規則座標超出範圍')
    for key in ('r', 'g', 'b', 'tolerance'):
        if not 0 <= rule[key] <= 255:
            raise ValueError(f'插隊規則 {key} 範圍 0–255')
    if rule['sample_mode'] not in _SAMPLE_MODES:
        raise ValueError('插隊規則 sample_mode 無效')
    ratio = rule['match_ratio']
    if type(ratio) not in (int, float) or not 0 < ratio <= 1:
        raise ValueError('插隊規則 match_ratio 需介於 (0, 1]')
    if not isinstance(rule['label'], str) or len(rule['label']) > 40:
        raise ValueError('插隊規則 label 需為 40 字以內的文字')
    return rule


def validate(raw):
    if raw is None:
        return []
    if not isinstance(raw, list):
        raise ValueError('priority_boosts 必須是清單')
    if len(raw) > MAX_RULES:
        raise ValueError(f'插隊規則最多 {MAX_RULES} 條')
    return [validate_rule(r) for r in raw]


def rule_node(rule):
    """轉成 detector.sample_node 可用的節點格式。"""
    return {
        'enabled': True, 'mode': 'color', 'x': rule['x'], 'y': rule['y'],
        'r': rule['r'], 'g': rule['g'], 'b': rule['b'], 'tolerance': rule['tolerance'],
        'threshold': 0, 'sample_mode': rule['sample_mode'], 'match_ratio': rule['match_ratio'],
    }


def condition_key(index):
    return f'Boost_{index}'


def apply(priority, conditions, rules):
    """依已取樣的插隊色塊重新排列順位。

    回傳 (new_priority, new_conditions, applied)；不修改傳入的物件。
    applied 是實際插隊的 [(規則序號, 技能)]。
    """
    order = list(priority)
    conds = dict(conditions)
    applied = []
    # 後面的規則先處理，讓清單中越前面的規則最後排到越前面（規則順序 = 插隊優先順序）
    for index in reversed(range(len(rules))):
        rule = rules[index]
        if not rule['enabled'] or not conds.get(condition_key(index)):
            continue
        skill = rule['skill']
        if skill not in order:
            continue  # 不把 AoE 白名單外的技能加進來
        if rule['require_base'] and not conds.get(skill):
            continue
        order.remove(skill)
        target = rule['before']
        pos = order.index(target) if target and target in order else 0
        order.insert(pos, skill)
        conds[skill] = True
        applied.append((index, skill))
    applied.reverse()
    return order, conds, applied
