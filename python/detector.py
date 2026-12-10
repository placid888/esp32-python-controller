"""Deadline worker. No Tk, file writes, ACK waits, or GUI callbacks in hot path."""
import copy, queue, threading, time
from aoe_mode import AoeTargetController, sample_auto_block, validate as validate_aoe_mode
from cast_guard import allow_key_set, sample_cast_guard, validate as validate_cast_guard
from boss_priority import sample_boss_node, validate as validate_boss_priority
from party_healer import PartyBarScanner, PartyHealerEngine, validate as validate_party_healer
from dispel_guard import DispelGuardEngine, sample_dispel_guard, validate as validate_dispel_guard
from reflex_guard import (
    ReflexGuardEngine,
    sample_reflex_lowhp,
    sample_reflex_interrupt,
    validate as validate_reflex_guard,
)
from decision import DecisionEngine, node_matches
from heartbeat_guard import HeartbeatMonitor
from identity_guard import IdentityMonitor
import priority_boost
from mark_icon import (
    DEFAULT_ICON_ROI,
    DEFAULT_ICON_SIZE,
    DEFAULT_ICON_THRESHOLD,
    MarkIconDetector,
)
from mark_opener import OpenerMark, mark_settings, MARK_SPELL_ID
import profession_assist
from skill_model import SKILL_PRIORITY, ALL_SKILL_SLOTS, skill_command, normalize_skill_priority

