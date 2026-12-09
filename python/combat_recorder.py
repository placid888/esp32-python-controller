"""戰鬥紀錄器：把偵測主迴圈的燈號、選鍵、送鍵與 ESP32 回覆，依「一場戰鬥一個檔」寫進 diagnostics/combat_logs。

設計重點
- 熱路徑（偵測執行緒，約 100Hz）只做「跟上一筆比有沒有變」與 put_nowait，不碰檔案、不等待。
- 寫檔、切分戰鬥、刪舊檔全部在背景執行緒。
- 佇列滿了就丟掉並計數，紀錄失敗絕不能影響送鍵（和 DetectorWorker.emit 相同原則）。
- 戰鬥起點：Node_Combat 亮起（沒啟用戰鬥節點時改用 Node_Target）；離開戰鬥超過 end_grace_s 秒才算結束。

檔案格式（JSON Lines，t 為該場開始後的秒數）
  {"type":"meta", ...}                  戰鬥開始時的設定（職業、專精、順位、各鍵技能名稱）
  {"type":"frame","t":..,"lit":[..],"chosen":..,"blocked":{..},"priority":[..],"gate":..,"cast":..}
  {"type":"dispatch","t":..,"source":..,"key":..,"queued":..,"delay_ms":..,"sched_err_ms":..}
  {"type":"ack","t":..,"status":..,"action":..,"msg":..}
  {"type":"end","t":..,"reason":..,"dropped":..}
"""
import json
import queue
import threading
import time
from datetime import datetime
from pathlib import Path

from skill_model import ALL_SKILL_KEYS

DEFAULT_KEEP_FILES = 0  # 0 = 不限制保留場數（可由介面自訂或手動歸零）
QUEUE_SIZE = 8192


def _short_reason(reason):
    """把 DecisionEngine.arbitration 的原因字串縮成穩定的分類代碼（報告用）。"""
    r = str(reason or '')
    if r.startswith('blocked_by_priority'):
        return 'priority'
    if r.startswith('cooldown_lock'):
        return 'lock'
    if r in ('blocked_by_Target', 'waiting_for_combat'):
        return 'gate'
    if r == 'selected_wait_delay':
        return 'delay'
    return r or 'unknown'


