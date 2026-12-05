"""盜賊（WoW 12.1 Midnight）三區模擬天賦樹、10~90 級漸進流派引導、1~0 配鍵建議與 /eab 連動檢查獨立視窗模組。"""

import copy
import json
from pathlib import Path
import tkinter as tk
from tkinter import ttk, messagebox

import eab_sync
import profile_store as store
import reflex_guard
import settings_backup
from skill_model import SKILL_PRIORITY, format_skill_priority


# 各盜賊專精在 AoE 模式下的建議優先順位（將群怪核心鍵提至前段）
ROGUE_AOE_PRIORITIES = {
    'outlaw': ['Skill_4', 'Skill_1', 'Skill_2', 'Skill_3', 'Skill_5', 'Skill_6', 'Skill_7', 'Skill_8', 'Skill_9', 'Skill_0'],
    'assassination': ['Skill_1', 'Skill_3', 'Skill_2', 'Skill_4', 'Skill_5', 'Skill_6', 'Skill_7', 'Skill_8', 'Skill_9', 'Skill_0'],
    'subtlety': ['Skill_5', 'Skill_3', 'Skill_4', 'Skill_1', 'Skill_2', 'Skill_6', 'Skill_7', 'Skill_8', 'Skill_9', 'Skill_0'],
}


DATA_PATH = Path(__file__).parent / 'data' / 'rogue_talents.json'

NODE_TYPE_LABELS = {
    'active': '主動技能（方框）',
    'passive': '被動強化（圓角）',
    'choice': '選擇節點（雙框）',
}

BLOCK_FRIENDLY_NAMES = {
    'interrupt': '自動斷法 (#5橘)',
    'lowhp': '自身低血量 (#9粉)',
    'proc1': '核心觸發 1 (#4黃)',
    'target_enrage': '目標激怒狀態（可在 /eab 任一格設為「目標激怒狀態」）',
}


def load_rogue_data(path: Path | None = None) -> dict:
    """載入解耦的盜賊天賦樹、英雄天賦與配鍵建議 JSON 資料檔。"""
    target = Path(path) if path else DATA_PATH
    if not target.is_file():
        raise FileNotFoundError(f'找不到盜賊天賦資料檔：{target}')
    return json.loads(target.read_text(encoding='utf-8'))


def resolve_build_points(
    build: dict,
    level: int,
    hero_unlock_level: int = 71,
) -> tuple[dict[str, int], dict[str, int], dict[str, int]]:
    """依目前選擇等級計算通用樹、英雄天賦樹（Lv.71+）與專精樹各自應點的節點與點數。"""
    lv = int(level)
    cls_pts = {
        p['id']: int(p.get('rank', 1))
        for p in build.get('class_points', [])
        if int(p.get('at_level', 10)) <= lv
    }
    if lv >= int(hero_unlock_level):
        hero_pts = {
            p['id']: int(p.get('rank', 1))
            for p in build.get('hero_points', [])
            if int(p.get('at_level', hero_unlock_level)) <= lv
        }
    else:
        hero_pts = {}
    spec_pts = {
        p['id']: int(p.get('rank', 1))
        for p in build.get('spec_points', [])
        if int(p.get('at_level', 10)) <= lv
    }
    return cls_pts, hero_pts, spec_pts


def resolve_build_hotkeys(spec: dict, build: dict) -> list[dict]:
    """合併專精預設 1~0 快捷鍵與單一流派微調（hotkey_overrides）。"""
    overrides = build.get('hotkey_overrides') or {}
    merged: list[dict] = []
    for hk in spec.get('hotkeys', []):
        item = dict(hk)
        ov = overrides.get(item['key'])
        if isinstance(ov, dict):
            item.update(ov)
        merged.append(item)
    return merged


def is_node_learned_in_snapshot(node: dict, snapshot: dict | None) -> bool:
    """比對遊戲 /eab 同步的 playerSnapshot，判斷玩家是否已學會該天賦／技能。"""
    if not isinstance(snapshot, dict):
        return False
    known_spells = snapshot.get('known_spells') or {}
    known_passives = snapshot.get('known_passives') or {}
    all_names = (snapshot.get('known_spell_names') or set()) | (snapshot.get('known_passive_names') or set())
    for sid in node.get('spell_ids', []):
        if sid in known_spells or sid in known_passives:
            return True
    name = str(node.get('name', ''))
    if name and name in all_names:
        return True
    return False


