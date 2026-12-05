"""High-HP / Elite / Boss target visual indicator for dynamic skill priority switching.

When enabled and the WeakAuras indicator square matches (e.g. purple 255,0,255),
DetectorWorker automatically switches from the normal burst priority (e.g. 1,3,2)
to the boss/long-fight priority (e.g. 3,1,2).
"""

import copy
from skill_model import normalize_skill_priority

DEFAULT_BOSS_PRIORITY = {
    'enabled': False,
    'x': 192,
    'y': 166,
    'mode': 'color',
    'r': 255,
    'g': 0,
    'b': 255,
    'tolerance': 25,
    'sample_mode': '3x3',
    'match_ratio': 0.30,
    'skill_priority': [
        'Skill_3', 'Skill_1', 'Skill_2', 'Skill_4', 'Skill_5',
        'Skill_6', 'Skill_7', 'Skill_8', 'Skill_9', 'Skill_0',
    ],
}

WEAKAURAS_BOSS_GUIDE = """【WeakAuras 高血量 / 菁英目標色塊設定步驟】
1. 打開 WeakAuras (/wa) → 新增 → 材質（Texture）→ 選純色方塊（大小 24x24）。
2. 顏色設為「紫色」：R=255, G=0, B=255（放到第一排安全區對應位置，例如 X=192, Y=166）。
3. 切到「觸發條件 (Trigger)」→ 類型選「自訂 (Custom)」→ 事件類型選「狀態 (Status)」→ 檢查時機選「事件 (Event)」。
4. 事件欄位填：PLAYER_TARGET_CHANGED, UNIT_MAXHEALTH
5. 「自訂觸發 (Custom Trigger)」貼入以下 6 行：

function()
    if not UnitExists("target") or UnitIsDead("target") or not UnitCanAttack("player", "target") then
        return false
    end
    local c = UnitClassification("target")
    return c == "worldboss" or c == "elite" or c == "rareelite" or (UnitHealthMax("target") >= UnitHealthMax("player") * 3)
end

（完成後用 F8 記下這顆紫色方塊的 X, Y 座標填入 Python，勾選「高血量/王自動切順位」並存檔即可！）
"""


def validate(raw=None) -> dict:
    merged = copy.deepcopy(DEFAULT_BOSS_PRIORITY)
    if isinstance(raw, dict):
        merged.update(raw)
    elif raw is not None:
        raise ValueError('boss_priority 必須是物件')

    if type(merged['enabled']) is not bool:
        raise ValueError('高血量切換 enabled 必須是布林值')
    for k in ('x', 'y', 'r', 'g', 'b', 'tolerance'):
        if type(merged[k]) is not int:
            raise ValueError(f'高血量切換 {k} 必須是整數')
    if not -100000 <= merged['x'] <= 100000 or not -100000 <= merged['y'] <= 100000:
        raise ValueError('高血量切換座標超出範圍')
    for k in ('r', 'g', 'b', 'tolerance'):
        if not 0 <= merged[k] <= 255:
            raise ValueError(f'高血量切換 {k} 範圍需為 0–255')
    if merged['sample_mode'] not in ('single_pixel', '3x3', '5x5'):
        raise ValueError('高血量切換 sample_mode 無效')
    ratio = merged['match_ratio']
    if type(ratio) not in (int, float) or not 0 < float(ratio) <= 1:
        raise ValueError('高血量切換 match_ratio 需介於 (0, 1]')
    merged['match_ratio'] = round(float(ratio), 3)
    merged['skill_priority'] = normalize_skill_priority(merged.get('skill_priority'))
    return merged


def sample_boss_node(vision, cfg: dict):
    """Sample the boss/high-HP indicator square using vision."""
    if not cfg or not cfg.get('enabled', False):
        return False, {'mode': 'color', 'actual_rgb': [0, 0, 0], 'ratio': 0.0}
    mode = cfg.get('sample_mode', '3x3')
    if mode == 'single_pixel' or not hasattr(vision, 'get_region_rgb'):
        pixels = [vision.get_pixel_rgb(cfg['x'], cfg['y'])]
    else:
        size = 3 if mode == '3x3' else 5
        pixels = vision.get_region_rgb(cfg['x'], cfg['y'], size)
    r0, g0, b0, tol = cfg['r'], cfg['g'], cfg['b'], cfg['tolerance']
    hits = sum(
        abs(int(px[0]) - r0) <= tol and abs(int(px[1]) - g0) <= tol and abs(int(px[2]) - b0) <= tol
        for px in pixels
    )
    ratio = hits / len(pixels) if pixels else 0.0
    center = list(pixels[len(pixels) // 2]) if pixels else [0, 0, 0]
    return ratio >= cfg.get('match_ratio', 0.30), {
        'actual_rgb': center,
        'matching_pixels': hits,
        'total_pixels': len(pixels),
        'ratio': ratio,
        'mode': 'color',
    }
