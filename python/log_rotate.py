"""共用日誌大小輪替工具：避免除錯與追蹤檔無限膨脹拖卡主執行緒。"""
from __future__ import annotations

import os
from pathlib import Path

DEFAULT_MAX_LOG_BYTES = 5 * 1024 * 1024  # 單檔上限 5 MB，保留 1 份 .1 舊檔


def rotate_log_if_needed(path: Path, max_bytes: int = DEFAULT_MAX_LOG_BYTES) -> bool:
    """若檔案大小超過 max_bytes，將其輪替為 `<name>.1`（覆蓋更舊的 .1）；回傳是否執行了輪替。"""
    try:
        if not path.exists():
            return False
        if path.stat().st_size < max_bytes:
            return False
        backup = path.with_name(path.name + '.1')
        os.replace(path, backup)
        return True
    except OSError:
        return False
