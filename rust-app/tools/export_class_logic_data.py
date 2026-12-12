"""把 Python 職業循環資料匯出成 Rust 內嵌的 JSON（rust-app/data/class_logic_data.json），
並產生 Rust 單元測試用的對照答案（rust-app/data/class_logic_golden.json）。

用法（在 repo 根目錄）：python rust-app/tools/export_class_logic_data.py
Python 端資料（class_logic_presets.py、wow_spellbook.py、data/*_talents.json）更新後重新執行即可。
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PY = ROOT / 'python'
OUT = ROOT / 'rust-app' / 'data'
sys.path.insert(0, str(PY))

import class_logic_presets as P  # noqa: E402
import class_registry  # noqa: E402
import eab_macros_parser as mp  # noqa: E402
import wow_spellbook as SB  # noqa: E402


def knob(k):
    return {
        'key': k.key, 'label': k.label, 'kind': k.kind, 'default': k.default,
        'min_val': k.min_val, 'max_val': k.max_val, 'unit': k.unit, 'hint': k.hint,
        'choices': [list(c) for c in k.choices],
    }


def spec_logic(d):
    return {
        'summary': d.summary,
        'knobs': [knob(k) for k in d.knobs],
        'slot_templates': [[k, v] for k, v in d.slot_templates.items()],
        'utility_keys': list(d.utility_keys),
        'show_hunter_barbed': d.show_hunter_barbed,
        'show_hunter_mark': d.show_hunter_mark,
        'default_combat_mode': d.default_combat_mode,
        'heal_keys': list(d.heal_keys),
    }


def entry(e):
    return {'unlock_level': e.unlock_level, 'key': e.key, 'name': e.name, 'role': e.role, 'priority': e.priority}


def talents(cid):
    data = P._talent_data(cid)
    specs = {}
    for sid, spec in (data.get('specs') or {}).items():
        specs[sid] = {'hotkeys': [
            {k: hk.get(k) for k in ('key', 'skill', 'spell_id', 'unlock_level', 'category', 'required_block')}
            for hk in spec.get('hotkeys', [])
        ]}
    return {'spec_ids': data.get('spec_ids') or {}, 'draft': data.get('draft') or {}, 'specs': specs}


def build_data():
    ref = json.loads((PY / 'data' / 'spell_reference_12_1.json').read_text(encoding='utf-8'))
    return {
        'class_icons': P.CLASS_ICONS,
        'classes': [{
            'id': c.id, 'name': c.name, 'default_spec': c.default_spec, 'classic_available': c.classic_available,
            'specs': [{'id': s.id, 'name': s.name, 'role': s.role, 'default_party_strategy': s.default_party_strategy,
                       'party_support_hint': s.party_support_hint, 'preset_group': s.preset_group} for s in c.specs],
        } for c in class_registry.CLASSES.values()],
        'spec_logic': {f'{c}.{s}': spec_logic(d) for (c, s), d in P.SPEC_LOGIC.items()},
        'rogue_starter_logic': spec_logic(P.ROGUE_STARTER_LOGIC),
        'rogue_starter_slots': [dict(x) for x in P.ROGUE_STARTER_SLOTS],
        'tactical_target_mode_labels': P.TACTICAL_TARGET_MODE_LABELS,
        'warlock_multi_cc_choices': [list(c) for c in P.WARLOCK_MULTI_CC_CHOICES],
        'warlock_seduce_macros': {k: list(v) for k, v in P._WARLOCK_SEDUCE_MACROS.items()},
        'tactical_row2_presets': {k: list(v) for k, v in P.TACTICAL_ROW2_PRESETS.items()},
        'rotation_ext_presets': {f'{c}.{s}': list(v) for (c, s), v in P.ROTATION_EXT_PRESETS.items()},
        'aoe_only_spells': {f'{c}.{s}': list(v) for (c, s), v in P.AOE_ONLY_SPELLS.items()},
        'dispel_spells': sorted(P.DISPEL_SPELLS),
        'game_versions': SB.GAME_VERSIONS,
        'spellbook': {v: {c: {s: [entry(e) for e in lst] for s, lst in specs.items()}
                          for c, specs in classes.items()} for v, classes in SB.SPELLBOOK.items()},
        'aoe_priority_presets': {v: {c: {s: list(t) for s, t in specs.items()} for c, specs in classes.items()}
                                 for v, classes in SB.AOE_PRIORITY_PRESETS.items()},
        'spec_rotation_guides': {f'{c}.{s}': g for (c, s), g in SB.SPEC_ROTATION_GUIDES.items()},
        'healer_key_guides': {f'{c}.{s}': [list(t) for t in g] for (c, s), g in SB.HEALER_KEY_GUIDES.items()},
        'talents': {cid: talents(cid) for cid in class_registry.CLASSES},
        'spell_info': P.spell_info_table(),
        'spell_reference_ids': {c: (v.get('ids') or {}) for c, v in (ref.get('classes') or {}).items()},
        'spell_cooldowns': json.loads((PY / 'data' / 'spell_cooldowns_12_1.json').read_text(encoding='utf-8'))['spells'],
    }


def build_golden():
    lua = ROOT / 'wow-addon' / 'ESP32AssistBlocks' / 'ESP32AssistBlocks_MacrosData.lua'
    library = mp.parse_builtin_macros_lua(lua.read_text(encoding='utf-8', errors='replace'))
    # 固定巨集庫與「沒有自訂技能書」，讓 Rust 測試可重現
    P._builtin_macro_library = lambda: library
    SB.load_custom_spellbook = lambda path=None: {}
    cases = []
    for c in class_registry.CLASSES.values():
        for s in c.specs:
            for lv in (5, 30, 90):
                defaults = P.default_knob_values(c.id, s.id, lv)
                variants = [('default', defaults)]
                alt = {}
                for k in P.get_spec_logic(c.id, s.id, lv).knobs:
                    if k.kind == 'bool':
                        alt[k.key] = not k.default
                    elif k.kind == 'choice':
                        alt[k.key] = k.choices[-1][0]
                    else:
                        alt[k.key] = k.max_val + 3
                variants.append(('alt', alt))
                for tag, knobs in variants:
                    vk = P.validate_knob_values(c.id, s.id, knobs, lv)
                    plan = P.zone_plan(c.id, s.id, lv, 'retail', vk)
                    cases.append({
                        'class_id': c.id, 'spec_id': s.id, 'level': lv, 'variant': tag,
                        'raw_knobs': knobs,
                        'knobs': vk,
                        'knob_keys': [k.key for k in P.get_spec_logic(c.id, s.id, lv).knobs],
                        'knob_labels': [k.label for k in P.get_spec_logic(c.id, s.id, lv).knobs],
                        'zone_plan': plan,
                        'rules': {str(k): v for k, v in P.build_slot_rules(c.id, s.id, lv, knobs).items()},
                        'aoe_priority': P.aoe_zone_priority(c.id, s.id, lv, 'retail', vk),
                        'summary': P.summary_text(c.id, s.id, lv),
                        'attached': P.attach_library_macros(c.id, plan, library),
                    })
    import skill_calc as sc
    calc = []
    for c in class_registry.CLASSES.values():
        for s in c.specs:
            for lv in (30, 90):
                for scen in ('stationary', 'mobile', 'quick', 'elite'):
                    for stand in (2.0, 0.8):
                        if scen != 'mobile' and stand != 2.0:
                            continue
                        r = sc.recommend(c.id, s.id, scen, lv, 'retail', stand)
                        calc.append({'class_id': c.id, 'spec_id': s.id, 'level': lv, 'scenario': scen, 'stand_s': stand,
                                     'order': r['order'], 'changes': r['changes'], 'factors': r['factors'],
                                     'table': sc.value_table(r)})
    return {'library': library, 'cases': cases, 'calc': calc}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    data = build_data()
    (OUT / 'class_logic_data.json').write_text(json.dumps(data, ensure_ascii=False, separators=(',', ':')),
                                               encoding='utf-8', newline='\n')
    golden = build_golden()
    (OUT / 'class_logic_golden.json').write_text(json.dumps(golden, ensure_ascii=False, separators=(',', ':')),
                                                 encoding='utf-8', newline='\n')
    print('ok', len(golden['cases']), 'cases')


if __name__ == '__main__':
    main()
