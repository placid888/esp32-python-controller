"""Canonical per-profile tree and detached legacy runtime view. No dispatch logic."""
import copy
import hashlib
import json
import aoe_mode
import party_healer
import dispel_guard
import priority_boost
from class_registry import CLASSES, MIGRATION_CLASS, MIGRATION_SPEC, definition, spec_definition
from skill_model import SKILL_PRIORITY, TACTICAL_SKILL_SLOTS, GATE_NAMES, NODE_NAMES, skill_command, normalize_skill_priority, validate_barbed_shot_settings
from mark_opener import MARK_DEFAULTS

COMBAT_KEYS = ('combat_mode',) + tuple(MARK_DEFAULTS)
SPEC_KEYS = ('skill_priority', 'barbed_shot_mode', 'barbed_shot_skill', 'aoe_mode', 'party_support', 'dispel_guard', 'priority_boosts')
CANONICAL = ('profile_version', 'selected_class', 'selected_spec', 'global', 'classes')


def gate_override(spec, name):
    """Absent override remains absent on disk. Only gate-node field patches allowed."""
    overrides = spec.get('node_overrides', {})
    if not isinstance(overrides, dict) or any(n not in GATE_NAMES for n in overrides):
        raise ValueError('node_overrides must contain gate node names only')
    allowed = {
        'enabled', 'x', 'y', 'threshold', 'min_delay', 'max_delay', 'mode', 'r', 'g', 'b',
        'tolerance', 'sample_mode', 'match_ratio', 'command', 'coordinate_mode',
    }
    for patch in overrides.values():
        if not isinstance(patch, dict) or any(k not in allowed for k in patch):
            raise ValueError('Invalid gate override fields')
        if 'command' in patch and patch['command'] is not None:
            raise ValueError('Gate override command must remain null')
    return overrides.get(name, {})


def resolve_gate_node(shared, spec, name, defaults=None):
    if defaults is None:
        from profile_store import default_nodes
        defaults = default_nodes()
    node = copy.deepcopy(defaults[name])
    node.update(copy.deepcopy(shared.get('nodes', {}).get(name, {})))
    node.update(copy.deepcopy(gate_override(spec, name)))
    from profile_store import validate_node
    validate_node(node)
    if node.get('command') is not None:
        raise ValueError('Gate command must remain null')
    return node


def fresh_spec(defaults):
    return {
        'nodes': {n: copy.deepcopy(defaults[n]) for n in SKILL_PRIORITY},
        'skill_priority': list(SKILL_PRIORITY),
        'barbed_shot_mode': 'custom',
        'barbed_shot_skill': 'Skill_3',
        'aoe_mode': aoe_mode.validate(None),
        'party_support': copy.deepcopy(party_healer.DEFAULT_PARTY_SUPPORT),
        'dispel_guard': dispel_guard.validate(None),
        'priority_boosts': [],
        'state_inputs': {},
        'decision_rules': [],
        'actions': [],
        'metadata': {},
    }


def fresh_class(reg, defaults):
    return {
        'shared': {'nodes': {n: copy.deepcopy(defaults[n]) for n in GATE_NAMES}, 'combat_mode': 'auto', **MARK_DEFAULTS},
        'specs': {s.id: fresh_spec(defaults) for s in reg.specs},
    }


def upgrade_flat(p, defaults):
    original = copy.deepcopy(p)
    classes = {reg.id: fresh_class(reg, defaults) for reg in CLASSES.values()}
    cls = classes[MIGRATION_CLASS]
    cls['shared']['nodes'] = {n: copy.deepcopy(p['nodes'][n]) for n in GATE_NAMES}
    for k in COMBAT_KEYS:
        cls['shared'][k] = copy.deepcopy(p[k])
    cls['specs'][MIGRATION_SPEC]['nodes'] = {n: copy.deepcopy(p['nodes'][n]) for n in SKILL_PRIORITY}
    for k in SPEC_KEYS:
        if k in p:
            cls['specs'][MIGRATION_SPEC][k] = copy.deepcopy(p[k])

    global_data = {k: v for k, v in original.items() if k not in ('nodes',) + COMBAT_KEYS + SPEC_KEYS}
    # 若舊版扁平設定帶有 party_healer，拆分為全域掃描設定與當前專精支援策略
    if 'party_healer' in global_data:
        scanner, support = party_healer.split_party_config(global_data.pop('party_healer'))
        global_data['party_scanner'] = scanner
        cls['specs'][MIGRATION_SPEC]['party_support'] = support

    p.update(
        profile_version=2,
        selected_class=MIGRATION_CLASS,
        selected_spec=MIGRATION_SPEC,
        classes=classes,
        **{'global': global_data},
    )


