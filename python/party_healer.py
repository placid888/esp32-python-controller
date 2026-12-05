"""5 人副本共用小隊掃描與全職業支援模組（掃描器與策略分離）。

設計原則：
1. 底層共用感知（全域共設）：PartyBarScanner 透過單次截圖掃描左側 5 格小隊血條，
   判斷每人血量與異常狀態（不在隊／死亡／超出距離），換職業不需重抓 ROI。
2. 上層可插拔策略（專精獨立）：
   - holy / direct_heal：直覺反應補血（危急大補 → 多人團補 → 單體常規補 → 滿血交回輸出）。
   - discipline / preventive_heal：先鋪護盾／HoT 鎖定再交回輸出（危急硬拉 → 群體技能鎖定 → 單人護盾／HoT 鎖定 → 立即交回打怪）。
   - ally_utility：非補師或坦輔支援（如獵人誤導、聖騎保護／犧牲、戰士援護），支援指定保護槽位或低血自動救援。
3. 支援新版 esp32-uac-fishing 韌體（usb_hid_tap_combo）：支援單字元、f1–f24、具名鍵與 ctrl+/shift+/alt+ 組合鍵（規則見 hid_keys.py）。
"""
import copy
import re
import time
import numpy as np

# 通用策略註冊表：定義各策略名稱與其說明，供 GUI 與專精設定共用
PARTY_STRATEGIES = {
    'holy': {
        'label': '神聖直補（危急 → 群補 → 單補）',
        'mode': 'direct',
    },
    'discipline': {
        'label': '戒律救贖（危急 → 耀鎖定 → 套盾鎖定 → 打怪）',
        'mode': 'preventive',
    },
    'direct_heal': {
        'label': '通用直覺補血（神聖騎／恢復薩／織霧／護存）',
        'mode': 'direct',
    },
    'preventive_heal': {
        'label': '通用預鋪 HoT／護盾（恢復德等）',
        'mode': 'preventive',
    },
    'ally_utility': {
        'label': '隊友支援技能（誤導／保護／犧牲／援護）',
        'mode': 'utility',
    },
}

# 保留舊常數名稱以維持既有外部模組與測試相容
HEALER_STRATEGIES = tuple(PARTY_STRATEGIES.keys())

# 按鍵規則唯一來源：hid_keys.py（逐行對照韌體 usb_hid_parse_key_spec）
import hid_keys as _hid_keys

# 全域共用小隊框架掃描設定（ROI、格數與選隊友鍵跨職業共享）
DEFAULT_PARTY_SCANNER = {
    'roi': '32,311,187,440',
    'header_px': 26,
    'slots': 5,
    'target_keys': ['f1', 'f2', 'f3', 'f4', 'f5'],
    'bar_top_ratio': 0.22,
    'bar_bottom_ratio': 0.68,
    'alive_brightness': 55,
    'oor_brightness': 38,
    'min_saturation': 22,
    'roi_calibrated': False,
}

# 職業專精層級的小隊支援設定（依各職業與專精獨立保存）
DEFAULT_PARTY_SUPPORT = {
    'enabled': False,
    'strategy': 'holy',
    # ally_utility 專用：1–5 指定固定支援隊友（如 P1 主坦），0 表示自動挑選最低血量隊友
    'support_slot': 1,
    'emergency_key': '8',
    'heal_key': '9',
    'aoe_key': '0',
    'shield_key': '7',
    # 執行支援後若處於戰鬥中且無敵對目標，自動按此鍵選取隊友目標繼續打怪（留空＝停用）
    'assist_key': '',
    'assist_cooldown_ms': 800,
    'emergency_pct': 45,
    'heal_pct': 80,
    'aoe_pct': 80,
    'aoe_min_count': 2,
    'target_cast_gap_ms': 55,
    'action_cooldown_ms': 350,
    'shield_lock_sec': 7.5,
    'radiance_lock_sec': 10.0,
}