def evaluate_eab_checks(
    data: dict,
    spec_id: str,
    build_id: str,
    level: int,
    eab_state: dict | None,
) -> list[tuple[str, str]]:
    """產生 /eab 連動白話檢查清單，回傳 [(severity, message), ...]。"""
    checks: list[tuple[str, str]] = []
    spec = data['specs'][spec_id]
    build = spec['builds'][build_id]
    hero_unlock = int(data.get('hero_unlock_level', 71))
    cls_pts, hero_pts, spec_pts = resolve_build_points(build, level, hero_unlock)
    recommended_ids = set(cls_pts) | set(hero_pts) | set(spec_pts)

    all_nodes = {n['id']: n for n in data['class_tree']['nodes']}
    all_nodes.update({n['id']: n for n in spec['nodes']})
    hero_id = build.get('hero_tree')
    if hero_id and hero_id in data.get('hero_trees', {}):
        all_nodes.update({n['id']: n for n in data['hero_trees'][hero_id]['nodes']})

    if not isinstance(eab_state, dict):
        checks.append((
            'warn',
            '尚未讀取到盜賊的 /eab 存檔（SavedVariables/ESP32AssistBlocks.lua）。請在遊戲內輸入 /reload 後點「🔄 重新讀取 /eab 狀態」。',
        ))
        return checks

    snap = eab_state.get('player_snapshot')
    ab = eab_state.get('action_bar') or {}
    slot_rules = eab_state.get('slot_rules') or {}
    blocks = eab_state.get('blocks') or {}

    if not ab.get('enabled', True):
        checks.append(('error', '目前 /eab 第三頁「啟用快捷欄 1~0 綠燈條」為關閉狀態，請先開啟並 /reload！'))

    checked_blocks: set[str] = set()
    for hk in resolve_build_hotkeys(spec, build):
        key = hk['key']
        skill = hk['skill']
        unlock_lv = int(hk.get('unlock_level', 1))
        req_tid = hk.get('required_talent')
        slot_num = 10 if key == '0' else int(key)

        # 4. 天賦前置與等級防呆
        if level < unlock_lv:
            checks.append(('info', f'🔒 鍵 {key}「{skill}」要到 Lv.{unlock_lv} 才解鎖，目前 Lv.{level} 建議先保持停用。'))
            continue

        if req_tid and req_tid not in recommended_ids:
            tname = all_nodes.get(req_tid, {}).get('name', req_tid)
            checks.append(('info', f'ℹ️ 鍵 {key}「{skill}」前置天賦「{tname}」在目前 Lv.{level} 流派尚未點出，請先停用此鍵或升級後再啟用。'))
            continue

        if req_tid and isinstance(snap, dict):
            node_obj = all_nodes.get(req_tid)
            if node_obj and not is_node_learned_in_snapshot(node_obj, snap):
                checks.append(('warn', f'⚠️ 天賦前置防呆：建議使用鍵 {key}「{skill}」，但遊戲快照尚未偵測到天賦「{node_obj["name"]}」，請在遊戲中補點後 /reload 或先停用鍵 {key}。'))

        # 1. 快捷欄 1~0 格數檢查
        rule = slot_rules.get(slot_num) or slot_rules.get(str(slot_num))
        if isinstance(rule, dict) and rule.get('enabled') is False:
            checks.append(('error', f'❌ 快捷欄檢查：建議將「{skill}」放至遊戲快捷鍵 {key}，但目前 /eab 第三頁第 {slot_num} 格為停用，請開啟後輸入 /reload。'))

        # 2. 防連發與觸發高亮檢查
        want_dot = hk.get('dot_lock_sec')
        if want_dot:
            cur_dot = rule.get('dotLockSec', -1) if isinstance(rule, dict) else -1
            if not isinstance(cur_dot, (int, float)) or cur_dot <= 0:
                checks.append(('warn', f'⏱️ 防連發提醒：鍵 {key}「{skill}」屬維持型／DoT 技能，建議在 /eab 第三頁點選【鍵 {key}】將防連發鎖定設為 {want_dot} 秒，避免連打浪費能量。'))

        if hk.get('proc_highlight'):
            checks.append(('info', f'✨ 觸發搶按提醒：鍵 {key}「{skill}」僅在觸發／暗舞高亮時搶按，請確認 /eab 對應高亮觸發條件正常亮燈。'))

        # 3. 第一頁狀態燈檢查
        req_block = hk.get('required_block')
        if req_block and req_block not in checked_blocks:
            checked_blocks.add(req_block)
            if req_block == 'target_enrage':
                has_enrage = any(
                    isinstance(b, dict) and b.get('enabled') and b.get('logicKey') == 'target_enrage'
                    for b in blocks.values()
                )
                if not has_enrage:
                    checks.append(('warn', f'💡 第一頁狀態燈：鍵 {key}「{skill}」用於驅散激怒，目前 /eab 第一頁尚未設定任何色塊為「目標激怒狀態」，請點任一格（如 #13）設定並啟用。'))
            else:
                bcfg = blocks.get(req_block)
                if not (isinstance(bcfg, dict) and bcfg.get('enabled')):
                    bname = BLOCK_FRIENDLY_NAMES.get(req_block, req_block)
                    checks.append(('warn', f'💡 第一頁狀態燈：鍵 {key}「{skill}」建議搭配 /eab 第一頁的「{bname}」，目前該色塊未啟用。'))

    # 英雄天賦同步檢查（Lv.71+）
    if level >= hero_unlock and hero_id and hero_id in data.get('hero_trees', {}) and isinstance(snap, dict):
        htree = data['hero_trees'][hero_id]
        keystone = htree['nodes'][0] if htree.get('nodes') else None
        if keystone and keystone['id'] in hero_pts and not is_node_learned_in_snapshot(keystone, snap):
            checks.append((
                'warn',
                f'🌟 英雄天賦提醒：目前 Lv.{level} 已解鎖【{htree["name"]}】，但遊戲快照尚未偵測到起點天賦「{keystone["name"]}」，請在遊戲中間英雄天賦欄選取並點出後 /reload。',
            ))

    if not any(sev in ('error', 'warn') for sev, _ in checks):
        checks.insert(0, ('ok', '✅ 太棒了！目前 /eab 快捷欄綠燈與第一頁狀態燈設定皆與本流派建議一致。'))

    return checks


