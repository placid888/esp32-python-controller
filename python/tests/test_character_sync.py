"""遊戲人物名字／職業／專精／等級連動（load_latest_character_snapshot）單元測試。"""
import tempfile
import unittest
from pathlib import Path

import eab_sync


class CharacterSnapshotSyncTest(unittest.TestCase):
    def test_picks_latest_character_from_last_player(self):
        lua_sv = '''
ESP32AssistBlocksDB = {
    ["lastPlayer"] = {
        ["playerName"] = "烏答答",
        ["realm"] = "日落沼澤",
        ["updatedAt"] = 1796608000,
        ["level"] = 4,
        ["classFile"] = "ROGUE",
        ["specID"] = 1453,
        ["specName"] = "",
    },
    ["playerSnapshot"] = {
        ["PRIEST"] = { ["level"] = 20, ["classFile"] = "PRIEST", ["specID"] = 258, ["specName"] = "暗影", ["updatedAt"] = 1796500000 },
    },
}
'''
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / 'ESP32AssistBlocks.lua'
            p.write_text(lua_sv, encoding='utf-8')
            snap = eab_sync.load_latest_character_snapshot(p)
            self.assertIsNotNone(snap)
            self.assertEqual(snap['player_name'], '烏答答')
            self.assertEqual(snap['class_id'], 'rogue')
            self.assertIsNone(snap['spec_id'])
            self.assertEqual(snap['level'], 4)

    def test_resolves_spec_name_for_level_20_priest(self):
        lua_sv = '''
ESP32AssistBlocksDB = {
    ["lastPlayer"] = {
        ["playerName"] = "烏躂躂",
        ["updatedAt"] = 1796608100,
        ["level"] = 20,
        ["classFile"] = "PRIEST",
        ["specID"] = 258,
        ["specName"] = "暗影",
    },
}
'''
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / 'ESP32AssistBlocks.lua'
            p.write_text(lua_sv, encoding='utf-8')
            snap = eab_sync.load_latest_character_snapshot(p)
            self.assertEqual(snap['player_name'], '烏躂躂')
            self.assertEqual(snap['class_id'], 'priest')
            self.assertEqual(snap['spec_id'], 'shadow')
            self.assertEqual(snap['level'], 20)

    def test_resolve_best_prefers_live_strip_over_disk_snapshot(self):
        import identity_guard
        import numpy as np

        cells = identity_guard.encode_cells(4, 260, 12, '', '烏答答')
        row = []
        for c in cells:
            rgb = [c[0] * 85, c[1] * 85, c[2] * 85]
            for _ in range(identity_guard.CELL_W):
                row.append(rgb)
        arr = np.array([row], dtype=np.uint8)

        class FakeVision:
            def grab_roi_rgb(self, x, y, w, h):
                return arr

        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / 'ESP32AssistBlocks.lua'
            # 磁碟還是舊的 Lv.4 初始專精，但螢幕色塊已經是即時 Lv.12 暴徒
            p.write_text('ESP32AssistBlocksDB = { ["lastPlayer"] = { ["playerName"] = "烏答答", ["level"] = 4, ["classFile"] = "ROGUE", ["specID"] = 1453 } }\n', encoding='utf-8')
            best = eab_sync.resolve_best_character_snapshot(
                vision=FakeVision(),
                identity_cfg={'enabled': True, 'x': 412, 'y': 166, 'tolerance': 30},
                saved_vars_path=p,
            )
            self.assertEqual(best['source'], 'live_strip')
            self.assertEqual(best['player_name'], '烏答答')
            self.assertEqual(best['class_id'], 'rogue')
            self.assertEqual(best['spec_id'], 'outlaw')
            self.assertEqual(best['level'], 12)


if __name__ == '__main__':
    unittest.main()
