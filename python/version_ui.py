"""版本資訊分頁介面：集中顯示 Python 主控台、ESP32 韌體與魔獸遊戲 UI 插件版本。"""
from __future__ import annotations

import tkinter as tk
from tkinter import ttk

from dashboard_layout import FONT, PALETTE
import version_info


class VersionInfoPanel:
    """管理「版本資訊」分頁的三張版本卡片與重新整理／複製摘要操作。"""

    def __init__(self, parent, repo_root=None):
        self.parent = parent
        self.repo_root = repo_root
        self.snapshot: dict = {}

        p = PALETTE
        # 頂部操作列：重新檢查與一鍵複製摘要
        toolbar = ttk.Frame(parent, style='App.TFrame')
        toolbar.pack(fill='x', padx=10, pady=(8, 6))
        ttk.Button(
            toolbar,
            text='🔄 重新檢查版本',
            style='Primary.TButton',
            command=self.refresh,
        ).pack(side='left', padx=(0, 8))
        ttk.Button(
            toolbar,
            text='📋 複製版本摘要',
            command=self.copy_summary,
        ).pack(side='left')
        self.action_hint = ttk.Label(toolbar, text='', style='AppMuted.TLabel')
        self.action_hint.pack(side='left', padx=(12, 0))

        # 卡片 1：Python 主控台程式
        self.card_py = ttk.LabelFrame(parent, text='Python 主控台程式版本', padding=12)
        self.card_py.pack(fill='x', padx=10, pady=6)
        self.py_fields = self._create_kv_rows(
            self.card_py,
            [
                ('app_version', '主程式版本', True),
                ('git_ref', 'Git 分支 / Commit', False),
                ('git_date', '最近提交時間', False),
                ('py_env', 'Python 執行環境', False),
                ('error', '狀態提醒', False),
            ],
        )

        # 卡片 2：ESP32 韌體
        self.card_esp = ttk.LabelFrame(parent, text='ESP32 韌體版本（專案建置資訊）', padding=12)
        self.card_esp.pack(fill='x', padx=10, pady=6)
        self.esp_fields = self._create_kv_rows(
            self.card_esp,
            [
                ('firmware_version', '韌體版本', True),
                ('target_idf', '目標晶片 / ESP-IDF', False),
                ('lcd_version', 'LCD 顯示協定版本', False),
                ('bin_built_at', '韌體編譯時間', False),
                ('error', '狀態提醒', False),
            ],
        )

        # 卡片 3：遊戲 UI（WoW AddOn）
        self.card_addon = ttk.LabelFrame(parent, text='遊戲 UI 插件版本（ESP32AssistBlocks）', padding=12)
        self.card_addon.pack(fill='x', padx=10, pady=6)
        self.addon_fields = self._create_kv_rows(
            self.card_addon,
            [
                ('repo_version', '專案內插件版本', True),
                ('repo_interface', '支援遊戲介面（Interface）', False),
                ('sync_status', '遊戲目錄安裝比對', False),
                ('error', '狀態提醒', False),
            ],
        )

        # 已安裝路徑明細區（動態渲染）
        self.installed_box = tk.Frame(self.card_addon, bg=p['bg_card'])
        self.installed_box.pack(fill='x', pady=(6, 0))

        self.refresh()

    def _create_kv_rows(self, container, specs) -> dict[str, tuple[ttk.Frame, tk.Label]]:
        """建立整齊對齊的「標籤：數值」列，回傳 key -> (row_frame, value_label)。"""
        p = PALETTE
        mapping: dict[str, tuple[ttk.Frame, tk.Label]] = {}
        for key, label_text, highlight in specs:
            row = ttk.Frame(container)
            row.pack(fill='x', pady=3)
            ttk.Label(row, text=f'{label_text}：', style='Muted.TLabel', width=22).pack(side='left', anchor='w')
            val = tk.Label(
                row,
                text='—',
                bg=p['bg_card'],
                fg=p['accent'] if highlight else p['fg'],
                font=(FONT, 12, 'bold') if highlight else (FONT, 9),
                anchor='w',
                justify='left',
            )
            val.pack(side='left', fill='x', expand=True)
            mapping[key] = (row, val)
        return mapping

    def _set_optional_error(self, fields: dict, err_text: str | None):
        """有錯誤訊息時顯示提醒列，正常時隱藏以免畫面雜亂。"""
        row, lbl = fields['error']
        if err_text:
            lbl.configure(text=err_text, fg=PALETTE['gold'])
            if not row.winfo_ismapped():
                row.pack(fill='x', pady=3)
        else:
            lbl.configure(text='')
            row.pack_forget()

    def refresh(self):
        """重新讀取三方版本資訊並更新畫面。"""
        p = PALETTE
        self.snapshot = version_info.collect_all_versions(repo_root=self.repo_root)
        py = self.snapshot['python']
        esp = self.snapshot['esp32']
        addon = self.snapshot['addon']

        # 更新 Python 卡片
        dirty_text = '（工作區有未提交修改）' if py.get('git_dirty') else '（工作區乾淨）'
        self.py_fields['app_version'][1].configure(text=f"v{py['app_version']}")
        self.py_fields['git_ref'][1].configure(text=f"{py['git_branch']}  @  {py['git_commit']}  {dirty_text}")
        self.py_fields['git_date'][1].configure(text=py['git_commit_date'])
        self.py_fields['py_env'][1].configure(text=f"Python {py['python_version']}  ({py['os_info']})")
        self._set_optional_error(self.py_fields, py.get('error'))

        # 更新 ESP32 卡片
        self.esp_fields['firmware_version'][1].configure(
            text=esp['firmware_version'],
            fg=p['green'] if esp['built'] else p['gold'],
        )
        self.esp_fields['target_idf'][1].configure(text=f"{esp['target']}  /  {esp['idf_version']}")
        lcd_str = f"v{esp['lcd_version']}" if esp['lcd_version'] is not None else '未偵測'
        self.esp_fields['lcd_version'][1].configure(text=lcd_str)
        self.esp_fields['bin_built_at'][1].configure(text=esp['bin_built_at'])
        self._set_optional_error(self.esp_fields, esp.get('error'))

        # 更新遊戲 UI 插件卡片
        self.addon_fields['repo_version'][1].configure(text=f"v{addon['repo_version']}")
        self.addon_fields['repo_interface'][1].configure(text=addon['repo_interface'])
        installed = addon.get('installed') or []
        if not installed:
            self.addon_fields['sync_status'][1].configure(
                text='未自動偵測到魔獸遊戲目錄中的插件（若安裝於自訂路徑屬正常）',
                fg=p['fg_muted'],
            )
        elif addon.get('all_synced'):
            self.addon_fields['sync_status'][1].configure(
                text=f'全部一致（已偵測 {len(installed)} 個遊戲目錄）',
                fg=p['green'],
            )
        else:
            self.addon_fields['sync_status'][1].configure(
                text='偵測到遊戲目錄內版本與專案不一致，建議更新插件',
                fg=p['gold'],
            )
        self._set_optional_error(self.addon_fields, addon.get('error'))

        # 重建遊戲目錄明細列
        for child in self.installed_box.winfo_children():
            child.destroy()
        for item in installed:
            badge_color = p['green'] if item.get('matched') else p['gold']
            badge_text = '一致' if item.get('matched') else '需同步'
            line = tk.Label(
                self.installed_box,
                text=f"  • [{item['flavor']}] v{item['version']}（{badge_text}）  —  {item['path']}",
                bg=p['bg_card'],
                fg=badge_color,
                font=(FONT, 8),
                anchor='w',
            )
            line.pack(fill='x', pady=1)

        self.action_hint.configure(text='已更新至最新狀態')

    def copy_summary(self):
        """將版本摘要複製至系統剪貼簿。"""
        text = version_info.format_version_summary(self.snapshot)
        try:
            root = self.parent.winfo_toplevel()
            root.clipboard_clear()
            root.clipboard_append(text)
            root.update_idletasks()
            self.action_hint.configure(text='已複製版本摘要至剪貼簿')
        except tk.TclError as exc:
            self.action_hint.configure(text=f'複製失敗：{exc}')


def build_version_panel(parent, repo_root=None) -> VersionInfoPanel:
    """於指定容器建立版本資訊分頁並回傳控制實例。"""
    return VersionInfoPanel(parent, repo_root=repo_root)