def apply_rogue_draft_to_profile(app, spec_id: str, build_id: str, level: int, data: dict) -> Path:
    """安全寫入盜賊 1~0 建議草稿到目前 Profile（寫入前自動備份，且所有技能保持 enabled=False）。"""
    if getattr(app, 'is_running', False):
        raise RuntimeError('請先停止視覺監控，再套用建議草稿。')

    config_path = Path(app.app_config_path)
    backup_dir = config_path.parent / 'backups'
    backup_path = settings_backup.create_backup(config_path, backup_dir)

    active = store.active(config_path)
    nodes = copy.deepcopy(active['nodes'])
    spec = data['specs'][spec_id]
    build = spec['builds'][build_id]

    for hk in resolve_build_hotkeys(spec, build):
        node_name = 'Skill_' + hk['key']
        if node_name not in nodes:
            continue
        unlocked = int(level) >= int(hk.get('unlock_level', 1))
        # 維持型／流血技能設 1200ms 送出後防連發鎖，一般技能設 220ms 消除畫面刷新空窗期重複連按
        anti_spam_ms = 1200 if hk.get('dot_lock_sec') else 220
        nodes[node_name]['enabled'] = False  # 安全防呆：草稿一律先維持停用，避免誤觸發
        nodes[node_name]['post_dispatch_cooldown_ms'] = anti_spam_ms
        nodes[node_name]['draft_skill_name'] = hk['skill']
        nodes[node_name]['draft_category'] = hk['category']
        nodes[node_name]['draft_resource_hint'] = hk['resource_hint']
        nodes[node_name]['draft_unlocked'] = unlocked
        nodes[node_name]['draft_build'] = f"{spec['name']} / {build['name']} (Lv.{level})"

    aoe_cfg = copy.deepcopy(active.get('aoe_mode') or {})
    aoe_cfg['skill_priority'] = list(ROGUE_AOE_PRIORITIES.get(spec_id, SKILL_PRIORITY))
    rg_cfg = reflex_guard.validate(active.get('reflex_guard'))
    rg_cfg['lowhp_key'] = '9'
    rg_cfg['interrupt_key'] = '7'

    store.update_active(config_path, {
        'nodes': nodes,
        'skill_priority': list(SKILL_PRIORITY),
        'aoe_mode': aoe_cfg,
        'combat_mode': 'manual_first_hit',  # 盜賊預設手動第一擊，保護潛行起手不破隱
        'reflex_guard': rg_cfg,
    })

    if hasattr(app, 'load_config_into_entries'):
        app.load_config_into_entries(show_log=False)
    if hasattr(app, 'skill_priority_var'):
        app.skill_priority_var.set(format_skill_priority(SKILL_PRIORITY))
    if hasattr(app, 'log_msg'):
        app.log_msg(
            f"💾 已備份設定（{backup_path.name}）並寫入盜賊【{spec['name']} - {build['name']} Lv.{level}】1~0 草稿（全部維持停用防誤觸發）。"
        )
    return backup_path