def _migrate_legacy_global_party_healer(p):
    """將舊版存在 global.party_healer 的設定平滑拆分為 global.party_scanner 與專精 party_support。"""
    global_cfg = p.setdefault('global', {})
    if 'party_healer' not in global_cfg:
        global_cfg['party_scanner'] = party_healer.validate_scanner(global_cfg.get('party_scanner'))
        return

    scanner, support = party_healer.split_party_config(global_cfg.pop('party_healer'))
    if 'party_scanner' not in global_cfg:
        global_cfg['party_scanner'] = scanner
    else:
        global_cfg['party_scanner'] = party_healer.validate_scanner(global_cfg['party_scanner'])

    # 若原本的補血設定對應牧師（holy/discipline），優先寫入對應牧師專精；否則寫入當前選中專精
    sel_cls = p.get('selected_class')
    sel_spec = p.get('selected_spec')
    target_spec_obj = None
    if support['strategy'] in ('holy', 'discipline') and 'priest' in p.get('classes', {}):
        priest_specs = p['classes']['priest'].get('specs', {})
        if support['strategy'] in priest_specs and 'party_support' not in priest_specs[support['strategy']]:
            target_spec_obj = priest_specs[support['strategy']]
    if target_spec_obj is None and sel_cls in p.get('classes', {}):
        sel_specs = p['classes'][sel_cls].get('specs', {})
        if sel_spec in sel_specs and 'party_support' not in sel_specs[sel_spec]:
            target_spec_obj = sel_specs[sel_spec]

    if target_spec_obj is not None:
        target_spec_obj['party_support'] = support


_SPEC_KEYS = ('nodes', 'skill_priority', 'barbed_shot_mode', 'barbed_shot_skill', 'aoe_mode', 'party_support',
              'dispel_guard', 'priority_boosts', 'state_inputs', 'decision_rules', 'actions', 'metadata')


def ensure_tree(p, defaults):
    p.setdefault('global', {})
    _migrate_legacy_global_party_healer(p)
    scanner_keys = p['global']['party_scanner']['target_keys']

    for reg in CLASSES.values():
        cls = p['classes'].get(reg.id)
        if cls is None:
            cls = p['classes'][reg.id] = fresh_class(reg, defaults)
        shared = cls.setdefault('shared', {})
        shared.setdefault('nodes', {})
        for name in GATE_NAMES:
            n = copy.deepcopy(defaults[name])
            n.update(shared['nodes'].get(name, {}))
            n['command'] = None
            shared['nodes'][name] = n
        shared.setdefault('combat_mode', 'auto')
        for k, v in MARK_DEFAULTS.items():
            shared.setdefault(k, v)
        specs = cls.setdefault('specs', {})
        for spec in reg.specs:
            saved = specs.get(spec.id)
            if saved is None:
                saved = specs[spec.id] = fresh_spec(defaults)
            saved.setdefault('nodes', {})
            for name in GATE_NAMES:
                resolve_gate_node(shared, saved, name, defaults)
            for name in SKILL_PRIORITY:
                n = copy.deepcopy(defaults[name])
                n.update(saved['nodes'].get(name, {}))
                n['command'] = skill_command(name)
                saved['nodes'][name] = n
            for name in TACTICAL_SKILL_SLOTS:
                if isinstance(saved['nodes'].get(name), dict):
                    n = copy.deepcopy(saved['nodes'][name])
                    n['command'] = skill_command(name)
                    saved['nodes'][name] = n
            # 只在真的缺欄位時才建立預設值，避免每個專精都完整複製一次預設樹（原本每次讀檔要 2～3 秒）
            if any(k not in saved for k in _SPEC_KEYS):
                for k, v in fresh_spec(defaults).items():
                    saved.setdefault(k, copy.deepcopy(v))
            # 驗證並補齊專精層級的 AoE 與小隊支援設定，確保各職業專精獨立保存且相容舊設定
            saved['aoe_mode'] = aoe_mode.validate(saved.get('aoe_mode'))
            saved['party_support'] = party_healer.validate_support(saved.get('party_support'), target_keys=scanner_keys)
            saved['priority_boosts'] = priority_boost.validate(saved.get('priority_boosts'))
    p['profile_version'] = 2
    definition(p['selected_class'])
    spec_definition(p['selected_class'], p['selected_spec'])


