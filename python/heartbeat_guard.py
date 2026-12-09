"""插件心跳監控：ESP32AssistBlocks v4.1 心跳色塊停止閃爍時，暫停所有送鍵。

插件每完成一輪色塊更新（約每 50ms），就把心跳色塊在白 (255,255,255) 與橘 (255,128,0)
之間切換一次。插件出錯、卡住、被關閉、遊戲畫面凍結或被其他視窗擋住時，心跳就不會再變化；
這時所有色塊都可能停在舊狀態（包括綠燈），因此一律停止送鍵。

判斷原則（不確定就不按）：
- 取樣顏色必須是白或橘其中之一，而且最近 timeout_ms 內有變化過，才算「插件正常」。
- 一開始還沒看到任何變化前，也視為「不正常」，不送鍵。
- 注意：「目標」色塊也是白色，所以只看顏色不夠，一定要看到白、橘交替。

設定放在 profile 的 global.heartbeat_guard，未設定時使用 DEFAULT_HEARTBEAT_GUARD。
"""
import copy

WHITE = (255, 255, 255)
ORANGE = (255, 128, 0)

DEFAULT_HEARTBEAT_GUARD = {
    'enabled': True,
    # 插件心跳色塊中心點（與插件 /eab 顯示的座標相同）
    'x': 392,
    'y': 166,
    'sample_mode': '3x3',
    'tolerance': 40,
    # 超過這個時間沒看到白／橘交替，就判定插件停止更新（預設 1000ms，兼顧安全與掉幀容錯）
    'timeout_ms': 1000,
}

_SAMPLE_SIZES = {'single_pixel': 1, '3x3': 3, '5x5': 5}


def validate(raw):
    cfg = copy.deepcopy(DEFAULT_HEARTBEAT_GUARD)
    if raw is None:
        return cfg
    if not isinstance(raw, dict):
        raise ValueError('heartbeat_guard 必須是物件')
    unknown = set(raw) - set(DEFAULT_HEARTBEAT_GUARD)
    if unknown:
        raise ValueError('heartbeat_guard 有未知欄位：' + ', '.join(sorted(unknown)))
    cfg.update(raw)
    if type(cfg['enabled']) is not bool:
        raise ValueError('heartbeat_guard.enabled 必須是 true 或 false')
    for key in ('x', 'y', 'tolerance', 'timeout_ms'):
        if type(cfg[key]) is not int:
            raise ValueError(f'heartbeat_guard.{key} 必須是整數')
    if not -100000 <= cfg['x'] <= 100000 or not -100000 <= cfg['y'] <= 100000:
        raise ValueError('heartbeat_guard 座標超出範圍')
    if not 0 <= cfg['tolerance'] <= 100:
        raise ValueError('heartbeat_guard.tolerance 需介於 0–100')
    if not 100 <= cfg['timeout_ms'] <= 5000:
        raise ValueError('heartbeat_guard.timeout_ms 需介於 100–5000')
    if cfg['sample_mode'] not in _SAMPLE_SIZES:
        raise ValueError('heartbeat_guard.sample_mode 需為 single_pixel、3x3 或 5x5')
    return cfg


def _near(rgb, ref, tol):
    return all(abs(int(a) - b) <= tol for a, b in zip(rgb, ref))


def classify(pixels, tolerance):
    """多數像素為白 → 'white'；多數為橘 → 'orange'；否則 'other'。"""
    if not pixels:
        return 'other'
    white = sum(_near(p, WHITE, tolerance) for p in pixels)
    orange = sum(_near(p, ORANGE, tolerance) for p in pixels)
    need = len(pixels) // 2 + 1
    if white >= need:
        return 'white'
    if orange >= need:
        return 'orange'
    return 'other'


class HeartbeatMonitor:
    """每次掃描呼叫 observe()；回傳 (alive, detail, events)。不送鍵、不碰 GUI。"""

    def __init__(self, cfg, clock):
        self.cfg = validate(cfg)
        self.clock = clock
        self.enabled = self.cfg['enabled']
        self.reset()

    def reset(self):
        self.last_color = None
        self.last_change = None
        self.started = None
        self.state = 'waiting'  # waiting / alive / lost
        self.lost_reported = False

    def observe(self, vision):
        now = self.clock()
        if self.started is None:
            self.started = now
        size = _SAMPLE_SIZES[self.cfg['sample_mode']]
        pixels = vision.get_region_rgb(self.cfg['x'], self.cfg['y'], size)
        color = classify(pixels, self.cfg['tolerance'])

        if color in ('white', 'orange') and self.last_color in ('white', 'orange') and color != self.last_color:
            self.last_change = now
        self.last_color = color

        timeout = self.cfg['timeout_ms'] / 1000.0
        alive = (
            color in ('white', 'orange')
            and self.last_change is not None
            and now - self.last_change <= timeout
        )

        events = []
        if alive:
            if self.state != 'alive':
                events.append({'event': 'HEARTBEAT_OK', 'recovered': self.state == 'lost'})
            self.state = 'alive'
            self.lost_reported = False
        else:
            if self.state == 'alive':
                self.state = 'lost'
                events.append({'event': 'HEARTBEAT_LOST', 'reason': self._reason(color, now), 'was_alive': True})
                self.lost_reported = True
            elif not self.lost_reported and now - self.started > timeout:
                # 啟動後一直等不到心跳：只通知一次
                self.state = 'lost'
                events.append({'event': 'HEARTBEAT_LOST', 'reason': self._reason(color, now), 'was_alive': False})
                self.lost_reported = True

        middle = pixels[len(pixels) // 2] if pixels else (0, 0, 0)
        detail = {
            'color': color,
            'actual_rgb': list(middle),
            'state': self.state,
            'ms_since_change': None if self.last_change is None else round((now - self.last_change) * 1000),
        }
        return alive, detail, events

    def _reason(self, color, now):
        if color == 'other':
            return f"心跳色塊位置 ({self.cfg['x']},{self.cfg['y']}) 看不到白／橘色（插件未啟用 v4.1、位置不對或被擋住）"
        if self.last_change is None:
            return '心跳色塊沒有閃爍（插件可能沒有更新）'
        return f"心跳已 {round((now - self.last_change) * 1000)}ms 沒有變化（插件停止更新或畫面凍結）"
