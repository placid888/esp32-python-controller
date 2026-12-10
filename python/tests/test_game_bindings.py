"""Python 送鍵需要的遊戲按鍵綁定：Python 端產生清單＋插件 BarApply 在（模擬）遊戲中綁上。"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import class_logic_presets as clp  # noqa: E402
import game_bindings as gb  # noqa: E402

ADDON_DIR = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
                         'wow-addon', 'ESP32AssistBlocks')

try:
    from lupa import luajit21 as lupa_rt
except ImportError:
    lupa_rt = None


def profile(aoe=None, party=None):
    return {
        'aoe_mode': {'enabled': False, 'auto_tab': True, 'tab_key': 'f11', **(aoe or {})},
        'party_healer': {'enabled': False, 'assist_key': '', 'target_keys': ['f1', 'f2', 'f3', 'f4', 'f5'],
                         **(party or {})},
    }


class WowKeyTest(unittest.TestCase):
    def test_conversion(self):
        self.assertEqual(gb.to_wow_binding_key('f11'), 'F11')
        self.assertEqual(gb.to_wow_binding_key('ctrl+4'), 'CTRL-4')
        self.assertEqual(gb.to_wow_binding_key('shift+alt+q'), 'ALT-SHIFT-Q')
        self.assertEqual(gb.to_wow_binding_key('s1'), 'SHIFT-1')        # ElvUI 簡寫，與韌體相同
        self.assertEqual(gb.to_wow_binding_key('c8'), 'CTRL-8')
        self.assertEqual(gb.to_wow_binding_key('pagedown'), 'PAGEDOWN')
        self.assertEqual(gb.to_wow_binding_key('F24'), 'F24')

    def test_refuses_unsafe_or_unknown(self):
        for k in ('esc', 'enter', 'space', 'up', '-', '`', '', 'f99', 'xyz', None):
            self.assertIsNone(gb.to_wow_binding_key(k), k)


class RequiredBindingsTest(unittest.TestCase):
    def test_nothing_enabled_means_no_bindings(self):
        b, notes = gb.required_bindings(profile())
        self.assertEqual(b, [])
        self.assertEqual(notes, [])

    def test_aoe_safe_target_macro(self):
        b, _ = gb.required_bindings(profile(aoe={'enabled': True}))
        self.assertEqual(b, [{'key': 'F11', 'label': 'AoE 戰鬥換目標',
                              'macroName': '戰鬥換怪', 'macroBody': gb.SAFE_TARGET_MACRO}])
        self.assertLessEqual(len(b[0]['macroName'].encode('utf-8')), 16)
        import aoe_mode
        self.assertEqual(gb.SAFE_TARGET_MACRO, aoe_mode.SAFE_TARGET_MACRO_TEXT)

    def test_native_tab_and_auto_tab_off_need_nothing(self):
        self.assertEqual(gb.required_bindings(profile(aoe={'enabled': True, 'tab_key': 'tab'}))[0], [])
        self.assertEqual(gb.required_bindings(profile(aoe={'enabled': True, 'auto_tab': False}))[0], [])

    def test_healer_party_keys_and_assist(self):
        b, notes = gb.required_bindings(profile(party={'enabled': True, 'assist_key': 'f12'}))
        keys = [(x['key'], x.get('command') or x.get('macroName')) for x in b]
        self.assertEqual(keys, [('F1', 'TARGETSELF'), ('F2', 'TARGETPARTYMEMBER1'), ('F3', 'TARGETPARTYMEMBER2'),
                                ('F4', 'TARGETPARTYMEMBER3'), ('F5', 'TARGETPARTYMEMBER4'), ('F12', '補師打怪')])
        self.assertLessEqual(len(gb.ASSIST_MACRO_NAME.encode('utf-8')), 16)
        self.assertEqual(notes, [])

    def test_healer_without_assist_key_gets_hint(self):
        b, notes = gb.required_bindings(profile(party={'enabled': True}))
        self.assertEqual(len(b), 5)
        self.assertTrue(any('協助目標鍵' in n for n in notes))

    def test_never_overrides_action_bar_keys_or_duplicates(self):
        b, notes = gb.required_bindings(profile(aoe={'enabled': True, 'tab_key': '4'}))
        self.assertEqual(b, [])
        self.assertTrue(any('快捷列' in n for n in notes))
        b, notes = gb.required_bindings(profile(aoe={'enabled': True, 'tab_key': 'shift+2'}))
        self.assertEqual(b, [])
        b, notes = gb.required_bindings(profile(aoe={'enabled': True, 'tab_key': 'f1'},
                                                party={'enabled': True, 'assist_key': 'f12'}))
        self.assertEqual([x['key'] for x in b].count('F1'), 1)
        self.assertTrue(any('已用於' in n for n in notes))

    def test_pending_lua_contains_bindings(self):
        b, _ = gb.required_bindings(profile(aoe={'enabled': True}, party={'enabled': True, 'assist_key': 'f12'}))
        lua = clp.render_pending_bar_lua('priest', 'holy', 90, [], {}, 't', 'tok', bindings=b)
        self.assertIn('bindings = {', lua)
        self.assertIn('key = "F11"', lua)
        self.assertIn('command = "TARGETSELF"', lua)
        self.assertIn('macroBody = "/assist [@focus,help,nodead]\\n/targetenemy', lua)

    def test_macros_match_eab_library(self):
        import eab_macros_parser as mp
        with open(os.path.join(ADDON_DIR, 'ESP32AssistBlocks_MacrosData.lua'), encoding='utf-8') as fh:
            common = {m['name']: m['body'] for m in mp.parse_builtin_macros_lua(fh.read())['COMMON']}
        self.assertEqual(common[gb.SAFE_TARGET_MACRO_NAME], gb.SAFE_TARGET_MACRO)
        self.assertEqual(common[gb.ASSIST_MACRO_NAME], gb.ASSIST_MACRO)
        sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'tools', 'macro_data'))
        import macros_src
        src = {m['name']: m['body'] for m in macros_src.COMMON}
        self.assertEqual(src[gb.ASSIST_MACRO_NAME], gb.ASSIST_MACRO)

    def test_describe(self):
        res = {'bindings': [{'key': 'F11', 'label': 'AoE 戰鬥換目標'}], 'binding_notes': ['提醒']}
        self.assertEqual(gb.describe_bindings(res), '遊戲自動綁定：F11＝AoE 戰鬥換目標。；提醒')
        res['addon_sync'] = {'updated': ['A.lua'], 'needs_restart': False}
        self.assertTrue(gb.describe_bindings(res).startswith('已自動更新遊戲插件 1 個檔案（A.lua）。；遊戲自動綁定'))
        self.assertEqual(gb.describe_bindings({}), '')


class AddonFileSyncTest(unittest.TestCase):
    def setUp(self):
        import tempfile
        from pathlib import Path
        self.tmp = Path(tempfile.mkdtemp())
        self.src = self.tmp / 'repo' / 'ESP32AssistBlocks'
        self.dst = self.tmp / 'game' / 'ESP32AssistBlocks'
        self.src.mkdir(parents=True)
        self.dst.mkdir(parents=True)
        for name, text in {'A.lua': 'new', 'X.toc': 'toc', 'ESP32AssistBlocks_Pending.lua': 'repo pending',
                           'notes.md': 'doc'}.items():
            (self.src / name).write_text(text, encoding='utf-8')
        for name, text in {'A.lua': 'old', 'X.toc': 'toc', 'ESP32AssistBlocks_Pending.lua': 'game pending',
                           'Extra.lua': 'keep'}.items():
            (self.dst / name).write_text(text, encoding='utf-8')

    def tearDown(self):
        import shutil
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_copies_changed_with_backup_and_skips_pending(self):
        res = clp.sync_addon_files(self.dst, self.src, self.tmp / 'backups')
        self.assertEqual(res['updated'], ['A.lua'])
        self.assertFalse(res['needs_restart'])
        self.assertEqual((self.dst / 'A.lua').read_text(encoding='utf-8'), 'new')
        self.assertEqual((res['backup'] / 'A.lua').read_text(encoding='utf-8'), 'old')
        self.assertEqual((self.dst / 'ESP32AssistBlocks_Pending.lua').read_text(encoding='utf-8'), 'game pending')
        self.assertTrue((self.dst / 'Extra.lua').is_file())          # 遊戲裡多的檔案不刪
        self.assertFalse((self.dst / 'notes.md').exists())            # 只同步 .lua／.toc／.xml
        self.assertEqual(clp.sync_addon_files(self.dst, self.src, self.tmp / 'backups')['updated'], [])

    def test_new_file_or_toc_needs_restart(self):
        (self.src / 'New.lua').write_text('n', encoding='utf-8')
        (self.src / 'X.toc').write_text('toc2', encoding='utf-8')
        res = clp.sync_addon_files(self.dst, self.src, self.tmp / 'backups')
        self.assertEqual(sorted(res['updated']), ['A.lua', 'New.lua', 'X.toc'])
        self.assertTrue(res['needs_restart'])
        self.assertIn('完全關閉魔獸', gb.describe_addon_sync(res))

    def test_missing_dirs_do_nothing(self):
        res = clp.sync_addon_files(self.tmp / 'nope', self.src, self.tmp / 'backups')
        self.assertEqual(res['updated'], [])

    def test_project_dir_points_at_repo_addon(self):
        self.assertTrue((clp.PROJECT_ADDON_DIR / 'ESP32AssistBlocks_BarApply.lua').is_file())


@unittest.skipUnless(lupa_rt, '需要 lupa 的 LuaJIT 版本')
class AddonBindingTest(unittest.TestCase):
    def setUp(self):
        self.lua = lupa_rt.LuaRuntime(unpack_returned_tuples=True)
        self.lua.execute('''
            CURSOR = nil; PLACED = {}; POPUP = nil; COMBAT = false; PRINTS = {}
            ESP32AssistBlocksDB = {}
            EVENT_HANDLER = nil; OVERRIDES = {}; MACROS = {}; MACRO_COUNT = 0; MACROS_LOADED = true
            CreateFrame = function(kind, name)
                local f = { name = name }
                f.RegisterEvent = function() end
                f.Hide = function() end
                f.GetName = function(self) return self.name end
                f.SetScript = function(self, what, fn)
                    if what == "OnEvent" then EVENT_HANDLER = fn end
                end
                return f
            end
            SetOverrideBindingClick = function() end
            ClearOverrideBindings = function(owner)
                for k, v in pairs(OVERRIDES) do if v.owner == owner then OVERRIDES[k] = nil end end
            end
            SetOverrideBinding = function(owner, prio, key, cmd) OVERRIDES[key] = { owner = owner, cmd = cmd } end
            SetOverrideBindingMacro = function(owner, prio, key, macro) OVERRIDES[key] = { owner = owner, macro = macro } end
            GetMacroIndexByName = function(name)
                if not MACROS_LOADED then return 0 end
                for i, m in pairs(MACROS) do if m.name == name then return i end end
                return 0
            end
            CreateMacro = function(name, icon, body, perChar)
                MACRO_COUNT = MACRO_COUNT + 1; MACROS[MACRO_COUNT] = { name = name, body = body }; return MACRO_COUNT
            end
            EditMacro = function(i, name, icon, body) MACROS[i] = { name = name, body = body } end
            ReloadUI = function() end
            StaticPopupDialogs = {}
            C_Spell = { PickupSpell = function() end }
            GetCursorInfo = function() return CURSOR end
            ClearCursor = function() CURSOR = nil end
            PlaceAction = function() end
            GetActionBarPage = function() return 1 end
            UnitClass = function() return "牧師", "PRIEST", 5 end
            GetSpecialization = function() return 2 end
            GetSpecializationInfo = function() return 257, "神聖" end
            InCombatLockdown = function() return COMBAT end
            StaticPopup_Show = function(name, text) POPUP = text end
            print = function(s) PRINTS[#PRINTS + 1] = s end
        ''')
        self.ns = self.lua.table()
        self.load = self.lua.eval('function(src) return loadstring(src) end')
        with open(os.path.join(ADDON_DIR, 'ESP32AssistBlocks_BarApply.lua'), encoding='utf-8') as fh:
            self.bar_apply = fh.read()

    def g(self, name):
        return self.lua.globals()[name]

    def send(self, token, prof):
        b, _ = gb.required_bindings(prof)
        src = clp.render_pending_bar_lua('priest', 'holy', 90, [], {}, '測試', token, spec_wow_id=257, bindings=b)
        self.load(src)('ESP32AssistBlocks', self.ns)
        if not getattr(self, '_addon_loaded', False):      # 插件檔案只載入一次（同遊戲）
            self.load(self.bar_apply)('ESP32AssistBlocks', self.ns)
            self._addon_loaded = True

    def test_apply_creates_macros_and_binds(self):
        self.send('T1', profile(aoe={'enabled': True}, party={'enabled': True, 'assist_key': 'f12'}))
        self.ns.ShowPendingBarLayout(True)
        self.assertIn('F11＝AoE 戰鬥換目標', self.g('POPUP'))          # 確認視窗列出會綁哪些鍵
        self.ns.ApplyPendingBarLayout()
        ov = self.g('OVERRIDES')
        self.assertEqual(ov['F1'].cmd, 'TARGETSELF')
        self.assertEqual(ov['F5'].cmd, 'TARGETPARTYMEMBER4')
        macros = self.g('MACROS')
        self.assertEqual(macros[ov['F11'].macro].name, '戰鬥換怪')
        self.assertEqual(macros[ov['F12'].macro].body, gb.ASSIST_MACRO)
        self.assertEqual(self.g('MACRO_COUNT'), 2)
        self.assertTrue(any('已自動綁定 7 個' in str(p) for p in self.g('PRINTS').values()))

    def test_relogin_rebinds_without_duplicate_macros(self):
        self.send('T1', profile(aoe={'enabled': True}))
        self.ns.ApplyPendingBarLayout()
        self.lua.execute('OVERRIDES = {}; MACROS_LOADED = false; C_Timer = { After = function() end }')
        handler = self.g('EVENT_HANDLER')
        handler(None, 'PLAYER_ENTERING_WORLD')         # 巨集清單還沒載入：不建立、等待
        self.assertIsNone(self.g('OVERRIDES')['F11'])
        self.assertEqual(self.g('MACRO_COUNT'), 1)
        self.lua.execute('MACROS_LOADED = true')
        handler(None, 'UPDATE_MACROS')                  # 載入後補綁
        self.assertEqual(self.g('OVERRIDES')['F11'].macro, 1)
        self.assertEqual(self.g('MACRO_COUNT'), 1)

    def test_combat_defers_rebind(self):
        self.send('T1', profile(aoe={'enabled': True}))
        self.ns.ApplyPendingBarLayout()
        self.lua.execute('OVERRIDES = {}; COMBAT = true; C_Timer = { After = function() end }')
        handler = self.g('EVENT_HANDLER')
        handler(None, 'PLAYER_ENTERING_WORLD')
        self.assertIsNone(self.g('OVERRIDES')['F11'])
        self.lua.execute('COMBAT = false')
        handler(None, 'PLAYER_REGEN_ENABLED')
        self.assertEqual(self.g('OVERRIDES')['F11'].macro, 1)

    def test_new_config_without_bindings_clears_old(self):
        self.send('T1', profile(aoe={'enabled': True}))
        self.ns.ApplyPendingBarLayout()
        self.assertIsNotNone(self.g('OVERRIDES')['F11'])
        self.send('T2', profile())
        self.ns.ApplyPendingBarLayout()
        self.assertIsNone(self.g('OVERRIDES')['F11'])
        self.assertEqual(len(list(self.g('ESP32AssistBlocksDB').pythonBindings.keys())), 0)

    def test_disable_one_key_in_eab_and_persist(self):
        self.send('T1', profile(aoe={'enabled': True}, party={'enabled': True, 'assist_key': 'f12'}))
        self.ns.ApplyPendingBarLayout()
        self.ns.SetPythonBindingEnabled('F1', False)
        self.assertIsNone(self.g('OVERRIDES')['F1'])                 # 恢復玩家原本的 F1
        self.assertEqual(self.g('OVERRIDES')['F2'].cmd, 'TARGETPARTYMEMBER1')
        rows = {r.key: r for r in self.ns.GetPythonBindingRows().values()}
        self.assertFalse(rows['F1'].enabled)
        self.assertEqual(rows['F1'].status, 'off')
        self.assertEqual(rows['F11'].status, 'ok')
        # Python 再同步一次：玩家停用的鍵維持停用
        self.send('T2', profile(aoe={'enabled': True}, party={'enabled': True, 'assist_key': 'f12'}))
        self.ns.ApplyPendingBarLayout()
        self.assertIsNone(self.g('OVERRIDES')['F1'])
        self.ns.SetPythonBindingEnabled('F1', True)
        self.assertEqual(self.g('OVERRIDES')['F1'].cmd, 'TARGETSELF')

    def test_combat_status_and_print(self):
        self.send('T1', profile(aoe={'enabled': True}))
        self.ns.ApplyPendingBarLayout()
        self.lua.execute('COMBAT = true')
        self.ns.ApplyPythonBindings(False)
        rows = list(self.ns.GetPythonBindingRows().values())
        self.assertEqual(rows[0].status, 'combat')
        self.lua.execute('COMBAT = false; PRINTS = {}')
        self.ns.PrintPythonBindings()
        self.assertTrue(any('F11＝AoE 戰鬥換目標' in str(p) for p in self.g('PRINTS').values()))

    def test_eab_panel_builds_and_refreshes(self):
        # 寬鬆的 UI 假物件：任何方法都可以呼叫
        self.lua.execute('''
            local function stub()
                local o = { checked = nil, shown = true, text = "" }
                return setmetatable(o, { __index = function(t, k)
                    if k == "SetChecked" then return function(self, v) self.checked = v end end
                    if k == "GetChecked" then return function(self) return self.checked end end
                    if k == "SetText" then return function(self, v) self.text = v end end
                    if k == "Show" then return function(self) self.shown = true end end
                    if k == "Hide" then return function(self) self.shown = false end end
                    if k == "SetShown" then return function(self, v) self.shown = v end end
                    if k == "CreateFontString" then return function() return stub() end end
                    if k == "SetScript" then return function(self, what, fn) self["on" .. what] = fn end end
                    return function() end
                end })
            end
            CreateFrame = function() return stub() end
        ''')
        self.send('T1', profile(aoe={'enabled': True}, party={'enabled': True, 'assist_key': 'f12'}))
        self.ns.ApplyPendingBarLayout()
        panel = self.ns.BuildBindingsPanel(self.lua.table())
        self.ns.RefreshBindingsPanel()
        rows = panel.rows
        self.assertIn('F11', rows[1].text.text)                     # 順序：AoE 換目標、F1~F5、協助打怪
        self.assertIn('戰鬥換怪', rows[1].text.text)
        self.assertTrue(rows[2].check.checked)
        self.assertIn('F12', rows[7].text.text)
        self.assertIn('補師打怪', rows[7].text.text)
        self.assertFalse(rows[8].check.shown)                       # 只有 7 個鍵
        self.assertFalse(panel.empty.shown)
        rows[2].check.checked = False
        rows[2].check.onOnClick(rows[2].check)                       # 在面板取消勾選 F1
        self.assertIsNone(self.g('OVERRIDES')['F1'])
        self.assertIsNotNone(self.g('OVERRIDES')['F11'])
        self.assertIn('已停用', panel.rows[2].text.text)

    def test_macro_body_updated_on_reapply(self):
        self.lua.execute('MACRO_COUNT = 1; MACROS[1] = { name = "戰鬥換怪", body = "舊內容" }')
        self.send('T1', profile(aoe={'enabled': True}))
        self.ns.ApplyPendingBarLayout()
        self.assertEqual(self.g('MACROS')[1].body, gb.SAFE_TARGET_MACRO)
        self.assertEqual(self.g('MACRO_COUNT'), 1)


if __name__ == '__main__':
    unittest.main()
