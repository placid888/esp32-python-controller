"""Non-intrusive World of Warcraft loot tracker via official /chatlog output.

Tails `Logs\\WoWChatLog.txt` (read-only) and parses Traditional Chinese,
Simplified Chinese, and English loot lines with or without square brackets:
  - 你拾取了物品：生鮮的彩鰭魚
  - 你拾取了物品：黑口魚x2
  - 你獲得了戰利品：[美味變異魚]。
  - You receive loot: [Deviate Fish]x2.
"""

import re
from pathlib import Path


DEFAULT_CANDIDATES = [
    Path(r"D:\World of Warcraft\_retail_\Logs\WoWChatLog.txt"),
    Path(r"C:\Program Files (x86)\World of Warcraft\_retail_\Logs\WoWChatLog.txt"),
    Path(r"C:\World of Warcraft\_retail_\Logs\WoWChatLog.txt"),
    Path(r"D:\World of Warcraft\_classic_\Logs\WoWChatLog.txt"),
    Path(r"D:\World of Warcraft\_classic_era_\Logs\WoWChatLog.txt"),
]

# Matches loot lines in zhTW, zhCN, and enUS (bracketed or plain text, optional xN)
LOOT_PATTERNS = [
    re.compile(
        r"(?:你獲得了戰利品|你拾取了物品|你得到了戰利品|你獲得了物品|你获得了物品|你拾取了物品)[：:]\s*"
        r"(?:\[([^\]]+)\]|([^。.\r\n]+?))"
        r"(?:\s*[xX×]\s*(\d+))?\s*[。.]?\s*$"
    ),
    re.compile(
        r"You receive loot:\s*"
        r"(?:\[([^\]]+)\]|([^.\r\n]+?))"
        r"(?:\s*[xX×]\s*(\d+))?\s*\.?\s*$"
    ),
]


def guess_chatlog_path() -> Path:
    for p in DEFAULT_CANDIDATES:
        if p.exists():
            return p
    for p in DEFAULT_CANDIDATES:
        if p.parent.exists():
            return p
    return DEFAULT_CANDIDATES[0]


def parse_loot_line(line: str) -> tuple[str, int] | None:
    for pat in LOOT_PATTERNS:
        m = pat.search(line)
        if m:
            raw_name = (m.group(1) or m.group(2) or "").strip()
            qty = int(m.group(3)) if m.group(3) else 1
            # Handle trailing xN inside plain-text capture group if no spaces
            if not m.group(3) and raw_name:
                m_qty = re.search(r"[xX×](\d+)$", raw_name)
                if m_qty:
                    qty = int(m_qty.group(1))
                    raw_name = raw_name[: m_qty.start()].strip()
            if raw_name:
                return raw_name, qty
    return None


class WowChatLogTailer:
    """Incrementally reads newly appended lines from WoWChatLog.txt."""

    def __init__(self, path: Path | str):
        self.path = Path(path)
        self._offset: int | None = None

    def set_path(self, path: Path | str):
        self.path = Path(path)
        self._offset = None

    def exists(self) -> bool:
        return self.path.exists()

    def read_all_loot(self) -> list[tuple[str, int]]:
        """Read all loot entries currently in the file and advance offset to EOF."""
        if not self.path.exists():
            self._offset = None
            return []
        try:
            raw = self.path.read_bytes()
            self._offset = len(raw)
        except OSError:
            return []
        items: list[tuple[str, int]] = []
        for line in raw.decode("utf-8", errors="replace").splitlines():
            parsed = parse_loot_line(line)
            if parsed:
                items.append(parsed)
        return items

    def poll_new_loot(self) -> list[tuple[str, int]]:
        if not self.path.exists():
            self._offset = None
            return []

        try:
            size = self.path.stat().st_size
        except OSError:
            return []

        # On first observation, seek to EOF so historical logs are not replayed
        if self._offset is None:
            self._offset = size
            return []

        # Handle file truncation / recreation
        if size < self._offset:
            self._offset = 0

        if size == self._offset:
            return []

        items: list[tuple[str, int]] = []
        try:
            with self.path.open("rb") as f:
                f.seek(self._offset)
                chunk = f.read()
                self._offset = f.tell()
        except OSError:
            return []

        text = chunk.decode("utf-8", errors="replace")
        for line in text.splitlines():
            parsed = parse_loot_line(line)
            if parsed:
                items.append(parsed)
        return items