# 合併後的完整預設值，維持對舊版 flat party_healer 結構的 100% 相容
DEFAULT_PARTY_HEALER = {
    **copy.deepcopy(DEFAULT_PARTY_SCANNER),
    **copy.deepcopy(DEFAULT_PARTY_SUPPORT),
}


def validate_hid_key_spec(raw, label: str) -> str:
    """驗證並正規化按鍵規格。規則與韌體完全一致，實作集中在 hid_keys.py。"""
    return _hid_keys.validate_hid_key_spec(raw, label)


def parse_roi(raw) -> tuple[int, int, int, int]:
    """解析並驗證小隊框架截圖區域字串 'left,top,width,height'。"""
    if isinstance(raw, (list, tuple)) and len(raw) == 4:
        parts = raw
    elif isinstance(raw, str):
        tokens = [t.strip() for t in raw.split(',') if t.strip() != '']
        if len(tokens) != 4:
            raise ValueError('小隊框架 ROI 格式需為 left,top,width,height 四個整數')
        try:
            parts = [int(t) for t in tokens]
        except ValueError as exc:
            raise ValueError('小隊框架 ROI 必須全部為整數') from exc
    else:
        raise ValueError('小隊框架 ROI 格式無效')

    left, top, width, height = parts
    for val in (left, top, width, height):
        if type(val) is not int:
            raise ValueError('小隊框架 ROI 必須全部為整數')
    if not (-100000 <= left <= 100000 and -100000 <= top <= 100000):
        raise ValueError('小隊框架 ROI 起始座標超出合理範圍')
    if width < 20 or width > 2000 or height < 50 or height > 2000:
        raise ValueError('小隊框架 ROI 寬高需介於 20–2000 / 50–2000 px')
    return left, top, width, height


def validate_scanner(raw=None) -> dict:
    """驗證並正規化全域共用的小隊框架掃描設定。"""
    merged = copy.deepcopy(DEFAULT_PARTY_SCANNER)
    if isinstance(raw, dict):
        for key in DEFAULT_PARTY_SCANNER:
            if key in raw:
                merged[key] = copy.deepcopy(raw[key])
    elif raw is not None:
        raise ValueError('party_scanner 設定必須為物件')

    left, top, width, height = parse_roi(merged['roi'])
    merged['roi'] = f'{left},{top},{width},{height}'

    if type(merged['header_px']) is not int or not (0 <= merged['header_px'] <= 120):
        raise ValueError('標題列保留高度 header_px 需為 0–120 整數')
    if type(merged['slots']) is not int or merged['slots'] != 5:
        raise ValueError('小隊格數 slots 目前固定支援 5 人隊伍')

    raw_keys = merged['target_keys']
    if not isinstance(raw_keys, (list, tuple)) or len(raw_keys) != 5:
        raise ValueError('target_keys 必須剛好包含 5 個選隊友按鍵')
    clean_keys = [validate_hid_key_spec(k, f'隊友 {idx + 1} 按鍵') for idx, k in enumerate(raw_keys)]
    if len(set(clean_keys)) != 5:
        raise ValueError('5 個選隊友按鍵不可重複')
    merged['target_keys'] = clean_keys

    for k in ('bar_top_ratio', 'bar_bottom_ratio'):
        val = merged[k]
        if type(val) not in (int, float) or not (0.0 <= float(val) <= 1.0):
            raise ValueError(f'{k} 需介於 0.0–1.0')
        merged[k] = round(float(val), 3)
    if merged['bar_top_ratio'] >= merged['bar_bottom_ratio']:
        raise ValueError('bar_top_ratio 必須小於 bar_bottom_ratio')

    for k in ('alive_brightness', 'oor_brightness', 'min_saturation'):
        if type(merged[k]) is not int or not (0 <= merged[k] <= 255):
            raise ValueError(f'{k} 需為 0–255 整數')
    if merged['oor_brightness'] >= merged['alive_brightness']:
        raise ValueError('oor_brightness 必須小於 alive_brightness')

    merged['roi_calibrated'] = bool(merged.get('roi_calibrated', False))
    return merged


