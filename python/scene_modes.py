"""一鍵場景模式切換模組（練等單刷 / 5人副本 / 打木樁測試 / 自動釣魚）。

職責單一：集中定義 4 種遊玩場景的開戰方式、保命／斷法反射層、AoE 與脫戰寬容時間，
並安全寫入 config.json 與即時同步執行期狀態，不動座標、技能順序與專精循環參數。
"""

from __future__ import annotations

import copy
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import aoe_mode
import profile_store as store
import reflex_guard
import skill_calc
from skill_model import SKILL_PRIORITY, format_skill_priority, normalize_skill_priority


@dataclass(frozen=True)
class SceneModePreset:
    """單一場景模式的純資料定義。"""
    id: str
    label: str
    short_label: str
    description: str
    # None 代表依目前職業決定（盜賊手動第一下，其餘自動開戰）
    combat_mode: str | None = None
    lowhp_enabled: bool | None = None
    interrupt_enabled: bool | None = None
    aoe_enabled: bool | None = None
    ooc_exit_delay_ms: int | None = None
    switch_to_fishing_tab: bool = False


SCENE_MODES: tuple[SceneModePreset, ...] = (
    SceneModePreset(
        id='solo',
        label='🗺️ 練等單刷',
        short_label='練等單刷',
        description='開啟低血量保命與自動斷法、單體模式、脫戰延遲 8 秒（盜賊維持手動第一下保護潛行）',
        combat_mode=None,
        lowhp_enabled=True,
        interrupt_enabled=True,
        aoe_enabled=False,
        ooc_exit_delay_ms=8000,
    ),
    SceneModePreset(
        id='dungeon',
        label='🏰 5人副本',
        short_label='5人副本',
        description='強制「手動第一下」防誤開怪 ADD、開啟低血量保命與自動斷法、脫戰延遲 10 秒',
        combat_mode='manual_first_hit',
        lowhp_enabled=True,
        interrupt_enabled=True,
        aoe_enabled=None,
        ooc_exit_delay_ms=10000,
    ),
    SceneModePreset(
        id='dummy',
        label='🎯 打木樁測試',
        short_label='打木樁',
        description='自動開戰、關閉保命與斷法、鎖定單體模式，專心測試純輸出循環節奏',
        combat_mode='auto',
        lowhp_enabled=False,
        interrupt_enabled=False,
        aoe_enabled=False,
        ooc_exit_delay_ms=8000,
    ),
    SceneModePreset(
        id='fishing',
        label='🎣 自動釣魚',
        short_label='自動釣魚',
        description='安全停止戰鬥監控並切換至自動釣魚分頁，避免誤按戰鬥鍵',
        switch_to_fishing_tab=True,
    ),
)

SCENE_MAP: dict[str, SceneModePreset] = {m.id: m for m in SCENE_MODES}


def get_scene(scene_id: str) -> SceneModePreset:
    """依 ID 取得場景設定；若傳入無效 ID 則拋出 ValueError。"""
    key = str(scene_id or '').strip().lower()
    if key not in SCENE_MAP:
        raise ValueError(f'不支援的場景模式：{scene_id}')
    return SCENE_MAP[key]


def resolve_combat_mode(scene: SceneModePreset, class_id: str) -> str:
    """依場景與職業決定開戰模式（練等單刷時盜賊預設手動第一下保護潛行）。"""
    if scene.combat_mode:
        return scene.combat_mode
    return 'manual_first_hit' if str(class_id) == 'rogue' else 'auto'


# ===== 一鍵快速技能邏輯預設（練功 / 打王 / 戰場機動，支援滑鼠點迷你控制列與 Ctrl+Alt+1/2/3 熱切換） =====
@dataclass(frozen=True)
class CombatLogicPreset:
    """整合技能計算優先順序與戰鬥保護的快速切換預設。"""
    id: str
    short_label: str
    label: str
    calc_scenario: str
    stand_s: float
    combat_mode: str | None
    ooc_exit_delay_ms: int
    hotkey_label: str
    description: str


