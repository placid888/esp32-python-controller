"""把現有角色的技能反應延遲從舊預設 180–280ms 改成 25–60ms。

只改「還是舊預設 180–280」的技能節點；手動調過的數值不會動。
執行前會先備份 config.json（同資料夾，檔名加上時間）。

用法（在 python 資料夾內）：
    python tools/fast_reaction.py          先列出會改哪些，再詢問是否套用
    python tools/fast_reaction.py --yes    不詢問直接套用
"""
import argparse
import shutil
import sys
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import profile_store  # noqa: E402
from skill_model import OLD_SKILL_REACTION_DELAY_MS, SKILL_PRIORITY, SKILL_REACTION_DELAY_MS  # noqa: E402


def plan_changes(data):
    """回傳 [(角色, 職業, 專精, 技能)]，只包含還是舊預設的節點。"""
    changes = []
    for pname, p in data['profiles'].items():
        for cls_id, cls in p['classes'].items():
            for spec_id, spec in cls['specs'].items():
                for name in SKILL_PRIORITY:
                    node = spec['nodes'][name]
                    if (node['min_delay'], node['max_delay']) == OLD_SKILL_REACTION_DELAY_MS:
                        changes.append((pname, cls_id, spec_id, name))
    return changes


def apply_changes(data, changes):
    for pname, cls_id, spec_id, name in changes:
        node = data['profiles'][pname]['classes'][cls_id]['specs'][spec_id]['nodes'][name]
        node['min_delay'], node['max_delay'] = SKILL_REACTION_DELAY_MS


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument('--config', default=str(ROOT / 'config.json'))
    ap.add_argument('--yes', action='store_true', help='不詢問直接套用')
    args = ap.parse_args(argv)
    path = Path(args.config)
    data = profile_store.read(path)
    changes = plan_changes(data)
    if not changes:
        print('沒有需要修改的技能（都已經不是舊預設 180–280ms）。')
        return 0

    by_spec = {}
    for pname, cls_id, spec_id, name in changes:
        by_spec.setdefault((pname, cls_id, spec_id), []).append(name.removeprefix('Skill_'))
    print(f'將把 {len(changes)} 個技能節點從 {OLD_SKILL_REACTION_DELAY_MS[0]}–{OLD_SKILL_REACTION_DELAY_MS[1]}ms '
          f'改成 {SKILL_REACTION_DELAY_MS[0]}–{SKILL_REACTION_DELAY_MS[1]}ms：')
    for (pname, cls_id, spec_id), keys in by_spec.items():
        print(f'  {pname} / {cls_id} / {spec_id}：技能 {",".join(keys)}')

    if not args.yes:
        answer = input('確定套用？輸入 y 後按 Enter：').strip().lower()
        if answer != 'y':
            print('已取消，沒有修改任何東西。')
            return 1

    backup = path.with_name(f'{path.stem}.backup-{datetime.now():%Y%m%d-%H%M%S}{path.suffix}')
    shutil.copy2(path, backup)
    apply_changes(data, changes)
    profile_store.write(path, data)
    remaining = plan_changes(profile_store.read(path))
    if remaining:
        print(f'⚠️ 寫入後仍有 {len(remaining)} 個節點是舊預設，請把 {backup.name} 改回 config.json 並回報。')
        return 2
    print(f'完成。原本的設定已備份為 {backup.name}。請重新開啟程式讓設定生效。')
    return 0


if __name__ == '__main__':
    sys.exit(main())
