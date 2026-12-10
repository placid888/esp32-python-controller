"""全職業／全專精 AoE 模式核心模組：設定驗證、嚴格白名單狀態機、全域切換熱鍵、提示音與點擊穿透浮層。"""
import copy
import ctypes
import os
import queue
import re
import threading
import time
from ctypes import wintypes

import hid_keys
from skill_model import ALL_SKILL_KEYS, SKILL_KEYS, SKILL_PRIORITY

# Windows 訊息與熱鍵常數（避開 F8=0x7b12 與 F9/F10=0x7b13,0x7b14）
AOE_HOTKEY_ID = 0x7b21
WM_HOTKEY = 0x0312
WM_QUIT = 0x0012
MOD_ALT = 0x0001
MOD_CONTROL = 0x0002
MOD_SHIFT = 0x0004
MOD_NOREPEAT = 0x4000

# 保留給既有的座標採色、亮度校正與急停功能，不可覆蓋
RESERVED_HOTKEYS = frozenset({'F8', 'F9', 'F10', 'F12'})

# 魔獸戰鬥安全換目標巨集：僅在戰鬥中且無目標／目標死亡／目標為友方時切換最近敵人
SAFE_TARGET_MACRO_TEXT = '/targetenemy [combat,noexists][combat,dead][combat,help]'

# UI 下拉選單建議熱鍵清單（也支援使用者手動輸入其他合法熱鍵）
AOE_HOTKEY_CHOICES = (
    'F7', 'F6', 'F4', 'F5', 'F11', 'F13', 'F14', 'F15', 'F16',
    '`', 'Pause', 'Alt+Q', 'Alt+A', 'Alt+E', 'Ctrl+F7',
)

# 修飾鍵正規化對應表，確保最終輸出維持固定順序 Ctrl+Alt+Shift
_MODIFIER_ALIASES = {
    'ctrl': ('Ctrl', MOD_CONTROL),
    'ctl': ('Ctrl', MOD_CONTROL),
    'control': ('Ctrl', MOD_CONTROL),
    'alt': ('Alt', MOD_ALT),
    'shift': ('Shift', MOD_SHIFT),
}
_MODIFIER_ORDER = ('Ctrl', 'Alt', 'Shift')

# 特殊鍵與常見符號鍵對應的 Windows 虛擬鍵碼 (VK)
_SPECIAL_VK_MAP = {
    'pause': ('Pause', 0x13),
    'scrolllock': ('ScrollLock', 0x91),
    'scroll_lock': ('ScrollLock', 0x91),
    'scroll': ('ScrollLock', 0x91),
    'insert': ('Insert', 0x2D),
    'ins': ('Insert', 0x2D),
    'home': ('Home', 0x24),
    'end': ('End', 0x23),
    'pageup': ('PageUp', 0x21),
    'pgup': ('PageUp', 0x21),
    'pagedown': ('PageDown', 0x22),
    'pgdn': ('PageDown', 0x22),
    '`': ('`', 0xC0),
    '[': ('[', 0xDB),
    ']': (']', 0xDD),
    ';': (';', 0xBA),
    "'": ("'", 0xDE),
    '-': ('-', 0xBD),
    '=': ('=', 0xBB),
    '\\': ('\\', 0xDC),
    ',': (',', 0xBC),
    '.': ('.', 0xBE),
    '/': ('/', 0xBF),
}

DEFAULT_AOE_MODE = {
    'enabled': False,
    'hotkey': 'F7',
    'skill_priority': [],
    'auto_tab': True,
    'tab_key': 'f11',
    'tab_delay_ms': 220,
    'tab_retry_ms': 450,
    'tab_max_attempts': 4,
    'auto_exit_on_ooc': True,
    'ooc_exit_delay_ms': 8000,
    'overlay_enabled': True,
    'overlay_x': -1,
    'overlay_y': 90,
    'sound_enabled': True,
    # 自動判別群怪：讀 /eab 設為「附近敵人數」的色塊（插件數交戰中的敵方名條），亮了自動切 AoE 順序
    'auto_detect': False,
    # 幾隻以上算群怪：Python 同步時寫進 /eab「附近敵人數」色塊（不用進遊戲設定）
    'auto_min_enemies': 3,
    'auto_enter_ms': 500,     # 色塊連續亮這麼久才切到群怪（避免一閃而過）
    'auto_exit_ms': 3000,     # 色塊連續熄這麼久才切回單體（怪死一隻不會馬上跳回）
    # 色塊位置與顏色：監控開始時自動從 /eab 存檔帶入，x < 0 表示還沒找到
    'auto_x': -1,
    'auto_y': -1,
    'auto_r': 0,
    'auto_g': 0,
    'auto_b': 255,
    'auto_tolerance': 40,
}


