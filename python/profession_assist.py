"""專業輔助模組（首波：戰後自動拾取＋順便自動剝皮，支援非阻塞狀態機與安全中斷）。

設計原則：
1. 僅在戰鬥結束（Node_Combat 從 True 轉為 False，且該場戰鬥持續 >= min_combat_s）後才排程執行。
2. 全程非阻塞（純時間戳推進），絕對不 sleep 卡住 100Hz 偵測迴圈。
3. 一旦重新進入戰鬥（Node_Combat == True），立刻中止所有剩餘拾取／剝皮排程，優先讓位給戰鬥輸出。
4. 支援互動鍵（預設 f，搭配遊戲「自動拾取」）依序送出「拾取 → 等待 → 剝皮（可設次數）」。
"""

from __future__ import annotations

import copy
import threading
import time
from typing import Any, Callable


DEFAULT_PROFESSION_ASSIST: dict[str, Any] = {
    'auto_loot': False,
    'auto_skin': False,
    'interact_key': 'f',
    'skin_key': '',          # 留空＝沿用互動鍵（推薦）；也可填專用鍵位
    'loot_delay_ms': 650,
    'skin_delay_ms': 950,
    'skin_interval_ms': 1850,
    'skin_attempts': 1,
    'min_combat_s': 1.5,
    # 採集後自動上坐騎
    'mount_key': '',
    'gather_cast_ms': 2400,
    # 全專業批量加工／分解／開箱節拍器
    'batch_preset': 'enchanting',
    'batch_key': '0',
    'batch_count': 20,
    'batch_interval_ms': 2200,
}

# 全 13 專業 + 通用開箱預設表（含建議間隔與魔獸 12.1 繁中巨集範本）
PROFESSION_PRESETS: dict[str, dict[str, Any]] = {
    'enchanting': {
        'label': '✨ 附魔：分解綠藍裝 (Disenchant)',
        'interval_ms': 2200,
        'macro': '#showtooltip 分解\n/cast 分解\n/use 0 1\n/run -- 可搭配附魔清單插件或指定背包格逐件分解',
        'note': '每次間隔約 2.2 秒，適合把同批待拆裝備依序放進對應背包格批量分解。',
    },
    'jewelcrafting': {
        'label': '💎 珠寶：批量勘探礦石 (Prospecting)',
        'interval_ms': 2200,
        'macro': '#showtooltip 勘探\n/cast 勘探\n/use 礦石名稱',
        'note': '請將「礦石名稱」換成你要勘探的礦石；批量勘探亦可用單鍵節拍。',
    },
    'inscription': {
        'label': '📜 銘文：批量研磨草藥 (Milling)',
        'interval_ms': 2200,
        'macro': '#showtooltip 研磨\n/cast 研磨\n/use 草藥名稱',
        'note': '請將「草藥名稱」換成目標草藥，適合消化大批舊版或零散草藥。',
    },
    'engineering': {
        'label': '⚙️ 工程：拆解廢料／開零件 (Salvage)',
        'interval_ms': 2200,
        'macro': '/use 一堆廢料\n/use 工程零件箱',
        'note': '適合連續拆解廢料堆或工程可開啟戰利品箱。',
    },
    'tailoring': {
        'label': '🧵 裁縫：拆布／重複加工 (Unravel)',
        'interval_ms': 2200,
        'macro': '#showtooltip 拆解\n/cast 拆解\n/use 布料名稱',
        'note': '適合無法一次全自動拆完的布料或批量製捲。',
    },
    'blacksmithing': {
        'label': '🔨 鍛造：批量精煉／開材料箱',
        'interval_ms': 2300,
        'macro': '/use 鍛造材料箱',
        'note': '搭配「全部製造」按鈕之外的手動重複開啟／加工動作。',
    },
    'leatherworking': {
        'label': '🧤 製皮：批量加工／制皮補充',
        'interval_ms': 2300,
        'macro': '/use 製皮材料袋',
        'note': '戰後剝皮請用上方「戰後自動拾取＋剝皮」；此處適合開袋與重複加工。',
    },
    'alchemy': {
        'label': '🧪 鍊金：轉化／重複煉藥',
        'interval_ms': 2300,
        'macro': '/use 鍊金實驗包',
        'note': '可設好次數上限協助重複領悟或開啟鍊金材料袋。',
    },
    'cooking': {
        'label': '🍳 烹飪：批量開食材箱／料理',
        'interval_ms': 1800,
        'macro': '/use 食材補給箱',
        'note': '適合連開釣魚或任務給的食材袋。',
    },
    'mining': {
        'label': '⛏️ 採礦：互動採礦＋自動上坐騎',
        'interval_ms': 2500,
        'macro': '-- 採礦建議直接用「採集＋上坐騎」按鈕（互動鍵 f → 等 2.4 秒 → 坐騎鍵）',
        'note': '在遊戲「系統 → 控制」開啟互動鍵後，靠近礦點按一下即可開採並自動騎走。',
    },
    'herbalism': {
        'label': '🌿 草藥學：互動採草＋自動上坐騎',
        'interval_ms': 2500,
        'macro': '-- 草藥建議直接用「採集＋上坐騎」按鈕（互動鍵 f → 等 2.4 秒 → 坐騎鍵）',
        'note': '若已點出「騎馬採草」天賦，把坐騎延遲調小或只按互動鍵即可。',
    },
    'skinning': {
        'label': '🔪 剝皮：戰後自動拾取＋剝皮',
        'interval_ms': 1850,
        'macro': '-- 剝皮建議直接勾選上方「打完怪脫戰自動拾取＋順便自動剝皮」',
        'note': '打完怪脫戰自動按互動鍵拾取並補剝皮，進戰鬥立刻中止。',
    },
    'archaeology': {
        'label': '🏺 考古學：定時勘測 (Survey)',
        'interval_ms': 2400,
        'macro': '#showtooltip 勘測\n/cast 勘測',
        'note': '可搭配坐騎鍵進行點對點快速勘測。',
    },
    'lootbox': {
        'label': '🎁 通用：連開寶箱／蚌殼／清灰裝',
        'interval_ms': 1500,
        'macro': '/use 戰利品箱名稱\n/run for b=0,4 do for s=1,C_Container.GetContainerNumSlots(b) do local l=C_Container.GetContainerItemLink(b,s) if l and select(3,C_Item.GetItemInfo(l))==0 then C_Container.PickupContainerItem(b,s) DeleteCursorItem() end end end',
        'note': '連開箱子或安全清理灰色垃圾（使用清包前請確認背包沒有要賣商店的貴灰裝）。',
    },
}