def validate_support(raw=None, target_keys=None) -> dict:
    """驗證並正規化單一職業專精的小隊支援／補血策略設定。"""
    merged = copy.deepcopy(DEFAULT_PARTY_SUPPORT)
    if isinstance(raw, dict):
        for key in DEFAULT_PARTY_SUPPORT:
            if key in raw:
                merged[key] = copy.deepcopy(raw[key])
    elif raw is not None:
        raise ValueError('party_support 設定必須為物件')

    if type(merged['enabled']) is not bool:
        raise ValueError('小隊支援 enabled 必須為布林值')
    if merged['strategy'] not in PARTY_STRATEGIES:
        raise ValueError(f'小隊支援策略僅支援 {tuple(PARTY_STRATEGIES.keys())}')
    if type(merged['support_slot']) is not int or not (0 <= merged['support_slot'] <= 5):
        raise ValueError('指定支援槽位 support_slot 需為 0–5 整數（0 代表自動選最低血量）')

    merged['emergency_key'] = validate_hid_key_spec(merged['emergency_key'], '緊急大補／救急鍵')
    merged['heal_key'] = validate_hid_key_spec(merged['heal_key'], '常規單補／輔助鍵')
    merged['aoe_key'] = validate_hid_key_spec(merged['aoe_key'], '群補／耀鍵')
    merged['shield_key'] = validate_hid_key_spec(merged['shield_key'], '護盾／HoT 鍵')

    all_skill_keys = {merged['emergency_key'], merged['heal_key'], merged['aoe_key'], merged['shield_key']}
    clean_target_keys = set(target_keys) if target_keys is not None else set()
    if clean_target_keys and (clean_target_keys & all_skill_keys):
        raise ValueError('選隊友按鍵不可與治療／輔助技能鍵重複')

    raw_assist = merged.get('assist_key', '')
    if not isinstance(raw_assist, str):
        raise ValueError('協助目標鍵 assist_key 必須為字串')
    if raw_assist.strip() == '':
        merged['assist_key'] = ''
    else:
        assist_norm = validate_hid_key_spec(raw_assist, '協助目標鍵')
        if assist_norm in clean_target_keys or assist_norm in all_skill_keys:
            raise ValueError('協助目標鍵不可與選隊友或治療／輔助技能鍵重複')
        merged['assist_key'] = assist_norm

    if type(merged['assist_cooldown_ms']) is not int or not (200 <= merged['assist_cooldown_ms'] <= 5000):
        raise ValueError('協助目標冷卻 assist_cooldown_ms 需為 200–5000 ms')

    for k in ('emergency_pct', 'heal_pct', 'aoe_pct'):
        if type(merged[k]) is not int or not (5 <= merged[k] <= 100):
            raise ValueError(f'{k} 需為 5–100 的整數百分比')
    if merged['emergency_pct'] > merged['heal_pct']:
        raise ValueError('緊急血線 emergency_pct 不可高於常規血線 heal_pct')

    if type(merged['aoe_min_count']) is not int or not (2 <= merged['aoe_min_count'] <= 5):
        raise ValueError('群補觸發人數 aoe_min_count 需為 2–5 整數')
    if type(merged['target_cast_gap_ms']) is not int or not (15 <= merged['target_cast_gap_ms'] <= 500):
        raise ValueError('選目標與施法間隔 target_cast_gap_ms 需為 15–500 ms')
    if type(merged['action_cooldown_ms']) is not int or not (80 <= merged['action_cooldown_ms'] <= 5000):
        raise ValueError('動作冷卻 action_cooldown_ms 需為 80–5000 ms')

    for k in ('shield_lock_sec', 'radiance_lock_sec'):
        val = merged[k]
        if type(val) not in (int, float) or not (0.5 <= float(val) <= 60.0):
            raise ValueError(f'{k} 需介於 0.5–60.0 秒')
        merged[k] = round(float(val), 2)

    return merged