def sample_node(vision, node, pixels=None):
    size={'single_pixel':1,'3x3':3,'5x5':5}[node.get('sample_mode','single_pixel')]
    coordinate_mode=node.get('coordinate_mode','desktop_absolute')
    metadata={}
    if coordinate_mode=='wow_client':
        # Exceptions must propagate to worker.run -> DETECTOR_ERROR / STOPPED.
        # Do NOT turn an invalid Mark sample into False (which could request a cast).
        pixels,metadata=vision.get_node_pixels(node,size)
    elif coordinate_mode=='desktop_absolute':
        if pixels is None:pixels=vision.get_region_rgb(node['x'],node['y'],size)
    else:raise ValueError('Unknown coordinate_mode')
    hits=sum(node_matches(rgb,node) for rgb in pixels)
    ratio=hits/len(pixels)
    return ratio>=node.get('match_ratio',.30), {'actual_rgb':list(pixels[len(pixels)//2]),
        'brightness':sum(pixels[len(pixels)//2])/3, 'matching_pixels':hits,
        'total_pixels':len(pixels),'ratio':ratio,'mode':node['mode'],**metadata}

class DetectorWorker:
    def __init__(self,nodes,sender,vision_factory,interval=.025,clock=time.monotonic,combat_mode='auto',hunter_mark_mode='off',hunter_mark_key='3',hunter_mark_retry_ms=500,hunter_mark_max_attempts=2,hunter_mark_detect_mode='both',hunter_mark_icon_roi=DEFAULT_ICON_ROI,hunter_mark_icon_size=DEFAULT_ICON_SIZE,hunter_mark_icon_threshold=DEFAULT_ICON_THRESHOLD,mark_icon_detector=None,cast_guard=None,mark_trace=None,output_observer=None,skill_priority=None,boss_priority=None,aoe_mode=None,aoe_controller=None,party_healer=None,dispel_guard=None,reflex_guard=None,heartbeat_guard=None,priority_boosts=None,combat_recorder=None,identity_guard=None,expected_identity=None,profession_assist_cfg=None):
        if combat_mode not in ('auto','manual_first_hit'):raise ValueError('Unknown combat_mode')
        self.cast_guard=validate_cast_guard(cast_guard)
        self.cast_allow_keys=allow_key_set(self.cast_guard)
        self.boss_priority=validate_boss_priority(boss_priority)
        self.boss_skill_priority=tuple(self.boss_priority['skill_priority'])
        self.dispel_guard=validate_dispel_guard(dispel_guard)
        self.dispel_engine=DispelGuardEngine(self.dispel_guard,clock=clock)
        # 緊急反射層（自身低血量保命 > 自動斷法），高於驅散與一般輸出優先插隊
        self.reflex_guard=validate_reflex_guard(reflex_guard)
        self.reflex_engine=ReflexGuardEngine(self.reflex_guard,clock=clock)
        # 插件心跳：心跳停止閃爍時，所有送鍵路徑（補血、反射、驅散、印記、換目標、輸出）一律暫停
        self.heartbeat=HeartbeatMonitor(heartbeat_guard,clock=clock)
        self.heartbeat_hold_count=0
        # 角色身分比對：插件身分色塊顯示的職業／專精與 Python 選的不同時，暫停所有送鍵
        exp=expected_identity or {}
        self.identity=IdentityMonitor(identity_guard if exp else {'enabled':False},exp.get('class',''),exp.get('spec',''),clock=clock)
        self.identity_hold_count=0
        self.identity_detail=None
        # 條件式插隊（例如鋒銳射擊滿 2 層時排到最前面），只改排序不改送鍵規則
        self.priority_boosts=priority_boost.validate(priority_boosts)
        self.boost_applied=[]
        # 5 人本自動補血（共用小隊掃描器 ＋ 神聖／戒律策略仲裁）
        self.party_healer=validate_party_healer(party_healer)
        self.party_scanner=PartyBarScanner()
        self.party_healer_engine=PartyHealerEngine(self.party_healer,clock=clock)
        # 驗證 AoE 模式設定並建立狀態機（供熱鍵切換群怪順位與戰鬥中自動換目標）
        self.aoe_mode=validate_aoe_mode(aoe_mode)
        self.aoe_controller=(
            aoe_controller
            if aoe_controller is not None
            else AoeTargetController(self.aoe_mode,clock=clock)
        )
        self.mark_config=mark_settings(dict(
            hunter_mark_mode=hunter_mark_mode,
            hunter_mark_key=hunter_mark_key,
            hunter_mark_retry_ms=hunter_mark_retry_ms,
            hunter_mark_max_attempts=hunter_mark_max_attempts,
            hunter_mark_detect_mode=hunter_mark_detect_mode,
            hunter_mark_icon_roi=hunter_mark_icon_roi,
            hunter_mark_icon_size=hunter_mark_icon_size,
            hunter_mark_icon_threshold=hunter_mark_icon_threshold,
        ))
        self.mark_trace=mark_trace
        self.mark_mode=hunter_mark_mode
        self.mark_detect_mode=self.mark_config['hunter_mark_detect_mode']
        if self.mark_detect_mode in ('debuff_icon','both'):
            self.mark_icon_detector=(
                mark_icon_detector
                if mark_icon_detector is not None
                else MarkIconDetector(
                    roi=self.mark_config['hunter_mark_icon_roi'],
                    icon_size=self.mark_config['hunter_mark_icon_size'],
                    threshold=self.mark_config['hunter_mark_icon_threshold'],
                )
            )
        else:
            self.mark_icon_detector=None
        self.opener=OpenerMark(hunter_mark_key,hunter_mark_retry_ms,hunter_mark_max_attempts)
        self.combat_mode=combat_mode
        self.skill_priority=tuple(normalize_skill_priority(skill_priority))
        self.nodes=copy.deepcopy(nodes)  # Immutable session snapshot; updates stop/restart worker.
        self.sender=sender;self.vision_factory=vision_factory;self.interval=interval;self.clock=clock
        self.brain=DecisionEngine(clock=clock);self.stop_event=threading.Event()
        self.events=queue.Queue(maxsize=256);self.thread=None;self.lock=threading.Lock()
        self.scan_count=0;self.dispatch_count=0;self.cancel_count=0;self.samples=[];self.grab_samples=[]
        self.started=None;self.last_snapshot=None
        self.output_observer=output_observer
        # 戰鬥紀錄器（combat_recorder.CombatRecorder）：只排入佇列，寫檔在它自己的背景執行緒
        self.combat_recorder=combat_recorder
        # 專業輔助（戰後自動拾取／剝皮）：純脫戰排程，進戰立即讓位
        self.profession_assist=profession_assist.ProfessionAssistController(profession_assist_cfg)
    def _rec(self,method,**kwargs):
        # 紀錄失敗絕不能改變決策或阻擋送鍵
        r=self.combat_recorder
        if r is None:return
        try:getattr(r,method)(self.clock(),**kwargs)
        except Exception:pass
    def _moving(self):
        # 只給戰鬥紀錄統計用（鍵盤 WASD／滑鼠左右鍵），不影響決策
        try:
            import movement_probe
            return movement_probe.is_moving()
        except Exception:
            return False
    def _rec_frame(self,conditions,active_priority,gate,reason):
        # 這一輪有取樣到戰鬥節點才用它判斷「戰鬥中」；auto 模式通常不取樣戰鬥節點，改用「有目標」
        active=bool(conditions['Node_Combat']) if 'Node_Combat' in conditions and self.nodes.get('Node_Combat',{}).get('enabled',False) else bool(conditions.get('Node_Target'))
        lit={n for n in ALL_SKILL_SLOTS if conditions.get(n) and self.nodes.get(n,{}).get('enabled',False)}
        self._rec('frame',active=active,gate=gate,lit=lit,chosen=self.brain.chosen_skill,
            arbitration=self.brain.arbitration,priority=tuple(active_priority),
            casting=bool(conditions.get('Node_Casting')),aoe=self.aoe_controller.is_active(),reason=reason,
            moving=self._moving())
    def trace_call(self,method,*args,**kwargs):
        # Evidence failure must never change a decision or block command submission.
        try:
            if self.mark_trace is not None:return getattr(self.mark_trace,method)(*args,**kwargs)
        except Exception:pass
        return None
    def emit(self,event,**data):
        try:self.events.put_nowait({'event':event,**data})
        except queue.Full:pass  # Telemetry loss must never stall sampling.
    def start(self):
        # 設為 daemon 避免極端情況下背景執行緒卡住時拖住整個程式無法結束
        self.thread=threading.Thread(target=self.run,name='visual-detector',daemon=True);self.thread.start()
    def stop(self,wait_timeout:float=2.0):
        # 先通知停止並與最後一次送鍵同步，join 加上超時避免拖死 Tk 主執行緒
        self.stop_event.set()
        with self.lock:self.stop_event.set()
        if self.thread and self.thread is not threading.current_thread():self.thread.join(timeout=wait_timeout)
        self.opener.reset_target()
        self.aoe_controller.reset()
        self.party_healer_engine.reset()
        self.reflex_engine.reset()
        self.heartbeat.reset()
    def toggle_aoe_mode(self,reason='hotkey'):
        """執行緒安全切換單目標與 AoE 模式，並回傳切換後狀態。"""
        return self.aoe_controller.toggle(reason=reason)
    def set_aoe_mode(self,active,reason='manual'):
        """執行緒安全設定 AoE 開關狀態，並回傳實際狀態。"""
        return self.aoe_controller.set_active(active,reason=reason)
    def aoe_status(self):
        """取得目前 AoE 狀態快照，供 GUI 與螢幕字標同步顯示。"""
        return self.aoe_controller.status_snapshot()
    def aoe_tab_allowed(self,conditions):
        """僅在 AoE 啟用、允許自動換目標、Node_Combat 啟用且仍在戰鬥中缺目標時放行換目標鍵。"""
        combat_enabled=bool(self.nodes.get('Node_Combat',{}).get('enabled',False))
        return bool(
            self.aoe_controller.is_active()
            and self.aoe_mode.get('auto_tab',True)
            and combat_enabled
            and not conditions.get('Node_Target')
            and conditions.get('Node_Combat')
        )
    def mark_detector_ready(self):
        wa_enabled=bool(self.nodes.get('Node_Mark',{}).get('enabled',False))
        if self.mark_detect_mode=='wa_node':return wa_enabled
        if self.mark_detect_mode=='debuff_icon':return self.mark_icon_detector is not None
        return wa_enabled or self.mark_icon_detector is not None
    def sample_mark(self,vision):
        node=self.nodes.get('Node_Mark',{})
        if self.mark_detect_mode=='wa_node':
            if not node.get('enabled',False):
                return False,{'mode':node.get('mode','color'),'detect_mode':'wa_node','matched_by':'none'}
            ok,detail=sample_node(vision,node)
            return ok,{**detail,'detect_mode':'wa_node','matched_by':'wa_node' if ok else 'none'}
        if self.mark_detect_mode=='debuff_icon':
            if self.mark_icon_detector is not None and hasattr(vision,'grab_roi_rgb'):
                ok,detail=self.mark_icon_detector.detect(vision)
                return ok,{**detail,'detect_mode':'debuff_icon'}
            return False,{'mode':'debuff_icon','detect_mode':'debuff_icon','matched_by':'none','icon_skipped':'no_roi_capture'}
        wa_ok=False;wa_detail={}
        if node.get('enabled',False):
            wa_ok,wa_detail=sample_node(vision,node)
            if wa_ok:
                return True,{**wa_detail,'detect_mode':'both','matched_by':'wa_node'}
        if self.mark_icon_detector is not None and hasattr(vision,'grab_roi_rgb'):
            icon_ok,icon_detail=self.mark_icon_detector.detect(vision)
            merged={**wa_detail,**icon_detail,'detect_mode':'both','matched_by':'debuff_icon' if icon_ok else 'none'}
            return icon_ok,merged
        return wa_ok,{**wa_detail,'detect_mode':'both','matched_by':'wa_node' if wa_ok else 'none','icon_skipped':'no_roi_capture'}
    def mark_satisfied(self, conditions):
        if self.mark_mode=='off':return True
        if not self.mark_detector_ready():return False
        if conditions.get('Node_Mark') or self.opener.exhausted:return True
        if self.mark_mode=='pre_combat' and conditions.get('Node_Combat'):return True
        return False
    def normal_allowed(self, conditions):
        if conditions.get('Node_Casting') and not self.cast_allow_keys:return False
        return bool(conditions.get('Node_Target') and
            (self.combat_mode=='auto' or conditions.get('Node_Combat')) and
            self.mark_satisfied(conditions) and
            (self.mark_mode!='post_combat' or conditions.get('Node_Combat')))
    def opener_allowed(self, conditions):
        if conditions.get('Node_Casting'):return False
        if self.mark_mode=='off' or self.opener.exhausted:return False
        if not conditions.get('Node_Target') or not self.mark_detector_ready():return False
        if conditions.get('Node_Mark'):return False
        if self.mark_mode=='pre_combat' and conditions.get('Node_Combat'):return False
        if self.mark_mode=='post_combat' and not conditions.get('Node_Combat'):return False
        return True
    def scan(self,vision):
        conditions={};details={}
        def read(name):
            if name=='Node_Mark':
                if self.mark_detector_ready():conditions[name],details[name]=self.sample_mark(vision)
                else:conditions[name]=False
                return
            node=self.nodes.get(name,{})
            if node.get('enabled',False):conditions[name],details[name]=sample_node(vision,node)
            else:conditions[name]=False
        read('Node_Target')
        # 緊急保命 (LowHP) 即使暫無敵對目標也要即時掃描，確保危急時第一時間喝瓶／開減傷
        if self.reflex_guard['lowhp_enabled']:
            conditions['Node_Reflex_LowHP'],details['Node_Reflex_LowHP']=sample_reflex_lowhp(vision,self.reflex_guard)
        # 啟用 5 人本自動補血時，即使未選敵對目標也要即時掃描小隊血條與自身施法狀態
        if self.party_healer['enabled']:
            if self.cast_guard['enabled'] and 'Node_Casting' not in conditions:
                conditions['Node_Casting'],details['Node_Casting']=sample_cast_guard(vision,self.cast_guard)
            try:
                party_slots=self.party_scanner.scan_vision(vision,self.party_healer)
                details['Party_Healer']={'slots':party_slots,'summary':self.party_healer_engine.format_status(party_slots)}
            except Exception as exc:
                details['Party_Healer']={'slots':[],'error':str(exc),'summary':'掃描失敗'}
        # AoE 模式或 5 人本補血協助目標運作中（無論有無目標）都必須即時掌握進戰狀態，供換目標／切回主坦判斷
        if self.aoe_controller.needs_combat_scan() or (self.party_healer['enabled'] and self.party_healer.get('assist_key')):
            read('Node_Combat')
        if not conditions['Node_Target']:return conditions,details
        if self.cast_guard['enabled'] and 'Node_Casting' not in conditions:
            conditions['Node_Casting'],details['Node_Casting']=sample_cast_guard(vision,self.cast_guard)
        if self.boss_priority['enabled']:
            conditions['Node_Boss'],details['Node_Boss']=sample_boss_node(vision,self.boss_priority)
        if self.dispel_guard['enabled']:
            conditions['Node_Dispel'],details['Node_Dispel']=sample_dispel_guard(vision,self.dispel_guard)
        if self.reflex_guard['interrupt_enabled']:
            conditions['Node_Reflex_Interrupt'],details['Node_Reflex_Interrupt']=sample_reflex_interrupt(vision,self.reflex_guard)
        if self.mark_mode=='pre_combat':
            if 'Node_Combat' not in conditions:read('Node_Combat')
            read('Node_Mark')
            if not self.mark_satisfied(conditions):return conditions,details
            if self.combat_mode=='manual_first_hit' and not conditions['Node_Combat']:return conditions,details
        else:
            # B always needs Combat, even when the normal combat mode is Auto.
            if self.combat_mode=='manual_first_hit' or self.mark_mode=='post_combat':
                if 'Node_Combat' not in conditions:read('Node_Combat')
                if not conditions['Node_Combat']:return conditions,details
            if self.mark_mode=='post_combat':
                read('Node_Mark')
                if not self.mark_satisfied(conditions):return conditions,details
        casting=bool(conditions.get('Node_Casting'))
        if casting and not self.cast_allow_keys:
            return conditions,details
        enabled={
            name:self.nodes[name]
            for name in ALL_SKILL_SLOTS
            if name in self.nodes and self.nodes[name].get('enabled',False) and (not casting or skill_command(name)['key'] in self.cast_allow_keys)
        }
        batch=vision.capture_nodes(enabled) if hasattr(vision,'capture_nodes') else {}
        for name in ALL_SKILL_SLOTS:
            if name in enabled:conditions[name],details[name]=sample_node(vision,enabled[name],batch.get(name))
        for index,rule in enumerate(self.priority_boosts):
            # 技能本身沒啟用（或施法中不允許）時不取樣，也不會插隊
            if rule['enabled'] and rule['skill'] in enabled:
                key=priority_boost.condition_key(index)
                conditions[key],details[key]=sample_node(vision,priority_boost.rule_node(rule))
        return conditions,details
    def gate_reason(self, conditions):
        if not conditions.get('Node_Target'):return 'target_false'
        if conditions.get('Node_Casting') and not self.cast_allow_keys:return 'casting_pause'
        if self.mark_mode=='post_combat' and not conditions.get('Node_Combat'):return 'waiting_for_combat'
        if self.mark_mode!='off' and not self.mark_detector_ready():return 'mark_node_disabled'
        if self.mark_mode!='off' and not conditions.get('Node_Mark'):
            if self.opener.exhausted:
                if self.combat_mode=='manual_first_hit' and not conditions.get('Node_Combat'):return 'waiting_for_combat'
                return 'gate_open_mark_retries_exhausted'
            if self.mark_mode=='pre_combat' and conditions.get('Node_Combat'):return 'gate_open_in_combat_skip_pre_mark'
            return 'waiting_for_post_combat_mark' if self.mark_mode=='post_combat' else 'waiting_for_hunters_mark'
        if self.combat_mode=='manual_first_hit' and not conditions.get('Node_Combat'):return 'waiting_for_combat'
        return 'gate_open'
    def _hold_for_heartbeat(self,t,hb_detail,lost_now,reason='heartbeat_lost',source='Heartbeat_Guard',detail_key='Heartbeat'):
        """插件心跳不正常或角色身分不符：取消所有排隊中的動作，這一輪不送任何鍵。"""
        had_pending=bool(self.brain.pending) or self.opener.pending is not None
        self.brain.reset()
        if self.opener.reset_target():self.cancel_count+=1
        elif had_pending:self.cancel_count+=1
        if lost_now:
            # 從正常變成停止的那一刻，保險起見送一次全部放開（之後不重複送）
            with self.lock:
                if not self.stop_event.is_set():
                    actual=self.clock()
                    self.sender({'action':'release_all'},source_node=source,
                        schedule={'deadline':actual,'chosen_delay_ms':0,'first_detected_time':actual})
                    self._rec('dispatch',source=source,key=None,queued=True)
        self._rec('frame',active=False,gate=False,lit=set(),chosen=None,arbitration={},
            priority=self.skill_priority,reason=reason)
        if reason=='identity_mismatch':self.identity_hold_count+=1
        else:self.heartbeat_hold_count+=1
        self.scan_count+=1;self.samples.append((self.clock()-t)*1000)
        self.last_snapshot={'combat_mode':self.combat_mode,'hunter_mark_mode':self.mark_mode,
            'hunter_mark_detect_mode':self.mark_detect_mode,'opener_key':self.opener.key,'spell_id':MARK_SPELL_ID,
            'Gate':False,'reason':reason,'heartbeat':hb_detail if detail_key=='Heartbeat' else None,
            'identity':self.identity_detail,
            'aoe':self.aoe_controller.status_snapshot(),'conditions':{},'details':{detail_key:hb_detail},
            'priority_selected':None,'arbitration':{}}
    def step(self,vision):
        t=self.clock();before=dict(self.brain.pending)
        if self.heartbeat.enabled:
            alive,hb_detail,hb_events=self.heartbeat.observe(vision)
            lost_now=False
            for ev in hb_events:
                ev=dict(ev);name=ev.pop('event')
                if name=='HEARTBEAT_LOST' and ev.get('was_alive'):lost_now=True
                self.emit(name,**ev)
            if not alive:
                self._hold_for_heartbeat(t,hb_detail,lost_now)
                return
        if self.identity.enabled:
            was_blocked=self.identity.state=='mismatch'
            blocked,id_detail,id_events=self.identity.observe(vision)
            if id_detail is not None:self.identity_detail=id_detail
            for ev in id_events:
                ev=dict(ev);name=ev.pop('event')
                self.emit(name,**ev)
            if blocked:
                self._hold_for_heartbeat(t,self.identity_detail,not was_blocked,
                    reason='identity_mismatch',source='Identity_Guard',detail_key='Identity')
                return
        try:
            if self.output_observer:self.output_observer.verify_sampling_surface(self,vision)
            conditions,details=self.scan(vision)
            if self.output_observer:self.output_observer.verify_sampling_surface(self,vision)
        except Exception as exc:
            if self.output_observer:self.output_observer.unknown(self,exc)
            raise  # Unknown never reaches observe(False), poll, or sender.
        self.trace_call("scan",self,conditions,details)
        # 自動判別群怪：讀 /eab「附近敵人數」色塊，連續亮就切 AoE 順序、連續熄就切回（只關自動開的）
        if self.aoe_controller.auto_detect_ready():
            try:
                aoe_lit,aoe_detail=sample_auto_block(vision,self.aoe_mode)
            except Exception:
                aoe_lit,aoe_detail=False,{'error':True}
            details['Node_AoE_Auto']=dict(aoe_detail,lit=aoe_lit)
            self.aoe_controller.observe_auto(aoe_lit,now=self.clock())
        # 先推進 AoE 狀態機並發出切換／警告事件，確保後續技能順位立即反映最新模式
        for aoe_ev in self.aoe_controller.observe(
            node_target=bool(conditions.get('Node_Target')),
            node_combat=bool(conditions.get('Node_Combat')),
            combat_node_enabled=bool(self.nodes.get('Node_Combat',{}).get('enabled',False)),
            now=self.clock(),
        ):
            ev_copy=dict(aoe_ev)
            ev_name=ev_copy.pop('event')
            self.emit(ev_name,**ev_copy)
        active_priority=self.aoe_controller.active_skill_priority(
            self.skill_priority,
            boss_active=bool(conditions.get('Node_Boss')),
            boss_priority=self.boss_skill_priority,
        )
        self.boost_applied=[]
        if self.priority_boosts:
            active_priority,conditions,self.boost_applied=priority_boost.apply(active_priority,conditions,self.priority_boosts)
        self.brain.observe(conditions,self.nodes,self.combat_mode,skill_priority=active_priority)
        self._rec_frame(conditions,active_priority,
            gate=bool(self.brain.states.get('Skill_Gate')) and self.normal_allowed(conditions),
            reason=self.gate_reason(conditions))
        if self.output_observer:self.output_observer.observe(self,conditions,details)
        if before and next(iter(before))!=self.brain.chosen_skill:
            cancel_reason=('preempted_by='+str(self.brain.chosen_skill)) if self.brain.chosen_skill else 'gate_or_condition_lost'
            self.trace_call('cancel',self,conditions,details,'NORMAL_PENDING_CANCEL',reason=cancel_reason,cancelled_skill=next(iter(before)))
            self.cancel_count+=1;self.emit('PENDING_CANCEL',skill=next(iter(before)),reason=cancel_reason)
        # Opener is outside Skill priority. A missing Mark scan supplies no Skill
        # matches, so observe above cancels every normal pending event first.
        if not conditions.get('Node_Target') or conditions.get('Node_Mark'):
            cancelled_opener=self.opener.reset_target()
        else:
            cancelled_opener=self.opener.observe(self.opener_allowed(conditions),self.clock())
        if cancelled_opener:
            self.trace_call('cancel',self,conditions,details,'MARK_PENDING_CANCEL',reason=self.gate_reason(conditions))
            self.cancel_count+=1;self.emit('OPENER_CANCEL',node='Opener_Mark',reason=self.gate_reason(conditions))
        # 5 人本自動補血優先仲裁：隊友需補血／套盾時立即清空待送輸出並優先送鍵；健康且無目標時自動協助主坦
        heal_sent=False
        if self.party_healer['enabled']:
            party_slots=details.get('Party_Healer',{}).get('slots',[])
            heal_action=self.party_healer_engine.decide(party_slots,now=self.clock(),is_casting=bool(conditions.get('Node_Casting')))
            if heal_action is not None:
                # 隊友需要補血時立刻清除排隊中的輸出技能，確保第一時間轉去治療
                self.brain.reset()
                with self.lock:
                    if self.stop_event.is_set():
                        self.party_healer_engine.reset();self.aoe_controller.reset();self.opener.reset_target();self.brain.reset();return
                    actual=self.clock()
                    schedule={'deadline':actual,'chosen_delay_ms':0,'first_detected_time':actual}
                    queued=bool(self.sender(heal_action['command'],source_node=heal_action['source_node'],schedule=schedule))
                heal_sent=True;self.dispatch_count+=int(queued)
                self._rec('dispatch',source=heal_action['source_node'],key=heal_action['command'].get('key'),queued=queued)
                self.emit('PARTY_HEAL_DISPATCH',node=heal_action['source_node'],slot=heal_action['slot'],
                    key=heal_action['command']['key'],reason=heal_action['reason'],phase=heal_action['phase'],
                    actual_dispatch_time=actual,outcome='queued' if queued else 'queue_rejected')
            else:
                assist_action=self.party_healer_engine.decide_assist(
                    has_target=bool(conditions.get('Node_Target')),
                    in_combat=bool(conditions.get('Node_Combat')),
                    now=self.clock(),
                    is_casting=bool(conditions.get('Node_Casting')),
                )
                if assist_action is not None:
                    with self.lock:
                        if self.stop_event.is_set():
                            self.party_healer_engine.reset();self.aoe_controller.reset();self.opener.reset_target();self.brain.reset();return
                        actual=self.clock()
                        schedule={'deadline':actual,'chosen_delay_ms':0,'first_detected_time':actual}
                        queued=bool(self.sender(assist_action['command'],source_node=assist_action['source_node'],schedule=schedule))
                    heal_sent=True;self.dispatch_count+=int(queued)
                    self._rec('dispatch',source=assist_action['source_node'],key=assist_action['command'].get('key'),queued=queued)
                    self.emit('PARTY_ASSIST_DISPATCH',node=assist_action['source_node'],
                        key=assist_action['command']['key'],reason=assist_action['reason'],phase=assist_action['phase'],
                        actual_dispatch_time=actual,outcome='queued' if queued else 'queue_rejected')
        # 🛡️ 緊急反射層（自身低血量保命 > 自動斷法），高於驅散激怒與一般輸出，觸發時立即清空排隊插隊送出
        reflex_sent=False
        if not heal_sent and (self.reflex_guard['lowhp_enabled'] or self.reflex_guard['interrupt_enabled']):
            reflex_action=self.reflex_engine.decide(
                lowhp_matched=bool(conditions.get('Node_Reflex_LowHP')),
                interrupt_matched=bool(conditions.get('Node_Reflex_Interrupt')),
                has_target=bool(conditions.get('Node_Target')),
                is_casting=bool(conditions.get('Node_Casting')),
                now=self.clock(),
            )
            if reflex_action is not None:
                self.brain.reset()
                with self.lock:
                    if self.stop_event.is_set():
                        self.reflex_engine.reset();self.dispel_engine.reset();self.party_healer_engine.reset();self.aoe_controller.reset();self.opener.reset_target();self.brain.reset();return
                    actual=self.clock()
                    schedule={'deadline':actual,'chosen_delay_ms':0,'first_detected_time':actual}
                    queued=bool(self.sender(reflex_action['command'],source_node=reflex_action['source_node'],schedule=schedule))
                reflex_sent=True;self.dispatch_count+=int(queued)
                self._rec('dispatch',source=reflex_action['source_node'],key=reflex_action['key'],queued=queued)
                self.emit('REFLEX_DISPATCH',node=reflex_action['source_node'],kind=reflex_action['kind'],key=reflex_action['key'],
                    reason=reflex_action['reason'],actual_dispatch_time=actual,
                    outcome='queued' if queued else 'queue_rejected')
        # ✨ 敵對目標增益優先驅散（高於一般輸出與開怪印記，僅次於危急補血與緊急反射層）
        dispel_sent=False
        if not heal_sent and not reflex_sent and self.dispel_guard['enabled']:
            dispel_action=self.dispel_engine.decide(
                matched=bool(conditions.get('Node_Dispel')),
                has_target=bool(conditions.get('Node_Target')),
                is_casting=bool(conditions.get('Node_Casting')),
                now=self.clock(),
            )
            if dispel_action is not None:
                self.brain.reset()
                with self.lock:
                    if self.stop_event.is_set():
                        self.dispel_engine.reset();self.party_healer_engine.reset();self.aoe_controller.reset();self.opener.reset_target();self.brain.reset();return
                    actual=self.clock()
                    schedule={'deadline':actual,'chosen_delay_ms':0,'first_detected_time':actual}
                    queued=bool(self.sender(dispel_action['command'],source_node=dispel_action['source_node'],schedule=schedule))
                dispel_sent=True;self.dispatch_count+=int(queued)
                self._rec('dispatch',source=dispel_action['source_node'],key=dispel_action['key'],queued=queued)
                self.emit('DISPEL_DISPATCH',node=dispel_action['source_node'],key=dispel_action['key'],
                    reason=dispel_action['reason'],actual_dispatch_time=actual,
                    outcome='queued' if queued else 'queue_rejected')
        opener_sent=False
        if not heal_sent and not reflex_sent and not dispel_sent and self.opener.is_due(self.clock()):
            deadline=self.opener.pending
            with self.lock:
                if self.stop_event.is_set():self.party_healer_engine.reset();self.aoe_controller.reset();self.opener.reset_target();self.brain.reset();return
                actual=self.clock()
                trace_context=self.trace_call('attempt',self,conditions,details,actual,deadline)
                schedule={'deadline':deadline,'chosen_delay_ms':0,'first_detected_time':deadline}
                if trace_context is not None:schedule['mark_trace']=trace_context
                queued=bool(self.sender(self.opener.command(),source_node='Opener_Mark',schedule=schedule))
                # Retry after accepted OR rejected queue attempt; never busy retry.
                self.opener.attempted(self.clock())
            self.trace_call('cancel',self,conditions,details,'MARK_QUEUE_RESULT',queued=queued,reason='queue_accepted' if queued else 'queue_rejected')
            opener_sent=True;self.dispatch_count+=int(queued)
            self._rec('dispatch',source='Opener_Mark',key=self.opener.key,queued=queued,
                sched_err_ms=(actual-deadline)*1000)
            self.emit('OPENER_DISPATCH',node='Opener_Mark',key=self.opener.key,
                hunter_mark_mode=self.mark_mode,spell_id=MARK_SPELL_ID,
                reason='hunters_mark_missing',retry_delay_ms=self.opener.retry_ms,
                attempt=self.opener.attempts,max_attempts=self.opener.max_attempts,exhausted=self.opener.exhausted,
                deadline=deadline,actual_dispatch_time=actual,outcome='queued' if queued else 'queue_rejected')
        # AoE 戰鬥中目標消失時自動送出換目標鍵，且與 Opener／一般技能錯開同一輪送鍵
        aoe_tab_sent=False
        if not heal_sent and not reflex_sent and not dispel_sent and not opener_sent and self.aoe_tab_allowed(conditions) and self.aoe_controller.is_tab_due(self.clock()):
            deadline=self.aoe_controller.next_deadline()
            with self.lock:
                if self.stop_event.is_set():self.party_healer_engine.reset();self.aoe_controller.reset();self.opener.reset_target();self.brain.reset();return
                actual=self.clock()
                tab_cmd=self.aoe_controller.command()
                schedule={'deadline':deadline,'chosen_delay_ms':0,'first_detected_time':deadline}
                queued=bool(self.sender(tab_cmd,source_node='Aoe_AutoTab',schedule=schedule))
                # 不論排入成功或遭拒皆推進嘗試次數，達上限即停送避免無限狂按
                tab_result=self.aoe_controller.mark_tab_dispatched(actual)
            aoe_tab_sent=True;self.dispatch_count+=int(queued)
            self._rec('dispatch',source='Aoe_AutoTab',key=tab_result['key'],queued=queued)
            self.emit('AOE_TAB_DISPATCH',node='Aoe_AutoTab',key=tab_result['key'],
                attempt=tab_result['attempt'],max_attempts=tab_result['max_attempts'],
                exhausted=tab_result['exhausted'],deadline=deadline,actual_dispatch_time=actual,
                outcome='queued' if queued else 'queue_rejected')
        # This scan is the expiry re-check, not a cached GUI observation.
        pending=dict(self.brain.pending)
        for event in ([] if heal_sent or reflex_sent or dispel_sent or opener_sent or aoe_tab_sent or not self.normal_allowed(conditions) else self.brain.poll()):
            name=event['node'];deadline=pending[name][0]
            with self.lock:
                if self.stop_event.is_set():self.aoe_controller.reset();self.brain.reset();return
                actual=self.clock()
                queued=bool(self.sender(skill_command(name),source_node=name, schedule={'deadline':deadline,'chosen_delay_ms':event['delay_ms'],'first_detected_time':deadline-event['delay_ms']/1000}))
            self.dispatch_count+=int(queued)
            self._rec('dispatch',source=name,key=skill_command(name)['key'],queued=queued,
                delay_ms=event['delay_ms'],sched_err_ms=(actual-deadline)*1000)
            self.emit('GATE_DISPATCH',hunter_mark_mode=self.mark_mode,Node_Mark=conditions.get('Node_Mark'),combat_mode=self.combat_mode,Node_Target=bool(conditions.get('Node_Target')),Node_Combat=conditions.get('Node_Combat'),skill=name,key=skill_command(name)['key'],Gate=True,
                first_detected_time=deadline-event['delay_ms']/1000,
                chosen_delay_ms=event['delay_ms'],deadline=deadline,actual_dispatch_time=actual,
                scheduling_error_ms=(actual-deadline)*1000,outcome='queued' if queued else 'queue_rejected')
            # Next loop resamples every enabled skill; no remembered winner bypass.
            self.brain.complete_dispatch(name)
        # 專業輔助（戰後拾取／剝皮）：僅在脫戰且本輪沒有送出任何戰鬥／補血／反射指令時推進
        if not heal_sent and not reflex_sent and not dispel_sent and not opener_sent and not aoe_tab_sent and self.brain.chosen_skill is None:
            prof_act=self.profession_assist.step(
                in_combat=bool(conditions.get('Node_Combat')),
                moving=self._moving(),
                now=self.clock(),
            )
            if prof_act is not None:
                p_cmd, p_src=prof_act
                with self.lock:
                    if not self.stop_event.is_set():
                        actual=self.clock()
                        queued=bool(self.sender(p_cmd,source_node=p_src,schedule={'deadline':actual,'chosen_delay_ms':0,'first_detected_time':actual}))
                        self.dispatch_count+=int(queued)
                        self._rec('dispatch',source=p_src,key=p_cmd.get('key'),queued=queued)
        self.scan_count+=1;self.samples.append((self.clock()-t)*1000)
        self.last_snapshot={'combat_mode':self.combat_mode,'hunter_mark_mode':self.mark_mode,
            'hunter_mark_detect_mode':self.mark_detect_mode,
            'opener_key':self.opener.key,'spell_id':MARK_SPELL_ID,'Node_Target':bool(conditions.get('Node_Target')),
            'Node_Combat':conditions.get('Node_Combat'),'Node_Mark':conditions.get('Node_Mark'),
            'Node_Casting':conditions.get('Node_Casting'),
            'opener_complete':self.mark_mode!='off' and bool(conditions.get('Node_Mark')),
            'Gate':self.normal_allowed(conditions),'reason':self.gate_reason(conditions),
            'identity':self.identity_detail,
            'aoe':self.aoe_controller.status_snapshot(),'active_priority':list(active_priority),
            'party_healer':{'enabled':self.party_healer['enabled'],'strategy':self.party_healer['strategy'],'reason':self.party_healer_engine.last_reason,'summary':details.get('Party_Healer',{}).get('summary','')},
            'reflex_guard':{'lowhp_enabled':self.reflex_guard['lowhp_enabled'],'interrupt_enabled':self.reflex_guard['interrupt_enabled'],'reason':self.reflex_engine.last_reason},
            'heartbeat':None if not self.heartbeat.enabled else {'state':self.heartbeat.state},
            'priority_boosts':[{'rule':i,'skill':sk} for i,sk in self.boost_applied],
            'conditions':conditions,'details':details,'priority_selected':self.brain.chosen_skill,
            'arbitration':dict(self.brain.arbitration)}
    def performance(self):
        now=self.clock();pending=self.brain.pending
        return dict(hunter_mark_mode=self.mark_mode,opener_pending_deadline=self.opener.pending,combat_mode=self.combat_mode,scan_count=self.scan_count,scan_hz=self.scan_count/max(now-self.started,1e-9),
            avg_scan_ms=sum(self.samples)/max(len(self.samples),1),max_scan_ms=max(self.samples,default=0),
            avg_grab_ms=sum(self.grab_samples)/max(len(self.grab_samples),1),max_grab_ms=max(self.grab_samples,default=0),
            frame_rect=list(self._compute_frame_rect() or ()),
            enabled_skill_count=sum(1 for n in ALL_SKILL_SLOTS if self.nodes.get(n,{}).get('enabled',False)),
            pending_skill=next(iter(pending),None),
            pending_remaining_ms=max(0,(next(iter(pending.values()))[0]-now)*1000) if pending else 0,
            aoe_active=self.aoe_controller.is_active(),
            dispatch_count=self.dispatch_count,cancel_count=self.cancel_count,
            heartbeat_state=self.heartbeat.state if self.heartbeat.enabled else 'disabled',
            heartbeat_hold_count=self.heartbeat_hold_count,
            identity_state=self.identity.state if self.identity.enabled else 'disabled',
            identity_hold_count=self.identity_hold_count)
    def _compute_frame_rect(self):
        """計算所有啟用色塊的最小外接矩形 (left, top, width, height)，避免每輪全螢幕 BitBlt。"""
        pts = []
        for n in (self.nodes or {}).values():
            if isinstance(n, dict) and n.get('enabled') and n.get('coordinate_mode', 'desktop_absolute') == 'desktop_absolute':
                if isinstance(n.get('x'), (int, float)) and isinstance(n.get('y'), (int, float)):
                    pts.append((int(n['x']), int(n['y'])))
        hb_cfg = getattr(self.heartbeat, 'cfg', None) or {}
        if self.heartbeat.enabled and isinstance(hb_cfg.get('x'), (int, float)) and isinstance(hb_cfg.get('y'), (int, float)):
            pts.append((int(hb_cfg['x']), int(hb_cfg['y'])))
        for k_x, k_y, flag in (('lowhp_x', 'lowhp_y', 'lowhp_enabled'), ('interrupt_x', 'interrupt_y', 'interrupt_enabled')):
            if self.reflex_guard.get(flag) and isinstance(self.reflex_guard.get(k_x), (int, float)) and isinstance(self.reflex_guard.get(k_y), (int, float)):
                pts.append((int(self.reflex_guard[k_x]), int(self.reflex_guard[k_y])))
        aoe_cfg = getattr(self.aoe_controller, 'cfg', {}) or {}
        if aoe_cfg.get('enabled') and aoe_cfg.get('auto_detect') and aoe_cfg.get('auto_x', -1) >= 0:
            pts.append((int(aoe_cfg['auto_x']), int(aoe_cfg['auto_y'])))
        if not pts:
            return None
        x0 = min(p[0] for p in pts) - 8
        y0 = min(p[1] for p in pts) - 8
        x1 = max(p[0] for p in pts) + 8
        y1 = max(p[1] for p in pts) + 8
        w, h = x1 - x0, y1 - y0
        if w <= 0 or h <= 0 or (w * h) > 600000:
            return None
        return (x0, y0, w, h)

    def run(self):
        vision=None;self.started=self.clock();next_diag=self.started+.5;next_perf=self.started+1
        self.trace_call("begin",self)
        try:
            vision=self.vision_factory()  # MSS MUST be created and used on this same thread.
            frame_rect = self._compute_frame_rect()
            consec_grab_err = 0
            while not self.stop_event.is_set():
                begin=self.clock()
                try:
                    if hasattr(vision, 'begin_frame') and frame_rect is not None:
                        # 整塊截圖在 step() 之外，單獨計時，PERFORMANCE 才看得到真正的每輪成本
                        grab_t = self.clock()
                        vision.begin_frame(frame_rect)
                        self.grab_samples.append((self.clock() - grab_t) * 1000)
                    self.step(vision)
                    consec_grab_err = 0
                except Exception as exc:
                    msg = str(exc)
                    is_transient = ('BitBlt' in msg or 'ScreenShotError' in type(exc).__name__ or 'graphics' in msg.lower())
                    consec_grab_err += 1
                    if is_transient and consec_grab_err <= 20:
                        try:
                            if vision and hasattr(vision, 'close'):
                                vision.close()
                        except Exception:
                            pass
                        self.stop_event.wait(0.15)
                        if not self.stop_event.is_set():
                            vision = self.vision_factory()
                        continue
                    raise
                finally:
                    if hasattr(vision, 'end_frame'):
                        try:
                            vision.end_frame()
                        except Exception:
                            pass
                now=self.clock()
                if now>=next_diag:
                    self.emit('VISION_SNAPSHOT',**self.last_snapshot);next_diag=now+.5
                if now>=next_perf:
                    self.emit('PERFORMANCE',**self.performance());self.samples.clear();self.grab_samples.clear();next_perf=now+1
                deadline=next(iter(self.brain.pending.values()))[0] if self.brain.pending else now+self.interval
                if self.opener.pending is not None:deadline=min(deadline,self.opener.pending)
                aoe_deadline=self.aoe_controller.next_deadline()
                if aoe_deadline is not None:deadline=min(deadline,aoe_deadline)
                # 至少讓出 5ms，避免筆電降頻／高負載時緊密迴圈搶佔 GIL 導致 GUI 按鈕卡死
                self.stop_event.wait(max(0.005,min(begin+self.interval,deadline)-self.clock()))
        except Exception as exc:self.emit('DETECTOR_ERROR',message=str(exc));self.stop_event.set()
        finally:
            if self.opener.pending is not None or self.brain.pending:
                self.trace_call('cancel',self,(self.last_snapshot or {}).get('conditions',{}),(self.last_snapshot or {}).get('details',{}),'MARK_CANCEL_ON_STOP',reason='monitor_stopped_or_error')
            if self.brain.pending:self.cancel_count+=1
            if self.opener.reset_target():self.cancel_count+=1
            self.aoe_controller.reset()
            self.party_healer_engine.reset()
            self.profession_assist.reset()
            self.brain.reset()
            if vision and hasattr(vision,'close'):vision.close()
            self.trace_call('end',reason='monitor_stopped_or_error',scan_count=self.scan_count,dispatch_count=self.dispatch_count)
            self.emit('DETECTOR_STOPPED',scan_count=self.scan_count,dispatch_count=self.dispatch_count,cancel_count=self.cancel_count)
