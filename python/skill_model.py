"""Single source of truth for visual-skill priority, presets, and fixed HID keys."""
import re

SKILL_PRIORITY = tuple('Skill_' + key for key in '1234567890')
SKILL_KEYS = {name: name.removeprefix('Skill_') for name in SKILL_PRIORITY}
# 第二排戰術格（S1~S9, S0，共 10 格，對應魔獸 DominosActionButton13~22 / Shift+1~Shift+0，預設關閉）
TACTICAL_SKILL_SLOTS = tuple(f'Skill_S{k}' for k in '1234567890')
TACTICAL_SKILL_KEYS = {f'Skill_S{k}': f'shift+{k}' for k in '1234567890'}
ALL_SKILL_SLOTS = SKILL_PRIORITY + TACTICAL_SKILL_SLOTS
ALL_SKILL_KEYS = {**SKILL_KEYS, **TACTICAL_SKILL_KEYS}
# 統一快捷列分區的 AoE 區（第二排 S1~S3）：只在群怪模式由 AoE 白名單帶出來，單體時不自動按
AOE_ZONE_SLOTS = ('Skill_S1', 'Skill_S2', 'Skill_S3')
GATE_NAMES = ('Node_Target', 'Node_Combat', 'Node_Mark')

# 技能綠燈亮起後到送鍵的隨機反應延遲（毫秒）。
# 舊預設 180–280ms 在模擬中比遊戲允許的少放 10–20% 技能；
# 現在有送出後 400ms 防連發鎖定（decision.py），可以安全縮短。
SKILL_REACTION_DELAY_MS = (25, 60)
OLD_SKILL_REACTION_DELAY_MS = (180, 280)
NODE_NAMES = ('Node_Target',) + SKILL_PRIORITY + ('Node_Combat', 'Node_Mark')

BARBED_SHOT_PRESETS = {
    'full_2_charges': {
        'label': '滿 2 層才放（防溢層，看青色方塊）',
        'patch': {'x': 164, 'y': 166, 'mode': 'color', 'r': 0, 'g': 255, 'b': 255, 'tolerance': 25, 'sample_mode': '3x3'},
    },
    'one_charge_yellow': {
        'label': '1 層時放（看黃色方塊）',
        'patch': {'x': 108, 'y': 166, 'mode': 'color', 'r': 255, 'g': 255, 'b': 0, 'tolerance': 25, 'sample_mode': '3x3'},
    },
    'any_charge_icon': {
        'label': '有充能就放（看快捷欄 3 號綠燈）',
        'patch': {'x': 80, 'y': 194, 'mode': 'color', 'threshold': 175, 'r': 0, 'g': 255, 'b': 0, 'tolerance': 25, 'sample_mode': '3x3'},
    },
    'dual_priority': {
        'label': '雙優先：滿 2 層插隊到最前，1 層照原順位',
        # 技能本身：看快捷欄 3 號綠燈（有充能且可施放）→ 照原本順位出手
        'patch': {'x': 80, 'y': 194, 'mode': 'color', 'threshold': 175, 'r': 0, 'g': 255, 'b': 0, 'tolerance': 25, 'sample_mode': '3x3'},
        # 插隊：WeakAuras 青色「滿 2 層」方塊亮起時排到最前面（並且綠燈也要亮）
        'boost': {'x': 164, 'y': 166, 'r': 0, 'g': 255, 'b': 255, 'tolerance': 25, 'sample_mode': '3x3',
                  'match_ratio': 0.6, 'require_base': True, 'before': '', 'label': '鋒銳射擊滿 2 層'},
    },
    'custom': {
        'label': '自訂（保留表格手動數值）',
        'patch': None,
    },
}


def skill_command(name):
    return {'action': 'tap', 'key': ALL_SKILL_KEYS[name]}


def normalize_skill_priority(value):
    """Normalize a list/tuple or string (e.g. '1,3,2' or '1 > 3 > 2') into all 10 Skill_* names."""
    if value is None:
        return list(SKILL_PRIORITY)
    if isinstance(value, str):
        text = value.strip()
        if not text:
            return list(SKILL_PRIORITY)
        tokens = [t for t in re.split(r'[\s,>、;]+', text) if t]
        # Also allow compact digits like '132'
        if len(tokens) == 1 and len(tokens[0]) > 1 and all(ch in '1234567890' for ch in tokens[0]):
            tokens = list(tokens[0])
    elif isinstance(value, (list, tuple)):
        tokens = list(value)
    else:
        raise ValueError('技能優先順序格式錯誤，請輸入例如 1,3,2')

    ordered = []
    seen = set()
    for item in tokens:
        if not isinstance(item, str):
            raise ValueError('技能優先順序項目必須是字串或數字鍵')
        token = item.strip()
        if token in SKILL_KEYS:
            name = token
        elif len(token) == 1 and token in '1234567890':
            name = 'Skill_' + token
        else:
            raise ValueError(f'無效的技能順位項目：{token}（僅允許 1-0 或 Skill_1..Skill_0）')
        if name in seen:
            raise ValueError(f'技能優先順序重複：{SKILL_KEYS[name]}')
        seen.add(name)
        ordered.append(name)

    for name in SKILL_PRIORITY:
        if name not in seen:
            ordered.append(name)
    return ordered


def format_skill_priority(priority):
    """Format canonical Skill_* priority list as compact comma-separated keys, e.g. '1,3,2,4,5,6,7,8,9,0'."""
    return ','.join(SKILL_KEYS[name] for name in normalize_skill_priority(priority))


def validate_barbed_shot_settings(mode='custom', skill='Skill_3'):
    if mode not in BARBED_SHOT_PRESETS:
        raise ValueError(f'未知的鋒銳射擊模式：{mode}')
    if skill not in SKILL_KEYS:
        raise ValueError(f'未知的鋒銳射擊對應節點：{skill}')
    return {'barbed_shot_mode': mode, 'barbed_shot_skill': skill}