def merge_scanner_and_support(scanner_cfg=None, support_cfg=None) -> dict:
    """將全域掃描設定與專精支援設定組裝為執行期單一設定物件。"""
    scanner = validate_scanner(scanner_cfg)
    support = validate_support(support_cfg, target_keys=scanner['target_keys'])
    return {**scanner, **support}


def split_party_config(flat_cfg=None) -> tuple[dict, dict]:
    """將舊版整合式 party_healer 設定拆分為 (scanner_cfg, support_cfg)，供資料升級遷移使用。"""
    validated = validate(flat_cfg)
    scanner = {k: copy.deepcopy(validated[k]) for k in DEFAULT_PARTY_SCANNER}
    support = {k: copy.deepcopy(validated[k]) for k in DEFAULT_PARTY_SUPPORT}
    return scanner, support


def validate(raw=None) -> dict:
    """驗證並正規化整合式小隊支援設定（維持與舊版 party_healer 完全相容）。"""
    if raw is not None and not isinstance(raw, dict):
        raise ValueError('party_healer 設定必須為物件')
    scanner = validate_scanner(raw)
    support = validate_support(raw, target_keys=scanner['target_keys'])
    return {**scanner, **support}


class PartyBarScanner:
    """共用小隊血條掃描器：將單張小隊截圖拆為 5 格，估算每格血量與狀態。"""

    SEGMENTS = 10

    def __init__(self, clock=time.monotonic, fg_interval_sec: float = 0.25, scan_interval_sec: float = 0.05):
        self.clock = clock
        self._fg_interval_sec = float(fg_interval_sec)
        self._scan_interval_sec = float(scan_interval_sec)
        self._fg_checked_at = -1e9
        self._fg_ok = True
        self._last_scan_at = -1e9
        self._last_scan_key = None
        self._last_scan_results: list[dict] = []

    @staticmethod
    def _count_filled_segments(seg_filled: list[bool]) -> int:
        """計算血條有效區段數，容許因名字文字或職責圖示遮擋造成的單格中斷，連兩格暗段才視為真正缺血。"""
        filled = 0
        i = 0
        n = len(seg_filled)
        while i < n:
            if seg_filled[i]:
                filled = i + 1
                i += 1
            elif i + 1 < n and seg_filled[i + 1]:
                # 單一暗格後方緊接有血量區段，視為文字／圖示遮擋而非真實扣血
                filled = i + 2
                i += 2
            else:
                break
        return filled

    def scan_image(self, rgb_array: np.ndarray, cfg: dict) -> list[dict]:
        """分析 RGB 影像陣列 (H, W, 3)，回傳 5 格狀態列表。"""
        if rgb_array is None or not isinstance(rgb_array, np.ndarray) or rgb_array.ndim != 3 or rgb_array.shape[2] < 3:
            raise ValueError('rgb_array 必須為 (H, W, 3) 影像陣列')

        cfg = validate_scanner(cfg)
        h, w, _ = rgb_array.shape
        slots = cfg['slots']
        header_px = min(cfg['header_px'], max(0, h - slots * 4))
        body_h = h - header_px
        if body_h < slots * 4 or w < 20:
            raise ValueError('截圖尺寸過小，無法切分 5 格小隊血條')

        results = []
        x0 = max(0, int(w * 0.06))
        x1 = max(x0 + self.SEGMENTS, int(w * 0.94))
        seg_edges = np.linspace(x0, x1, self.SEGMENTS + 1, dtype=int)

        alive_b = float(cfg['alive_brightness'])
        oor_b = float(cfg['oor_brightness'])
        min_sat = float(cfg['min_saturation'])
        # 白色職業條（如牧師）飽和度低但亮度極高，額外放寬高亮度判定避免誤判缺血
        white_b = min(250.0, alive_b + 55.0)

        for idx in range(slots):
            y_start = header_px + int(round(idx * body_h / slots))
            y_end = header_px + int(round((idx + 1) * body_h / slots))
            cell = rgb_array[y_start:y_end, :, :3]
            cell_h = cell.shape[0]
            cell_mean = float(cell.mean()) if cell.size else 0.0

            # 格子整塊近乎全黑代表目前隊伍未滿 5 人，該位置無隊友
            if cell_mean < 16.0:
                results.append({
                    'slot': idx + 1,
                    'state': 'absent',
                    'hp_pct': 0,
                    'avg_brightness': round(cell_mean, 1),
                    'filled_segments': 0,
                })
                continue

            by0 = max(0, int(cell_h * cfg['bar_top_ratio']))
            by1 = min(cell_h, max(by0 + 1, int(cell_h * cfg['bar_bottom_ratio'])))
            bar_band = cell[by0:by1, :, :3]

            seg_filled = []
            seg_brightness = []
            for s in range(self.SEGMENTS):
                sx0, sx1 = int(seg_edges[s]), int(seg_edges[s + 1])
                patch = bar_band[:, sx0:sx1, :3].astype(np.float32)
                if patch.size == 0:
                    seg_filled.append(False)
                    seg_brightness.append(0.0)
                    continue
                bright = patch.mean(axis=2)
                sat = patch.max(axis=2) - patch.min(axis=2)
                is_health_px = (bright >= alive_b) & ((sat >= min_sat) | (bright >= white_b))
                hit_ratio = float(is_health_px.mean())
                seg_filled.append(hit_ratio >= 0.35)
                seg_brightness.append(float(bright.mean()))

            filled = self._count_filled_segments(seg_filled)

            left_b = seg_brightness[0]
            max_b = max(seg_brightness) if seg_brightness else 0.0
            if filled == 0:
                if oor_b <= left_b < alive_b or (oor_b <= max_b < alive_b):
                    state = 'out_of_range'
                else:
                    state = 'dead'
                hp_pct = 0
            else:
                state = 'ok'
                hp_pct = min(100, filled * 10)

            results.append({
                'slot': idx + 1,
                'state': state,
                'hp_pct': hp_pct,
                'avg_brightness': round(cell_mean, 1),
                'filled_segments': filled,
            })

        return results

    def scan_vision(self, vision, cfg: dict, require_foreground: bool = True) -> list[dict]:
        """透過 GameVision.grab_roi_rgb 擷取並掃描小隊 5 格；快取前景與截圖頻率避免吃滿 CPU。"""
        cfg = validate_scanner(cfg)
        if not hasattr(vision, 'grab_roi_rgb'):
            raise RuntimeError('目前視覺引擎不支援 grab_roi_rgb 區域擷取')

        now = self.clock()
        if require_foreground and hasattr(vision, 'sct'):
            # 前景檢查每 250ms 執行一次，避免 100Hz 列舉全 Windows 視窗拖垮效能
            if now - self._fg_checked_at >= self._fg_interval_sec:
                from dry_monitor import wow_foreground_ready
                try:
                    self._fg_ok = bool(wow_foreground_ready())
                except Exception:
                    self._fg_ok = False
                self._fg_checked_at = now
            if not self._fg_ok:
                self._last_scan_results = []
                return []

        # 截圖掃描節流至 20Hz（50ms），避免 100Hz 重複擷取與 NumPy 運算
        scan_key = (cfg['roi'], cfg['header_px'], cfg['slots'], id(vision))
        if (
            self._last_scan_results
            and self._last_scan_key == scan_key
            and (now - self._last_scan_at) < self._scan_interval_sec
        ):
            return self._last_scan_results

        left, top, width, height = parse_roi(cfg['roi'])
        frame = vision.grab_roi_rgb(left, top, width, height)
        if frame.size == 0:
            raise RuntimeError('小隊框架區域擷取結果為空，請確認 ROI 座標在螢幕範圍內')
        results = self.scan_image(frame, cfg)
        self._last_scan_at = now
        self._last_scan_key = scan_key
        self._last_scan_results = results
        return results