def _resolve_main_vk(token: str, has_modifier: bool) -> tuple[str, int]:
    """解析主按鍵名稱並回傳 (標準顯示名稱, Windows VK 碼)。"""
    lowered = token.lower()

    # 支援 F1–F24 功能鍵；F13–F24 特別適合滑鼠側鍵映射而不與遊戲鍵衝突
    f_match = re.fullmatch(r'f([1-9]|1[0-9]|2[0-4])', lowered)
    if f_match:
        num = int(f_match.group(1))
        canonical = f'F{num}'
        if not has_modifier and canonical in RESERVED_HOTKEYS:
            raise ValueError(f'{canonical} 為系統保留鍵（採色／校正／急停），請改用其他按鍵或加上修飾鍵')
        return canonical, 0x70 + (num - 1)

    if lowered in _SPECIAL_VK_MAP:
        return _SPECIAL_VK_MAP[lowered]

    # 允許字母與數字搭配至少一個修飾鍵，避免裸鍵劫持打字或技能列 1–0
    if len(token) == 1 and (('a' <= lowered <= 'z') or ('0' <= lowered <= '9')):
        if not has_modifier:
            raise ValueError('不可使用純字母或純數字作為全域熱鍵，請加上 Ctrl/Alt/Shift 或改用功能鍵／符號鍵')
        upper = token.upper()
        return upper, ord(upper)

    raise ValueError(f'不支援的 AoE 切換熱鍵：{token}')


def parse_hotkey(spec: str) -> tuple[str, int, int]:
    """解析熱鍵字串，回傳 (標準化標籤, 不含 NOREPEAT 的修飾旗標, VK 碼)。"""
    if not isinstance(spec, str) or not spec.strip():
        raise ValueError('AoE 切換熱鍵不可為空白')

    parts = [part.strip() for part in spec.strip().split('+')]
    if any(not part for part in parts):
        raise ValueError(f'熱鍵格式不正確：{spec}')

    seen_mods: dict[str, int] = {}
    for mod_token in parts[:-1]:
        mod_entry = _MODIFIER_ALIASES.get(mod_token.lower())
        if mod_entry is None:
            raise ValueError(f'不認識的修飾鍵：{mod_token}（僅支援 Ctrl、Alt、Shift）')
        mod_name, mod_flag = mod_entry
        if mod_name in seen_mods:
            raise ValueError(f'熱鍵修飾鍵重複：{mod_name}')
        seen_mods[mod_name] = mod_flag

    # 檢查最後一段是否誤填成單純修飾鍵
    if parts[-1].lower() in _MODIFIER_ALIASES:
        raise ValueError('熱鍵缺少主按鍵（例如不可只有 Ctrl）')

    mod_flags = 0
    ordered_mods = []
    for name in _MODIFIER_ORDER:
        if name in seen_mods:
            ordered_mods.append(name)
            mod_flags |= seen_mods[name]

    canonical_key, vk_code = _resolve_main_vk(parts[-1], bool(mod_flags))
    canonical_label = '+'.join([*ordered_mods, canonical_key])
    return canonical_label, mod_flags, vk_code


def _split_target_key_parts(raw: str) -> tuple[list[str], str]:
    """拆解換目標按鍵的修飾前綴與主鍵本體，保留對單字元 '+' 的支援。"""
    text = raw.strip()
    if text == '+':
        return [], '+'

    ordered_mods: list[str] = []
    remaining = text
    while True:
        lower_rem = remaining.lower()
        matched_mod = None
        for prefix, canonical in (('ctrl+', 'ctrl'), ('ctl+', 'ctrl'), ('shift+', 'shift'), ('alt+', 'alt')):
            if lower_rem.startswith(prefix):
                matched_mod = (prefix, canonical)
                break
        if matched_mod is None:
            break
        prefix, canonical = matched_mod
        if canonical in ordered_mods:
            raise ValueError(f'換目標按鍵修飾鍵重複：{canonical}')
        ordered_mods.append(canonical)
        remaining = remaining[len(prefix):]

    return ordered_mods, remaining


def validate_target_key(raw: str) -> str:
    """驗證並正規化換目標按鍵，確保符合 ESP32 雙模韌體 usb_hid_tap_combo 格式。"""
    if not isinstance(raw, str) or not raw.strip():
        raise ValueError('換目標按鍵不可為空白（建議填 f11 或 tab）')

    mods, base = _split_target_key_parts(raw)
    if not base or any(ch.isspace() for ch in base):
        raise ValueError('換目標按鍵格式錯誤，不可含空白字元')

    base_lower = base.lower()
    # 主鍵規則與韌體一致（hid_keys.py）：單一字元、f1–f24、具名鍵
    if len(base) > 1 and (base_lower in hid_keys.NAMED_KEYS or hid_keys._parse_fkey(base_lower)):
        norm_base = base_lower
    elif len(base) == 1 and base_lower in hid_keys.ASCII_KEYS and not base.isspace():
        # 雙模韌體會將英文字母統一轉為小寫並依鍵碼輸出，預先正規化避免歧義
        norm_base = base_lower
    else:
        raise ValueError(
            f'無效的換目標按鍵：{raw}（支援單一英數或美式鍵盤符號、f1–f24、tab 等具名鍵，可搭 ctrl+/alt+/shift+）'
        )

    # 依固定順序組合修飾鍵與主鍵
    canonical_mods = [m for m in ('ctrl', 'alt', 'shift') if m in mods]
    result = '+'.join([*canonical_mods, norm_base])
    if not hid_keys.firmware_accepts(result):
        raise ValueError(f'無效的換目標按鍵：{raw}（韌體無法解析）')
    return result


