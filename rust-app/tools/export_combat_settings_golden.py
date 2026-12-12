"""匯出戰鬥設定編輯（profile_ui.py）用到的 Python 解析／驗證結果：data/combat_settings_golden.json。

涵蓋技能順序與 AoE 白名單正規化、換目標鍵與 AoE 熱鍵驗證、隊友鍵解析、鋒銳射擊預設、AoE 設定驗證。
用法：python rust-app/tools/export_combat_settings_golden.py
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PY = ROOT / 'python'
sys.path.insert(0, str(PY))

import aoe_mode  # noqa: E402
import priority_boost  # noqa: E402
from profile_ui import ProfileMixin  # noqa: E402
from skill_model import BARBED_SHOT_PRESETS, format_skill_priority, normalize_skill_priority  # noqa: E402


def run(fn, *args):
    try:
        return {'ok': fn(*args)}
    except Exception as exc:  # noqa: BLE001
        return {'err': str(exc)}


def main():
    prio = ['', '1,3,2', '1 > 3 > 2', '132', '0987654321', '1,1', '1,a', 'Skill_5,2', '3、4;5', ' 7 ']
    aoe = ['', '5,1,2,4', '5124', 's1,S2,3', 'Skill_S3,Skill_1', '1,1', 'x', 's11', '0']
    tab = ['f11', 'F11', 'tab', 'TAB', 'ctrl+f5', 'shift+ctrl+x', 'Alt+Shift+1', 'ctrl+ctrl+1', '', ' ', 'ab', 'f25',
           '+', 'ctrl+', 'a b', 'ctl+q', ']', 'enter', 'space']
    hotkeys = ['F7', 'f7', 'ctrl+q', 'Shift+Alt+Ctrl+F1', 'F8', 'ctrl+F8', 'q', '`', 'ctrl', 'ctrl+ctrl+q', '', 'f25',
               'win+q', 'ctrl++']
    healer = [('f1,f2,f3,f4,f5', 5), ("[];',", 5), ('8907', 4), ('shift+1,9,0,7', 4), ('1,2,3', 5), ('8,9,0', 4),
              (' 1 , 2 ,3,4,5 ', 5)]
    aoe_cfgs = [
        {},
        {'enabled': True, 'hotkey': 'f7', 'tab_key': 'TAB', 'skill_priority': '5,1'},
        {'tab_delay_ms': 49}, {'tab_retry_ms': 5001}, {'tab_max_attempts': 0}, {'ooc_exit_delay_ms': 199},
        {'auto_min_enemies': 11}, {'auto_enter_ms': 10001}, {'auto_exit_ms': 100}, {'hotkey': 'F12'},
        {'tab_key': ''}, {'skill_priority': '1,1'},
    ]
    out = {
        'skill_priority': [[t, run(lambda v: format_skill_priority(normalize_skill_priority(v)), t)] for t in prio],
        'aoe_priority': [[t, run(aoe_mode.format_aoe_skill_priority, t)] for t in aoe],
        'tab_key': [[t, run(aoe_mode.validate_target_key, t)] for t in tab],
        'hotkey': [[t, run(lambda v: aoe_mode.parse_hotkey(v)[0], t)] for t in hotkeys],
        'healer_keys': [[raw, n, run(ProfileMixin._parse_healer_keys, raw, n, 'x')] for raw, n in healer],
        'aoe_validate': [[c, run(lambda v: {k: v2 for k, v2 in aoe_mode.validate(v).items()}, c)] for c in aoe_cfgs],
        'barbed_presets': BARBED_SHOT_PRESETS,
        'barbed_boost': priority_boost.validate_rule({**BARBED_SHOT_PRESETS['dual_priority']['boost'], 'skill': 'Skill_3'}),
    }
    p = Path(__file__).resolve().parents[1] / 'data' / 'combat_settings_golden.json'
    p.write_text(json.dumps(out, ensure_ascii=False, indent=1), encoding='utf-8')
    print('ok', {k: len(v) for k, v in out.items() if isinstance(v, list)})


if __name__ == '__main__':
    main()