def _clamp_int(val: Any, lo: int, hi: int, default: int) -> int:
    try:
        iv = int(val)
    except (TypeError, ValueError):
        return default
    return max(lo, min(hi, iv))


def _clamp_float(val: Any, lo: float, hi: float, default: float) -> float:
    try:
        fv = float(val)
    except (TypeError, ValueError):
        return default
    return max(lo, min(hi, fv))


def validate(raw: dict[str, Any] | None) -> dict[str, Any]:
    """驗證並夾限專業輔助設定，防止非法型別或極端延遲。"""
    src = raw if isinstance(raw, dict) else {}
    out = copy.deepcopy(DEFAULT_PROFESSION_ASSIST)
    out['auto_loot'] = bool(src.get('auto_loot', out['auto_loot']))
    out['auto_skin'] = bool(src.get('auto_skin', out['auto_skin']))
    ik = str(src.get('interact_key', out['interact_key']) or 'f').strip().lower()[:15]
    out['interact_key'] = ik or 'f'
    sk = str(src.get('skin_key', '') or '').strip().lower()[:15]
    out['skin_key'] = sk
    out['loot_delay_ms'] = _clamp_int(src.get('loot_delay_ms'), 150, 5000, out['loot_delay_ms'])
    out['skin_delay_ms'] = _clamp_int(src.get('skin_delay_ms'), 300, 5000, out['skin_delay_ms'])
    out['skin_interval_ms'] = _clamp_int(src.get('skin_interval_ms'), 600, 6000, out['skin_interval_ms'])
    out['skin_attempts'] = _clamp_int(src.get('skin_attempts'), 1, 5, out['skin_attempts'])
    out['min_combat_s'] = round(_clamp_float(src.get('min_combat_s'), 0.2, 30.0, out['min_combat_s']), 2)
    mk = str(src.get('mount_key', '') or '').strip().lower()[:15]
    out['mount_key'] = mk
    out['gather_cast_ms'] = _clamp_int(src.get('gather_cast_ms'), 800, 6000, out['gather_cast_ms'])
    bp = str(src.get('batch_preset', out['batch_preset']) or out['batch_preset']).strip()
    out['batch_preset'] = bp if bp in PROFESSION_PRESETS else out['batch_preset']
    bk = str(src.get('batch_key', out['batch_key']) or out['batch_key']).strip().lower()[:15]
    out['batch_key'] = bk or '0'
    out['batch_count'] = _clamp_int(src.get('batch_count'), 1, 500, out['batch_count'])
    out['batch_interval_ms'] = _clamp_int(src.get('batch_interval_ms'), 400, 15000, out['batch_interval_ms'])
    return out


