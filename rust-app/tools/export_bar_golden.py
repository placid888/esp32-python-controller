"""產生視覺化 20 格技能條（action_bar_designer_ui.py）的 Python 對照答案：data/bar_golden.json。

巨集庫固定用專案內的 ESP32AssistBlocks_MacrosData.lua（與 class_logic_golden.json 相同），自訂技能書視為空。
用法：python rust-app/tools/export_bar_golden.py
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PY = ROOT / 'python'
sys.path.insert(0, str(PY))

import action_bar_designer_ui as D  # noqa: E402
import class_logic_presets as P  # noqa: E402
import class_registry  # noqa: E402
import eab_macros_parser as mp  # noqa: E402
import wow_spellbook as SB  # noqa: E402

SAMPLE_CACHE = 'VER 3 0000000000000001 "爆發" "INV_MISC_QUESTIONMARK"\n#showtooltip\n/cast 狂野怒火\n/use 13\nEND\n' \
               'VER 3 0000000000000002 "空的" ""\nEND\n' \
               'VER 3 0000000000000003 "打斷" "Ability_Kick"\n  /cast [@focus] 反制射擊  \nEND\n'


def main():
    lua = ROOT / 'wow-addon' / 'ESP32AssistBlocks' / 'ESP32AssistBlocks_MacrosData.lua'
    library = mp.parse_builtin_macros_lua(lua.read_text(encoding='utf-8', errors='replace'))
    P._builtin_macro_library = lambda: library
    SB.load_custom_spellbook = lambda path=None: {}
    cases = []
    for c in class_registry.CLASSES.values():
        for s in c.specs:
            for lv in (5, 30, 90):
                for name, knobs in (('default', None), ('plain', {'use_eab_macros': False, 'include_utility_bar': False})):
                    slots, rules = D.build_default_bar_state(c.id, s.id, lv, knobs)
                    cases.append({'class_id': c.id, 'spec_id': s.id, 'level': lv, 'variant': name,
                                  'slots': {str(k): v for k, v in slots.items()},
                                  'rules': {str(k): v for k, v in rules.items()}})
    out = Path(__file__).resolve().parents[1] / 'data' / 'bar_golden.json'
    out.write_text(json.dumps({'cases': cases, 'cache_sample': SAMPLE_CACHE,
                               'cache_parsed': mp.parse_wow_macros_cache(SAMPLE_CACHE, '角色:測試')},
                              ensure_ascii=False), encoding='utf-8')
    print('ok', len(cases), out.stat().st_size)


if __name__ == '__main__':
    main()