def is_firmware_tab_key(key: str) -> bool:
    """判斷換目標按鍵是否使用原生 Tab（供 UI 提示雙模韌體相容性）。"""
    if not isinstance(key, str) or not key.strip():
        return False
    try:
        _, base = _split_target_key_parts(key)
    except ValueError:
        return False
    return base.lower() == 'tab'


def normalize_aoe_skill_priority(value) -> list[str]:
    """嚴格白名單正規化：僅保留明確指定的 Skill_* 項目，絕不自動補齊未填技能。"""
    if value is None:
        return []
    if isinstance(value, str):
        text = value.strip()
        if not text:
            return []
        tokens = [t for t in re.split(r'[\s,>、;]+', text) if t]
        # 也相容緊湊寫法如 '5124'
        if len(tokens) == 1 and len(tokens[0]) > 1 and all(ch in '1234567890' for ch in tokens[0]):
            tokens = list(tokens[0])
    elif isinstance(value, (list, tuple)):
        tokens = list(value)
    else:
        raise ValueError('AoE 技能順序格式錯誤，請輸入例如 5,1,2,4 或留空')

    ordered: list[str] = []
    seen: set[str] = set()
    for item in tokens:
        if not isinstance(item, str):
            raise ValueError('AoE 技能順序項目必須是字串或數字鍵')
        token = item.strip()
        if token in ALL_SKILL_KEYS:
            name = token
        elif len(token) == 1 and token in '1234567890':
            name = 'Skill_' + token
        elif len(token) == 2 and token[0] in 'sS' and token[1] in '1234567890':
            name = 'Skill_S' + token[1]          # 第二排（統一分區的 AoE 區 S1~S3 等）
        else:
            raise ValueError(f'無效的 AoE 技能順位項目：{token}（僅允許 1-0、S1-S0 或 Skill_1..Skill_S0）')
        if name in seen:
            raise ValueError(f'AoE 技能順序重複：{name.removeprefix("Skill_")}')
        seen.add(name)
        ordered.append(name)

    return ordered


def format_aoe_skill_priority(priority) -> str:
    """將 AoE 白名單格式化為逗號分隔按鍵文字，空名單回傳空字串。"""
    ordered = normalize_aoe_skill_priority(priority)
    return ','.join(name.removeprefix('Skill_') for name in ordered)


def validate(raw=None) -> dict:
    """驗證並補齊單一專精的 aoe_mode 設定，確保型別與數值範圍完全安全。"""
    merged = copy.deepcopy(DEFAULT_AOE_MODE)
    if isinstance(raw, dict):
        merged.update(raw)
    elif raw is not None:
        raise ValueError('aoe_mode 必須是物件')

    for key in ('enabled', 'auto_tab', 'auto_exit_on_ooc', 'overlay_enabled', 'sound_enabled', 'auto_detect'):
        if type(merged[key]) is not bool:
            raise ValueError(f'AoE 模式 {key} 必須是布林值')

    int_bounds = {
        'tab_delay_ms': (50, 5000, '死亡後換目標緩衝 (ms)'),
        'tab_retry_ms': (100, 5000, '換目標重試間隔 (ms)'),
        'tab_max_attempts': (1, 10, '連續換目標上限次數'),
        'ooc_exit_delay_ms': (200, 60000, '脫戰自動回單體延遲 (ms)'),
        'overlay_x': (-100000, 100000, '浮層 X 座標'),
        'overlay_y': (-100000, 100000, '浮層 Y 座標'),
        'auto_min_enemies': (2, 10, '自動群怪敵人隻數'),
        'auto_enter_ms': (0, 10000, '自動群怪進入延遲 (ms)'),
        'auto_exit_ms': (200, 60000, '自動群怪退出延遲 (ms)'),
        'auto_x': (-100000, 100000, '群怪色塊 X 座標'),
        'auto_y': (-100000, 100000, '群怪色塊 Y 座標'),
        'auto_r': (0, 255, '群怪色塊 R'),
        'auto_g': (0, 255, '群怪色塊 G'),
        'auto_b': (0, 255, '群怪色塊 B'),
        'auto_tolerance': (0, 255, '群怪色塊容差'),
    }
    for key, (low, high, label) in int_bounds.items():
        val = merged[key]
        if type(val) is not int:
            raise ValueError(f'{label} 必須是整數')
        if not low <= val <= high:
            raise ValueError(f'{label} 範圍需為 {low}–{high}')

    canonical_hotkey, _, _ = parse_hotkey(merged['hotkey'])
    merged['hotkey'] = canonical_hotkey
    merged['tab_key'] = validate_target_key(merged['tab_key'])
    merged['skill_priority'] = normalize_aoe_skill_priority(merged['skill_priority'])
    return merged