LOGIC_PRESETS: tuple[CombatLogicPreset, ...] = (
    CombatLogicPreset(
        id='quick',
        short_label='練功',
        label='🗡️ 練功升級',
        calc_scenario='quick',
        stand_s=2.0,
        combat_mode=None,
        ooc_exit_delay_ms=8000,
        hotkey_label='Ctrl+Alt+1',
        description='瞬發直傷優先、慢熱 DoT 往後排，開啟保命與斷法（盜賊保持手動起手護潛行）',
    ),
    CombatLogicPreset(
        id='boss',
        short_label='打王',
        label='🏰 副本打王',
        calc_scenario='stationary',
        stand_s=3.0,
        combat_mode='manual_first_hit',
        ooc_exit_delay_ms=10000,
        hotkey_label='Ctrl+Alt+2',
        description='完整爆發與持續傷害順序、強制手動第一下防 ADD、脫戰延遲 10 秒',
    ),
    CombatLogicPreset(
        id='mobile',
        short_label='戰場',
        label='⚡ 戰場機動',
        calc_scenario='mobile',
        stand_s=1.5,
        combat_mode=None,
        ooc_exit_delay_ms=8000,
        hotkey_label='Ctrl+Alt+3',
        description='高機動順序（站著才讀條、長讀條排後、瞬發搶按優先），僅調整自身順位',
    ),
)

LOGIC_MAP: dict[str, CombatLogicPreset] = {p.id: p for p in LOGIC_PRESETS}


def get_logic_preset(preset_id: str) -> CombatLogicPreset:
    key = str(preset_id or '').strip().lower()
    if key not in LOGIC_MAP:
        raise ValueError(f'不支援的技能邏輯預設：{preset_id}')
    return LOGIC_MAP[key]


def compute_logic_patch(
    profile: dict[str, Any],
    preset_id: str,
    level: int = 90,
    version: str = 'retail',
) -> dict[str, Any]:
    """純函式：依目前職業／專精／等級計算快速邏輯切換後的設定補丁。"""
    preset = get_logic_preset(preset_id)
    cid = str(profile.get('selected_class', 'rogue'))
    sid = str(profile.get('selected_spec', 'outlaw'))
    lv = max(1, min(90, int(level or 1)))
    cur_prio = normalize_skill_priority(profile.get('skill_priority') or SKILL_PRIORITY)

    new_prio = list(cur_prio)
    if lv >= 10 and skill_calc.spec_supported(cid, sid):
        try:
            rec = skill_calc.recommend(
                cid,
                sid,
                preset.calc_scenario,
                level=lv,
                version=version,
                stand_s=preset.stand_s,
                current=cur_prio,
            )
            new_prio = normalize_skill_priority(skill_calc.priority_list(rec['order']))
        except Exception:
            new_prio = list(cur_prio)

    combat_mode = preset.combat_mode or ('manual_first_hit' if cid == 'rogue' else 'auto')
    rg = reflex_guard.validate(profile.get('reflex_guard'))
    rg['lowhp_enabled'] = True
    rg['interrupt_enabled'] = True

    aoe_cfg = aoe_mode.validate(profile.get('aoe_mode'))
    aoe_cfg['ooc_exit_delay_ms'] = preset.ooc_exit_delay_ms

    return {
        'active_logic_preset': preset.id,
        'skill_priority': new_prio,
        'combat_mode': combat_mode,
        'reflex_guard': rg,
        'aoe_mode': aoe_cfg,
    }


def apply_combat_logic_preset(app, preset_id: str) -> tuple[CombatLogicPreset, dict[str, Any]]:
    """一鍵熱切換技能邏輯（練功 / 打王 / 戰場），監控執行中也能 0.1 秒即時生效。"""
    preset = get_logic_preset(preset_id)
    config_path = Path(app.app_config_path)
    active = store.active(config_path)
    lv = int(getattr(app, 'character_level', 10) or 10)
    ver = getattr(app, 'game_version', 'retail')
    patch = compute_logic_patch(active, preset.id, level=lv, version=ver)

    store.update_active(config_path, patch)
    app.active_logic_preset = preset.id
    app.runtime_skill_priority = list(patch['skill_priority'])
    app.runtime_combat_mode = patch['combat_mode']
    if hasattr(app, 'runtime_reflex_guard'):
        app.runtime_reflex_guard = copy.deepcopy(patch['reflex_guard'])
    if hasattr(app, 'runtime_aoe_mode') and isinstance(app.runtime_aoe_mode, dict):
        app.runtime_aoe_mode['ooc_exit_delay_ms'] = patch['aoe_mode']['ooc_exit_delay_ms']

    # 若正在監控中，直接熱更新執行中的 DetectorWorker，免停機、免重開
    det = getattr(app, 'detector', None)
    if det is not None and getattr(app, 'is_running', False):
        det.skill_priority = tuple(patch['skill_priority'])
        det.combat_mode = patch['combat_mode']
        if isinstance(getattr(det, 'reflex_guard', None), dict):
            det.reflex_guard['lowhp_enabled'] = True
            det.reflex_guard['interrupt_enabled'] = True

    if hasattr(app, 'skill_priority_var'):
        try:
            app.skill_priority_var.set(format_skill_priority(patch['skill_priority']))
        except Exception:
            pass
    if hasattr(app, 'combat_mode_var'):
        try:
            app.combat_mode_var.set({'auto': '自動開戰', 'manual_first_hit': '手動第一下'}.get(patch['combat_mode'], '手動第一下'))
        except Exception:
            pass
    if hasattr(app, 'log_msg'):
        prio_short = format_skill_priority(patch['skill_priority'])
        app.log_msg(f"⚡ 已熱切換邏輯：【{preset.label}】（{preset.hotkey_label}）順位={prio_short} — {preset.description}")
    return preset, patch


