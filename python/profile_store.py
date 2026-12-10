"""Versioned profile config with migration and atomic, latest-file updates."""
import copy
import json
import os
import pickle
import tempfile
import aoe_mode
import heartbeat_guard
import priority_boost
import party_healer
import spec_data
from class_registry import CLASSES
from pathlib import Path

from mark_opener import MARK_DEFAULTS, mark_settings
from skill_model import NODE_NAMES, SKILL_PRIORITY, TACTICAL_SKILL_SLOTS, ALL_SKILL_KEYS, skill_command, GATE_NAMES, normalize_skill_priority, validate_barbed_shot_settings, SKILL_REACTION_DELAY_MS

VALID_SKILL_CMD_KEYS = frozenset(ALL_SKILL_KEYS.values())

def default_nodes():
    nodes={name:{'enabled':name in GATE_NAMES,'x':0,'y':0,'threshold':175,
          'min_delay':SKILL_REACTION_DELAY_MS[0],'max_delay':SKILL_REACTION_DELAY_MS[1],'mode':'color',
          'r':0,'g':255,'b':0,'tolerance':25,'sample_mode':'3x3','match_ratio':0.30,
          'command':None if name in GATE_NAMES else skill_command(name)} for name in NODE_NAMES}
    # 新人物與全職業預設使用 ESP32AssistBlocks v4.0 第二排快捷欄綠燈座標 (Y=194)
    for idx,name in enumerate(SKILL_PRIORITY):
        nodes[name].update(x=24+idx*28,y=194,mode='color',r=0,g=255,b=0,tolerance=25,threshold=175,min_delay=SKILL_REACTION_DELAY_MS[0],max_delay=SKILL_REACTION_DELAY_MS[1],sample_mode='3x3',match_ratio=0.30)
    # 第一排狀態閘門座標 (Y=166)：進戰紅、印記綠、目標白
    nodes['Node_Combat'].update(x=24,y=166,mode='color',r=255,g=0,b=0,tolerance=25,threshold=200,min_delay=25,max_delay=60,sample_mode='3x3')
    nodes['Node_Mark'].update(x=52,y=166,mode='color',r=0,g=255,b=0,tolerance=25,threshold=200,min_delay=25,max_delay=60,sample_mode='3x3')
    nodes['Node_Target'].update(x=80,y=166,mode='color',r=255,g=255,b=255,tolerance=25,threshold=200,min_delay=25,max_delay=60,sample_mode='3x3')
    return nodes

def validate_node(n):
    if not isinstance(n,dict):raise ValueError('節點必須是物件')
    # Missing mode is intentionally implicit: do not migrate/write old configs.
    if n.get('coordinate_mode','desktop_absolute') not in ('desktop_absolute','wow_client'):
        raise ValueError('Unknown coordinate_mode')
    if type(n.get('enabled')) is not bool:raise ValueError('enabled 必須是布林值')
    for k in ('x','y','threshold','min_delay','max_delay','r','g','b','tolerance'):
        if type(n.get(k)) is not int:raise ValueError(k+' 必須是整數')
    if not -100000<=n['x']<=100000 or not -100000<=n['y']<=100000:raise ValueError('座標超出範圍')
    for k in ('threshold','r','g','b','tolerance'):
        if not 0<=n[k]<=255:raise ValueError(k+' 範圍 0–255')
    if not 0<=n['min_delay']<=n['max_delay']<=60000:raise ValueError('延遲必須符合 0 ≤ Min ≤ Max ≤ 60000 ms')
    if n['mode'] not in ('brightness','red','color'):raise ValueError('未知比對模式')
    if n.get('sample_mode','single_pixel') not in ('single_pixel','3x3','5x5'):raise ValueError('Invalid sample mode')
    ratio=n.get('match_ratio',.30)
    if type(ratio) not in (int,float) or not 0<ratio<=1:raise ValueError('match_ratio must be > 0 and <= 1')
    c=n['command']
    if c is not None and (not isinstance(c,dict) or c.get('action')!='tap' or not isinstance(c.get('key'),str) or c.get('key') not in VALID_SKILL_CMD_KEYS):
        raise ValueError('技能 command 僅允許固定數字或第二排戰術鍵 tap')
    return n