def sample_auto_block(vision, cfg) -> tuple[bool, dict]:
    """讀「附近敵人數」色塊（3x3 取樣，三成以上像素符合顏色即算亮）。"""
    if not cfg.get('auto_detect') or cfg.get('auto_x', -1) < 0:
        return False, {'skipped': True}
    pixels = vision.get_region_rgb(cfg['auto_x'], cfg['auto_y'], 3)
    r0, g0, b0, tol = cfg['auto_r'], cfg['auto_g'], cfg['auto_b'], cfg['auto_tolerance']
    hits = sum(abs(int(p[0]) - r0) <= tol and abs(int(p[1]) - g0) <= tol and abs(int(p[2]) - b0) <= tol for p in pixels)
    ratio = hits / len(pixels) if pixels else 0.0
    center = list(pixels[len(pixels) // 2]) if pixels else [0, 0, 0]
    return ratio >= 0.30, {'actual_rgb': center, 'ratio': round(ratio, 3)}


class AoeTargetController:
    """AoE 模式狀態機：負責順位切換選擇、戰鬥中自動換目標排程、防卡死上限與脫戰自動回歸。"""

    def __init__(self, config=None, clock=time.monotonic):
        self._cfg = validate(config)
        self._clock = clock
        self._lock = threading.Lock()
        self._active = False
        self._saw_combat = False
        self._ooc_exit_deadline: float | None = None
        self._tab_deadline: float | None = None
        self._tab_attempts = 0
        self._tab_exhausted = False
        self._tab_blocked_warned = False
        self._last_reason = 'init'
        self._pending_events: list[dict] = []
        # 自動判別群怪
        self._auto_owned = False        # 目前的 AoE 是自動開的（只有自動開的才會被自動關）
        self._auto_suppressed = False   # 色塊亮著時手動關掉：等色塊熄過一次才再自動開
        self._auto_lit = False
        self._auto_lit_since: float | None = None
        self._auto_dark_since: float | None = None

    def _clear_tab_schedule_locked(self):
        """清除任何待送換目標計時器與連續重試計數。"""
        self._tab_deadline = None
        self._tab_attempts = 0
        self._tab_exhausted = False

    def is_active(self) -> bool:
        """回傳目前是否啟用且處於 AoE 模式。"""
        with self._lock:
            return bool(self._cfg['enabled'] and self._active)

    def needs_combat_scan(self) -> bool:
        """處於 AoE 模式且啟用時，即使當前無目標也必須讀取 Node_Combat 判斷是否在戰。"""
        with self._lock:
            return bool(self._cfg['enabled'] and self._active)

    def reset(self):
        """重設狀態機為單目標待機，並清除所有待送事件與計時器。"""
        with self._lock:
            self._active = False
            self._saw_combat = False
            self._ooc_exit_deadline = None
            self._clear_tab_schedule_locked()
            self._tab_blocked_warned = False
            self._last_reason = 'reset'
            self._pending_events.clear()
            self._auto_owned = False
            self._auto_suppressed = False
            self._auto_lit = False
            self._auto_lit_since = None
            self._auto_dark_since = None

    def set_active(self, active: bool, reason: str = 'manual') -> bool:
        """明確設定 AoE 開關狀態；若整體功能停用則強制維持單目標。回傳設定後狀態。"""
        with self._lock:
            target_state = bool(active) and bool(self._cfg['enabled'])
            changed = target_state != self._active
            self._active = target_state
            if not str(reason).startswith('auto_detect'):
                # 手動切換優先：手動開的不會被自動關；色塊亮著時手動關，等熄燈後才再自動開
                self._auto_owned = False
                if not target_state and self._auto_lit:
                    self._auto_suppressed = True
            if changed:
                self._saw_combat = False
                self._ooc_exit_deadline = None
                self._clear_tab_schedule_locked()
                self._tab_blocked_warned = False
                self._last_reason = reason
                self._pending_events.append({
                    'event': 'AOE_MODE_CHANGED',
                    'active': self._active,
                    'reason': reason,
                    'hotkey': self._cfg['hotkey'],
                })
            return self._active

    def toggle(self, reason: str = 'hotkey') -> bool:
        """切換單目標與 AoE 模式，並回傳切換後是否為 AoE 模式。"""
        with self._lock:
            if not self._cfg['enabled']:
                return False
            target_state = not self._active
        return self.set_active(target_state, reason=reason)

    def active_skill_priority(self, default_priority, boss_active: bool = False, boss_priority=None) -> tuple[str, ...]:
        """依目前模式選擇技能順位：AoE 非空白名單最優先，否則沿用 Boss／一般順位。"""
        with self._lock:
            if self._cfg['enabled'] and self._active and self._cfg['skill_priority']:
                # 先按 AoE 白名單，其餘技能接在後面：AoE 技能都在冷卻時照單體循環打，不會卡住
                head = tuple(self._cfg['skill_priority'])
                base = tuple(boss_priority) if (boss_active and boss_priority) else tuple(default_priority or SKILL_PRIORITY)
                return head + tuple(name for name in base if name not in head)
        if boss_active and boss_priority:
            return tuple(boss_priority)
        return tuple(default_priority or SKILL_PRIORITY)

    def observe(
        self,
        node_target: bool,
        node_combat: bool,
        combat_node_enabled: bool,
        now: float | None = None,
    ) -> list[dict]:
        """依據最新畫面掃描結果推進狀態機，並回傳本次產生的狀態／警告事件。"""
        t = self._clock() if now is None else float(now)
        with self._lock:
            events = list(self._pending_events)
            self._pending_events.clear()

            if not self._cfg['enabled'] or not self._active:
                self._ooc_exit_deadline = None
                self._clear_tab_schedule_locked()
                return events

            # 安全紅線：沒有啟用 Node_Combat 作為進戰依據時，嚴禁自動送出換目標鍵
            if not combat_node_enabled:
                self._ooc_exit_deadline = None
                self._clear_tab_schedule_locked()
                if self._cfg['auto_tab'] and not self._tab_blocked_warned:
                    self._tab_blocked_warned = True
                    events.append({
                        'event': 'AOE_TAB_BLOCKED',
                        'reason': 'combat_node_disabled',
                    })
                return events

            self._tab_blocked_warned = False

            if node_combat:
                # 只要在戰鬥中就記下已進戰，並清除脫戰自動回歸倒數
                self._saw_combat = True
                self._ooc_exit_deadline = None

                if node_target:
                    # 成功鎖定活著的敵對目標後，立即清除換目標計時與重試次數
                    self._clear_tab_schedule_locked()
                elif self._cfg['auto_tab'] and not self._tab_exhausted:
                    if self._tab_deadline is None:
                        delay_ms = self._cfg['tab_delay_ms'] if self._tab_attempts == 0 else self._cfg['tab_retry_ms']
                        self._tab_deadline = t + (delay_ms / 1000.0)
                else:
                    self._tab_deadline = None
                return events

            # 脫戰瞬間立即撤銷任何待送換目標，絕不在非戰鬥狀態誤按 Tab 引怪
            self._clear_tab_schedule_locked()

            # 僅在「本次 AoE 曾經進戰過」之後才開始脫戰倒數，避免開怪前預開 AoE 被立刻關掉
            if self._cfg['auto_exit_on_ooc'] and self._saw_combat:
                if self._ooc_exit_deadline is None:
                    self._ooc_exit_deadline = t + (self._cfg['ooc_exit_delay_ms'] / 1000.0)
                elif t >= self._ooc_exit_deadline - 1e-9:
                    self._active = False
                    self._saw_combat = False
                    self._ooc_exit_deadline = None
                    self._auto_owned = False
                    self._last_reason = 'ooc_auto_exit'
                    events.append({
                        'event': 'AOE_MODE_CHANGED',
                        'active': False,
                        'reason': 'ooc_auto_exit',
                        'hotkey': self._cfg['hotkey'],
                    })
            else:
                self._ooc_exit_deadline = None

            return events

    def auto_detect_ready(self) -> bool:
        with self._lock:
            return bool(self._cfg['enabled'] and self._cfg['auto_detect'] and self._cfg['auto_x'] >= 0)

    def observe_auto(self, lit: bool, now: float | None = None) -> list[dict]:
        """自動判別群怪：依「附近敵人數」色塊亮滅推進，連續亮 auto_enter_ms 開 AoE、連續熄 auto_exit_ms 關（只關自動開的）。"""
        t = self._clock() if now is None else float(now)
        turn_on = turn_off = False
        with self._lock:
            if not (self._cfg['enabled'] and self._cfg['auto_detect']):
                return []
            lit = bool(lit)
            self._auto_lit = lit
            if lit:
                self._auto_dark_since = None
                if self._auto_lit_since is None:
                    self._auto_lit_since = t
                held = (t - self._auto_lit_since) * 1000.0 >= self._cfg['auto_enter_ms'] - 1e-6
                if held and not self._active and not self._auto_suppressed:
                    turn_on = True
            else:
                self._auto_lit_since = None
                self._auto_suppressed = False
                if self._auto_dark_since is None:
                    self._auto_dark_since = t
                held = (t - self._auto_dark_since) * 1000.0 >= self._cfg['auto_exit_ms'] - 1e-6
                if held and self._active and self._auto_owned:
                    turn_off = True
        if turn_on:
            self.set_active(True, reason='auto_detect')
            with self._lock:
                self._auto_owned = True
        elif turn_off:
            self.set_active(False, reason='auto_detect_exit')
        return []

    def next_deadline(self) -> float | None:
        """回傳下一個需準時喚醒掃描的時間點（換目標到期或脫戰回歸到期）。"""
        with self._lock:
            if not self._cfg['enabled'] or not self._active:
                return None
            deadlines = [d for d in (self._tab_deadline, self._ooc_exit_deadline) if d is not None]
            return min(deadlines) if deadlines else None

    def is_tab_due(self, now: float | None = None) -> bool:
        """檢查是否已到排程送出換目標鍵的時間。"""
        t = self._clock() if now is None else float(now)
        with self._lock:
            if not self._cfg['enabled'] or not self._active or not self._cfg['auto_tab']:
                return False
            if self._tab_exhausted or self._tab_deadline is None:
                return False
            return t >= self._tab_deadline - 1e-9

    def command(self) -> dict:
        """產生與 ESP32 UDP 協定相容的單次換目標按鍵指令。"""
        with self._lock:
            return {'action': 'tap', 'key': self._cfg['tab_key']}

    def mark_tab_dispatched(self, now: float | None = None) -> dict:
        """於實際嘗試送出換目標指令後更新重試次數、上限保護與下次排程。"""
        t = self._clock() if now is None else float(now)
        with self._lock:
            self._tab_attempts += 1
            max_attempts = self._cfg['tab_max_attempts']
            if self._tab_attempts >= max_attempts:
                self._tab_exhausted = True
                self._tab_deadline = None
            elif self._cfg['enabled'] and self._active and self._cfg['auto_tab']:
                self._tab_deadline = t + (self._cfg['tab_retry_ms'] / 1000.0)
            else:
                self._tab_deadline = None
            return {
                'attempt': self._tab_attempts,
                'max_attempts': max_attempts,
                'exhausted': self._tab_exhausted,
                'next_deadline': self._tab_deadline,
                'key': self._cfg['tab_key'],
            }

    def status_snapshot(self) -> dict:
        """回傳目前 AoE 狀態快照，供 GUI 與浮層渲染使用。"""
        with self._lock:
            return {
                'enabled': bool(self._cfg['enabled']),
                'active': bool(self._cfg['enabled'] and self._active),
                'hotkey': self._cfg['hotkey'],
                'auto_tab': bool(self._cfg['auto_tab']),
                'tab_key': self._cfg['tab_key'],
                'tab_pending': self._tab_deadline is not None,
                'tab_attempts': self._tab_attempts,
                'tab_max_attempts': self._cfg['tab_max_attempts'],
                'tab_exhausted': self._tab_exhausted,
                'saw_combat': self._saw_combat,
                'ooc_pending': self._ooc_exit_deadline is not None,
                'auto_exit_on_ooc': bool(self._cfg['auto_exit_on_ooc']),
                'last_reason': self._last_reason,
                'auto_detect': bool(self._cfg['auto_detect']),
                'auto_ready': bool(self._cfg['auto_detect'] and self._cfg['auto_x'] >= 0),
                'auto_lit': self._auto_lit,
                'auto_owned': self._auto_owned,
            }


class AoeHotkeyListener:
    """Windows 全域 AoE 切換熱鍵監聽器；由獨立背景執行緒運作 Win32 訊息迴圈。"""

    def __init__(self, hotkey_spec: str = 'F7', on_toggle=None):
        self.hotkey_label, self.modifiers, self.vk = parse_hotkey(hotkey_spec)
        self._on_toggle = on_toggle
        self.events: queue.Queue = queue.Queue(maxsize=32)
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._tid = 0

    @property
    def alive(self) -> bool:
        """背景熱鍵執行緒是否仍存活。"""
        return self._thread is not None and self._thread.is_alive()

    def _emit(self, event: dict):
        """非阻塞寫入事件佇列，滿載時捨棄最舊一筆以保護即時性。"""
        try:
            self.events.put_nowait(event)
        except queue.Full:
            try:
                self.events.get_nowait()
            except queue.Empty:
                pass
            try:
                self.events.put_nowait(event)
            except queue.Full:
                pass

    def start(self) -> bool:
        """啟動全域熱鍵背景監聽。"""
        if self.alive:
            return False
        if os.name != 'nt':
            self._emit({'kind': 'error', 'message': 'AoE 全域熱鍵目前僅支援 Windows。'})
            return False
        while True:
            try:
                self.events.get_nowait()
            except queue.Empty:
                break
        self._stop.clear()
        self._thread = threading.Thread(target=self._run, name='aoe-hotkey', daemon=True)
        self._thread.start()
        return True

    def stop(self, wait_timeout: float = 0.5):
        """通知背景執行緒結束並解除熱鍵註冊。"""
        self._stop.set()
        tid = self._tid
        if tid and os.name == 'nt':
            user = ctypes.WinDLL('user32', use_last_error=True)
            user.PostThreadMessageW.argtypes = [wintypes.DWORD, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
            user.PostThreadMessageW.restype = wintypes.BOOL
            user.PostThreadMessageW(tid, WM_QUIT, 0, 0)
        if self._thread is not None and self._thread is not threading.current_thread():
            self._thread.join(timeout=wait_timeout)

    def poll(self, limit: int = 32) -> list[dict]:
        """非阻塞讀取熱鍵狀態與切換事件。"""
        result = []
        for _ in range(limit):
            try:
                result.append(self.events.get_nowait())
            except queue.Empty:
                break
        return result

    def _run(self):
        """執行 Win32 RegisterHotKey 與 GetMessageW 迴圈。"""
        user = ctypes.WinDLL('user32', use_last_error=True)
        kernel = ctypes.WinDLL('kernel32', use_last_error=True)
        user.RegisterHotKey.argtypes = [wintypes.HWND, ctypes.c_int, wintypes.UINT, wintypes.UINT]
        user.RegisterHotKey.restype = wintypes.BOOL
        user.UnregisterHotKey.argtypes = [wintypes.HWND, ctypes.c_int]
        user.UnregisterHotKey.restype = wintypes.BOOL
        user.PeekMessageW.argtypes = [ctypes.POINTER(wintypes.MSG), wintypes.HWND, wintypes.UINT, wintypes.UINT, wintypes.UINT]
        user.PeekMessageW.restype = wintypes.BOOL
        user.GetMessageW.argtypes = [ctypes.POINTER(wintypes.MSG), wintypes.HWND, wintypes.UINT, wintypes.UINT]
        user.GetMessageW.restype = ctypes.c_int
        kernel.GetCurrentThreadId.restype = wintypes.DWORD

        registered = False
        try:
            msg = wintypes.MSG()
            # 先建立執行緒訊息佇列再記錄 thread id，避免 stop() 早於佇列成立
            user.PeekMessageW(ctypes.byref(msg), None, 0, 0, 0)
            self._tid = kernel.GetCurrentThreadId()
            if self._stop.is_set():
                return

            if not user.RegisterHotKey(None, AOE_HOTKEY_ID, MOD_NOREPEAT | self.modifiers, self.vk):
                code = ctypes.get_last_error()
                if code == 1409:
                    msg_text = f'無法註冊 AoE 熱鍵 {self.hotkey_label}；已被其他程式占用，請改選其他按鍵。'
                elif code == 5:
                    msg_text = f'無法註冊 AoE 熱鍵 {self.hotkey_label}（權限不足或受桌面隔離限制；若魔獸以系統管理員執行，請確認程式權限一致）。'
                else:
                    msg_text = f'無法註冊 AoE 熱鍵 {self.hotkey_label}（Win32 錯誤碼 {code}）。'
                raise OSError(code, msg_text)
            registered = True
            self._emit({'kind': 'ready', 'hotkey': self.hotkey_label})

            while not self._stop.is_set():
                result = user.GetMessageW(ctypes.byref(msg), None, 0, 0)
                if result == 0:
                    break
                if result == -1:
                    raise ctypes.WinError(ctypes.get_last_error())
                if msg.message != WM_HOTKEY or msg.wParam != AOE_HOTKEY_ID or self._stop.is_set():
                    continue
                self._emit({'kind': 'toggle', 'hotkey': self.hotkey_label, 'timestamp': time.monotonic()})
                if self._on_toggle is not None:
                    try:
                        self._on_toggle(self.hotkey_label)
                    except Exception as exc:
                        self._emit({'kind': 'callback_error', 'message': str(exc)})
        except Exception as exc:
            self._emit({'kind': 'error', 'message': str(exc)})
        finally:
            if registered:
                user.UnregisterHotKey(None, AOE_HOTKEY_ID)
            self._tid = 0
            self._emit({'kind': 'stopped', 'hotkey': self.hotkey_label})


def play_mode_beep(active: bool):
    """在獨立背景執行緒播放短促提示音（進 AoE 高音、回單體低音），不阻塞熱路徑。"""
    if os.name != 'nt':
        return
    try:
        import winsound
    except ImportError:
        return

    freq = 980 if active else 520

    def _beep():
        try:
            winsound.Beep(freq, 90)
        except (RuntimeError, ValueError, OSError):
            # 系統無蜂鳴器或音訊裝置忙碌時略過，不影響戰鬥流程
            pass

    threading.Thread(target=_beep, name='aoe-beep', daemon=True).start()


class AoeStatusOverlay:
    """永遠置頂的螢幕 AoE 狀態字標浮層；鎖定時具備滑鼠點擊穿透能力，不干擾遊戲操作。"""

    _GWL_EXSTYLE = -20
    _WS_EX_LAYERED = 0x00080000
    _WS_EX_TRANSPARENT = 0x00000020
    _SWP_NOSIZE = 0x0001
    _SWP_NOMOVE = 0x0002
    _SWP_NOZORDER = 0x0004
    _SWP_FRAMECHANGED = 0x0020

    def __init__(self, root, x: int = -1, y: int = 90, on_position_changed=None):
        import tkinter as tk

        self._tk = tk
        self.root = root
        self._on_position_changed = on_position_changed
        self._drag_x = 0
        self._drag_y = 0
        self._unlocked = False
        self._visible = False
        self._click_through_error_logged = False

        self.window = tk.Toplevel(root)
        self.window.overrideredirect(True)
        self.window.attributes('-topmost', True)
        try:
            self.window.attributes('-alpha', 0.90)
        except tk.TclError:
            pass
        self.window.configure(bg='#9a3412')

        self.card = tk.Frame(
            self.window,
            bg='#9a3412',
            highlightthickness=2,
            highlightbackground='#fb923c',
            padx=16,
            pady=7,
        )
        self.card.pack(fill='both', expand=True)

        self.label = tk.Label(
            self.card,
            text='🔥 AOE 模式 ON',
            bg='#9a3412',
            fg='#ffffff',
            font=('Microsoft JhengHei UI', 13, 'bold'),
        )
        self.label.pack()

        for widget in (self.card, self.label):
            widget.bind('<ButtonPress-1>', self._start_drag)
            widget.bind('<B1-Motion>', self._on_drag)
            widget.bind('<ButtonRelease-1>', self._stop_drag)

        self.set_position(x, y)
        self.window.withdraw()
        self._apply_click_through(True)

    def _resolve_pos(self, x: int, y: int) -> tuple[int, int]:
        """當 x < 0 時自動置中於螢幕上方安全位置。"""
        if int(x) < 0:
            screen_w = max(800, int(self.root.winfo_screenwidth()))
            pos_x = max(20, (screen_w - 340) // 2)
        else:
            pos_x = int(x)
        return pos_x, int(y)

    def set_position(self, x: int, y: int):
        """設定浮層左上角螢幕座標。"""
        if not self.window.winfo_exists():
            return
        px, py = self._resolve_pos(x, y)
        self.window.geometry(f'+{px}+{py}')

    def _apply_click_through(self, enable: bool):
        """透過 Win32 延伸視窗樣式切換滑鼠點擊穿透，避免擋到魔獸選怪與轉視角。"""
        if os.name != 'nt' or not self.window.winfo_exists():
            return
        try:
            self.window.update_idletasks()
            user = ctypes.WinDLL('user32', use_last_error=True)
            hwnd = user.GetParent(self.window.winfo_id()) or self.window.winfo_id()
            get_long = getattr(user, 'GetWindowLongPtrW', None) or user.GetWindowLongW
            set_long = getattr(user, 'SetWindowLongPtrW', None) or user.SetWindowLongW
            long_ptr = ctypes.c_ssize_t

            get_long.argtypes = [wintypes.HWND, ctypes.c_int]
            get_long.restype = long_ptr
            set_long.argtypes = [wintypes.HWND, ctypes.c_int, long_ptr]
            set_long.restype = long_ptr
            user.SetWindowPos.argtypes = [
                wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int,
                ctypes.c_int, ctypes.c_int, ctypes.c_uint,
            ]
            user.SetWindowPos.restype = wintypes.BOOL

            style = int(get_long(hwnd, self._GWL_EXSTYLE))
            if enable:
                new_style = style | self._WS_EX_LAYERED | self._WS_EX_TRANSPARENT
            else:
                new_style = (style | self._WS_EX_LAYERED) & ~self._WS_EX_TRANSPARENT
            set_long(hwnd, self._GWL_EXSTYLE, new_style)
            flags = self._SWP_NOMOVE | self._SWP_NOSIZE | self._SWP_NOZORDER | self._SWP_FRAMECHANGED
            user.SetWindowPos(hwnd, 0, 0, 0, 0, 0, flags)
        except Exception as exc:
            if not self._click_through_error_logged:
                self._click_through_error_logged = True
                print(f'⚠️ AoE 浮層點擊穿透設定失敗：{exc}')

    def _start_drag(self, event):
        if not self._unlocked:
            return
        self._drag_x = event.x
        self._drag_y = event.y

    def _on_drag(self, event):
        if not self._unlocked or not self.window.winfo_exists():
            return
        nx = self.window.winfo_x() + (event.x - self._drag_x)
        ny = self.window.winfo_y() + (event.y - self._drag_y)
        self.window.geometry(f'+{nx}+{ny}')

    def _stop_drag(self, _event):
        if not self._unlocked or not self.window.winfo_exists():
            return
        if self._on_position_changed is not None:
            self._on_position_changed(int(self.window.winfo_x()), int(self.window.winfo_y()))

    def _render(self, text: str, bg: str, border: str):
        """更新字標文字與配色，並確保顯示於最上層。"""
        if not self.window.winfo_exists():
            return
        self.window.configure(bg=bg)
        self.card.configure(bg=bg, highlightbackground=border, cursor='fleur' if self._unlocked else '')
        self.label.configure(text=text, bg=bg, cursor='fleur' if self._unlocked else '')
        if not self._visible:
            self.window.deiconify()
            self._visible = True
        self.window.attributes('-topmost', True)
        self.window.lift()
        self._apply_click_through(not self._unlocked)

    def set_unlocked(self, unlocked: bool):
        """切換「解鎖拖曳位置」與「鎖定點擊穿透」模式。"""
        self._unlocked = bool(unlocked)
        if not self.window.winfo_exists():
            return
        if self._unlocked:
            self._render('✥ 拖曳調整 AoE 提示位置（調整後請鎖定）', '#1e3a8a', '#38bdf8')
        else:
            self._apply_click_through(True)
            self.hide()

    def hide(self):
        """隱藏浮層（解鎖拖曳時保持顯示以便調整）。"""
        if self._unlocked or not self.window.winfo_exists():
            return
        if self._visible:
            self.window.withdraw()
            self._visible = False

    def update_status(self, snapshot: dict, overlay_enabled: bool = True):
        """依狀態機快照即時更新浮層內容或自動隱藏。"""
        if not self.window.winfo_exists():
            return
        if self._unlocked:
            self._render('✥ 拖曳調整 AoE 提示位置（調整後請鎖定）', '#1e3a8a', '#38bdf8')
            return
        if not overlay_enabled or not snapshot.get('active'):
            self.hide()
            return

        hotkey = snapshot.get('hotkey', 'F7')
        if snapshot.get('tab_exhausted'):
            text = f'⚠️ AOE 模式｜自動換目標達上限，請手動選怪（{hotkey} 切回）'
            bg, border = '#991b1b', '#fbbf24'
        elif snapshot.get('tab_pending'):
            attempts = snapshot.get('tab_attempts', 0)
            limit = snapshot.get('tab_max_attempts', 4)
            text = f'🔄 AOE 模式｜自動換目標中 ({attempts}/{limit})'
            bg, border = '#c2410c', '#fdba74'
        elif snapshot.get('auto_tab'):
            tab_key = snapshot.get('tab_key', 'f11')
            text = f'🔥 AOE 模式 ON｜{hotkey} 切回單體｜換目標[{tab_key}]'
            bg, border = '#9a3412', '#fb923c'
        else:
            text = f'🔥 AOE 模式 ON｜{hotkey} 切回單體'
            bg, border = '#9a3412', '#fb923c'

        self._render(text, bg, border)

    def close(self):
        """安全銷毀浮層視窗。"""
        try:
            if self.window.winfo_exists():
                self.window.destroy()
        except self._tk.TclError:
            pass