def materialize(p):
    base = {k: copy.deepcopy(p[k]) for k in CANONICAL}
    cls = base['classes'][base['selected_class']]
    shared = cls['shared']
    spec = cls['specs'][base['selected_spec']]
    view = {k: copy.deepcopy(v) for k, v in base['global'].items() if k not in CANONICAL}
    view.update({k: copy.deepcopy(shared[k]) for k in COMBAT_KEYS})
    if base['selected_class'] != 'hunter':
        view['hunter_mark_mode'] = 'off'
    view['skill_priority'] = normalize_skill_priority(spec.get('skill_priority'))
    view.update(validate_barbed_shot_settings(spec.get('barbed_shot_mode', 'custom'), spec.get('barbed_shot_skill', 'Skill_3')))
    view['aoe_mode'] = aoe_mode.validate(spec.get('aoe_mode'))
    view['dispel_guard'] = dispel_guard.validate(spec.get('dispel_guard'))
    view['priority_boosts'] = priority_boost.validate(spec.get('priority_boosts'))

    # 組合全域小隊掃描器與當前專精支援策略，維持既有 party_healer 執行期介面
    scanner_cfg = party_healer.validate_scanner(base['global'].get('party_scanner'))
    support_cfg = party_healer.validate_support(spec.get('party_support'), target_keys=scanner_cfg['target_keys'])
    view['party_scanner'] = scanner_cfg
    view['party_support'] = support_cfg
    view['party_healer'] = party_healer.merge_scanner_and_support(scanner_cfg, support_cfg)

    view['nodes'] = {n: resolve_gate_node(shared, spec, n) if n in GATE_NAMES else copy.deepcopy(spec['nodes'][n]) for n in NODE_NAMES}
    for name in TACTICAL_SKILL_SLOTS:
        if isinstance(spec['nodes'].get(name), dict):
            n = copy.deepcopy(spec['nodes'][name])
            n['command'] = skill_command(name)
            view['nodes'][name] = n
    p.clear()
    p.update(base)
    p.update(view)
    p['_runtime_view_hash'] = view_hash(view)


def apply_changes(p, changes):
    cls = p['classes'][p['selected_class']]
    spec = cls['specs'][p['selected_spec']]
    for key, value in changes.items():
        if key == 'nodes':
            for name, node in value.items():
                if name in GATE_NAMES:
                    # GUI sends complete materialized nodes. Never copy inherited
                    # fields back into a sparse override or leak overrides to shared.
                    if name in spec.get('node_overrides', {}):
                        before = resolve_gate_node(cls['shared'], spec, name)
                        delta = {k: copy.deepcopy(v) for k, v in node.items() if k not in before or v != before[k]}
                        patch = spec['node_overrides'][name]
                        patch.update(delta)
                        resolve_gate_node(cls['shared'], spec, name)  # validate merged result
                    else:
                        cls['shared']['nodes'][name] = copy.deepcopy(node)
                elif name in SKILL_PRIORITY or name in TACTICAL_SKILL_SLOTS:
                    n = copy.deepcopy(node)
                    n['command'] = skill_command(name)
                    spec['nodes'][name] = n
                else:
                    raise ValueError('Unknown node')
        elif key in COMBAT_KEYS:
            cls['shared'][key] = copy.deepcopy(value)
        elif key == 'skill_priority':
            spec['skill_priority'] = normalize_skill_priority(value)
        elif key in ('barbed_shot_mode', 'barbed_shot_skill'):
            merged = {
                'barbed_shot_mode': spec.get('barbed_shot_mode', 'custom'),
                'barbed_shot_skill': spec.get('barbed_shot_skill', 'Skill_3'),
                key: value,
            }
            spec.update(validate_barbed_shot_settings(merged['barbed_shot_mode'], merged['barbed_shot_skill']))
        elif key == 'aoe_mode':
            spec['aoe_mode'] = aoe_mode.validate(value)
        elif key == 'dispel_guard':
            spec['dispel_guard'] = dispel_guard.validate(value)
        elif key == 'priority_boosts':
            spec['priority_boosts'] = priority_boost.validate(value)
        elif key == 'party_scanner':
            scanner_cfg = party_healer.validate_scanner(value)
            # 更新全域掃描設定時同步檢查當前專精的按鍵衝突
            party_healer.validate_support(spec.get('party_support'), target_keys=scanner_cfg['target_keys'])
            p['global']['party_scanner'] = scanner_cfg
        elif key == 'party_support':
            scanner_cfg = party_healer.validate_scanner(p['global'].get('party_scanner'))
            spec['party_support'] = party_healer.validate_support(value, target_keys=scanner_cfg['target_keys'])
        elif key == 'party_healer':
            # 相容舊式整合儲存路徑：自動拆分回全域 scanner 與專精 support
            scanner_cfg, support_cfg = party_healer.split_party_config(value)
            p['global']['party_scanner'] = scanner_cfg
            spec['party_support'] = support_cfg
        elif key in CANONICAL:
            raise ValueError('Use select_character / explicit tree APIs')
        else:
            p['global'][key] = copy.deepcopy(value)
    materialize(p)


def disk_profile(p):
    return {k: copy.deepcopy(p[k]) for k in CANONICAL}


def view_hash(view):
    return hashlib.sha256(json.dumps(view, sort_keys=True, ensure_ascii=False).encode('utf-8')).hexdigest()


def commit_view_edits(p):
    baseline = p.get('_runtime_view_hash')
    if baseline is None:
        return
    flat = {k: v for k, v in p.items() if k not in CANONICAL and k != '_runtime_view_hash'}
    if view_hash(flat) == baseline:
        return
    projection = copy.deepcopy(p)
    materialize(projection)
    if projection['_runtime_view_hash'] != baseline:
        raise ValueError('Both canonical and compatibility view changed; use update_active')
    apply_changes(p, flat)