class ProfessionAssistController:
    """戰後自動拾取與自動剝皮的非阻塞排程控制器。"""

    def __init__(self, config: dict[str, Any] | None = None):
        self.cfg = validate(config)
        self._in_combat: bool = False
        self._combat_started_at: float | None = None
        # 待執行動作佇列：list of (due_time, kind, key)
        self._queue: list[tuple[float, str, str]] = []

    def update_config(self, config: dict[str, Any] | None):
        self.cfg = validate(config)
        if not (self.cfg['auto_loot'] or self.cfg['auto_skin']):
            self._queue.clear()

    def reset(self):
        self._in_combat = False
        self._combat_started_at = None
        self._queue.clear()

    def _schedule_post_combat(self, now: float):
        self._queue.clear()
        do_loot = bool(self.cfg['auto_loot'])
        do_skin = bool(self.cfg['auto_skin'])
        if not (do_loot or do_skin):
            return

        ik = self.cfg['interact_key']
        sk = self.cfg['skin_key'] or ik
        cursor_t = now + (self.cfg['loot_delay_ms'] / 1000.0)

        if do_loot:
            self._queue.append((cursor_t, 'loot', ik))
            cursor_t += (self.cfg['skin_delay_ms'] / 1000.0)

        if do_skin:
            attempts = int(self.cfg['skin_attempts'])
            interval_s = self.cfg['skin_interval_ms'] / 1000.0
            for i in range(attempts):
                self._queue.append((cursor_t + i * interval_s, 'skin', sk))

    def step(self, *, in_combat: bool, moving: bool, now: float) -> tuple[dict[str, Any], str] | None:
        """推進狀態機：若到點且安全（脫戰、非移動中），回傳 (HID指令, 事件名)，否則回傳 None。"""
        if in_combat:
            if not self._in_combat:
                self._in_combat = True
                self._combat_started_at = now
            # 一旦重新進入戰鬥，立即取消所有剩餘拾取／剝皮排程
            if self._queue:
                self._queue.clear()
            return None

        # 偵測戰鬥結束（True -> False）
        if self._in_combat and not in_combat:
            dur = (now - self._combat_started_at) if self._combat_started_at is not None else 0.0
            self._in_combat = False
            self._combat_started_at = None
            if dur >= float(self.cfg['min_combat_s']):
                self._schedule_post_combat(now)

        if not self._queue:
            return None

        # 移動中不按互動鍵；若超時 8 秒仍在移動就自動放棄避免誤觸
        due_t, kind, key = self._queue[0]
        if now - due_t > 8.0:
            self._queue.clear()
            return None
        if moving or now < due_t:
            return None

        self._queue.pop(0)
        cmd = {'action': 'tap', 'key': key}
        return cmd, f'PROF_{kind.upper()}'


class BatchCraftRunner:
    """全專業通用安全計次節拍器（支援進度回報、達標自動停與隨時急停）。"""

    def __init__(
        self,
        sender: Callable[[dict[str, Any]], Any],
        *,
        on_progress: Callable[[int, int, bool], None] | None = None,
        sleep_fn: Callable[[float], None] = time.sleep,
    ):
        self.sender = sender
        self.on_progress = on_progress
        self.sleep_fn = sleep_fn
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self.running = False

    def start(self, key: str, count: int, interval_ms: int) -> bool:
        if self.running:
            return False
        k = str(key or '').strip().lower()[:15]
        if not k:
            return False
        total = _clamp_int(count, 1, 500, 20)
        wait_s = _clamp_int(interval_ms, 400, 15000, 2200) / 1000.0
        self._stop.clear()
        self.running = True

        def worker():
            done = 0
            try:
                for i in range(total):
                    if self._stop.is_set():
                        break
                    self.sender({'action': 'tap', 'key': k})
                    done = i + 1
                    if self.on_progress:
                        self.on_progress(done, total, False)
                    if done < total and not self._stop.is_set():
                        # 分小段 wait，確保按下急停時能在 50ms 內立即中止
                        self._stop.wait(wait_s)
            finally:
                self.running = False
                if self.on_progress:
                    self.on_progress(done, total, True)

        self._thread = threading.Thread(target=worker, name='prof-batch-runner', daemon=True)
        self._thread.start()
        return True

    def stop(self):
        self._stop.set()
        t = self._thread
        if t is not None and t.is_alive() and threading.current_thread() is not t:
            t.join(timeout=0.3)
        self.running = False


def run_gather_and_mount(
    sender: Callable[[dict[str, Any]], Any],
    interact_key: str,
    mount_key: str,
    cast_ms: int,
    *,
    on_done: Callable[[str], None] | None = None,
) -> threading.Thread | None:
    """非阻塞執行「按互動鍵採礦/採草 → 等讀條結束 → 按坐騎鍵」。"""
    ik = str(interact_key or 'f').strip().lower()[:15]
    mk = str(mount_key or '').strip().lower()[:15]
    if not ik:
        return None
    wait_s = _clamp_int(cast_ms, 800, 6000, 2400) / 1000.0

    def worker():
        sender({'action': 'tap', 'key': ik})
        if mk:
            time.sleep(wait_s)
            sender({'action': 'tap', 'key': mk})
            if on_done:
                on_done(f'已送出採集鍵 ({ik}) → 等待 {wait_s:.1f}s → 已按坐騎鍵 ({mk})')
        elif on_done:
            on_done(f'已送出採集鍵 ({ik})（未設定坐騎鍵，略過上坐騎）')

    t = threading.Thread(target=worker, name='prof-gather-mount', daemon=True)
    t.start()
    return t
