"""tools/fast_reaction.py：只改舊預設 180–280ms 的技能節點，其他設定一律不動。

執行：在 python 資料夾內輸入  python -m unittest discover -s tests
"""
import contextlib
import io
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / 'tools'))

import fast_reaction  # noqa: E402
import profile_store  # noqa: E402
from skill_model import OLD_SKILL_REACTION_DELAY_MS, SKILL_REACTION_DELAY_MS  # noqa: E402


def flatten(o, path=''):
    if isinstance(o, dict):
        for k, v in o.items():
            yield from flatten(v, f'{path}.{k}')
    else:
        yield path, o


class FastReactionTest(unittest.TestCase):
    def setUp(self):
        src = HERE / 'config.json'
        if not src.exists():
            self.skipTest('沒有 config.json')
        self.dir = Path(tempfile.mkdtemp())
        self.cfg = self.dir / 'config.json'
        shutil.copy(src, self.cfg)
        # 先手動調一個節點，確認工具不會覆蓋
        data = profile_store.read(self.cfg)
        p = data['profiles'][data['last_used']]
        spec = p['classes'][p['selected_class']]['specs'][p['selected_spec']]
        spec['nodes']['Skill_1']['min_delay'], spec['nodes']['Skill_1']['max_delay'] = OLD_SKILL_REACTION_DELAY_MS
        spec['nodes']['Skill_2']['min_delay'], spec['nodes']['Skill_2']['max_delay'] = (100, 150)
        profile_store.write(self.cfg, data)
        self.where = (data['last_used'], p['selected_class'], p['selected_spec'])

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def run_tool(self):
        with contextlib.redirect_stdout(io.StringIO()):
            return fast_reaction.main(['--config', str(self.cfg), '--yes'])

    def test_only_old_defaults_change(self):
        before = dict(flatten(profile_store.read(self.cfg)['profiles']))
        self.assertEqual(self.run_tool(), 0)
        after_data = profile_store.read(self.cfg)
        after = dict(flatten(after_data['profiles']))
        changed = {k for k in before if before[k] != after.get(k) and not k.endswith('_runtime_view_hash')}
        self.assertTrue(changed)
        self.assertTrue(all(k.endswith(('.min_delay', '.max_delay')) for k in changed), changed)
        pname, cls_id, spec_id = self.where
        nodes = after_data['profiles'][pname]['classes'][cls_id]['specs'][spec_id]['nodes']
        self.assertEqual((nodes['Skill_1']['min_delay'], nodes['Skill_1']['max_delay']), SKILL_REACTION_DELAY_MS)
        self.assertEqual((nodes['Skill_2']['min_delay'], nodes['Skill_2']['max_delay']), (100, 150))

    def test_backup_and_idempotent(self):
        self.run_tool()
        self.assertEqual(len(list(self.dir.glob('config.backup-*.json'))), 1)
        self.assertEqual(fast_reaction.plan_changes(profile_store.read(self.cfg)), [])


if __name__ == '__main__':
    unittest.main()
