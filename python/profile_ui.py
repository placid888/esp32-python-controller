"""Tk profile and generic node editor. Network work stays in transport.py."""
import copy
import json
import time
import tkinter as tk
from tkinter import ttk,simpledialog,messagebox,scrolledtext
from PIL import Image
import profile_store as store
import aoe_mode
import cast_guard
import boss_priority
import party_healer
import dispel_guard
import priority_boost
import heartbeat_guard
import reflex_guard
import safety_ui
import class_logic_ui
import profession_ui
import endpoint_settings
import lcd_settings
import spec_ui
import eab_sync
from class_registry import recommended_party_strategy, spec_definition
from mark_icon import DEFAULT_ICON_ROI, DEFAULT_ICON_SIZE, DEFAULT_ICON_THRESHOLD, MarkIconDetector
from mark_opener import mark_settings
from skill_model import (
    BARBED_SHOT_PRESETS,
    SKILL_PRIORITY,
    TACTICAL_SKILL_SLOTS,
    format_skill_priority,
    normalize_skill_priority,
    skill_command,
    validate_barbed_shot_settings,
)
MARK_LABELS={'off':'關閉','pre_combat':'A－開戰前印記','post_combat':'B－開戰後印記'}
MARK_DETECT_LABELS={'both':'WA＋原生目標圖示(雙保險)','debuff_icon':'僅原生目標圖示(免WA)','wa_node':'僅 WA 綠方塊'}
CAST_MODE_LABELS={'dark':'變暗觸發(黑底)','brightness':'變亮觸發(亮條)','color':'指定顏色(RGB)'}
HEALER_STRATEGY_LABELS={
    'holy':'神聖直補',
    'discipline':'戒律救贖',
    'direct_heal':'通用直覺補血',
    'preventive_heal':'通用預鋪HoT/盾',
    'ally_utility':'隊友支援(誤導/保命)',
}
BARBED_LABELS={k:v['label'] for k,v in BARBED_SHOT_PRESETS.items()}

