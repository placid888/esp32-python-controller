"""Priority-selected repeat, one in-flight event, per-skill anti-spam cooldown, freshly timed after each dispatch."""
import random
import time
from skill_model import AOE_ZONE_SLOTS, SKILL_PRIORITY, TACTICAL_SKILL_SLOTS, skill_command

# 送出後同一技能的防連發鎖定（毫秒）。節點沒設定時使用此值。
# 色塊在按鍵後通常還會亮 50–300ms（插件每 50ms 更新＋遊戲延遲），沒有鎖定會重複送同一個鍵。
# 400ms 對應 WoW 預設的施法佇列視窗（SpellQueueWindow=400）：在公共冷卻最後 400ms 內按下會排隊，
# 冷卻一結束就施放，所以不會少放技能。模擬比較 150–400ms，400ms 是唯一在「有／沒有施法佇列」
# 兩種情況下都保住全部高優先技能的值。請勿把遊戲的 SpellQueueWindow 設成 0。
# 節點明確設定的值（含 0）優先。
DEFAULT_POST_DISPATCH_COOLDOWN_MS = 400


class DecisionEngine:
    def __init__(self, clock=time.monotonic, randint=random.randint):
        self.clock = clock
        self.randint = randint
        self.reset()

    def reset(self):
        self.states = {}
        self.latched = {}
        self.pending = {}
        self.chosen_skill = None
        self.arbitration = {}
        self._inflight = None
        self._bounds = {}
        self._cooldown_ms = {}
        self.cooldown_until = {}

    def _arm(self, name):
        low, high = self._bounds[name]
        if low < 1 or high < low:
            raise ValueError('重複模式需要 1 <= Min Delay <= Max Delay，避免零延遲 HID spam')
        delay = self.randint(low, high)
        self.pending[name] = (self.clock() + delay / 1000.0, skill_command(name), delay)

    def cooldown_remaining_ms(self, name, now=None) -> int:
        """回傳指定技能剩餘的送出後防連發冷卻毫秒數（0 表示可施放）。"""
        t = self.clock() if now is None else float(now)
        until = self.cooldown_until.get(name, 0.0)
        if until <= t:
            return 0
        return max(1, int((until - t) * 1000))

    def observe(self, conditions, nodes, combat_mode='auto', skill_priority=None):
        now = self.clock()
        gate = bool(nodes.get('Node_Target', {}).get('enabled', False) and conditions.get('Node_Target', False))
        self.states['Node_Target'] = gate
        combat = bool(nodes.get('Node_Combat', {}).get('enabled', False) and conditions.get('Node_Combat', False))
        self.states['Node_Combat'] = combat
        gate = bool(gate and (combat_mode == 'auto' or (combat_mode == 'manual_first_hit' and combat)))
        self.states['Skill_Gate'] = gate
        base_priority = tuple(skill_priority) if skill_priority else SKILL_PRIORITY
        # 第二排有啟用的格子（核心擴充、驅散控場機動）自動排在第一排輸出之前；
        # AoE 區（S1~S3）例外：只有群怪模式把它們放進優先順序時才會按，單體時不按
        tactical_active = tuple(
            name for name in TACTICAL_SKILL_SLOTS
            if name not in base_priority and name not in AOE_ZONE_SLOTS and nodes.get(name, {}).get('enabled', False)
        )
        priority = tactical_active + base_priority

        eligible = []
        cooldown_rem = {}
        for name in priority:
            n = nodes.get(name, {})
            raw_cd = n.get('post_dispatch_cooldown_ms', DEFAULT_POST_DISPATCH_COOLDOWN_MS)
            cd_ms = int(raw_cd) if isinstance(raw_cd, (int, float)) and 0 <= raw_cd <= 60000 else DEFAULT_POST_DISPATCH_COOLDOWN_MS
            self._cooldown_ms[name] = cd_ms
            self._bounds[name] = (n.get('min_delay', 25), n.get('max_delay', 60))

            rem = self.cooldown_remaining_ms(name, now=now)
            cooldown_rem[name] = rem
            active = bool(gate and n.get('enabled', False) and conditions.get(name, False) and rem == 0)
            self.states[name] = active
            if active:
                eligible.append(name)

        chosen = eligible[0] if eligible else None
        if set(self.pending) != (set([chosen]) if chosen else set()):
            self.pending.clear()
        self.chosen_skill = chosen
        if chosen and chosen not in self.pending and self._inflight is None:
            self._arm(chosen)

        arb = {}
        for name in priority:
            if not gate:
                arb[name] = 'blocked_by_Target' if not self.states['Node_Target'] else 'waiting_for_combat'
            elif not nodes.get(name, {}).get('enabled', False):
                arb[name] = 'disabled'
            elif not conditions.get(name, False):
                arb[name] = 'own_condition_false'
            elif cooldown_rem[name] > 0:
                arb[name] = f'cooldown_lock_remaining_ms={cooldown_rem[name]}'
            elif name == chosen:
                arb[name] = 'selected_wait_delay'
            else:
                arb[name] = 'blocked_by_priority=' + str(chosen)
        self.arbitration = arb

    def is_due(self):
        return bool(self.pending and self.clock() >= next(iter(self.pending.values()))[0])

    def poll(self):
        if self._inflight is not None or not self.is_due():
            return []
        name, (deadline, command, delay) = next(iter(self.pending.items()))
        self.pending.clear()
        if not self.states.get('Skill_Gate', False) or not self.states.get(name, False) or name != self.chosen_skill:
            return []
        self._inflight = name
        return [{'node': name, 'command': skill_command(name), 'delay_ms': delay}]

    def complete_dispatch(self, name):
        # 送出後啟動該技能的防連發冷卻鎖（若 >0），消除遊戲色塊未及時熄滅的空窗期連發
        if self._inflight != name:
            return
        self._inflight = None
        cd_ms = self._cooldown_ms.get(name, 0)
        if cd_ms > 0:
            self.cooldown_until[name] = self.clock() + cd_ms / 1000.0
            return
        if self.states.get('Skill_Gate', False) and self.chosen_skill == name and self.states.get(name, False):
            self._arm(name)


def node_matches(rgb, node):
    r, g, b = (int(v) for v in rgb)
    if not node['enabled']:
        return False
    if node['mode'] == 'color':
        return all(abs(a - node[k]) <= node[k_tol] for a, k, k_tol in ((r, 'r', 'tolerance'), (g, 'g', 'tolerance'), (b, 'b', 'tolerance')))
    value = r if node['mode'] == 'red' else (r + g + b) / 3
    return value > node['threshold']
