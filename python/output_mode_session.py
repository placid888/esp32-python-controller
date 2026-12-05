"""GUI 輸出模式啟動與切換交接模組。預設以正常 UDP 模式啟動，僅在明確指定參數時才進入 Dry Run。"""

import subprocess
import sys
from pathlib import Path

# 明確要求以 Dry Run 模擬模式啟動 GUI 時所使用的命令列旗標
DRY_RUN_FLAG = '--dry-run-session'


def startup_mode(argv=None, stream=None):
    """判斷 GUI 啟動時的輸出模式。

    為了避免每次開啟主控台都必須手動切換模式，預設一律回傳 'normal'；
    僅當命令列參數明確包含 DRY_RUN_FLAG 時，才回傳 'dry_run'。
    保留 stream 參數僅為相容既有呼叫端介面。
    """
    # 若未傳入 argv，則讀取目前程序的 sys.argv
    args = sys.argv if argv is None else argv

    # 僅在命令列明確帶入 Dry Run 旗標時才啟用安全模擬模式
    if DRY_RUN_FLAG in args:
        return 'dry_run'

    # 預設直接採用正常 UDP 輸出模式（仍須於畫面手動初始化 UDP 與啟動監控）
    return 'normal'


def launch_session(mode):
    """以獨立子程序啟動指定輸出模式的 GUI 視窗。

    因 Dry Run 的 Socket 防護鎖為程序級別且不可於原地移除，
    切換模式時透過重新啟動 START_GUI.pyw 確保環境隔離與乾淨狀態。
    """
    # 嚴格驗證外部傳入的模式參數，防範非法旗標注入
    if mode not in ('dry_run', 'normal'):
        raise ValueError(f'未知的輸出模式：{mode!r}')

    launcher = Path(__file__).with_name('START_GUI.pyw')
    # 啟動前先確認入口檔案存在，避免發生難以排查的空白失敗
    if not launcher.is_file():
        raise FileNotFoundError(f'找不到 GUI 啟動入口檔案：{launcher}')

    args = [sys.executable, '-B', str(launcher)]
    # 僅當目標模式為 dry_run 時，才附加旗標讓新視窗進入 Dry Run
    if mode == 'dry_run':
        args.append(DRY_RUN_FLAG)

    try:
        # 使用獨立工作目錄啟動無主控台黑框的 GUI 程序
        child = subprocess.Popen(args, cwd=str(launcher.parent))
    except OSError as exc:
        # 明確捕捉並回報程序啟動失敗原因，禁止靜默吞錯
        raise RuntimeError(f'無法以 {mode} 模式啟動 GUI 程序：{exc}') from exc

    return child