class PartyHealerEngine:
    """上層小隊支援仲裁狀態機：依策略表決定「先選隊友、間隔後施法」動作序列。"""

    def __init__(self, cfg: dict, clock=time.monotonic):
        self.cfg = validate(cfg)
        self.clock = clock
        self._pending_cast = None  # (due_time, slot, key, reason, lock_kind)
        self._next_action_at = 0.0
        self._next_assist_at = 0.0
        self._shield_lock_until = {}  # slot -> monotonic timestamp
        self._radiance_lock_until = 0.0
        self.last_reason = 'idle'
        self.last_slot = None

    def reset(self):
        """停止監控或重設策略時清空所有待送出按鍵與鎖定計時器。"""
        self._pending_cast = None
        self._next_action_at = 0.0
        self._next_assist_at = 0.0
        self._shield_lock_until.clear()
        self._radiance_lock_until = 0.0
        self.last_reason = 'idle'
        self.last_slot = None

    def _select_plan(self, active_slots: list[dict], now: float):
        """依目前策略表選出 (slot, spell_key, reason, lock_kind) 或 None（交回輸出）。"""
        strategy = self.cfg['strategy']
        mode = PARTY_STRATEGIES[strategy]['mode']
        lowest = min(active_slots, key=lambda r: (r['hp_pct'], r['slot']))
        aoe_hurt = [r for r in active_slots if r['hp_pct'] < self.cfg['aoe_pct']]

        if mode == 'direct':
            # 直覺反應補血（神聖牧／神聖騎／恢復薩／織霧／護存）：危急 → 群補 → 單補 → 交回輸出
            prefix = 'holy' if strategy == 'holy' else 'direct'
            if lowest['hp_pct'] < self.cfg['emergency_pct']:
                return lowest['slot'], self.cfg['emergency_key'], f'{prefix}_emergency', None
            if len(aoe_hurt) >= self.cfg['aoe_min_count']:
                return lowest['slot'], self.cfg['aoe_key'], f'{prefix}_aoe', None
            if lowest['hp_pct'] < self.cfg['heal_pct']:
                return lowest['slot'], self.cfg['heal_key'], f'{prefix}_single', None
            return None

        if mode == 'preventive':
            # 預鋪鎖定型補血（戒律牧／恢復德）：危急硬拉 → 群體鎖定 → 單人護盾／HoT 鎖定 → 交回打怪
            prefix = 'disc' if strategy == 'discipline' else 'prev'
            if lowest['hp_pct'] < self.cfg['emergency_pct']:
                return lowest['slot'], self.cfg['emergency_key'], f'{prefix}_emergency', None
            if len(aoe_hurt) >= self.cfg['aoe_min_count'] and now >= self._radiance_lock_until:
                return lowest['slot'], self.cfg['aoe_key'], f'{prefix}_radiance', 'radiance'

            need_shield = [
                r for r in active_slots
                if r['hp_pct'] < self.cfg['heal_pct'] and now >= self._shield_lock_until.get(r['slot'], 0.0)
            ]
            if need_shield:
                target = min(need_shield, key=lambda r: (r['hp_pct'], r['slot']))
                return target['slot'], self.cfg['shield_key'], f'{prefix}_shield', 'shield'
            return None

        # 隊友支援型（誤導／保護／犧牲／援護）：先救危急隊友，否則對指定槽位（預設 P1 主坦）定期施放輔助技能
        if lowest['hp_pct'] < self.cfg['emergency_pct']:
            return lowest['slot'], self.cfg['emergency_key'], 'utility_emergency', None

        preferred_slot = self.cfg.get('support_slot', 1)
        target = None
        if preferred_slot > 0:
            target = next((r for r in active_slots if r['slot'] == preferred_slot), None)
        if target is None:
            target = lowest

        if now >= self._shield_lock_until.get(target['slot'], 0.0):
            return target['slot'], self.cfg['shield_key'], 'utility_support', 'shield'
        return None

    def decide(self, scan_results: list[dict], now: float | None = None, is_casting: bool = False) -> dict | None:
        """根據目前 5 格掃描結果回傳下一個需送出的 ESP32 指令，無需求則回傳 None。"""
        if not self.cfg['enabled']:
            self.last_reason = 'disabled'
            return None

        now = self.clock() if now is None else float(now)

        # 正在讀條補血或打怪時不可插隊送鍵，避免打斷當前施法
        if is_casting:
            self._pending_cast = None
            self.last_reason = 'casting_pause'
            return None

        # 第一段已送出選隊友鍵，等待間隔結束後送出第二段補血／護盾／輔助鍵
        if self._pending_cast is not None:
            due_time, slot, spell_key, reason, lock_kind = self._pending_cast
            if now < due_time:
                return None
            self._pending_cast = None
            self._next_action_at = now + self.cfg['action_cooldown_ms'] / 1000.0
            if lock_kind == 'shield':
                self._shield_lock_until[slot] = now + self.cfg['shield_lock_sec']
            elif lock_kind == 'radiance':
                self._radiance_lock_until = now + self.cfg['radiance_lock_sec']
            self.last_reason = reason
            self.last_slot = slot
            return {
                'command': {'action': 'tap', 'key': spell_key},
                'source_node': f'Party_Heal_{slot}',
                'reason': reason,
                'slot': slot,
                'phase': 'cast',
            }

        if now < self._next_action_at:
            return None

        active_slots = [r for r in scan_results if r.get('state') == 'ok']
        if not active_slots:
            self.last_reason = 'no_active_party'
            self.last_slot = None
            return None

        plan = self._select_plan(active_slots, now)
        if plan is None:
            self.last_reason = 'party_healthy_or_locked'
            self.last_slot = None
            return None

        slot, spell_key, reason, lock_kind = plan
        target_key = self.cfg['target_keys'][slot - 1]
        gap_sec = self.cfg['target_cast_gap_ms'] / 1000.0
        self._pending_cast = (now + gap_sec, slot, spell_key, reason, lock_kind)
        self.last_reason = f'{reason}_target'
        self.last_slot = slot
        return {
            'command': {'action': 'tap', 'key': target_key},
            'source_node': f'Party_Target_{slot}',
            'reason': reason,
            'slot': slot,
            'phase': 'target',
        }

    def decide_assist(
        self,
        has_target: bool,
        in_combat: bool,
        now: float | None = None,
        is_casting: bool = False,
    ) -> dict | None:
        """補完血且隊伍健康時，若仍在戰鬥中但目標停在隊友身上，自動協助鎖定主坦目標。"""
        assist_key = self.cfg['assist_key']
        if not self.cfg['enabled'] or not assist_key:
            return None
        # 已有敵對目標、非戰鬥中（防跑路誤開怪）、正在讀條或兩段動作尚未結束時，不觸發協助
        if has_target or not in_combat or is_casting or self._pending_cast is not None:
            return None

        now = self.clock() if now is None else float(now)
        if now < self._next_action_at or now < self._next_assist_at:
            return None

        self._next_assist_at = now + self.cfg['assist_cooldown_ms'] / 1000.0
        self.last_reason = 'assist_target'
        self.last_slot = None
        return {
            'command': {'action': 'tap', 'key': assist_key},
            'source_node': 'Party_Assist',
            'reason': 'assist_target',
            'slot': None,
            'phase': 'assist',
        }

    def format_status(self, scan_results: list[dict]) -> str:
        """產生簡短 5 格血量狀態摘要，供 GUI 測試／即時監看顯示。"""
        state_map = {'absent': '空位', 'dead': '死亡', 'out_of_range': '超距'}
        parts = []
        for item in scan_results:
            slot = item['slot']
            st = item['state']
            if st == 'ok':
                parts.append(f"P{slot}:{item['hp_pct']}%")
            else:
                parts.append(f"P{slot}:{state_map.get(st, st)}")
        return '  '.join(parts)