def validate_profile(p):
    node_keys = set(p.get('nodes',{})) if isinstance(p,dict) else set()
    allowed_keys = set(NODE_NAMES) | set(TACTICAL_SKILL_SLOTS)
    if not isinstance(p,dict) or not set(NODE_NAMES).issubset(node_keys) or not node_keys.issubset(allowed_keys):
        raise ValueError('需有完整十三個節點')
    mark_settings(p)
    if p.get('combat_mode','auto') not in ('auto','manual_first_hit'):raise ValueError('Unknown combat_mode')
    if 'skill_priority' in p:normalize_skill_priority(p['skill_priority'])
    if 'barbed_shot_mode' in p or 'barbed_shot_skill' in p:
        validate_barbed_shot_settings(p.get('barbed_shot_mode','custom'),p.get('barbed_shot_skill','Skill_3'))
    if 'aoe_mode' in p:aoe_mode.validate(p['aoe_mode'])
    if 'party_scanner' in p:party_healer.validate_scanner(p['party_scanner'])
    if 'party_support' in p:
        scanner_keys = p.get('party_scanner', {}).get('target_keys') if isinstance(p.get('party_scanner'), dict) else None
        party_healer.validate_support(p['party_support'], target_keys=scanner_keys)
    if 'party_healer' in p:party_healer.validate(p['party_healer'])
    if 'heartbeat_guard' in p:heartbeat_guard.validate(p['heartbeat_guard'])
    if 'priority_boosts' in p:priority_boost.validate(p['priority_boosts'])
    for name,n in p['nodes'].items():
        expected=None if name in GATE_NAMES else skill_command(name)
        if n.get('command')!=expected:raise ValueError(name+' command 與固定映射不符')
        try:validate_node(n)
        except (ValueError,KeyError,TypeError) as e:raise ValueError(name+': '+str(e)) from e
    return p

def migrate(data):
    if not isinstance(data,dict):raise ValueError('config 根節點必須是物件')
    result=copy.deepcopy(data) if 'profiles' in data else {'last_used':'Default','profiles':{'Default':copy.deepcopy(data)}}
    if not isinstance(result.get('profiles'),dict) or not result['profiles']:raise ValueError('至少需一個 Profile')
    for name,p in result['profiles'].items():
        validate_name(name)
        if 'classes' in p:
            spec_data.commit_view_edits(p)
            spec_data.ensure_tree(p,default_nodes());spec_data.materialize(p)
        old_nodes=p.get('nodes',{})
        if not isinstance(old_nodes,dict):raise ValueError('nodes 必須是物件')
        nodes=default_nodes()
        target=old_nodes.get('Node_Target',p.get('target'))
        if target is not None:nodes['Node_Target'].update(copy.deepcopy(target))
        nodes['Node_Target']['command']=None
        if 'Node_Combat' in old_nodes:nodes['Node_Combat'].update(copy.deepcopy(old_nodes['Node_Combat']))
        nodes['Node_Combat']['command']=None
        p.setdefault('combat_mode','auto')
        if 'Node_Mark' in old_nodes:nodes['Node_Mark'].update(copy.deepcopy(old_nodes['Node_Mark']))
        nodes['Node_Mark']['command']=None
        for key,value in MARK_DEFAULTS.items():p.setdefault(key,value)
        for skill in SKILL_PRIORITY:
            if skill in old_nodes:nodes[skill].update(copy.deepcopy(old_nodes[skill]))
            nodes[skill]['command']=skill_command(skill)  # Never trust an old/edited letter command.
        for tskill in TACTICAL_SKILL_SLOTS:
            if isinstance(old_nodes.get(tskill), dict):
                tnode = copy.deepcopy(old_nodes[tskill])
                tnode['command'] = skill_command(tskill)
                nodes[tskill] = tnode
        for legacy in ('hp_bar','target','skill_q','skill_e'):p.pop(legacy,None)
        p['nodes']=nodes;validate_profile(p)
        if 'classes' not in p:spec_data.upgrade_flat(p,default_nodes())
        spec_data.ensure_tree(p,default_nodes())
        for reg in CLASSES.values():
            cls=p['classes'][reg.id];mark_settings(cls['shared'])
            if cls['shared']['combat_mode'] not in ('auto','manual_first_hit'):raise ValueError('Unknown combat_mode')
            for spec in cls['specs'].values():
                spec['skill_priority']=normalize_skill_priority(spec.get('skill_priority'))
                spec.update(validate_barbed_shot_settings(spec.get('barbed_shot_mode','custom'),spec.get('barbed_shot_skill','Skill_3')))
                # 舊設定檔升級時自動補齊與驗證各專精的 AoE 與小隊支援設定
                spec['aoe_mode']=aoe_mode.validate(spec.get('aoe_mode'))
                scanner_keys=p.get('global',{}).get('party_scanner',{}).get('target_keys')
                spec['party_support']=party_healer.validate_support(spec.get('party_support'),target_keys=scanner_keys)
                for node in spec['nodes'].values():validate_node(node)
            for node in cls['shared']['nodes'].values():validate_node(node)
        spec_data.materialize(p)
    result['schema_version']=4
    if result.get('last_used') not in result['profiles']:result['last_used']=next(iter(result['profiles']))
    return result