class RogueTalentGuideWindow:
    """獨立的盜賊（Midnight 12.1）三區模擬天賦樹＋10~90 漸進流派＋1~0 配鍵＋/eab 檢查視窗。"""

    def __init__(self, app):
        self.app = app
        self.data = load_rogue_data()
        self.spec_id = self.data.get('default_spec', 'outlaw')
        if getattr(app, 'selected_class', '') == 'rogue' and getattr(app, 'selected_spec', '') in self.data['specs']:
            self.spec_id = app.selected_spec

        self.build_id = next(iter(self.data['specs'][self.spec_id]['builds']))
        init_lv = int(getattr(app, 'character_level', 10) or 10)
        self.max_level = int(self.data.get('max_level', 90))
        self.hero_unlock_level = int(self.data.get('hero_unlock_level', 71))
        self.level = max(10, min(self.max_level, init_lv))
        self.eab_state = None
        self.selected_node = None
        self._node_hitboxes: list[tuple[tk.Canvas, int, int, int, int, dict, str]] = []

        self.win = tk.Toplevel(app.root)
        ver = self.data.get('game_version', '12.1 (Midnight)')
        self.win.title(f'🌳 盜賊（Rogue）{ver} 三區模擬天賦樹・10~{self.max_level} 級流派教學與 /eab 連動引導')
        self.win.geometry('1380x860')
        self.win.minsize(1220, 760)
        self.win.configure(bg='#0d1117')
        self.win.protocol('WM_DELETE_WINDOW', self.close)

        self._build_ui()
        self.reload_eab_state(refresh=False)
        self.refresh_all()

    def _build_ui(self):
        # --- 1. 頂部控制列（專精、3 流派選單、10~90 等級滑桿與 8 段快速按鈕）---
        top = tk.Frame(self.win, bg='#161b22', padx=12, pady=8, highlightbackground='#30363d', highlightthickness=1)
        top.pack(fill='x', padx=10, pady=(10, 6))

        row1 = tk.Frame(top, bg='#161b22')
        row1.pack(fill='x')
        tk.Label(row1, text='專精：', bg='#161b22', fg='#f0f6fc', font=('Microsoft JhengHei UI', 9, 'bold')).pack(side='left')
        self.spec_btns: dict[str, tk.Button] = {}
        for sid, sdata in self.data['specs'].items():
            label = sdata['name'] + (' ★推薦' if sdata.get('recommended') else '')
            btn = tk.Button(
                row1, text=label, command=lambda s=sid: self.select_spec(s),
                bg='#21262d', fg='#c9d1d9', relief='flat', padx=10, pady=4,
                font=('Microsoft JhengHei UI', 9, 'bold'), cursor='hand2',
            )
            btn.pack(side='left', padx=(4, 6))
            self.spec_btns[sid] = btn

        tk.Label(row1, text='  流派（3套）：', bg='#161b22', fg='#f0f6fc', font=('Microsoft JhengHei UI', 9, 'bold')).pack(side='left', padx=(8, 4))
        self.build_var = tk.StringVar()
        self.build_combo = ttk.Combobox(row1, textvariable=self.build_var, state='readonly', width=34)
        self.build_combo.pack(side='left')
        self.build_combo.bind('<<ComboboxSelected>>', lambda _e: self._on_build_selected())

        tk.Button(
            row1, text='🔄 重新讀取 /eab 狀態', command=self.reload_eab_state,
            bg='#1f6feb', fg='#ffffff', activebackground='#388bfd', activeforeground='#ffffff',
            relief='flat', padx=10, pady=4, font=('Microsoft JhengHei UI', 8, 'bold'), cursor='hand2',
        ).pack(side='right')

        row2 = tk.Frame(top, bg='#161b22')
        row2.pack(fill='x', pady=(8, 0))
        tk.Label(row2, text='漸進等級：', bg='#161b22', fg='#93c5fd', font=('Microsoft JhengHei UI', 9, 'bold')).pack(side='left')
        for lv in self.data.get('level_milestones', [10, 15, 20, 30, 45, 60, 70, 90]):
            txt = f'滿級({lv})' if lv >= self.max_level else f'{lv}級'
            tk.Button(
                row2, text=txt, command=lambda v=lv: self.set_level(v),
                bg='#1e293b', fg='#e2e8f0', activebackground='#334155', activeforeground='#ffffff',
                relief='flat', padx=7, pady=2, font=('Microsoft JhengHei UI', 8, 'bold'), cursor='hand2',
            ).pack(side='left', padx=2)

        self.level_var = tk.IntVar(value=self.level)
        self.level_scale = tk.Scale(
            row2, from_=10, to=self.max_level, orient='horizontal', variable=self.level_var,
            command=self._on_scale_change, bg='#161b22', fg='#fbbf24',
            troughcolor='#0d1117', highlightthickness=0, length=180, showvalue=False,
        )
        self.level_scale.pack(side='left', padx=(8, 6))
        self.level_badge = tk.Label(row2, text='', bg='#2a2216', fg='#fbbf24', padx=8, pady=2, font=('Microsoft JhengHei UI', 9, 'bold'))
        self.level_badge.pack(side='left')

        self.build_summary_lbl = tk.Label(row2, text='', bg='#161b22', fg='#8b949e', font=('Microsoft JhengHei UI', 8), anchor='w')
        self.build_summary_lbl.pack(side='left', padx=(12, 0), fill='x', expand=True)

        # --- 2. 中央主區：左三區天賦樹（通用｜英雄｜專精）＋ 右教學與 1~0 配鍵 ---
        body = tk.Frame(self.win, bg='#0d1117')
        body.pack(fill='both', expand=True, padx=10, pady=4)
        body.grid_columnconfigure(0, weight=13)
        body.grid_columnconfigure(1, weight=7)
        body.grid_rowconfigure(0, weight=1)

        # 左欄：三區天賦樹 + 點擊節點白話解析卡
        left_col = tk.Frame(body, bg='#0d1117')
        left_col.grid(row=0, column=0, sticky='nsew', padx=(0, 8))

        trees_row = tk.Frame(left_col, bg='#0d1117')
        trees_row.pack(fill='both', expand=True)
        trees_row.grid_columnconfigure(0, weight=10)
        trees_row.grid_columnconfigure(1, weight=8)
        trees_row.grid_columnconfigure(2, weight=10)
        trees_row.grid_rowconfigure(0, weight=1)

        # 2-A. 左：盜賊通用職業樹
        cls_box = tk.Frame(trees_row, bg='#161b22', highlightbackground='#30363d', highlightthickness=1)
        cls_box.grid(row=0, column=0, sticky='nsew', padx=(0, 5))
        tk.Label(
            cls_box, text='🛡️ 盜賊通用職業樹（Class）',
            bg='#161b22', fg='#60a5fa', font=('Microsoft JhengHei UI', 9, 'bold'), pady=5,
        ).pack(fill='x')
        self.class_canvas = tk.Canvas(cls_box, bg='#0d1117', highlightthickness=0, width=300, height=405)
        self.class_canvas.pack(fill='both', expand=True, padx=3, pady=(0, 3))
        self.class_canvas.bind('<Button-1>', lambda e: self._on_canvas_click(self.class_canvas, e))

        # 2-B. 中：英雄天賦分支（Lv.71+ 解鎖）
        hero_box = tk.Frame(trees_row, bg='#161b22', highlightbackground='#4c1d95', highlightthickness=1)
        hero_box.grid(row=0, column=1, sticky='nsew', padx=3)
        self.hero_tree_title_lbl = tk.Label(
            hero_box, text='🌟 英雄天賦（Lv.71）',
            bg='#161b22', fg='#c084fc', font=('Microsoft JhengHei UI', 9, 'bold'), pady=5,
        )
        self.hero_tree_title_lbl.pack(fill='x')
        self.hero_canvas = tk.Canvas(hero_box, bg='#0d1117', highlightthickness=0, width=230, height=405)
        self.hero_canvas.pack(fill='both', expand=True, padx=3, pady=(0, 3))
        self.hero_canvas.bind('<Button-1>', lambda e: self._on_canvas_click(self.hero_canvas, e))

        # 2-C. 右：專精天賦樹
        spec_box = tk.Frame(trees_row, bg='#161b22', highlightbackground='#30363d', highlightthickness=1)
        spec_box.grid(row=0, column=2, sticky='nsew', padx=(5, 0))
        self.spec_tree_title_lbl = tk.Label(
            spec_box, text='⚔️ 暴徒專精樹（Spec）',
            bg='#161b22', fg='#f59e0b', font=('Microsoft JhengHei UI', 9, 'bold'), pady=5,
        )
        self.spec_tree_title_lbl.pack(fill='x')
        self.spec_canvas = tk.Canvas(spec_box, bg='#0d1117', highlightthickness=0, width=300, height=405)
        self.spec_canvas.pack(fill='both', expand=True, padx=3, pady=(0, 3))
        self.spec_canvas.bind('<Button-1>', lambda e: self._on_canvas_click(self.spec_canvas, e))

        # 圖例說明條
        legend = tk.Frame(left_col, bg='#0d1117')
        legend.pack(fill='x', pady=(4, 2))
        tk.Label(
            legend,
            text='圖例：金色發光框 = 目前等級建議點｜紫色發光框 = 71級英雄天賦｜右上 🟢✔已點 = 遊戲已點出｜🟠!待點 = 遊戲尚未點｜點擊任一格看白話解析',
            bg='#0d1117', fg='#94a3b8', font=('Microsoft JhengHei UI', 8), anchor='w',
        ).pack(fill='x')

        # 節點白話解析卡
        detail_card = tk.Frame(left_col, bg='#161b22', padx=10, pady=7, highlightbackground='#30363d', highlightthickness=1)
        detail_card.pack(fill='x', pady=(2, 0))
        self.node_title_lbl = tk.Label(
            detail_card, text='👆 點擊上方任一天賦方塊（通用／英雄／專精），查看繁中＆英文原名與白話解說',
            bg='#161b22', fg='#fbbf24', font=('Microsoft JhengHei UI', 9, 'bold'), anchor='w',
        )
        self.node_title_lbl.pack(fill='x')
        self.node_desc_lbl = tk.Label(
            detail_card, text='這裡會用最白話的方式說明這顆天賦對打怪與按鍵的實際幫助。',
            bg='#161b22', fg='#e6edf3', font=('Microsoft JhengHei UI', 8), anchor='w', justify='left', wraplength=820,
        )
        self.node_desc_lbl.pack(fill='x', pady=(2, 1))
        self.node_impact_lbl = tk.Label(
            detail_card, text='', bg='#161b22', fg='#34d399',
            font=('Microsoft JhengHei UI', 8, 'bold'), anchor='w', justify='left', wraplength=820,
        )
        self.node_impact_lbl.pack(fill='x')

        # 右欄：流派白話教學（一句話＋原理＋階段攻略）+ 1~0 快捷鍵配置表 + 一鍵套用草稿
        right_col = tk.Frame(body, bg='#161b22', padx=10, pady=8, highlightbackground='#30363d', highlightthickness=1)
        right_col.grid(row=0, column=1, sticky='nsew')

        # 流派白話教學區（可捲動 Text，確保 9 套流派的詳細原理與起手順序完整呈現不截斷）
        guide_card = tk.Frame(right_col, bg='#0d1117', padx=8, pady=6, highlightbackground='#1f6feb', highlightthickness=1)
        guide_card.pack(fill='x', pady=(0, 6))
        self.stage_title_lbl = tk.Label(
            guide_card, text='📖 當前流派與階段攻略',
            bg='#0d1117', fg='#60a5fa', font=('Microsoft JhengHei UI', 9, 'bold'), anchor='w',
        )
        self.stage_title_lbl.pack(fill='x')
        self.guide_text = tk.Text(
            guide_card, height=8, bg='#0d1117', fg='#e6edf3',
            font=('Microsoft JhengHei UI', 8), relief='flat', wrap='word', state='disabled',
        )
        self.guide_text.pack(fill='x', pady=(3, 0))
        self.guide_text.tag_config('oneliner', foreground='#fbbf24', font=('Microsoft JhengHei UI', 8, 'bold'))
        self.guide_text.tag_config('heading', foreground='#38bdf8', font=('Microsoft JhengHei UI', 8, 'bold'))
        self.guide_text.tag_config('body', foreground='#cbd5e1')

        hk_header = tk.Frame(right_col, bg='#161b22')
        hk_header.pack(fill='x', pady=(2, 4))
        tk.Label(
            hk_header, text='⌨️ 快捷鍵 1~0 建議配置（固定優先 1 > 2 > ... > 0）',
            bg='#161b22', fg='#fbbf24', font=('Microsoft JhengHei UI', 9, 'bold'),
        ).pack(side='left')

        self.hotkey_frame = tk.Frame(right_col, bg='#161b22')
        self.hotkey_frame.pack(fill='both', expand=True)

        tk.Button(
            right_col,
            text='💾 套用此流派配鍵到目前 Profile（備份並保持停用）',
            command=self._on_apply_draft,
            bg='#238636', fg='#ffffff', activebackground='#2ea043', activeforeground='#ffffff',
            relief='flat', padx=10, pady=6, font=('Microsoft JhengHei UI', 9, 'bold'), cursor='hand2',
        ).pack(fill='x', pady=(6, 0))

        # --- 3. 底部：/eab 即時連動檢查提示面板 ---
        bottom = tk.Frame(self.win, bg='#161b22', padx=10, pady=7, highlightbackground='#30363d', highlightthickness=1)
        bottom.pack(fill='x', padx=10, pady=(4, 10))
        self.eab_title_lbl = tk.Label(
            bottom, text='🔍 /eab（ESP32AssistBlocks）即時連動檢查清單',
            bg='#161b22', fg='#38bdf8', font=('Microsoft JhengHei UI', 9, 'bold'), anchor='w',
        )
        self.eab_title_lbl.pack(fill='x')
        self.eab_text = tk.Text(
            bottom, height=4, bg='#0d1117', fg='#e6edf3',
            font=('Microsoft JhengHei UI', 8), relief='flat', wrap='word', state='disabled',
        )
        self.eab_text.pack(fill='x', pady=(3, 0))
        self.eab_text.tag_config('ok', foreground='#34d399')
        self.eab_text.tag_config('info', foreground='#93c5fd')
        self.eab_text.tag_config('warn', foreground='#fbbf24')
        self.eab_text.tag_config('error', foreground='#f87171')

    def reload_eab_state(self, refresh=True):
        try:
            self.eab_state = eab_sync.load_eab_sync('rogue')
        except Exception:
            self.eab_state = None
        if refresh:
            self.refresh_all()

    def select_spec(self, spec_id: str):
        if spec_id not in self.data['specs']:
            return
        self.spec_id = spec_id
        self.build_id = next(iter(self.data['specs'][spec_id]['builds']))
        self.selected_node = None
        self.refresh_all()

    def _on_build_selected(self):
        chosen_name = self.build_var.get()
        for bid, bdata in self.data['specs'][self.spec_id]['builds'].items():
            if bdata['name'] == chosen_name:
                self.build_id = bid
                break
        self.refresh_all()

    def set_level(self, lv: int):
        self.level = max(10, min(self.max_level, int(lv)))
        self.level_var.set(self.level)
        self.refresh_all()

    def _on_scale_change(self, val):
        lv = int(float(val))
        if lv != self.level:
            self.level = lv
            self.refresh_all()

    def refresh_all(self):
        spec = self.data['specs'][self.spec_id]
        build = spec['builds'][self.build_id]
        hero_id = build.get('hero_tree')
        hero_tree = self.data.get('hero_trees', {}).get(hero_id)

        # 更新專精按鈕樣式
        for sid, btn in self.spec_btns.items():
            if sid == self.spec_id:
                btn.config(bg='#d97706', fg='#ffffff')
            else:
                btn.config(bg='#21262d', fg='#c9d1d9')

        # 更新流派選單
        build_names = [b['name'] for b in spec['builds'].values()]
        self.build_combo['values'] = build_names
        self.build_var.set(build['name'])
        self.build_summary_lbl.config(text=build.get('summary', ''))
        lv_suffix = '（英雄天賦已解鎖）' if self.level >= self.hero_unlock_level else f'（Lv.{self.hero_unlock_level} 解鎖英雄）'
        self.level_badge.config(text=f'Lv.{self.level} {lv_suffix}')
        self.spec_tree_title_lbl.config(text=f"⚔️ {spec['tree_title']}")

        if hero_tree:
            lock_tag = '✅ 已解鎖' if self.level >= self.hero_unlock_level else f'🔒 Lv.{self.hero_unlock_level} 解鎖'
            self.hero_tree_title_lbl.config(text=f"🌟 {hero_tree['name']} ({lock_tag})")
        else:
            self.hero_tree_title_lbl.config(text='🌟 英雄天賦')

        cls_pts, hero_pts, spec_pts = resolve_build_points(build, self.level, self.hero_unlock_level)
        snap = self.eab_state.get('player_snapshot') if isinstance(self.eab_state, dict) else None

        self._node_hitboxes.clear()
        self._draw_tree(self.class_canvas, self.data['class_tree'], cls_pts, snap, accent='#fbbf24', locked=False)
        if hero_tree:
            self._draw_tree(
                self.hero_canvas, hero_tree, hero_pts, snap,
                accent='#c084fc', locked=(self.level < self.hero_unlock_level),
            )
        self._draw_tree(self.spec_canvas, spec, spec_pts, snap, accent='#fbbf24', locked=False)
        self._refresh_stage_guide(build, hero_tree)
        self._refresh_hotkeys(spec, build, cls_pts, hero_pts, spec_pts)
        self._refresh_eab_panel()

    def _draw_tree(
        self,
        canvas: tk.Canvas,
        tree_data: dict,
        rec_points: dict[str, int],
        snapshot: dict | None,
        accent: str = '#fbbf24',
        locked: bool = False,
    ):
        canvas.delete('all')
        cols = max(1, int(tree_data.get('cols', 4)))
        rows = max(1, int(tree_data.get('rows', 5)))
        w = max(int(canvas.winfo_width()), int(canvas['width']))
        h = max(int(canvas.winfo_height()), int(canvas['height']))

        pad_x, pad_y = 14, 16
        cell_w = (w - pad_x * 2) / cols
        cell_h = (h - pad_y * 2) / rows
        box_w = min(72, int(cell_w * 0.86))
        box_h = min(50, int(cell_h * 0.72))

        pos_map: dict[str, tuple[float, float]] = {}
        nodes_by_id: dict[str, dict] = {}
        for n in tree_data.get('nodes', []):
            cx = pad_x + (int(n['col']) + 0.5) * cell_w
            cy = pad_y + (int(n['row']) + 0.5) * cell_h
            pos_map[n['id']] = (cx, cy)
            nodes_by_id[n['id']] = n

        # 畫前後置連線
        for src, dst in tree_data.get('edges', []):
            if src not in pos_map or dst not in pos_map:
                continue
            x1, y1 = pos_map[src]
            x2, y2 = pos_map[dst]
            both_rec = (not locked) and (src in rec_points) and (dst in rec_points)
            line_col = accent if both_rec else '#263042'
            canvas.create_line(x1, y1, x2, y2, fill=line_col, width=2.4 if both_rec else 1.2)

        # 畫節點方塊與狀態徽章
        for nid, n in nodes_by_id.items():
            cx, cy = pos_map[nid]
            x0, y0 = cx - box_w / 2, cy - box_h / 2
            x1, y1 = cx + box_w / 2, cy + box_h / 2
            rec_rank = 0 if locked else int(rec_points.get(nid, 0))
            max_rank = int(n.get('max_rank', 1))
            learned = (not locked) and is_node_learned_in_snapshot(n, snapshot)
            is_selected = self.selected_node is not None and self.selected_node.get('id') == nid

            fill = '#1e1b2e' if (rec_rank > 0 and accent == '#c084fc') else ('#2a2216' if rec_rank > 0 else '#141922')
            outline = '#38bdf8' if is_selected else (accent if rec_rank > 0 else '#334155')
            width = 3 if is_selected else (2 if rec_rank > 0 else 1)

            ntype = n.get('type', 'passive')
            if ntype == 'active':
                canvas.create_rectangle(x0, y0, x1, y1, fill=fill, outline=outline, width=width)
            elif ntype == 'choice':
                canvas.create_rectangle(x0, y0, x1, y1, fill=fill, outline=outline, width=width)
                canvas.create_rectangle(x0 + 3, y0 + 3, x1 - 3, y1 - 3, outline=outline, width=1)
            else:
                r = 8
                pts = [
                    x0 + r, y0, x1 - r, y0, x1, y0, x1, y0 + r,
                    x1, y1 - r, x1, y1, x1 - r, y1, x0 + r, y1,
                    x0, y1, x0, y1 - r, x0, y0 + r, x0, y0,
                ]
                canvas.create_polygon(pts, smooth=True, fill=fill, outline=outline, width=width)

            short_name = n['name'][:6] + ('…' if len(n['name']) > 6 else '')
            txt_col = '#f5d0fe' if (rec_rank > 0 and accent == '#c084fc') else ('#fef08a' if rec_rank > 0 else '#7d8590')
            canvas.create_text(
                cx, cy - 6, text=short_name,
                fill=txt_col, font=('Microsoft JhengHei UI', 7, 'bold' if rec_rank > 0 else 'normal'),
            )
            canvas.create_text(
                cx, cy + 11, text=f'{rec_rank}/{max_rank}',
                fill=accent if rec_rank > 0 else '#4b5563',
                font=('Consolas', 7, 'bold'),
            )

            # 實際遊戲同步狀態徽章
            if learned:
                canvas.create_rectangle(x1 - 32, y0 - 6, x1 + 2, y0 + 7, fill='#065f46', outline='#10b981')
                canvas.create_text(x1 - 15, y0 + 1, text='✔已點', fill='#a7f3d0', font=('Microsoft JhengHei UI', 6, 'bold'))
            elif rec_rank > 0 and snapshot is not None:
                canvas.create_rectangle(x1 - 32, y0 - 6, x1 + 2, y0 + 7, fill='#7c2d12', outline='#f97316')
                canvas.create_text(x1 - 15, y0 + 1, text='!待點', fill='#fed7aa', font=('Microsoft JhengHei UI', 6, 'bold'))

            if locked:
                status_desc = f'尚未解鎖（需達 Lv.{self.hero_unlock_level}）'
            elif learned:
                status_desc = '遊戲內已點出 ✔'
            elif rec_rank > 0:
                status_desc = '目前等級建議點出（尚未點）'
            else:
                status_desc = '此階段暫不需點'
            self._node_hitboxes.append((canvas, int(x0), int(y0), int(x1), int(y1), n, status_desc))

        if locked:
            canvas.create_rectangle(10, h - 34, w - 10, h - 8, fill='#1e1b2e', outline='#7c3aed', width=1)
            canvas.create_text(
                w / 2, h - 21,
                text=f'🔒 Lv.{self.hero_unlock_level} 解鎖英雄天賦（點擊上方仍可預習）',
                fill='#d8b4fe', font=('Microsoft JhengHei UI', 7, 'bold'),
            )

    def _on_canvas_click(self, canvas: tk.Canvas, event):
        for c, x0, y0, x1, y1, node, status_desc in self._node_hitboxes:
            if c is canvas and x0 <= event.x <= x1 and y0 <= event.y <= y1:
                self.selected_node = node
                tlabel = NODE_TYPE_LABELS.get(node.get('type', 'passive'), '天賦')
                en_part = f" ({node['en_name']})" if node.get('en_name') else ''
                self.node_title_lbl.config(
                    text=f"✨ 【{node['name']}{en_part}】｜{tlabel}｜解鎖 Lv.{node.get('unlock_level', 10)}｜狀態：{status_desc}"
                )
                self.node_desc_lbl.config(text=f"白話解說：{node.get('plain_desc', '')}")
                self.node_impact_lbl.config(text=f"快捷鍵與 /eab 影響：{node.get('hotkey_impact', '無')}")
                self.refresh_all()
                return

    def _refresh_stage_guide(self, build: dict, hero_tree: dict | None):
        stages = build.get('stage_guides', [])
        chosen = stages[0] if stages else {'title': '階段攻略', 'text': ''}
        for st in stages:
            if self.level >= int(st.get('min_level', 10)):
                chosen = st
        self.stage_title_lbl.config(text=f"📖 {chosen['title']}（Lv.{self.level}）")

        self.guide_text.config(state='normal')
        self.guide_text.delete('1.0', tk.END)
        if build.get('one_liner'):
            self.guide_text.insert(tk.END, f"💡 核心打法一句話：{build['one_liner']}\n\n", 'oneliner')
        self.guide_text.insert(tk.END, f"🪜 本階段重點（Lv.{self.level}）：", 'heading')
        self.guide_text.insert(tk.END, f"{chosen.get('text', '')}\n\n", 'body')
        if build.get('beginner_principle'):
            self.guide_text.insert(tk.END, '🧠 新手運作原理：', 'heading')
            self.guide_text.insert(tk.END, f"{build['beginner_principle']}\n\n", 'body')
        if build.get('opener_burst'):
            self.guide_text.insert(tk.END, '🔥 起手與爆發循環：', 'heading')
            self.guide_text.insert(tk.END, f"{build['opener_burst']}\n", 'body')
        if hero_tree and self.level >= self.hero_unlock_level:
            self.guide_text.insert(tk.END, f"\n🌟 搭配英雄天賦【{hero_tree['name']}】：", 'heading')
            self.guide_text.insert(tk.END, hero_tree.get('summary', ''), 'body')
        self.guide_text.config(state='disabled')

    def _refresh_hotkeys(self, spec: dict, build: dict, cls_pts: dict, hero_pts: dict, spec_pts: dict):
        for w in self.hotkey_frame.winfo_children():
            w.destroy()
        rec_ids = set(cls_pts) | set(hero_pts) | set(spec_pts)

        for hk in resolve_build_hotkeys(spec, build):
            unlocked = self.level >= int(hk.get('unlock_level', 1))
            req_tid = hk.get('required_talent')
            has_talent = (not req_tid) or (req_tid in rec_ids)
            active_now = unlocked and has_talent

            row = tk.Frame(
                self.hotkey_frame,
                bg='#0d1117' if active_now else '#11141a',
                highlightbackground='#30363d', highlightthickness=1, padx=6, pady=2,
            )
            row.pack(fill='x', pady=1)

            tk.Label(
                row, text=f"鍵 {hk['key']}",
                bg='#2a2216' if active_now else '#1f2937',
                fg='#fbbf24' if active_now else '#64748b',
                font=('Consolas', 8, 'bold'), width=5,
            ).pack(side='left', padx=(0, 6))

            title_txt = f"{hk['skill']} ({hk['category']})"
            if not unlocked:
                title_txt += f" [🔒Lv.{hk['unlock_level']}]"
            elif not has_talent:
                title_txt += ' [待點前置]'

            tk.Label(
                row, text=title_txt,
                bg=row['bg'], fg='#f0f6fc' if active_now else '#64748b',
                font=('Microsoft JhengHei UI', 8, 'bold'), anchor='w',
            ).pack(side='left')

            tk.Label(
                row, text=hk['resource_hint'],
                bg=row['bg'], fg='#93c5fd' if active_now else '#475569',
                font=('Microsoft JhengHei UI', 7), anchor='e',
            ).pack(side='right')

    def _refresh_eab_panel(self):
        checks = evaluate_eab_checks(self.data, self.spec_id, self.build_id, self.level, self.eab_state)
        self.eab_text.config(state='normal')
        self.eab_text.delete('1.0', tk.END)
        for sev, msg in checks:
            self.eab_text.insert(tk.END, msg + '\n', sev)
        self.eab_text.config(state='disabled')

    def _on_apply_draft(self):
        if not messagebox.askyesno(
            '確認套用建議草稿',
            '這會先自動備份目前的 config.json，再將此盜賊流派的 1~0 建議配置寫入目前 Profile 的 Skill_1~Skill_0 草稿。\n\n'
            '⚠️ 所有技能格會保持「停用 (enabled=False)」以防止誤觸發，確認後請自行勾選啟用並按存檔。\n\n確定要套用嗎？',
            parent=self.win,
        ):
            return
        try:
            backup_path = apply_rogue_draft_to_profile(self.app, self.spec_id, self.build_id, self.level, self.data)
            messagebox.showinfo(
                '已套用建議草稿',
                f'已自動備份原設定至：\n{backup_path.name}\n\n1~0 建議配置草稿已寫入目前 Profile（全部技能維持停用），請回到主視窗確認！',
                parent=self.win,
            )
        except Exception as exc:
            messagebox.showerror('套用草稿失敗', str(exc), parent=self.win)

    def close(self):
        try:
            if self.win.winfo_exists():
                self.win.destroy()
        except Exception:
            pass
        if getattr(self.app, 'rogue_talent_window', None) is self:
            self.app.rogue_talent_window = None


def open_rogue_talent_guide(app):
    """開啟或置頂盜賊模擬天賦樹與流派配鍵引導視窗。"""
    existing = getattr(app, 'rogue_talent_window', None)
    if existing is not None:
        try:
            if existing.win.winfo_exists():
                existing.win.lift()
                return existing
        except Exception:
            pass
    app.rogue_talent_window = RogueTalentGuideWindow(app)
    return app.rogue_talent_window