def apply_scene_to_profile_dict(profile: dict[str, Any], scene_id: str) -> dict[str, Any]:
    """純函式：將指定場景套用到 profile 副本並回傳新字典（方便單元測試）。"""
    scene = get_scene(scene_id)
    out = copy.deepcopy(profile)
    out['active_scene_mode'] = scene.id
    if scene.switch_to_fishing_tab:
        return out

    cid = str(out.get('selected_class', 'rogue'))
    out['combat_mode'] = resolve_combat_mode(scene, cid)

    rg = reflex_guard.validate(out.get('reflex_guard'))
    if scene.lowhp_enabled is not None:
        rg['lowhp_enabled'] = scene.lowhp_enabled
    if scene.interrupt_enabled is not None:
        rg['interrupt_enabled'] = scene.interrupt_enabled
    out['reflex_guard'] = rg

    aoe_cfg = aoe_mode.validate(out.get('aoe_mode'))
    if scene.ooc_exit_delay_ms is not None:
        aoe_cfg['ooc_exit_delay_ms'] = scene.ooc_exit_delay_ms
    out['aoe_mode'] = aoe_cfg
    return out


def apply_scene(app, scene_id: str) -> SceneModePreset:
    """於主視窗或懸浮小按鈕套用場景模式，同步更新 config.json、介面與執行期狀態。"""
    scene = get_scene(scene_id)
    config_path = Path(app.app_config_path)
    active = store.active(config_path)
    updated = apply_scene_to_profile_dict(active, scene.id)

    if scene.switch_to_fishing_tab:
        if getattr(app, 'is_running', False):
            if hasattr(app, 'stop_all'):
                app.stop_all()
            elif hasattr(app, 'stop_monitoring'):
                app.stop_monitoring()
        store.update_active(config_path, {'active_scene_mode': scene.id})
        app.active_scene_mode = scene.id
        nb = getattr(app, 'main_tabs', None) or getattr(app, 'notebook', None)
        if nb is not None:
            try:
                nb.select(1)
            except Exception:
                pass
        if hasattr(app, 'refresh_scene_buttons'):
            app.refresh_scene_buttons()
        if hasattr(app, 'log_msg'):
            app.log_msg(f'🎯 已切換場景：【{scene.label}】— {scene.description}')
        return scene

    patch = {
        'active_scene_mode': scene.id,
        'combat_mode': updated['combat_mode'],
        'reflex_guard': updated['reflex_guard'],
        'aoe_mode': updated['aoe_mode'],
    }
    store.update_active(config_path, patch)
    app.active_scene_mode = scene.id

    # 同步執行期狀態，讓正在監控中也能即時生效
    app.runtime_combat_mode = updated['combat_mode']
    if hasattr(app, 'runtime_reflex_guard'):
        app.runtime_reflex_guard = copy.deepcopy(updated['reflex_guard'])
    if hasattr(app, 'runtime_aoe_mode') and isinstance(app.runtime_aoe_mode, dict):
        app.runtime_aoe_mode['ooc_exit_delay_ms'] = updated['aoe_mode']['ooc_exit_delay_ms']
    if scene.aoe_enabled is not None and hasattr(app, 'aoe_runtime'):
        try:
            app.aoe_runtime.enabled = bool(scene.aoe_enabled)
        except Exception:
            pass
    if scene.aoe_enabled is not None and hasattr(app, 'aoe_enabled_var'):
        try:
            app.aoe_enabled_var.set(bool(scene.aoe_enabled))
        except Exception:
            pass

    if hasattr(app, 'load_config_into_entries'):
        try:
            app.load_config_into_entries(show_log=False)
        except Exception:
            pass
    if hasattr(app, 'refresh_scene_buttons'):
        app.refresh_scene_buttons()
    if hasattr(app, 'log_msg'):
        app.log_msg(f'🎯 已切換場景：【{scene.label}】— {scene.description}')
    return scene