class ProfileMixin:
    def create_profile_bar(self):
        # Card 1 (full-width): Profile + Character/Spec
        left_card=ttk.LabelFrame(self.profile_parent,text='設定檔與角色專精',padding=10)
        left_card.pack(fill='x',padx=10,pady=(8,6))
        prof_row=ttk.Frame(left_card);prof_row.pack(fill='x',pady=(0,6))
        ttk.Label(prof_row,text='Profile：').pack(side='left')
        self.profile_var=tk.StringVar(value=self.active_profile_name)
        self.profile_combo=ttk.Combobox(prof_row,textvariable=self.profile_var,state='readonly',values=list(self.profile_data['profiles']),width=18)
        self.profile_combo.pack(side='left',padx=(4,8))
        self.profile_combo.bind('<<ComboboxSelected>>',self.switch_profile)
        for text,cmd in [('新增',self.new_profile),('改名',self.rename_profile),('刪除',self.delete_profile),('🪪 抓取遊戲人物',self.sync_profile_from_game)]:
            ttk.Button(prof_row,text=text,command=cmd).pack(side='left',padx=(0,4))
        ttk.Separator(left_card,orient='horizontal').pack(fill='x',pady=6)
        spec_ui.create_bar(self,parent=left_card)

        # Card 2 (full-width): 模組化 4 子分頁戰鬥設定（告別超長捲動牆）
        combat_box=ttk.LabelFrame(self.profile_parent,text='戰鬥與技能邏輯設定（依功能分頁整理）',padding=8)
        combat_box.pack(fill='x',padx=10,pady=(0,6))
        # 自動存檔狀態：改完任何設定約 0.7 秒自動存進目前 Profile（監控中會自動用新設定重新啟動）
        save_row=ttk.Frame(combat_box);save_row.pack(fill='x',pady=(0,4))
        self.autosave_status_var=tk.StringVar(value='💾 設定改完會自動存檔（約 0.7 秒），不用再按「立即儲存」')
        ttk.Label(save_row,textvariable=self.autosave_status_var,foreground='#34d399').pack(side='left')
        self.game_sync_status_var=tk.StringVar(value='')
        ttk.Label(save_row,textvariable=self.game_sync_status_var,foreground='#38bdf8').pack(side='left',padx=(16,0))
        self._autosave_after_id=None
        for seq in ('<KeyRelease>','<ButtonRelease-1>','<<ComboboxSelected>>','<FocusOut>'):
            self.root.bind_all(seq,self.schedule_autosave,add='+')

        self.combat_subtabs=ttk.Notebook(combat_box)
        self.combat_subtabs.pack(fill='x',expand=True)
        tab_basic=ttk.Frame(self.combat_subtabs,padding=8)
        tab_guard=ttk.Frame(self.combat_subtabs,padding=8)
        tab_aoe_heal=ttk.Frame(self.combat_subtabs,padding=8)
        self.combat_subtabs.add(tab_basic,text='⚔️ 基礎輸出與 /eab 同步')
        self.combat_subtabs.add(tab_guard,text='🛡️ 防打斷與王戰')
        self.combat_subtabs.add(tab_aoe_heal,text='🔥 AoE 與小隊補血')
        class_logic_ui.build(
            self,
            self.combat_subtabs,
            barbed_labels=BARBED_LABELS,
            mark_labels=MARK_LABELS,
            mark_detect_labels=MARK_DETECT_LABELS,
            skill_priority=SKILL_PRIORITY,
        )
        safety_ui.build(self,self.combat_subtabs)

        # --- 子分頁 1：基礎輸出、10 格免逗號順序與魔獸 /eab 同步 ---
        mode_row=ttk.Frame(tab_basic);mode_row.pack(fill='x',pady=(0,8))
        ttk.Label(mode_row,text='開戰方式').pack(side='left',padx=(0,6))
        self.combat_mode_var=tk.StringVar(value='自動開戰')
        self.combat_mode_combo=ttk.Combobox(mode_row,textvariable=self.combat_mode_var,values=('自動開戰','手動第一下'),state='readonly',width=12)
        self.combat_mode_combo.pack(side='left',padx=(0,12))
        ttk.Label(mode_row,text='技能順序').pack(side='left',padx=(0,6))
        self.skill_priority_var=tk.StringVar(value=format_skill_priority(SKILL_PRIORITY))
        self.skill_priority_entry=ttk.Frame(mode_row)
        self.skill_priority_entry.pack(side='left')
        self._syncing_priority_slots=False
        self.skill_priority_slot_vars=[]
        for idx,default_key in enumerate('1234567890'):
            sv=tk.StringVar(value=default_key)
            ent=ttk.Entry(self.skill_priority_entry,textvariable=sv,width=2,justify='center')
            ent.pack(side='left',padx=1)
            sv.trace_add('write',lambda *_a,i=idx:self._on_priority_slot_edit(i))
            self.skill_priority_slot_vars.append(sv)
        self.skill_priority_var.trace_add('write',lambda *_a:self._sync_slots_from_priority_var())
        ttk.Button(self.skill_priority_entry,text='重設1~0',command=self._reset_priority_slots).pack(side='left',padx=(6,4))
        ttk.Label(self.skill_priority_entry,text='(- + 保留手動)',foreground='#94a3b8').pack(side='left')

        eab_row=ttk.Frame(tab_basic);eab_row.pack(fill='x',pady=(2,0))
        ttk.Button(eab_row,text='🔄 從魔獸 /eab 同步設定',style='Primary.TButton',command=self.sync_from_wow_eab).pack(side='left',padx=(0,10))
        self.eab_sync_status_var=tk.StringVar(value='在遊戲 /eab 改完並 /reload 後，點左側按鈕即可自動讀取座標與啟用狀態。')
        ttk.Label(eab_row,textvariable=self.eab_sync_status_var,foreground='#38bdf8',wraplength=650,justify='left').pack(side='left',fill='x',expand=True)

        # --- 子分頁 4（動態職業與專精邏輯）已由 class_logic_ui.build() 建立 ---

        # --- 子分頁 2：施法條防打斷與王戰切順位 ---
        cast_row1=ttk.Frame(tab_guard);cast_row1.pack(fill='x')
        self.cast_guard_enabled_var=tk.BooleanVar(value=False)
        self.cast_guard_chk=ttk.Checkbutton(cast_row1,text='施法條防打斷',variable=self.cast_guard_enabled_var)
        self.cast_guard_chk.pack(side='left',padx=(0,8))
        ttk.Label(cast_row1,text='X').pack(side='left',padx=(0,3))
        self.cast_guard_x_var=tk.StringVar(value=str(cast_guard.DEFAULT_CAST_GUARD['x']))
        ttk.Entry(cast_row1,textvariable=self.cast_guard_x_var,width=5).pack(side='left',padx=(0,6))
        ttk.Label(cast_row1,text='Y').pack(side='left',padx=(0,3))
        self.cast_guard_y_var=tk.StringVar(value=str(cast_guard.DEFAULT_CAST_GUARD['y']))
        ttk.Entry(cast_row1,textvariable=self.cast_guard_y_var,width=5).pack(side='left',padx=(0,8))
        ttk.Label(cast_row1,text='模式').pack(side='left',padx=(0,4))
        self.cast_guard_mode_var=tk.StringVar(value=CAST_MODE_LABELS[cast_guard.DEFAULT_CAST_GUARD['mode']])
        ttk.Combobox(cast_row1,textvariable=self.cast_guard_mode_var,values=tuple(CAST_MODE_LABELS.values()),state='readonly',width=14).pack(side='left',padx=(0,8))
        ttk.Label(cast_row1,text='門檻').pack(side='left',padx=(0,3))
        self.cast_guard_threshold_var=tk.StringVar(value=str(cast_guard.DEFAULT_CAST_GUARD['threshold']))
        ttk.Entry(cast_row1,textvariable=self.cast_guard_threshold_var,width=4).pack(side='left')

        cast_row2=ttk.Frame(tab_guard);cast_row2.pack(fill='x',pady=(4,0))
        ttk.Label(cast_row2,text='容許穿插鍵').pack(side='left',padx=(0,4))
        self.cast_guard_allow_var=tk.StringVar(value='')
        ttk.Entry(cast_row2,textvariable=self.cast_guard_allow_var,width=6).pack(side='left',padx=(0,8))
        ttk.Button(cast_row2,text='測試施法條',width=10,command=lambda:self.test_cast_guard(hide_window=True)).pack(side='left',padx=(0,8))
        self.cast_guard_test_var=tk.StringVar(value='尚未測試')
        ttk.Label(cast_row2,textvariable=self.cast_guard_test_var,foreground='#94a3b8').pack(side='left')

        ttk.Separator(tab_guard,orient='horizontal').pack(fill='x',pady=8)
        boss_row1=ttk.Frame(tab_guard);boss_row1.pack(fill='x')
        self.boss_enabled_var=tk.BooleanVar(value=False)
        ttk.Checkbutton(boss_row1,text='高血量/王自動切順位',variable=self.boss_enabled_var).pack(side='left',padx=(0,8))
        ttk.Label(boss_row1,text='王戰順位').pack(side='left',padx=(0,4))
        self.boss_priority_var=tk.StringVar(value=format_skill_priority(boss_priority.DEFAULT_BOSS_PRIORITY['skill_priority']))
        ttk.Entry(boss_row1,textvariable=self.boss_priority_var,width=16).pack(side='left',padx=(0,8))
        ttk.Label(boss_row1,text='X').pack(side='left',padx=(0,3))
        self.boss_x_var=tk.StringVar(value=str(boss_priority.DEFAULT_BOSS_PRIORITY['x']))
        ttk.Entry(boss_row1,textvariable=self.boss_x_var,width=5).pack(side='left',padx=(0,6))
        ttk.Label(boss_row1,text='Y').pack(side='left',padx=(0,3))
        self.boss_y_var=tk.StringVar(value=str(boss_priority.DEFAULT_BOSS_PRIORITY['y']))
        ttk.Entry(boss_row1,textvariable=self.boss_y_var,width=5).pack(side='left')

        boss_row2=ttk.Frame(tab_guard);boss_row2.pack(fill='x',pady=(4,0))
        ttk.Label(boss_row2,text='色塊RGB').pack(side='left',padx=(0,4))
        self.boss_rgb_var=tk.StringVar(value='255,0,255')
        ttk.Entry(boss_row2,textvariable=self.boss_rgb_var,width=11).pack(side='left',padx=(0,8))
        ttk.Button(boss_row2,text='測試高血量色塊',width=13,command=lambda:self.test_boss_priority(hide_window=True)).pack(side='left',padx=(0,6))
        ttk.Button(boss_row2,text='WeakAuras 腳本',width=13,command=self.show_boss_wa_guide).pack(side='left',padx=(0,8))
        self.boss_test_var=tk.StringVar(value='尚未測試')
        ttk.Label(boss_row2,textvariable=self.boss_test_var,foreground='#94a3b8').pack(side='left')

        ttk.Separator(tab_guard,orient='horizontal').pack(fill='x',pady=8)
        dispel_row1=ttk.Frame(tab_guard);dispel_row1.pack(fill='x')
        self.dispel_enabled_var=tk.BooleanVar(value=False)
        ttk.Checkbutton(dispel_row1,text='✨ 目標增益優先驅散（第一優先）',variable=self.dispel_enabled_var).pack(side='left',padx=(0,8))
        ttk.Label(dispel_row1,text='驅散鍵').pack(side='left',padx=(0,4))
        self.dispel_key_var=tk.StringVar(value=dispel_guard.DEFAULT_DISPEL_GUARD['key'])
        ttk.Entry(dispel_row1,textvariable=self.dispel_key_var,width=5).pack(side='left',padx=(0,8))
        ttk.Label(dispel_row1,text='X').pack(side='left',padx=(0,3))
        self.dispel_x_var=tk.StringVar(value=str(dispel_guard.DEFAULT_DISPEL_GUARD['x']))
        ttk.Entry(dispel_row1,textvariable=self.dispel_x_var,width=5).pack(side='left',padx=(0,6))
        ttk.Label(dispel_row1,text='Y').pack(side='left',padx=(0,3))
        self.dispel_y_var=tk.StringVar(value=str(dispel_guard.DEFAULT_DISPEL_GUARD['y']))
        ttk.Entry(dispel_row1,textvariable=self.dispel_y_var,width=5).pack(side='left',padx=(0,8))
        ttk.Label(dispel_row1,text='RGB').pack(side='left',padx=(0,4))
        self.dispel_rgb_var=tk.StringVar(value='0,0,255')
        ttk.Entry(dispel_row1,textvariable=self.dispel_rgb_var,width=10).pack(side='left',padx=(0,8))
        ttk.Label(dispel_row1,text='冷卻ms').pack(side='left',padx=(0,3))
        self.dispel_cd_var=tk.StringVar(value=str(dispel_guard.DEFAULT_DISPEL_GUARD['cooldown_ms']))
        ttk.Entry(dispel_row1,textvariable=self.dispel_cd_var,width=6).pack(side='left')

        dispel_row2=ttk.Frame(tab_guard);dispel_row2.pack(fill='x',pady=(4,0))
        ttk.Button(dispel_row2,text='測試驅散色塊',width=12,command=lambda:self.test_dispel_guard(hide_window=True)).pack(side='left',padx=(0,8))
        self.dispel_test_var=tk.StringVar(value='尚未測試')
        ttk.Label(dispel_row2,textvariable=self.dispel_test_var,foreground='#94a3b8').pack(side='left',padx=(0,10))
        self.dispel_hint_var=tk.StringVar(value='')
        ttk.Label(dispel_row2,textvariable=self.dispel_hint_var,foreground='#38bdf8').pack(side='left')

        # --- 子分頁 3：AoE 熱鍵切換與 5 人本小隊支援／自動補血 ---
        aoe_row1=ttk.Frame(tab_aoe_heal);aoe_row1.pack(fill='x')
        self.aoe_enabled_var=tk.BooleanVar(value=False)
        ttk.Checkbutton(aoe_row1,text='啟用 AoE 熱鍵切換',variable=self.aoe_enabled_var).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row1,text='熱鍵').pack(side='left',padx=(0,4))
        self.aoe_hotkey_var=tk.StringVar(value=aoe_mode.DEFAULT_AOE_MODE['hotkey'])
        ttk.Combobox(aoe_row1,textvariable=self.aoe_hotkey_var,values=aoe_mode.AOE_HOTKEY_CHOICES,state='normal',width=10).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row1,text='AoE 技能白名單').pack(side='left',padx=(0,4))
        self.aoe_priority_var=tk.StringVar(value='')
        ttk.Entry(aoe_row1,textvariable=self.aoe_priority_var,width=16).pack(side='left',fill='x',expand=True,padx=(0,6))
        ttk.Label(aoe_row1,text='(僅放填寫鍵，未填如衝鋒不施放)',foreground='#94a3b8').pack(side='left')

        aoe_row2=ttk.Frame(tab_aoe_heal);aoe_row2.pack(fill='x',pady=(4,0))
        self.aoe_auto_tab_var=tk.BooleanVar(value=aoe_mode.DEFAULT_AOE_MODE['auto_tab'])
        ttk.Checkbutton(aoe_row2,text='戰鬥死怪自動換目標',variable=self.aoe_auto_tab_var).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row2,text='換目標鍵').pack(side='left',padx=(0,4))
        self.aoe_tab_key_var=tk.StringVar(value=aoe_mode.DEFAULT_AOE_MODE['tab_key'])
        ttk.Entry(aoe_row2,textvariable=self.aoe_tab_key_var,width=6).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row2,text='緩衝ms').pack(side='left',padx=(0,3))
        self.aoe_tab_delay_var=tk.StringVar(value=str(aoe_mode.DEFAULT_AOE_MODE['tab_delay_ms']))
        ttk.Entry(aoe_row2,textvariable=self.aoe_tab_delay_var,width=5).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row2,text='重試ms').pack(side='left',padx=(0,3))
        self.aoe_tab_retry_var=tk.StringVar(value=str(aoe_mode.DEFAULT_AOE_MODE['tab_retry_ms']))
        ttk.Entry(aoe_row2,textvariable=self.aoe_tab_retry_var,width=5).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row2,text='上限').pack(side='left',padx=(0,3))
        self.aoe_tab_max_var=tk.StringVar(value=str(aoe_mode.DEFAULT_AOE_MODE['tab_max_attempts']))
        ttk.Entry(aoe_row2,textvariable=self.aoe_tab_max_var,width=3).pack(side='left')

        aoe_row3=ttk.Frame(tab_aoe_heal);aoe_row3.pack(fill='x',pady=(4,0))
        self.aoe_auto_ooc_var=tk.BooleanVar(value=aoe_mode.DEFAULT_AOE_MODE['auto_exit_on_ooc'])
        ttk.Checkbutton(aoe_row3,text='脫戰自動切回單體',variable=self.aoe_auto_ooc_var).pack(side='left',padx=(0,6))
        ttk.Label(aoe_row3,text='防抖ms').pack(side='left',padx=(0,3))
        self.aoe_ooc_delay_var=tk.StringVar(value=str(aoe_mode.DEFAULT_AOE_MODE['ooc_exit_delay_ms']))
        ttk.Entry(aoe_row3,textvariable=self.aoe_ooc_delay_var,width=5).pack(side='left',padx=(0,8))
        self.aoe_overlay_enabled_var=tk.BooleanVar(value=aoe_mode.DEFAULT_AOE_MODE['overlay_enabled'])
        ttk.Checkbutton(aoe_row3,text='螢幕大字提示',variable=self.aoe_overlay_enabled_var).pack(side='left',padx=(0,6))
        self.aoe_sound_enabled_var=tk.BooleanVar(value=aoe_mode.DEFAULT_AOE_MODE['sound_enabled'])
        ttk.Checkbutton(aoe_row3,text='提示音',variable=self.aoe_sound_enabled_var).pack(side='left',padx=(0,8))
        self.btn_aoe_overlay_pos=ttk.Button(aoe_row3,text='調整浮層位置',command=self.toggle_aoe_overlay_move)
        self.btn_aoe_overlay_pos.pack(side='left',padx=(0,6))
        ttk.Button(aoe_row3,text='安全換目標巨集',command=self.show_aoe_macro_guide).pack(side='left')

        aoe_row4=ttk.Frame(tab_aoe_heal);aoe_row4.pack(fill='x',pady=(4,0))
        self.aoe_auto_detect_var=tk.BooleanVar(value=aoe_mode.DEFAULT_AOE_MODE['auto_detect'])
        ttk.Checkbutton(aoe_row4,text='自動判別群怪',variable=self.aoe_auto_detect_var).pack(side='left',padx=(0,4))
        ttk.Label(aoe_row4,text='交戰敵人≥').pack(side='left',padx=(0,2))
        self.aoe_auto_min_var=tk.StringVar(value=str(aoe_mode.DEFAULT_AOE_MODE['auto_min_enemies']))
        ttk.Spinbox(aoe_row4,from_=2,to=10,textvariable=self.aoe_auto_min_var,width=3).pack(side='left',padx=(0,2))
        ttk.Label(aoe_row4,text='隻（同步時自動設定 /eab 色塊）').pack(side='left',padx=(0,8))
        ttk.Label(aoe_row4,text='亮多久切群怪ms').pack(side='left',padx=(0,3))
        self.aoe_auto_enter_var=tk.StringVar(value=str(aoe_mode.DEFAULT_AOE_MODE['auto_enter_ms']))
        ttk.Entry(aoe_row4,textvariable=self.aoe_auto_enter_var,width=5).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row4,text='熄多久切回單體ms').pack(side='left',padx=(0,3))
        self.aoe_auto_exit_var=tk.StringVar(value=str(aoe_mode.DEFAULT_AOE_MODE['auto_exit_ms']))
        ttk.Entry(aoe_row4,textvariable=self.aoe_auto_exit_var,width=5).pack(side='left',padx=(0,8))
        ttk.Label(aoe_row4,text='(需先勾「啟用 AoE 熱鍵切換」；熱鍵仍可手動覆蓋)',foreground='#94a3b8').pack(side='left')

        ttk.Separator(tab_aoe_heal,orient='horizontal').pack(fill='x',pady=8)
        heal_row1=ttk.Frame(tab_aoe_heal);heal_row1.pack(fill='x')
        self.party_healer_enabled_var=tk.BooleanVar(value=False)
        ttk.Checkbutton(heal_row1,text='5人本小隊支援/補血',variable=self.party_healer_enabled_var).pack(side='left',padx=(0,8))
        ttk.Label(heal_row1,text='策略').pack(side='left',padx=(0,4))
        self.party_healer_strategy_var=tk.StringVar(value=HEALER_STRATEGY_LABELS[party_healer.DEFAULT_PARTY_HEALER['strategy']])
        ttk.Combobox(heal_row1,textvariable=self.party_healer_strategy_var,values=tuple(HEALER_STRATEGY_LABELS.values()),state='readonly',width=17).pack(side='left',padx=(0,8))
        ttk.Label(heal_row1,text='指定格(0自動)').pack(side='left',padx=(0,3))
        self.party_healer_slot_var=tk.StringVar(value=str(party_healer.DEFAULT_PARTY_HEALER['support_slot']))
        ttk.Entry(heal_row1,textvariable=self.party_healer_slot_var,width=2).pack(side='left',padx=(0,6))
        ttk.Label(heal_row1,text='急補%').pack(side='left',padx=(0,3))
        self.party_healer_emerg_var=tk.StringVar(value=str(party_healer.DEFAULT_PARTY_HEALER['emergency_pct']))
        ttk.Entry(heal_row1,textvariable=self.party_healer_emerg_var,width=3).pack(side='left',padx=(0,6))
        ttk.Label(heal_row1,text='常補%').pack(side='left',padx=(0,3))
        self.party_healer_heal_var=tk.StringVar(value=str(party_healer.DEFAULT_PARTY_HEALER['heal_pct']))
        ttk.Entry(heal_row1,textvariable=self.party_healer_heal_var,width=3).pack(side='left',padx=(0,6))
        ttk.Label(heal_row1,text='群補人').pack(side='left',padx=(0,3))
        self.party_healer_aoe_cnt_var=tk.StringVar(value=str(party_healer.DEFAULT_PARTY_HEALER['aoe_min_count']))
        ttk.Entry(heal_row1,textvariable=self.party_healer_aoe_cnt_var,width=2).pack(side='left',padx=(0,8))
        ttk.Button(heal_row1,text='套用專精建議',width=12,command=self.apply_recommended_party_strategy).pack(side='left',padx=(0,4))
        ttk.Button(heal_row1,text='📐 框選小隊血條',width=14,command=self.capture_party_healer_roi).pack(side='left',padx=(0,4))
        ttk.Button(heal_row1,text='測試掃描5格',width=11,command=lambda:self.test_party_healer(hide_window=True)).pack(side='left')
        self.party_roi_calibrated_var=tk.BooleanVar(value=False)

        heal_row2=ttk.Frame(tab_aoe_heal);heal_row2.pack(fill='x',pady=(4,0))
        ttk.Label(heal_row2,text='小隊ROI(共用)').pack(side='left',padx=(0,4))
        self.party_healer_roi_var=tk.StringVar(value=party_healer.DEFAULT_PARTY_HEALER['roi'])
        ttk.Entry(heal_row2,textvariable=self.party_healer_roi_var,width=15).pack(side='left',padx=(0,8))
        ttk.Label(heal_row2,text='隊友5鍵').pack(side='left',padx=(0,3))
        self.party_healer_targets_var=tk.StringVar(value=','.join(party_healer.DEFAULT_PARTY_HEALER['target_keys']))
        ttk.Entry(heal_row2,textvariable=self.party_healer_targets_var,width=16).pack(side='left',padx=(0,8))
        ttk.Label(heal_row2,text='急補群盾').pack(side='left',padx=(0,3))
        self.party_healer_skills_var=tk.StringVar(value=','.join([
            party_healer.DEFAULT_PARTY_HEALER['emergency_key'],
            party_healer.DEFAULT_PARTY_HEALER['heal_key'],
            party_healer.DEFAULT_PARTY_HEALER['aoe_key'],
            party_healer.DEFAULT_PARTY_HEALER['shield_key'],
        ]))
        ttk.Entry(heal_row2,textvariable=self.party_healer_skills_var,width=14).pack(side='left',padx=(0,8))
        ttk.Label(heal_row2,text='協助坦鍵').pack(side='left',padx=(0,3))
        self.party_healer_assist_var=tk.StringVar(value=party_healer.DEFAULT_PARTY_HEALER['assist_key'])
        ttk.Entry(heal_row2,textvariable=self.party_healer_assist_var,width=7).pack(side='left',padx=(0,8))
        self.party_healer_test_var=tk.StringVar(value='尚未測試')
        ttk.Label(heal_row2,textvariable=self.party_healer_test_var,foreground='#94a3b8').pack(side='left')
        heal_row3=ttk.Frame(tab_aoe_heal);heal_row3.pack(fill='x',pady=(2,0))
        self.party_healer_hint_var=tk.StringVar(value='')
        ttk.Label(heal_row3,textvariable=self.party_healer_hint_var,foreground='#64748b').pack(side='left')

        spec_ui.create_spellbook_card(self,self.profile_parent)
    def edited_mark_settings(self):
        mode={v:k for k,v in MARK_LABELS.items()}[self.hunter_mark_mode_var.get()]
        detect_mode={v:k for k,v in MARK_DETECT_LABELS.items()}[self.hunter_mark_detect_var.get()]
        return mark_settings({
            'hunter_mark_mode':mode,
            'hunter_mark_key':self.hunter_mark_key_var.get(),
            'hunter_mark_retry_ms':int(self.hunter_mark_retry_var.get()),
            'hunter_mark_max_attempts':int(self.hunter_mark_max_attempts_var.get()),
            'hunter_mark_detect_mode':detect_mode,
            'hunter_mark_icon_roi':self.hunter_mark_icon_roi_var.get(),
            'hunter_mark_icon_size':int(self.hunter_mark_icon_size_var.get()),
            'hunter_mark_icon_threshold':float(self.hunter_mark_icon_threshold_var.get()),
        })
    def test_hunter_mark_icon(self,hide_window=False):
        if getattr(self,'_mark_icon_testing',False):
            return
        try:
            cfg=self.edited_mark_settings()
            detector=MarkIconDetector(
                roi=cfg['hunter_mark_icon_roi'],
                icon_size=cfg['hunter_mark_icon_size'],
                threshold=cfg['hunter_mark_icon_threshold'],
            )
        except Exception as exc:
            self.mark_icon_test_var.set('測試失敗')
            self.log_msg(f'❌ 圖示偵測測試失敗：{exc}')
            return

        def _run_capture():
            try:
                roi_rgb=self.vision.grab_roi_rgb(*detector.roi)
                try:
                    if roi_rgb.size>0:
                        preview_path=self.app_config_path.resolve().parent/'logs'/'mark_icon_test_roi.png'
                        preview_path.parent.mkdir(parents=True,exist_ok=True)
                        Image.fromarray(roi_rgb,mode='RGB').save(preview_path,format='PNG')
                except Exception:
                    pass
                t0=time.perf_counter()
                matched,detail=detector.match_rgb(roi_rgb)
                elapsed_ms=round((time.perf_counter()-t0)*1000.0,2)
                pos=detail.get('icon_pos')
                if pos is not None:
                    sx=detector.roi[0]+pos[0];sy=detector.roi[1]+pos[1]
                    pos_text=f'({sx},{sy})'
                else:
                    pos_text='(--,--)'
                score=detail['icon_score']
                if matched:
                    self.mark_icon_test_var.set(f'命中 {score:.2f} {pos_text}')
                else:
                    self.mark_icon_test_var.set(f'未命中 {score:.2f}')
                self.log_msg(
                    f"🎯 印記圖示測試：{'命中' if matched else '未命中'} score={score:.4f} "
                    f"(r_ncc={detail['icon_r_ncc']:.3f}, color={detail['icon_color_sim']:.3f}, "
                    f"mae={detail['icon_mae']:.1f}, cand={detail['icon_candidates']}, "
                    f"pos={pos_text}, size={detail['icon_size']}px, roi={detector.roi_str}, {elapsed_ms} ms)"
                )
            except Exception as exc:
                self.mark_icon_test_var.set('測試失敗')
                self.log_msg(f'❌ 圖示偵測測試失敗：{exc}')
            finally:
                self._mark_icon_testing=False
                if hide_window:
                    try:
                        if self.root.winfo_exists():
                            self.root.deiconify()
                            self.root.lift()
                    except Exception:
                        pass

        self._mark_icon_testing=True
        if hide_window:
            self.mark_icon_test_var.set('擷取中…')
            self.root.withdraw()
            self.root.update_idletasks()
            self.root.after(250,_run_capture)
        else:
            _run_capture()
    def edited_combat_mode(self):
        return {'自動開戰':'auto','手動第一下':'manual_first_hit'}[self.combat_mode_var.get()]
    def edited_cast_guard(self):
        base=copy.deepcopy(getattr(self,'runtime_cast_guard',cast_guard.DEFAULT_CAST_GUARD))
        mode={v:k for k,v in CAST_MODE_LABELS.items()}[self.cast_guard_mode_var.get()]
        base.update({
            'enabled':bool(self.cast_guard_enabled_var.get()),
            'x':int(self.cast_guard_x_var.get().strip()),
            'y':int(self.cast_guard_y_var.get().strip()),
            'mode':mode,
            'threshold':int(self.cast_guard_threshold_var.get().strip()),
            'allow_keys':self.cast_guard_allow_var.get().strip(),
        })
        return cast_guard.validate(base)
    @staticmethod
    def _format_healer_keys(keys):
        """將按鍵列表轉為介面顯示字串；若包含逗號鍵則沿用無逗號緊湊格式以免歧義。"""
        if ',' in keys:
            return ''.join(keys)
        return ','.join(keys)

    @staticmethod
    def _parse_healer_keys(raw, expected_count, example_hint):
        """解析逗號分隔的按鍵輸入（如 f1,f2,f3,f4,f5），並相容舊式單字元緊湊寫法（如 [];', 或 8907）。"""
        parts = [p.strip() for p in raw.split(',') if p.strip()]
        if len(parts) == expected_count:
            return parts
        # 若為舊式單字元緊湊寫法（長度剛好等於 expected_count），逐字拆解向下相容
        compact = raw.strip()
        if len(compact) == expected_count and ' ' not in compact:
            return list(compact)
        raise ValueError(f'需填入剛好 {expected_count} 個按鍵，以逗號分隔（例如 {example_hint}）')

    def apply_recommended_party_strategy(self):
        """依目前選中的職業專精套用建議的小隊支援策略。"""
        cls_id = getattr(self, 'active_class_id', None)
        spec_id = getattr(self, 'active_spec_id', None)
        if not cls_id or not spec_id:
            profile = store.active(self.app_config_path)
            cls_id = profile['selected_class']
            spec_id = profile['selected_spec']
        rec = recommended_party_strategy(cls_id, spec_id)
        self.party_healer_strategy_var.set(HEALER_STRATEGY_LABELS[rec])
        self.log_msg(f'已套用 {cls_id}/{spec_id} 建議小隊策略：{HEALER_STRATEGY_LABELS[rec]}')

    def edited_party_healer(self):
        """彙整介面中的 5 人本小隊支援設定欄位，交由 party_healer.validate 嚴格驗證。"""
        base=copy.deepcopy(getattr(self,'runtime_party_healer',party_healer.DEFAULT_PARTY_HEALER))
        strategy={v:k for k,v in HEALER_STRATEGY_LABELS.items()}[self.party_healer_strategy_var.get()]
        target_keys=self._parse_healer_keys(self.party_healer_targets_var.get(), 5, 'f1,f2,f3,f4,f5')
        skill_keys=self._parse_healer_keys(self.party_healer_skills_var.get(), 4, '8,9,0,7 或 shift+1,9,0,7')
        try:
            support_slot=int(self.party_healer_slot_var.get().strip())
            emerg_pct=int(self.party_healer_emerg_var.get().strip())
            heal_pct=int(self.party_healer_heal_var.get().strip())
            aoe_cnt=int(self.party_healer_aoe_cnt_var.get().strip())
        except ValueError as exc:
            raise ValueError('指定格、急補%、常補%、群補人數必須填入整數') from exc
        base.update({
            'enabled':bool(self.party_healer_enabled_var.get()),
            'strategy':strategy,
            'support_slot':support_slot,
            'roi':self.party_healer_roi_var.get().strip(),
            'roi_calibrated':bool(getattr(self,'party_roi_calibrated_var',tk.BooleanVar(value=False)).get()),
            'target_keys':target_keys,
            'emergency_key':skill_keys[0],
            'heal_key':skill_keys[1],
            'aoe_key':skill_keys[2],
            'shield_key':skill_keys[3],
            'assist_key':self.party_healer_assist_var.get().strip(),
            'emergency_pct':emerg_pct,
            'heal_pct':heal_pct,
            'aoe_pct':heal_pct,
            'aoe_min_count':aoe_cnt,
        })
        return party_healer.validate(base)
    def edited_boss_priority(self):
        base=copy.deepcopy(getattr(self,'runtime_boss_priority',boss_priority.DEFAULT_BOSS_PRIORITY))
        rgb_parts=[p.strip() for p in self.boss_rgb_var.get().split(',') if p.strip()]
        if len(rgb_parts)!=3:
            raise ValueError('高血量色塊 RGB 格式需為 R,G,B（例如 255,0,255）')
        base.update({
            'enabled':bool(self.boss_enabled_var.get()),
            'x':int(self.boss_x_var.get().strip()),
            'y':int(self.boss_y_var.get().strip()),
            'r':int(rgb_parts[0]),
            'g':int(rgb_parts[1]),
            'b':int(rgb_parts[2]),
            'skill_priority':normalize_skill_priority(self.boss_priority_var.get()),
        })
        return boss_priority.validate(base)
    def edited_dispel_guard(self):
        base=copy.deepcopy(getattr(self,'runtime_dispel_guard',dispel_guard.DEFAULT_DISPEL_GUARD))
        rgb_parts=[p.strip() for p in self.dispel_rgb_var.get().split(',') if p.strip()]
        if len(rgb_parts)!=3:
            raise ValueError('優先驅散 RGB 格式需為 R,G,B（例如 0,0,255）')
        base.update({
            'enabled':bool(self.dispel_enabled_var.get()),
            'key':self.dispel_key_var.get().strip(),
            'x':int(self.dispel_x_var.get().strip()),
            'y':int(self.dispel_y_var.get().strip()),
            'r':int(rgb_parts[0]),
            'g':int(rgb_parts[1]),
            'b':int(rgb_parts[2]),
            'cooldown_ms':int(self.dispel_cd_var.get().strip()),
        })
        return dispel_guard.validate(base)
    def test_dispel_guard(self,hide_window=False):
        try:
            cfg=self.edited_dispel_guard()
        except Exception as exc:
            self.dispel_test_var.set('測試失敗')
            self.log_msg(f'❌ 驅散色塊測試失敗：{exc}')
            return
        def _run():
            try:
                matched,detail=dispel_guard.sample_dispel_guard(self.vision,cfg)
                st='偵測到增益(優先驅散)' if matched else '無增益(正常輸出)'
                self.dispel_test_var.set(f"{st} RGB={detail['actual_rgb']}")
                self.log_msg(f"✨ 驅散色塊測試：{st} X={cfg['x']} Y={cfg['y']} rgb={detail['actual_rgb']} ratio={detail['ratio']}")
            except Exception as exc:
                self.dispel_test_var.set('測試失敗')
                self.log_msg(f'❌ 驅散色塊測試失敗：{exc}')
            finally:
                if hide_window:
                    try:
                        if self.root.winfo_exists():self.root.deiconify();self.root.lift()
                    except Exception:pass
        if hide_window:
            self.dispel_test_var.set('擷取中…')
            self.root.withdraw();self.root.update_idletasks();self.root.after(250,_run)
        else:
            _run()
    def show_boss_wa_guide(self):
        win=tk.Toplevel(self.root)
        win.title('WeakAuras 高血量 / 菁英色塊腳本')
        win.geometry('640x360')
        txt=scrolledtext.ScrolledText(win,font=('Consolas',10))
        txt.pack(fill='both',expand=True,padx=8,pady=8)
        txt.insert('1.0',boss_priority.WEAKAURAS_BOSS_GUIDE)
    def edited_aoe_mode(self):
        """彙整介面中的 AoE 設定欄位並保留既有浮層座標，交由 aoe_mode.validate 嚴格驗證。"""
        base=copy.deepcopy(getattr(self,'runtime_aoe_mode',aoe_mode.DEFAULT_AOE_MODE))
        try:
            tab_delay=int(self.aoe_tab_delay_var.get().strip())
            tab_retry=int(self.aoe_tab_retry_var.get().strip())
            tab_max=int(self.aoe_tab_max_var.get().strip())
            ooc_delay=int(self.aoe_ooc_delay_var.get().strip())
            auto_enter=int(self.aoe_auto_enter_var.get().strip())
            auto_exit=int(self.aoe_auto_exit_var.get().strip())
            auto_min=int(self.aoe_auto_min_var.get().strip())
        except ValueError as exc:
            raise ValueError('AoE 緩衝、重試、上限、防抖與自動群怪延遲必須填入整數') from exc
        base.update({
            'enabled':bool(self.aoe_enabled_var.get()),
            'hotkey':self.aoe_hotkey_var.get(),
            'skill_priority':aoe_mode.normalize_aoe_skill_priority(self.aoe_priority_var.get()),
            'auto_tab':bool(self.aoe_auto_tab_var.get()),
            'tab_key':self.aoe_tab_key_var.get(),
            'tab_delay_ms':tab_delay,
            'tab_retry_ms':tab_retry,
            'tab_max_attempts':tab_max,
            'auto_exit_on_ooc':bool(self.aoe_auto_ooc_var.get()),
            'ooc_exit_delay_ms':ooc_delay,
            'overlay_enabled':bool(self.aoe_overlay_enabled_var.get()),
            'sound_enabled':bool(self.aoe_sound_enabled_var.get()),
            'auto_detect':bool(self.aoe_auto_detect_var.get()),
            'auto_min_enemies':auto_min,
            'auto_enter_ms':auto_enter,
            'auto_exit_ms':auto_exit,
        })
        return aoe_mode.validate(base)
    def show_aoe_macro_guide(self):
        """彈出說明視窗，提供魔獸戰鬥安全換目標巨集與雙模韌體免重燒設定教學。"""
        win=tk.Toplevel(self.root)
        win.title('AoE 戰鬥安全換目標巨集說明')
        win.geometry('680x360')
        txt=scrolledtext.ScrolledText(win,font=('Consolas',10))
        txt.pack(fill='both',expand=True,padx=8,pady=8)
        guide=(
            "【AoE 戰鬥安全換目標巨集（免重燒雙模韌體）】\n\n"
            "1. 在遊戲輸入 /eab m 開啟內建巨集庫，於「全職業通用」拖出「戰鬥換怪」，\n"
            "   或新增巨集貼入以下指令：\n\n"
            f"   {aoe_mode.SAFE_TARGET_MACRO_TEXT}\n\n"
            "2. 將此巨集放到不常手按的快捷鍵（建議綁 F11，避開 Pawn 的 ] 與釣魚 F6，並與 Python 欄位「換目標鍵」相同）。\n"
            "3. 雙重保護機制：\n"
            "   - 現有雙模韌體可改綁 f11 搭配安全換目標巨集（新版韌體亦已支援原生 \"tab\"）。\n"
            "   - 巨集內的 [combat,...] 可確保脫戰瞬間絕不誤引路人怪，且不搶切你剛手動選中的目標。\n"
            "4. 熱鍵可使用滑鼠側鍵映射（如 F13~F24、Alt+Q、`），並搭配螢幕點擊穿透大字提示。\n"
        )
        txt.insert('1.0',guide)
    def test_boss_priority(self,hide_window=False):
        try:
            cfg=self.edited_boss_priority()
            cfg_test=dict(cfg);cfg_test['enabled']=True
        except Exception as exc:
            self.boss_test_var.set('測試失敗')
            self.log_msg(f'❌ 高血量色塊測試失敗：{exc}')
            return
        def _run():
            try:
                matched,detail=boss_priority.sample_boss_node(self.vision,cfg_test)
                rgb=detail.get('actual_rgb',[0,0,0])
                txt='高血量/王(切順位)' if matched else '一般怪(原順位)'
                self.boss_test_var.set(f'{txt} RGB({rgb[0]},{rgb[1]},{rgb[2]})')
                self.log_msg(f"👑 高血量色塊測試：{txt} pos=({cfg['x']},{cfg['y']}) actual_rgb={rgb}")
            except Exception as exc:
                self.boss_test_var.set('測試失敗')
                self.log_msg(f'❌ 高血量色塊測試失敗：{exc}')
            finally:
                if hide_window:
                    try:
                        if self.root.winfo_exists():self.root.deiconify();self.root.lift()
                    except Exception:pass
        if hide_window:
            self.boss_test_var.set('擷取中…')
            self.root.withdraw();self.root.update_idletasks();self.root.after(250,_run)
        else:
            _run()
    def test_cast_guard(self,hide_window=False):
        if getattr(self,'_cast_guard_testing',False):
            return
        try:
            cfg=self.edited_cast_guard()
        except Exception as exc:
            self.cast_guard_test_var.set('測試失敗')
            self.log_msg(f'❌ 施法條測試失敗：{exc}')
            return

        def _run_capture():
            try:
                casting,detail=cast_guard.sample_cast_guard(self.vision,cfg)
                br=detail['brightness']
                state_txt='施法中(暫停)' if casting else '未施法(放行)'
                self.cast_guard_test_var.set(f'{state_txt} 亮{br:.0f}')
                self.log_msg(
                    f"🔮 施法條測試：{state_txt} X={cfg['x']} Y={cfg['y']} "
                    f"mode={cfg['mode']} threshold={cfg['threshold']} "
                    f"brightness={br:.1f} rgb={detail['actual_rgb']} ratio={detail['ratio']}"
                )
            except Exception as exc:
                self.cast_guard_test_var.set('測試失敗')
                self.log_msg(f'❌ 施法條測試失敗：{exc}')
            finally:
                self._cast_guard_testing=False
                if hide_window:
                    try:
                        if self.root.winfo_exists():
                            self.root.deiconify()
                            self.root.lift()
                    except Exception:
                        pass

        self._cast_guard_testing=True
        if hide_window:
            self.cast_guard_test_var.set('擷取中…')
            self.root.withdraw()
            self.root.update_idletasks()
            self.root.after(250,_run_capture)
        else:
            _run_capture()
    def capture_party_healer_roi(self):
        """開啟全螢幕半透明框選層，讓使用者直接用滑鼠框出魔獸左側 5 格小隊血條區域。"""
        if getattr(self,'is_running',False):
            self.log_msg('⚠️ 請先停止監控再框選小隊血條位置。')
            return
        self.root.withdraw()
        self.root.update_idletasks()

        overlay=tk.Toplevel(self.root)
        overlay.overrideredirect(True)
        overlay.attributes('-topmost',True)
        try:
            overlay.attributes('-alpha',0.28)
        except Exception:
            pass
        sw=overlay.winfo_screenwidth()
        sh=overlay.winfo_screenheight()
        overlay.geometry(f'{sw}x{sh}+0+0')
        canvas=tk.Canvas(overlay,bg='#0f172a',highlightthickness=0,cursor='crosshair')
        canvas.pack(fill='both',expand=True)
        canvas.create_text(
            sw//2,48,
            text='請用滑鼠左鍵拖曳框住《魔獸世界》左側 5 格小隊血條（放開即完成，按 Esc 取消）',
            fill='#fde047',font=('Microsoft JhengHei UI',14,'bold'),
        )
        state={'x0':0,'y0':0,'rect':None}

        def finish(cancel=False,bbox=None):
            try:
                if overlay.winfo_exists():overlay.destroy()
            except Exception:
                pass
            try:
                if self.root.winfo_exists():
                    self.root.deiconify()
                    self.root.lift()
            except Exception:
                pass
            if cancel or not bbox:
                self.log_msg('已取消框選小隊血條位置。')
                return
            left,top,width,height=bbox
            roi_str=f'{left},{top},{width},{height}'
            self.party_healer_roi_var.set(roi_str)
            self.party_roi_calibrated_var.set(True)
            if isinstance(getattr(self,'runtime_party_healer',None),dict):
                self.runtime_party_healer['roi']=roi_str
                self.runtime_party_healer['roi_calibrated']=True
            self.party_healer_test_var.set(f'✅ 已框選 {roi_str}（請按儲存設定）')
            self.log_msg(f'📐 已捕捉小隊血條位置 ROI={roi_str}，並標記為已校準！請按「儲存設定」寫入 Profile。')

        def on_down(e):
            state['x0'],state['y0']=e.x_root,e.y_root
            if state['rect'] is not None:
                canvas.delete(state['rect'])
            state['rect']=canvas.create_rectangle(e.x,e.y,e.x,e.y,outline='#facc15',width=3)

        def on_drag(e):
            if state['rect'] is not None:
                canvas.coords(state['rect'],state['x0'],state['y0'],e.x_root,e.y_root)

        def on_up(e):
            x1,y1=e.x_root,e.y_root
            left=min(state['x0'],x1)
            top=min(state['y0'],y1)
            w=abs(x1-state['x0'])
            h=abs(y1-state['y0'])
            if w<20 or h<20:
                finish(cancel=True)
                return
            finish(cancel=False,bbox=(left,top,w,h))

        canvas.bind('<ButtonPress-1>',on_down)
        canvas.bind('<B1-Motion>',on_drag)
        canvas.bind('<ButtonRelease-1>',on_up)
        overlay.bind('<Escape>',lambda _e:finish(cancel=True))
        overlay.focus_force()

    def test_party_healer(self,hide_window=False):
        """截取左側 5 格小隊血條區域並即時顯示每格血量估算結果。"""
        if getattr(self,'_party_healer_testing',False):
            return
        try:
            cfg=self.edited_party_healer()
        except Exception as exc:
            self.party_healer_test_var.set('測試失敗')
            self.log_msg(f'❌ 小隊掃描測試失敗：{exc}')
            return

        def _run_capture():
            try:
                slots=party_healer.PartyBarScanner().scan_vision(self.vision,cfg)
                summary=party_healer.PartyHealerEngine(cfg).format_status(slots)
                if any(s.get('state')=='ok' for s in slots):
                    self.party_roi_calibrated_var.set(True)
                    if isinstance(getattr(self,'runtime_party_healer',None),dict):
                        self.runtime_party_healer['roi_calibrated']=True
                self.party_healer_test_var.set(summary)
                self.log_msg(f"🩺 小隊血條掃描 ({cfg['roi']})：{summary}")
            except Exception as exc:
                self.party_healer_test_var.set('測試失敗')
                self.log_msg(f'❌ 小隊掃描測試失敗：{exc}')
            finally:
                self._party_healer_testing=False
                if hide_window:
                    try:
                        if self.root.winfo_exists():
                            self.root.deiconify()
                            self.root.lift()
                    except Exception:
                        pass

        self._party_healer_testing=True
        if hide_window:
            self.party_healer_test_var.set('擷取中…')
            self.root.withdraw()
            self.root.update_idletasks()
            self.root.after(250,_run_capture)
        else:
            _run_capture()
    def _sync_slots_from_priority_var(self):
        """將 skill_priority_var 同步顯示到 10 個獨立小格子中。"""
        if getattr(self,'_syncing_priority_slots',False) or not hasattr(self,'skill_priority_slot_vars'):
            return
        self._syncing_priority_slots=True
        try:
            ordered=normalize_skill_priority(self.skill_priority_var.get())
            for sv,name in zip(self.skill_priority_slot_vars,ordered):
                sv.set(name.removeprefix('Skill_'))
        except Exception:
            pass
        finally:
            self._syncing_priority_slots=False
    def _on_priority_slot_edit(self,idx):
        """使用者在任一格子輸入數字時，免逗號自動同步回 skill_priority_var。"""
        if getattr(self,'_syncing_priority_slots',False):
            return
        self._syncing_priority_slots=True
        try:
            sv=self.skill_priority_slot_vars[idx]
            raw=''.join(ch for ch in sv.get() if ch in '1234567890')
            if len(raw)>1:
                raw=raw[-1]
            if sv.get()!=raw:
                sv.set(raw)
            keys=[v.get().strip() for v in self.skill_priority_slot_vars if v.get().strip() in '1234567890']
            if keys:
                self.skill_priority_var.set(','.join(keys))
        finally:
            self._syncing_priority_slots=False
    def _reset_priority_slots(self):
        """一鍵將技能順序重設回預設 1~0 順排。"""
        self.skill_priority_var.set(format_skill_priority(SKILL_PRIORITY))
    def edited_skill_priority(self):
        return normalize_skill_priority(self.skill_priority_var.get())
    def edited_priority_boosts(self):
        return priority_boost.validate(copy.deepcopy(getattr(self,'editing_priority_boosts',[])))
    def _refresh_boost_status(self):
        if not hasattr(self,'boost_status_var'):return
        rules=[r for r in self.edited_priority_boosts() if r['enabled']]
        if not rules:
            self.boost_status_var.set('條件式插隊：未使用');return
        parts=[]
        for r in rules:
            where='最前面' if not r['before'] else f"{r['before']} 前面"
            parts.append(f"{r['label'] or r['skill']}：色塊 ({r['x']},{r['y']}) 亮起時 {r['skill']} 排到{where}")
        self.boost_status_var.set('條件式插隊：'+'；'.join(parts))
    def edited_barbed_settings(self):
        mode={v:k for k,v in BARBED_LABELS.items()}[self.barbed_mode_var.get()]
        return validate_barbed_shot_settings(mode,self.barbed_skill_var.get())
    def apply_barbed_preset(self,auto=False):
        settings=self.edited_barbed_settings()
        preset=BARBED_SHOT_PRESETS[settings['barbed_shot_mode']]
        patch=preset['patch']
        if not patch:
            if not auto:self.log_msg('鋒銳射擊目前為「自訂」模式，維持表格手動數值。')
            return
        name=settings['barbed_shot_skill']
        # 換成其他鋒銳射擊模式時，移除這個技能原本的插隊規則；雙優先模式則重新建立
        boosts=[r for r in self.edited_priority_boosts() if r['skill']!=name]
        if preset.get('boost'):
            boosts.insert(0,priority_boost.validate_rule({**preset['boost'],'skill':name}))
        self.editing_priority_boosts=priority_boost.validate(boosts)
        self._refresh_boost_status()
        self.editing_nodes[name].update(copy.deepcopy(patch))
        self.editing_nodes[name]['enabled']=True
        if name in self.config_entries:
            for key,entry in self.config_entries[name].items():
                entry.delete(0,tk.END);entry.insert(0,str(self.editing_nodes[name][key]))
            self.node_vars[name]['enabled'].set(True)
            self.node_vars[name]['mode'].set(self.editing_nodes[name]['mode'])
        self.log_msg(f'已將「{preset["label"]}」套用到 {name}（請按儲存設定寫入 Profile）。')
    def sync_from_wow_eab(self):
        """從魔獸 /eab 的 SavedVariables 檔案讀取真實色塊座標與啟用狀態並套用到目前 Profile。"""
        if getattr(self,'is_running',False):
            self.log_msg('⚠️ 請先停止監控再從魔獸 /eab 同步設定。')
            return
        try:
            data=eab_sync.load_eab_sync(getattr(self,'selected_class','priest'))
        except Exception as exc:
            if hasattr(self,'eab_sync_status_var'):
                self.eab_sync_status_var.set(f'同步失敗：{exc}')
            self.log_msg(f'❌ 從魔獸 /eab 同步失敗：{exc}')
            return

        from skill_model import TACTICAL_SKILL_SLOTS, skill_command
        applied=0
        for name,patch in data['node_patches'].items():
            if hasattr(self,'editing_nodes'):
                if name in self.editing_nodes:
                    self.editing_nodes[name].update(patch)
                    applied+=1
                elif name in TACTICAL_SKILL_SLOTS:
                    node_obj=dict(patch)
                    node_obj.setdefault('threshold',175)
                    node_obj.setdefault('min_delay',25)
                    node_obj.setdefault('max_delay',60)
                    node_obj.setdefault('post_dispatch_cooldown_ms',400)
                    node_obj['command']=skill_command(name)
                    self.editing_nodes[name]=node_obj
                    applied+=1
            if hasattr(self,'config_entries') and name in self.config_entries:
                for field in ('x','y'):
                    ent=self.config_entries[name].get(field)
                    if ent is not None:
                        ent.delete(0,tk.END)
                        ent.insert(0,str(patch[field]))
            if hasattr(self,'node_vars') and name in self.node_vars:
                self.node_vars[name]['enabled'].set(bool(patch['enabled']))
                self.node_vars[name]['mode'].set(patch['mode'])

        boss_patch=data.get('boss_patch')
        if isinstance(boss_patch,dict):
            if hasattr(self,'boss_enabled_var'):self.boss_enabled_var.set(bool(boss_patch['enabled']))
            if hasattr(self,'boss_x_var'):self.boss_x_var.set(str(boss_patch['x']))
            if hasattr(self,'boss_y_var'):self.boss_y_var.set(str(boss_patch['y']))

        snap=data.get('player_snapshot')
        if isinstance(snap,dict) and snap.get('level'):
            try:
                self.character_level=int(snap['level'])
                if hasattr(self,'level_var'):
                    self.level_var.set(str(self.character_level))
            except Exception:
                pass
        spec_ui.refresh_spellbook(self)

        self.refresh_node_visibility()
        summary=data['summary']
        if hasattr(self,'eab_sync_status_var'):
            self.eab_sync_status_var.set('✅ '+summary)
        self.log_msg(f'🔄 {summary}（已套用 {applied} 個節點，請按「儲存設定」寫入 Profile）')

    def create_node_table(self,frame):
        toolbar=ttk.Frame(frame);toolbar.grid(row=0,column=0,columnspan=11,sticky='ew',pady=(0,6))
        self.show_enabled_only_var=tk.BooleanVar(value=False)
        ttk.Checkbutton(toolbar,text='只顯示已啟用節點（隱藏未使用的技能列）',variable=self.show_enabled_only_var,command=self.refresh_node_visibility).pack(side='left')
        self.btn_save_profile=ttk.Button(toolbar,text='立即儲存（平常會自動存）',command=self.save_config_from_entries)
        self.btn_save_profile.pack(side='right',padx=(4,0))
        ttk.Button(toolbar,text='重新載入',command=self.load_config_into_entries).pack(side='right',padx=4)
        ttk.Button(toolbar,text='🔄 同步 /eab',command=self.sync_from_wow_eab).pack(side='right',padx=4)

        headers=['節點（對應 /eab）','啟用','X','Y','門檻','Min','Max','模式','F8','進階','座標系']
        for col,text in enumerate(headers):ttk.Label(frame,text=text,font=('Microsoft JhengHei UI',9,'bold')).grid(row=1,column=col,sticky='w',padx=2,pady=4)
        all_table_nodes = ('Node_Target',) + SKILL_PRIORITY + TACTICAL_SKILL_SLOTS + ('Node_Combat', 'Node_Mark')
        self.config_entries={};self.node_vars={};self.capture_radios={};self.coordinate_labels={};self.node_row_widgets={}
        for row,name in enumerate(all_table_nodes,2):
            row_widgets=[]
            friendly=eab_sync.NODE_FRIENDLY_LABELS.get(name,name)
            lbl=ttk.Label(frame,text=friendly);lbl.grid(row=row,column=0,sticky='w',padx=2,pady=4);row_widgets.append(lbl)
            enabled=tk.BooleanVar();mode=tk.StringVar()
            self.node_vars[name]={'enabled':enabled,'mode':mode}
            chk=ttk.Checkbutton(frame,variable=enabled,command=self.refresh_node_visibility);chk.grid(row=row,column=1,padx=2);row_widgets.append(chk)
            fields={}
            for col,key in enumerate(('x','y','threshold','min_delay','max_delay'),2):
                entry=ttk.Entry(frame,width=4);entry.grid(row=row,column=col,sticky='ew',padx=2,pady=4);fields[key]=entry;row_widgets.append(entry)
            self.config_entries[name]=fields
            cmb=ttk.Combobox(frame,textvariable=mode,values=('brightness','red','color'),state='readonly',width=9);cmb.grid(row=row,column=7,padx=2);row_widgets.append(cmb)
            radio=ttk.Radiobutton(frame,variable=self.capture_target_var,value=name)
            radio.grid(row=row,column=8,padx=2);self.capture_radios[name]=radio;row_widgets.append(radio)
            btn=ttk.Button(frame,text='設定',width=4,command=lambda n=name:self.edit_node(n));btn.grid(row=row,column=9,padx=2);row_widgets.append(btn)
            label=tk.StringVar(value='Desktop');self.coordinate_labels[name]=label
            clbl=ttk.Label(frame,textvariable=label);clbl.grid(row=row,column=10,sticky='w',padx=2);row_widgets.append(clbl)
            self.node_row_widgets[name]=row_widgets
        for col in range(2,7):frame.columnconfigure(col,weight=1)
        ttk.Label(frame,text='brightness：RGB 平均 > 門檻；red：R > 門檻；color：依進階 RGB／Tolerance；Min/Max 單位 ms。第一排 1~0 依「技能順序」執行，第二排 S1~S0 啟用時自動優先插隊。',foreground='#94a3b8',wraplength=840,justify='left').grid(row=len(all_table_nodes)+2,column=0,columnspan=11,sticky='w',padx=2,pady=(6,2))
    def refresh_node_visibility(self):
        only_enabled=getattr(self,'show_enabled_only_var',None)
        filter_on=bool(only_enabled and only_enabled.get())
        for name,widgets in getattr(self,'node_row_widgets',{}).items():
            show=(not filter_on) or self.node_vars[name]['enabled'].get()
            for w in widgets:
                if show:w.grid()
                else:w.grid_remove()
    def edited_nodes(self):
        nodes=copy.deepcopy(self.editing_nodes)
        for name,fields in self.config_entries.items():
            for key,entry in fields.items():nodes[name][key]=int(entry.get().strip())
            nodes[name]['enabled']=self.node_vars[name]['enabled'].get();nodes[name]['mode']=self.node_vars[name]['mode'].get()
            store.validate_node(nodes[name])
        return nodes
    def load_config_into_entries(self,show_log=True):
        if self.is_running:self.stop_loop()
        try:
            profile=store.active(self.app_config_path);spec_ui.refresh(self,profile);nodes=copy.deepcopy(profile['nodes'])
            base_s1=nodes.get('Skill_1') or {}
            base_x=int(base_s1.get('x',24));base_y=int(base_s1.get('y',194))
            for idx,tname in enumerate(TACTICAL_SKILL_SLOTS):
                if not isinstance(nodes.get(tname),dict):
                    nodes[tname]={
                        'x':base_x+idx*28,'y':base_y+26,'enabled':False,'mode':'color',
                        'r':0,'g':255,'b':0,'tolerance':25,'threshold':175,
                        'sample_mode':'3x3','min_delay':25,'max_delay':60,
                        'post_dispatch_cooldown_ms':400,'coordinate_mode':'desktop_absolute',
                        'command':skill_command(tname),
                    }
                else:
                    nodes[tname].setdefault('threshold',175)
                    nodes[tname].setdefault('min_delay',25)
                    nodes[tname].setdefault('max_delay',60)
                    nodes[tname].setdefault('mode','color')
                    nodes[tname].setdefault('enabled',False)
                    nodes[tname]['command']=skill_command(tname)
            self.editing_nodes=copy.deepcopy(nodes)
            self.runtime_combat_mode=profile.get('combat_mode','auto')
            self.runtime_mark_settings=mark_settings(profile)
            self.runtime_cast_guard=cast_guard.validate(profile.get('cast_guard'))
            self.runtime_party_healer=party_healer.validate(profile.get('party_healer'))
            self.runtime_boss_priority=boss_priority.validate(profile.get('boss_priority'))
            self.runtime_dispel_guard=dispel_guard.validate(profile.get('dispel_guard'))
            self.runtime_aoe_mode=aoe_mode.validate(profile.get('aoe_mode'))
            self.runtime_skill_priority=normalize_skill_priority(profile.get('skill_priority'))
            self.runtime_barbed_settings=validate_barbed_shot_settings(profile.get('barbed_shot_mode','custom'),profile.get('barbed_shot_skill','Skill_3'))
            self.runtime_priority_boosts=priority_boost.validate(profile.get('priority_boosts'))
            safety_ui.load(self,profile)
            self.editing_priority_boosts=copy.deepcopy(self.runtime_priority_boosts)
            self._refresh_boost_status()
            self.hunter_mark_mode_var.set(MARK_LABELS[self.runtime_mark_settings['hunter_mark_mode']])
            self.hunter_mark_key_var.set(self.runtime_mark_settings['hunter_mark_key'])
            self.hunter_mark_retry_var.set(str(self.runtime_mark_settings['hunter_mark_retry_ms']))
            self.hunter_mark_max_attempts_var.set(str(self.runtime_mark_settings['hunter_mark_max_attempts']))
            self.hunter_mark_detect_var.set(MARK_DETECT_LABELS[self.runtime_mark_settings['hunter_mark_detect_mode']])
            self.hunter_mark_icon_roi_var.set(self.runtime_mark_settings['hunter_mark_icon_roi'])
            self.hunter_mark_icon_size_var.set(str(self.runtime_mark_settings['hunter_mark_icon_size']))
            self.hunter_mark_icon_threshold_var.set(str(self.runtime_mark_settings['hunter_mark_icon_threshold']))
            self.cast_guard_enabled_var.set(self.runtime_cast_guard['enabled'])
            self.cast_guard_x_var.set(str(self.runtime_cast_guard['x']))
            self.cast_guard_y_var.set(str(self.runtime_cast_guard['y']))
            self.cast_guard_mode_var.set(CAST_MODE_LABELS[self.runtime_cast_guard['mode']])
            self.cast_guard_threshold_var.set(str(self.runtime_cast_guard['threshold']))
            self.cast_guard_allow_var.set(self.runtime_cast_guard['allow_keys'])
            self.party_healer_enabled_var.set(self.runtime_party_healer['enabled'])
            self.party_healer_strategy_var.set(HEALER_STRATEGY_LABELS[self.runtime_party_healer['strategy']])
            self.party_healer_slot_var.set(str(self.runtime_party_healer.get('support_slot', 1)))
            self.party_healer_emerg_var.set(str(self.runtime_party_healer['emergency_pct']))
            self.party_healer_heal_var.set(str(self.runtime_party_healer['heal_pct']))
            self.party_healer_aoe_cnt_var.set(str(self.runtime_party_healer['aoe_min_count']))
            self.party_healer_roi_var.set(self.runtime_party_healer['roi'])
            if hasattr(self,'party_roi_calibrated_var'):
                self.party_roi_calibrated_var.set(bool(self.runtime_party_healer.get('roi_calibrated',False)))
            self.party_healer_targets_var.set(self._format_healer_keys(self.runtime_party_healer['target_keys']))
            self.party_healer_skills_var.set(self._format_healer_keys([
                self.runtime_party_healer['emergency_key'],
                self.runtime_party_healer['heal_key'],
                self.runtime_party_healer['aoe_key'],
                self.runtime_party_healer['shield_key'],
            ]))
            self.party_healer_assist_var.set(self.runtime_party_healer.get('assist_key',''))
            spec_def = spec_definition(profile['selected_class'], profile['selected_spec'])
            rec_strat = recommended_party_strategy(profile['selected_class'], profile['selected_spec'])
            hint_txt = spec_def.party_support_hint or f'建議策略：{HEALER_STRATEGY_LABELS[rec_strat]}'
            self.party_healer_hint_var.set(f'[{spec_def.name}] {hint_txt}')
            self.boss_enabled_var.set(self.runtime_boss_priority['enabled'])
            self.boss_priority_var.set(format_skill_priority(self.runtime_boss_priority['skill_priority']))
            self.boss_x_var.set(str(self.runtime_boss_priority['x']))
            self.boss_y_var.set(str(self.runtime_boss_priority['y']))
            self.boss_rgb_var.set(f"{self.runtime_boss_priority['r']},{self.runtime_boss_priority['g']},{self.runtime_boss_priority['b']}")
            self.dispel_enabled_var.set(self.runtime_dispel_guard['enabled'])
            self.dispel_key_var.set(self.runtime_dispel_guard['key'])
            self.dispel_x_var.set(str(self.runtime_dispel_guard['x']))
            self.dispel_y_var.set(str(self.runtime_dispel_guard['y']))
            self.dispel_rgb_var.set(f"{self.runtime_dispel_guard['r']},{self.runtime_dispel_guard['g']},{self.runtime_dispel_guard['b']}")
            self.dispel_cd_var.set(str(self.runtime_dispel_guard['cooldown_ms']))
            self.dispel_hint_var.set(dispel_guard.class_dispel_hint(profile.get('selected_class', 'priest')))
            self.aoe_enabled_var.set(self.runtime_aoe_mode['enabled'])
            self.aoe_hotkey_var.set(self.runtime_aoe_mode['hotkey'])
            self.aoe_priority_var.set(aoe_mode.format_aoe_skill_priority(self.runtime_aoe_mode['skill_priority']))
            self.aoe_auto_tab_var.set(self.runtime_aoe_mode['auto_tab'])
            self.aoe_tab_key_var.set(self.runtime_aoe_mode['tab_key'])
            self.aoe_tab_delay_var.set(str(self.runtime_aoe_mode['tab_delay_ms']))
            self.aoe_tab_retry_var.set(str(self.runtime_aoe_mode['tab_retry_ms']))
            self.aoe_tab_max_var.set(str(self.runtime_aoe_mode['tab_max_attempts']))
            self.aoe_auto_ooc_var.set(self.runtime_aoe_mode['auto_exit_on_ooc'])
            self.aoe_ooc_delay_var.set(str(self.runtime_aoe_mode['ooc_exit_delay_ms']))
            self.aoe_overlay_enabled_var.set(self.runtime_aoe_mode['overlay_enabled'])
            self.aoe_auto_detect_var.set(self.runtime_aoe_mode['auto_detect'])
            self.aoe_auto_min_var.set(str(self.runtime_aoe_mode.get('auto_min_enemies',3)))
            self.aoe_auto_enter_var.set(str(self.runtime_aoe_mode['auto_enter_ms']))
            self.aoe_auto_exit_var.set(str(self.runtime_aoe_mode['auto_exit_ms']))
            self.aoe_sound_enabled_var.set(self.runtime_aoe_mode['sound_enabled'])
            if getattr(self,'aoe_overlay',None) and self.aoe_overlay.window.winfo_exists():
                self.aoe_overlay.set_position(self.runtime_aoe_mode['overlay_x'],self.runtime_aoe_mode['overlay_y'])
            if hasattr(self,'_refresh_aoe_ui'):self._refresh_aoe_ui()
            self.combat_mode_var.set({'auto':'自動開戰','manual_first_hit':'手動第一下'}[self.runtime_combat_mode])
            self.skill_priority_var.set(format_skill_priority(self.runtime_skill_priority))
            self.barbed_mode_var.set(BARBED_LABELS[self.runtime_barbed_settings['barbed_shot_mode']])
            self.barbed_skill_var.set(self.runtime_barbed_settings['barbed_shot_skill'])
            for name,fields in self.config_entries.items():
                self.coordinate_labels[name].set('WoW Client' if nodes[name].get('coordinate_mode','desktop_absolute')=='wow_client' else 'Desktop')
                for key,entry in fields.items():entry.delete(0,tk.END);entry.insert(0,str(nodes[name][key]))
                for key,var in self.node_vars[name].items():var.set(nodes[name][key])
            self.runtime_nodes=copy.deepcopy(nodes);self.brain.reset()
            self.refresh_node_visibility()
            profession_ui.load(self)
            if hasattr(self,'refresh_dashboard_summary'):self.refresh_dashboard_summary()
            if show_log:self.log_msg('已載入目前 Profile 的狀態節點與二十個技能（1~0＋S1~S0）。')
            return True
        except (OSError,ValueError,KeyError,TypeError) as exc:
            self.log_msg('載入失敗：'+str(exc));return False
    def save_config_from_entries(self,auto=False):
        try:
            nodes=self.edited_nodes()
            was_running=self.is_running
            mode=self.edited_combat_mode()
            settings=self.edited_mark_settings()
            cg=self.edited_cast_guard()
            ph_cfg=self.edited_party_healer()
            bp=self.edited_boss_priority()
            dg=self.edited_dispel_guard()
            aoe_cfg=self.edited_aoe_mode()
            priority=self.edited_skill_priority()
            barbed=self.edited_barbed_settings()
            boosts=self.edited_priority_boosts()
            hb=safety_ui.edited_heartbeat(self)
            rg=safety_ui.edited_reflex(self)
            prof_cfg=profession_ui.collect(self)
            # 全部欄位都驗證通過才停監控、寫檔；監控中存檔後自動用新設定重新啟動（原本會停在那邊要手動再開）
            if was_running:self.stop_loop('settings_changed')
            store.update_active(self.app_config_path,{'nodes':nodes,'combat_mode':mode,'skill_priority':priority,'cast_guard':cg,'party_healer':ph_cfg,'boss_priority':bp,'dispel_guard':dg,'aoe_mode':aoe_cfg,'priority_boosts':boosts,'heartbeat_guard':hb,'reflex_guard':rg,'profession_assist':prof_cfg,**barbed,**settings})
            self.runtime_profession_assist=prof_cfg
            self.runtime_priority_boosts=boosts
            self.runtime_heartbeat_guard=hb
            self.runtime_reflex_guard=rg
            self.runtime_mark_settings=settings
            self.runtime_cast_guard=cg
            self.runtime_party_healer=ph_cfg
            self.runtime_boss_priority=bp
            self.runtime_dispel_guard=dg
            self.runtime_aoe_mode=aoe_cfg
            self.boss_priority_var.set(format_skill_priority(bp['skill_priority']))
            self.aoe_hotkey_var.set(aoe_cfg['hotkey'])
            self.aoe_priority_var.set(aoe_mode.format_aoe_skill_priority(aoe_cfg['skill_priority']))
            self.aoe_tab_key_var.set(aoe_cfg['tab_key'])
            self.runtime_combat_mode=mode
            self.runtime_skill_priority=priority
            self.runtime_barbed_settings=barbed
            self.skill_priority_var.set(format_skill_priority(priority))
            self.editing_nodes=copy.deepcopy(nodes);self.runtime_nodes=copy.deepcopy(nodes)
            self.brain.reset();self.current_conditions={}
            self.refresh_node_visibility()
            if hasattr(self,'_refresh_aoe_ui'):self._refresh_aoe_ui()
            if hasattr(self,'refresh_dashboard_summary'):self.refresh_dashboard_summary()
            if auto:
                self.log_msg('💾 已自動存檔；技能順序：'+format_skill_priority(priority))
            else:
                self.log_msg('已儲存目前 Profile；技能順序：'+format_skill_priority(priority))
            if hasattr(self,'autosave_status_var'):
                self.autosave_status_var.set(f"💾 已存檔 {time.strftime('%H:%M:%S')}"+('（監控已用新設定重新啟動）' if was_running else '（Python 設定，存檔即生效）'))
            if was_running:
                self.root.after(80,self.start_loop)
            if aoe_mode.is_firmware_tab_key(aoe_cfg['tab_key']):
                self.log_msg('ℹ️ 注意：若使用原生 "tab" 換目標，請確認 ESP32 已燒錄含 HID_KEY_TAB 支援的新版雙模韌體；若尚未重燒可先改用 f11 搭配安全換目標巨集。')
            return True
        except (OSError,ValueError,KeyError,TypeError) as exc:
            if auto:
                if hasattr(self,'autosave_status_var'):self.autosave_status_var.set('⚠️ 尚未存檔：'+str(exc))
                return False
            self.log_msg('儲存失敗：'+str(exc));return False

    def schedule_autosave(self,event=None):
        """任何按鍵／點擊／下拉選單變更後 0.7 秒檢查一次：設定有變而且格式正確就自動存檔。"""
        if getattr(self,'_autosave_after_id',None) is not None:
            try:self.root.after_cancel(self._autosave_after_id)
            except Exception:pass
        self._autosave_after_id=self.root.after(700,self._autosave_tick)

    def _autosave_tick(self):
        self._autosave_after_id=None
        if getattr(self,'_autosave_busy',False):return
        try:
            dirty=self._profile_dirty()
        except (ValueError,KeyError,TypeError) as exc:
            # 例如數字欄位打到一半：先不存，提示原因，打完再存
            if hasattr(self,'autosave_status_var'):self.autosave_status_var.set('✏️ 輸入中，尚未存檔：'+str(exc))
            return
        except OSError:
            return
        if not dirty:return
        self._autosave_busy=True
        try:self.save_config_from_entries(auto=True)
        finally:self._autosave_busy=False

    def _profile_dirty(self):
        """畫面上的設定和存檔不同時回傳 True；欄位格式錯誤時丟 ValueError。"""
        saved=store.active(self.app_config_path)
        saved_barbed=validate_barbed_shot_settings(saved.get('barbed_shot_mode','custom'),saved.get('barbed_shot_skill','Skill_3'))
        return (self.edited_nodes()!=saved['nodes'] or self.edited_combat_mode()!=saved.get('combat_mode','auto')
                or self.edited_mark_settings()!=mark_settings(saved)
                or self.edited_cast_guard()!=cast_guard.validate(saved.get('cast_guard'))
                or self.edited_party_healer()!=party_healer.validate(saved.get('party_healer'))
                or self.edited_boss_priority()!=boss_priority.validate(saved.get('boss_priority'))
                or self.edited_aoe_mode()!=aoe_mode.validate(saved.get('aoe_mode'))
                or self.edited_skill_priority()!=normalize_skill_priority(saved.get('skill_priority'))
                or self.edited_barbed_settings()!=saved_barbed
                or self.edited_priority_boosts()!=priority_boost.validate(saved.get('priority_boosts'))
                or safety_ui.edited_heartbeat(self)!=heartbeat_guard.validate(saved.get('heartbeat_guard'))
                or safety_ui.edited_reflex(self)!=reflex_guard.validate(saved.get('reflex_guard')))

    def profile_guard(self):
        try:
            dirty=self._profile_dirty()
        except (OSError,ValueError,KeyError,TypeError):dirty=True
        if dirty:
            answer=messagebox.askyesnocancel('未儲存參數','是否先儲存目前 Profile 的節點修改？',parent=self.root)
            if answer is None or (answer and not self.save_config_from_entries()):return False
        if (self.lcd_editor and self.lcd_editor.window.winfo_exists()) or (getattr(self,'node_editor',None) and self.node_editor.winfo_exists()):
            if not messagebox.askyesno('關閉編輯視窗','切換會關閉進階／LCD 編輯視窗，尚未套用的內容將丟棄。繼續？',parent=self.root):return False
        return True
    def quiesce_profile(self):
        self.stop_loop();self.capture_generation+=1
        if self.is_tracking:self.toggle_tracking()
        if self.controller.is_open:self.disconnect_hw()
        if self.lcd_editor and self.lcd_editor.window.winfo_exists():self.lcd_editor.window.destroy()
        self.lcd_editor=None
        if getattr(self,'node_editor',None) and self.node_editor.winfo_exists():self.node_editor.destroy()
    def refresh_profile(self):
        self.profile_data=store.read(self.app_config_path);self.active_profile_name=self.profile_data['last_used']
        self.profile_combo.configure(values=list(self.profile_data['profiles']));self.profile_var.set(self.active_profile_name)
        self.load_config_into_entries(show_log=False)
        host,port=endpoint_settings.load(self.app_config_path);self.target_ip_var.set(host);self.target_port_var.set(str(port))
        power=self.load_lcd_power_config()
        for attr,key in [('screensaver_enabled_var','screensaver_enabled'),('screensaver_seconds_var','screensaver_seconds'),('lcd_sleep_enabled_var','sleep_enabled'),('lcd_sleep_seconds_var','sleep_seconds')]:getattr(self,attr).set(power[key])
        self.lcd_display=lcd_settings.load(self.app_config_path)
        if hasattr(self,'load_fishing_settings_into_ui'):self.load_fishing_settings_into_ui()
        self.capture_samples.clear();self.capture_target_var.set('Node_Target');self.on_capture_target_change()
        self.log_msg('目前 Profile：'+self.active_profile_name+'；監控已停止，網路需手動初始化。')
    def profile_operation(self,operation):
        if not self.profile_guard():self.profile_var.set(self.active_profile_name);return False
        try:
            self.quiesce_profile();operation();self.refresh_profile();return True
        except (OSError,ValueError,KeyError,TypeError) as exc:
            self.profile_var.set(self.active_profile_name);messagebox.showerror('Profile 操作失敗',str(exc),parent=self.root);return False
    def switch_profile(self,event=None):
        name=self.profile_var.get()
        if name!=self.active_profile_name:self.profile_operation(lambda:store.select(self.app_config_path,name))
    def new_profile(self):
        name=simpledialog.askstring('新增設定檔','新名稱（複製目前已儲存參數）',parent=self.root)
        if name is not None:self.profile_operation(lambda:store.create(self.app_config_path,name.strip()))
    def rename_profile(self):
        name=simpledialog.askstring('重新命名','Profile 新名稱',initialvalue=self.active_profile_name,parent=self.root)
        if name is not None:self.profile_operation(lambda:store.rename(self.app_config_path,name.strip()))
    def delete_profile(self):
        if len(store.read(self.app_config_path)['profiles'])<=1:
            messagebox.showinfo('無法刪除','至少需保留一個 Profile。',parent=self.root);return
        if messagebox.askyesno('刪除設定檔','確定刪除 '+self.active_profile_name+'？',parent=self.root):self.profile_operation(lambda:store.delete(self.app_config_path))
    def sync_profile_from_game(self):
        """優先從即時螢幕身分色塊（免 /reload）抓取人物，讀不到時退回 SavedVariables 存檔。"""
        snap=eab_sync.resolve_best_character_snapshot()
        if not snap:
            messagebox.showwarning('尚未讀取到遊戲人物','螢幕身分色塊與 /eab 存檔目前都讀不到人物。\n請確認遊戲已開啟且色塊未被遮擋，或先在遊戲內輸入 /reload 後再按一次。',parent=self.root)
            return
        pname=snap.get('player_name') or ''
        if not pname:
            messagebox.showwarning('尚未寫入人物名字','目前的存檔是舊版插件寫入的（沒有人物名字）。\n請先在魔獸內輸入一次 /reload 讓新版插件寫入名字後再試。',parent=self.root)
            return
        cid=snap['class_id']
        sid=snap.get('spec_id')
        lv=int(snap.get('level') or 1)
        src_lbl='即時螢幕色塊(免/reload)' if snap.get('source')=='live_strip' else '遊戲存檔(SavedVariables)'
        def _apply():
            all_profs=store.read(self.app_config_path).get('profiles',{})
            if pname in all_profs:
                store.select(self.app_config_path,pname)
            else:
                store.create(self.app_config_path,pname)
            import class_registry
            cdef=class_registry.definition(cid)
            target_spec=sid if sid else cdef.default_spec
            store.select_character(self.app_config_path,cid,target_spec)
        if not self.profile_operation(_apply):
            return
        self.character_level=lv
        if hasattr(self,'level_var'):
            self.level_var.set(str(lv))
        spec_ui.on_level_change(self)
        import class_registry
        cname=class_registry.definition(cid).name
        sname=snap.get('spec_name') or ('未選專精' if lv<10 else class_registry.spec_definition(cid,sid or class_registry.definition(cid).default_spec).name)
        self.log_msg(f'🪪 已透過【{src_lbl}】連動遊戲人物【{pname}】：{cname}・{sname}・Lv.{lv}')
    def capture_node(self,name):
        self.capture_target_var.set(name)
        if not self.is_tracking:self.toggle_tracking()
    def edit_node(self,name):
        if getattr(self,'node_editor',None) and self.node_editor.winfo_exists():self.node_editor.destroy()
        window=self.node_editor=tk.Toplevel(self.root);window.title(name+' 進階設定');window.geometry('590x470');window.configure(bg='#11141b')
        try:
            from dashboard_layout import enable_dark_titlebar
            enable_dark_titlebar(window)
        except Exception:
            pass
        f=ttk.Frame(window,padding=14);f.pack(fill='both',expand=True);values={}
        self.node_editor_name=name;self.node_editor_vars=values
        for row,key in enumerate(('r','g','b','tolerance')):
            ttk.Label(f,text=key).grid(row=row,column=0,sticky='w',pady=5)
            v=tk.StringVar(value=str(self.editing_nodes[name][key]));values[key]=v;ttk.Entry(f,textvariable=v).grid(row=row,column=1,sticky='ew',pady=5)
        ttk.Label(f,text='單次 JSON 動作').grid(row=4,column=0,sticky='w',pady=5)
        command=tk.StringVar(value=json.dumps(self.editing_nodes[name]['command'],ensure_ascii=False));ttk.Entry(f,textvariable=command,width=52,state='readonly').grid(row=4,column=1,sticky='ew')
        coordinate_label='WoW Client' if self.editing_nodes[name].get('coordinate_mode','desktop_absolute')=='wow_client' else 'Desktop'
        ttk.Label(f,text='座標系：'+coordinate_label+'（唯讀）\nTarget / Combat / Mark command=null；技能鍵固定。color 使用 RGB/Tolerance。',justify='left',wraplength=550).grid(row=5,column=0,columnspan=2,sticky='w',pady=10)
        ttk.Label(f,text='Sample Mode').grid(row=6,column=0,sticky='w')
        sample=tk.StringVar(value=self.editing_nodes[name].get('sample_mode','single_pixel'))
        ttk.Combobox(f,textvariable=sample,values=('single_pixel','3x3','5x5'),state='readonly').grid(row=6,column=1,sticky='ew')
        ttk.Label(f,text='Match ratio (0 < ratio <= 1)').grid(row=7,column=0,sticky='w')
        ratio=tk.StringVar(value=str(self.editing_nodes[name].get('match_ratio',.30)))
        ttk.Entry(f,textvariable=ratio).grid(row=7,column=1,sticky='ew')
        message=tk.StringVar();ttk.Label(f,textvariable=message,wraplength=550).grid(row=8,column=0,columnspan=2,sticky='w');f.columnconfigure(1,weight=1)
        def apply():
            try:
                n=copy.deepcopy(self.editing_nodes[name]);n.update({k:int(v.get()) for k,v in values.items()});n['command']=json.loads(command.get());n['sample_mode']=sample.get();n['match_ratio']=float(ratio.get());store.validate_node(n)
                self.editing_nodes[name]=n;window.destroy();self.log_msg(name+' 進階內容已填入，請按儲存設定。')
            except (ValueError,TypeError,KeyError) as exc:message.set(str(exc))
        ttk.Button(f,text='填入（尚需儲存設定）',command=apply).grid(row=9,column=1,sticky='e',pady=8)
        if name in store.SKILL_PRIORITY:
            from calibration_ui import CalibrationPanel
            window.geometry('640x800')
            self.calibration_panel=CalibrationPanel(self,window,f,name,sample,ratio)