def validate_name(name):
    if not isinstance(name,str) or not name.strip() or name!=name.strip() or len(name)>64 or any(ord(c)<32 for c in name):raise ValueError('名稱需為 1–64 字且不能包含控制字元或前後空白')
    return name

# 讀檔快取：config.json 很大（多個設定檔×全部職業專精），每次 migrate 要好幾百 ms～數秒。
# 檔案大小與修改時間都沒變就直接還原上次 migrate 的結果（pickle 複本，呼叫端可自由修改）。
_read_cache={}

def _cache_key(path):
    return os.path.normcase(os.path.abspath(str(path)))

def read(path):
    path=Path(path);key=_cache_key(path)
    st=path.stat();stamp=(st.st_mtime_ns,st.st_size)
    hit=_read_cache.get(key)
    if hit is not None and hit[0]==stamp:return pickle.loads(hit[1])
    data=migrate(json.loads(path.read_text(encoding='utf-8')))
    _read_cache[key]=(stamp,pickle.dumps(data,protocol=pickle.HIGHEST_PROTOCOL))
    return data

def write(path,data):
    path=Path(path);data=migrate(data)
    fd,tmp=tempfile.mkstemp(prefix=path.name+'.',suffix='.tmp',dir=path.parent)
    try:
        with os.fdopen(fd,'w',encoding='utf-8') as f:
            # 用 json.dumps（C 加速）一次產生文字；json.dump 會走純 Python 編碼器，1.9MB 要約 0.5 秒。
            # 緊湊格式讓檔案小約 60%；資料剛 migrate 過且只讀，不需要再深度複製。
            f.write(json.dumps(_disk_view(data),ensure_ascii=False,separators=(',',':')));f.write('\n');f.flush();os.fsync(f.fileno())
        os.replace(tmp,path)
        _read_cache.pop(_cache_key(path),None)
    finally:
        if os.path.exists(tmp):os.unlink(tmp)

def active(path):
    data=read(path);return copy.deepcopy(data['profiles'][data['last_used']])

def update_active(path,changes):
    data=read(path);p=data['profiles'][data['last_used']];spec_data.apply_changes(p,changes);validate_profile(p);write(path,data)

def select(path,name):
    data=read(path)
    if name not in data['profiles']:raise ValueError('Profile 不存在')
    data['last_used']=name;write(path,data)

def create(path,name):
    validate_name(name);data=read(path)
    if name in data['profiles']:raise ValueError('名稱已存在')
    data['profiles'][name]=copy.deepcopy(data['profiles'][data['last_used']]);data['last_used']=name;write(path,data)

def rename(path,name):
    validate_name(name);data=read(path);old=data['last_used']
    if name!=old and name in data['profiles']:raise ValueError('名稱已存在')
    data['profiles']={name if k==old else k:v for k,v in data['profiles'].items()};data['last_used']=name;write(path,data)

def delete(path):
    data=read(path)
    if len(data['profiles'])<=1:raise ValueError('不能刪除最後一個 Profile')
    del data['profiles'][data['last_used']];data['last_used']=next(iter(data['profiles']));write(path,data)

def _disk_view(data):
    """disk_document() 的唯讀版本（不複製），只給 write() 序列化用。"""
    view={k:v for k,v in data.items() if k!='profiles'}
    view['profiles']={name:{k:p[k] for k in spec_data.CANONICAL} for name,p in data['profiles'].items()}
    return view

def disk_document(data):
    result=copy.deepcopy(data)
    result['profiles']={name:spec_data.disk_profile(p) for name,p in result['profiles'].items()}
    return result

def select_character(path,class_id,spec_id):
    from class_registry import spec_definition
    spec_definition(class_id,spec_id)
    data=read(path);p=data['profiles'][data['last_used']]
    p['selected_class']=class_id;p['selected_spec']=spec_id
    spec_data.materialize(p);write(path,data)