class CombatRecorder:
    def __init__(self, directory, clock=time.monotonic, wall=time.time, end_grace_s=3.0,
                 keep_files=DEFAULT_KEEP_FILES, start_thread=True, combatlog_tailer=None):
        self.directory = Path(directory)
        self.clock = clock
        self.wall = wall
        self.end_grace_s = float(end_grace_s)
        self.keep_files = int(keep_files)
        self.combatlog_tailer = combatlog_tailer
        self.last_combatlog = None
        self._pending_lcd_summary = None
        self.meta = {}
        self.dropped = 0
        self._q = queue.Queue(maxsize=QUEUE_SIZE)
        self._last_frame_key = None
        self._stop = threading.Event()
        self._thread = None
        # 背景執行緒狀態
        self._file = None
        self._path = None
        self._fight_t0 = None
        self._inactive_since = None
        self.finished_paths = []
        if start_thread:
            self._thread = threading.Thread(target=self._run, name='combat-recorder', daemon=True)
            self._thread.start()

    # ------------------------------------------------------------ 熱路徑（偵測執行緒）
    def set_meta(self, **meta):
        """GUI 在開始監控時設定一次；之後每場戰鬥的檔頭都會帶這份資料。"""
        self.meta = dict(meta)

    def _put(self, item):
        try:
            self._q.put_nowait(item)
        except queue.Full:
            self.dropped += 1

    def frame(self, t, *, active, gate, lit, chosen, arbitration, priority, casting=False, aoe=False, reason='',
              moving=False):
        """每輪偵測呼叫一次；只有內容改變時才排入佇列。"""
        lit_keys = tuple(ALL_SKILL_KEYS.get(n, n) for n in priority if n in lit)
        blocked = tuple(sorted((ALL_SKILL_KEYS.get(n, n), _short_reason(arbitration.get(n)))
                               for n in priority if n in lit and n != chosen))
        chosen_key = ALL_SKILL_KEYS.get(chosen) if chosen else None
        prio_keys = tuple(ALL_SKILL_KEYS.get(n, n) for n in priority)
        key = (bool(active), bool(gate), lit_keys, chosen_key, blocked, prio_keys, bool(casting), bool(aoe), reason,
               bool(moving))
        if key == self._last_frame_key:
            return
        self._last_frame_key = key
        self._put(('frame', t, {
            'active': bool(active), 'gate': bool(gate), 'lit': list(lit_keys), 'chosen': chosen_key,
            'blocked': dict(blocked), 'priority': list(prio_keys), 'cast': bool(casting), 'aoe': bool(aoe),
            'reason': reason, 'moving': bool(moving),
        }))

    def dispatch(self, t, *, source, key, queued, delay_ms=0, sched_err_ms=0.0):
        self._put(('dispatch', t, {
            'source': str(source), 'key': str(key) if key is not None else None, 'queued': bool(queued),
            'delay_ms': int(delay_ms or 0), 'sched_err_ms': round(float(sched_err_ms or 0.0), 2),
        }))

    # ------------------------------------------------------------ Tk 執行緒
    def ack(self, t, reply):
        if not isinstance(reply, dict):
            return
        self._put(('ack', t, {'status': reply.get('status'), 'action': reply.get('action'), 'msg': reply.get('msg')}))

    def damage(self, summary):
        """插件脫戰後的傷害結算（damage_strip.Collector 收齊後呼叫）。戰鬥檔已關閉就補寫到剛結束的那一場。"""
        if isinstance(summary, dict):
            self._put(('damage', self.clock(), dict(summary)))

    def close(self, reason='monitor_stop', timeout=2.0):
        self._put(('close', self.clock(), {'reason': reason}))
        self._stop.set()
        if self._thread is not None:
            self._thread.join(timeout=timeout)

    # ------------------------------------------------------------ 背景執行緒
    def _run(self):
        while True:
            try:
                item = self._q.get(timeout=0.25)
            except queue.Empty:
                if self._stop.is_set():
                    break
                self._check_idle(self.clock())
                continue
            try:
                if self.process(item):
                    break
            except Exception:
                # 紀錄器本身出錯：放棄這一場，不影響主程式
                self._close_file('recorder_error')
        self._close_file('monitor_stop')

    def process(self, item):
        """處理一筆紀錄；回傳 True 表示收到 close。測試可直接呼叫（start_thread=False）。"""
        kind, t, data = item
        if kind == 'close':
            self._close_file(data.get('reason', 'monitor_stop'))
            return True
        if kind == 'damage':
            self._write_damage(data)
            return False
        if kind == 'frame':
            if data['active']:
                self._inactive_since = None
                if self._file is None:
                    self._open_file(t)
            elif self._file is not None:
                if self._inactive_since is None:
                    self._inactive_since = t
                elif t - self._inactive_since >= self.end_grace_s:
                    self._write(kind, t, data)
                    self._close_file('combat_end', t)
                    return False
        else:
            self._check_idle(t)
        if self._file is not None:
            self._write(kind, t, data)
        return False

    def _write_damage(self, data):
        rec = {'type': 'damage', **data}
        line = json.dumps(rec, ensure_ascii=False, separators=(',', ':')) + '\n'
        if self._file is not None:
            self._file.write(line)
        elif self.finished_paths:
            with Path(self.finished_paths[-1]).open('a', encoding='utf-8') as f:
                f.write(line)

    def _check_idle(self, now):
        if self._file is not None and self._inactive_since is not None and now - self._inactive_since >= self.end_grace_s:
            self._close_file('combat_end', now)

    def _open_file(self, t):
        self.directory.mkdir(parents=True, exist_ok=True)
        stamp = datetime.fromtimestamp(self.wall()).strftime('%Y%m%d_%H%M%S')
        path = self.directory / f'fight_{stamp}.jsonl'
        n = 1
        while path.exists():
            n += 1
            path = self.directory / f'fight_{stamp}_{n}.jsonl'
        self._file = path.open('w', encoding='utf-8')
        self._path = path
        self._fight_t0 = t
        self._inactive_since = None
        self._dropped_at_start = self.dropped
        header = {'type': 'meta', 'started_at': datetime.fromtimestamp(self.wall()).isoformat(timespec='seconds'),
                  **self.meta}
        self._file.write(json.dumps(header, ensure_ascii=False, separators=(',', ':')) + '\n')
        if self.combatlog_tailer is not None:
            try:
                self.combatlog_tailer.mark_fight_start()
            except Exception:
                pass

    def _write(self, kind, t, data):
        rec = {'type': kind, 't': round(t - self._fight_t0, 3), **data}
        self._file.write(json.dumps(rec, ensure_ascii=False, separators=(',', ':')) + '\n')

    def _close_file(self, reason, t=None):
        if self._file is None:
            return
        try:
            end_t = (self._inactive_since if self._inactive_since is not None else (t if t is not None else self.clock()))
            if self.combatlog_tailer is not None:
                try:
                    cl_summary = self.combatlog_tailer.collect_since_start()
                    if isinstance(cl_summary, dict):
                        self.last_combatlog = cl_summary
                        dur = max(0.5, end_t - self._fight_t0)
                        total_done = float(cl_summary.get('total_done') or 0)
                        self._pending_lcd_summary = (
                            {'total': int(round(total_done)), 'dps': total_done / dur, 'duration': dur, 'readable': True},
                            cl_summary,
                        )
                        cl_rec = {'type': 'combatlog', **cl_summary}
                        self._file.write(json.dumps(cl_rec, ensure_ascii=False, separators=(',', ':')) + '\n')
                except Exception:
                    pass
            rec = {'type': 'end', 't': round(max(0.0, end_t - self._fight_t0), 3), 'reason': reason,
                   'dropped': self.dropped - getattr(self, '_dropped_at_start', 0)}
            self._file.write(json.dumps(rec, ensure_ascii=False, separators=(',', ':')) + '\n')
            self._file.close()
            self.finished_paths.append(self._path)
        finally:
            self._file = None
            self._path = None
            self._inactive_since = None
            self._prune()

    def pop_pending_lcd_summary(self):
        """取出待推播至 ESP32 LCD 的戰鬥紀錄結算 (summary_dict, combatlog_dict)。"""
        item = getattr(self, '_pending_lcd_summary', None)
        self._pending_lcd_summary = None
        return item

    def _prune(self):
        try:
            files = sorted(self.directory.glob('fight_*.jsonl'), key=lambda p: p.stat().st_mtime)
            for old in files[:-self.keep_files] if self.keep_files > 0 else []:
                old.unlink(missing_ok=True)
        except OSError:
            pass
