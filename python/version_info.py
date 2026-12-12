"""集中查詢 Python 主控台、ESP32 韌體與魔獸遊戲插件（UI）的版本資訊。

設計原則：
- 職責單一：只負責讀取檔案與 Git 狀態並整理成結構化資料，不碰 GUI 元件。
- 明確回報錯誤：檔案不存在、JSON 格式錯誤或 Git 指令失敗時，皆於回傳結果中保留原因。
"""
from __future__ import annotations

import datetime
import json
import platform
import re
import subprocess
import sys
from pathlib import Path

# Python 主控台統一版本號（發布新版時更新此處即可）
APP_VERSION = '4.4.0'

# 魔獸主程式子目錄類型（與 eab_sync 保持一致）
WOW_FLAVORS = ('_retail_', '_classic_', '_classic_era_')

# 解析 .toc 標頭欄位：例如 "## Version: 4.4"
_TOC_FIELD_RE = re.compile(r'^\s*##\s*([A-Za-z0-9_]+)\s*:\s*(.*?)\s*$')
# 解析 wifi_udp.c 中的 lcd_version 常數
_LCD_VER_RE = re.compile(r'cJSON_AddNumberToObject\s*\(\s*resp\s*,\s*"lcd_version"\s*,\s*(\d+)\s*\)')


def default_repo_root() -> Path:
    """推算專案根目錄（python/ 的上一層）。"""
    return Path(__file__).resolve().parent.parent


def parse_toc_text(text: str) -> dict:
    """解析 WoW AddOn 的 .toc 文字內容，擷取 Version / Interface / Title / Notes。"""
    if not isinstance(text, str):
        raise TypeError('toc 文字必須為字串')
    fields: dict[str, str] = {}
    for line in text.splitlines():
        match = _TOC_FIELD_RE.match(line)
        if match:
            key = match.group(1).lower()
            fields[key] = match.group(2).strip()
    return {
        'version': fields.get('version', ''),
        'interface': fields.get('interface', ''),
        'title': fields.get('title', ''),
        'notes': fields.get('notes', ''),
    }


def _run_git(repo_root: Path, *args: str) -> tuple[str | None, str | None]:
    """安全執行唯讀 git 指令，回傳 (stdout, error_message)。"""
    try:
        proc = subprocess.run(
            ['git', '-C', str(repo_root), *args],
            capture_output=True,
            text=True,
            encoding='utf-8',
            errors='replace',
            timeout=3,
            check=False,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        return None, f'無法執行 git：{exc}'
    if proc.returncode != 0:
        err = (proc.stderr or proc.stdout or f'exit {proc.returncode}').strip()
        return None, err
    return proc.stdout.strip(), None


def get_python_info(repo_root: Path | None = None) -> dict:
    """取得 Python 主控台本身的版本號、Git 分支／Commit 與 Python 執行環境資訊。"""
    root = Path(repo_root) if repo_root is not None else default_repo_root()
    branch, branch_err = _run_git(root, 'rev-parse', '--abbrev-ref', 'HEAD')
    commit, commit_err = _run_git(root, 'rev-parse', '--short', 'HEAD')
    commit_date, _ = _run_git(root, 'show', '-s', '--format=%ci', 'HEAD')
    dirty_out, _ = _run_git(root, 'status', '--porcelain')

    errors = [e for e in (branch_err, commit_err) if e]
    return {
        'app_version': APP_VERSION,
        'git_branch': branch or '未知',
        'git_commit': commit or '未知',
        'git_commit_date': commit_date or '未知',
        'git_dirty': bool(dirty_out) if dirty_out is not None else None,
        'python_version': platform.python_version(),
        'python_executable': sys.executable,
        'os_info': f'{platform.system()} {platform.release()}',
        'error': '; '.join(errors) if errors else None,
    }


def _extract_idf_version(idf_path: str) -> str:
    """從 esp-idf 路徑字串擷取版本號（例如 esp-idf-v5.5.5）。"""
    if not idf_path:
        return '未知'
    name = Path(idf_path).name
    return name or idf_path


def _read_lcd_version(fw_root: Path) -> int | None:
    """從 wifi_udp.c 原始碼讀取 lcd_version 數值。"""
    udp_c = fw_root / 'main' / 'wifi_udp.c'
    if not udp_c.is_file():
        return None
    try:
        text = udp_c.read_text(encoding='utf-8', errors='replace')
    except OSError:
        return None
    match = _LCD_VER_RE.search(text)
    return int(match.group(1)) if match else None


def get_esp32_info(repo_root: Path | None = None) -> dict:
    """取得專案內 ESP32 韌體的建置版本、目標晶片、ESP-IDF 版本與 LCD 協定版本。"""
    root = Path(repo_root) if repo_root is not None else default_repo_root()
    fw_root = root / 'esp32-uac-fishing'
    desc_path = fw_root / 'build' / 'project_description.json'
    bin_path = fw_root / 'build' / 'esp32_uac_fishing.bin'
    lcd_version = _read_lcd_version(fw_root)

    info = {
        'project_name': 'esp32_uac_fishing',
        'firmware_version': '尚未建置',
        'target': 'esp32s3',
        'idf_version': '未知',
        'lcd_version': lcd_version,
        'bin_built_at': '尚未建置',
        'firmware_dir': str(fw_root),
        'built': False,
        'error': None,
    }

    if not fw_root.is_dir():
        info['error'] = f'找不到 ESP32 韌體目錄：{fw_root}'
        return info

    if not desc_path.is_file():
        info['error'] = '找不到 build/project_description.json（本機尚未編譯韌體）'
        return info

    try:
        raw = json.loads(desc_path.read_text(encoding='utf-8'))
        if not isinstance(raw, dict):
            raise ValueError('project_description.json 根節點必須為 JSON 物件')
    except (OSError, ValueError) as exc:
        info['error'] = f'讀取韌體建置資訊失敗：{exc}'
        return info

    info['project_name'] = str(raw.get('project_name') or info['project_name'])
    info['firmware_version'] = str(raw.get('project_version') or '未知')
    info['target'] = str(raw.get('target') or info['target'])
    info['idf_version'] = _extract_idf_version(str(raw.get('idf_path') or ''))
    info['built'] = True

    if bin_path.is_file():
        try:
            mtime = datetime.datetime.fromtimestamp(bin_path.stat().st_mtime)
            info['bin_built_at'] = mtime.strftime('%Y-%m-%d %H:%M:%S')
        except OSError as exc:
            info['error'] = f'無法讀取韌體 bin 時間：{exc}'
    return info


def _default_wow_roots() -> tuple[str, ...]:
    """安全取得 eab_sync 定義的魔獸安裝路徑候選清單。"""
    try:
        import eab_sync
        roots = getattr(eab_sync, 'DEFAULT_SEARCH_ROOTS', ())
        return tuple(str(r) for r in roots)
    except Exception:
        return ()


def _find_installed_addon_tocs(extra_wow_roots=()) -> list[dict]:
    """掃描本機魔獸目錄中已安裝的 ESP32AssistBlocks.toc。"""
    found: list[dict] = []
    seen: set[str] = set()
    search_roots = tuple(str(r) for r in extra_wow_roots) + _default_wow_roots()
    for root_str in search_roots:
        root_path = Path(root_str)
        if not root_path.is_dir():
            continue
        for flavor in WOW_FLAVORS:
            toc_path = root_path / flavor / 'Interface' / 'AddOns' / 'ESP32AssistBlocks' / 'ESP32AssistBlocks.toc'
            if not toc_path.is_file():
                continue
            key = str(toc_path.resolve()).lower()
            if key in seen:
                continue
            seen.add(key)
            try:
                parsed = parse_toc_text(toc_path.read_text(encoding='utf-8', errors='replace'))
                found.append({
                    'flavor': flavor,
                    'path': str(toc_path),
                    'version': parsed['version'] or '未知',
                    'interface': parsed['interface'] or '未知',
                    'error': None,
                })
            except OSError as exc:
                found.append({
                    'flavor': flavor,
                    'path': str(toc_path),
                    'version': '讀取失敗',
                    'interface': '未知',
                    'error': str(exc),
                })
    return found


def get_addon_info(repo_root: Path | None = None, extra_wow_roots=()) -> dict:
    """取得專案內與遊戲目錄內的魔獸插件（遊戲 UI）版本並進行比對。"""
    root = Path(repo_root) if repo_root is not None else default_repo_root()
    repo_toc = root / 'wow-addon' / 'ESP32AssistBlocks' / 'ESP32AssistBlocks.toc'

    info = {
        'addon_name': 'ESP32AssistBlocks',
        'repo_version': '未偵測',
        'repo_interface': '未知',
        'repo_toc_path': str(repo_toc),
        'installed': [],
        'all_synced': None,
        'error': None,
    }

    if not repo_toc.is_file():
        info['error'] = f'找不到專案插件定義檔：{repo_toc}'
    else:
        try:
            parsed = parse_toc_text(repo_toc.read_text(encoding='utf-8', errors='replace'))
            info['repo_version'] = parsed['version'] or '未知'
            info['repo_interface'] = parsed['interface'] or '未知'
        except OSError as exc:
            info['error'] = f'讀取專案插件 .toc 失敗：{exc}'

    installed = _find_installed_addon_tocs(extra_wow_roots=extra_wow_roots)
    for item in installed:
        item['matched'] = bool(info['repo_version'] not in ('未偵測', '未知') and item['version'] == info['repo_version'])
    info['installed'] = installed
    if installed:
        info['all_synced'] = all(item['matched'] for item in installed)
    return info


def collect_all_versions(repo_root: Path | None = None, extra_wow_roots=()) -> dict:
    """一次蒐集 Python 主控台、ESP32 韌體與遊戲 UI 插件的完整版本快照。"""
    return {
        'python': get_python_info(repo_root=repo_root),
        'esp32': get_esp32_info(repo_root=repo_root),
        'addon': get_addon_info(repo_root=repo_root, extra_wow_roots=extra_wow_roots),
    }


def format_version_summary(snapshot: dict) -> str:
    """將版本快照整理為易於複製與分享的純文字摘要。"""
    py = snapshot.get('python', {})
    esp = snapshot.get('esp32', {})
    addon = snapshot.get('addon', {})
    dirty_tag = ' (有未提交修改)' if py.get('git_dirty') else ''
    lcd_text = f"v{esp['lcd_version']}" if esp.get('lcd_version') is not None else '未知'

    lines = [
        '=== ESP32 Controller 版本摘要 ===',
        f"Python 主控台：v{py.get('app_version', '未知')} | Git: {py.get('git_branch', '未知')}@{py.get('git_commit', '未知')}{dirty_tag}",
        f"Python 環境：{py.get('python_version', '未知')} ({py.get('os_info', '未知')})",
        f"ESP32 韌體：{esp.get('firmware_version', '未知')} | 晶片: {esp.get('target', '未知')} | IDF: {esp.get('idf_version', '未知')} | LCD 協定: {lcd_text}",
        f"ESP32 編譯時間：{esp.get('bin_built_at', '尚未建置')}",
        f"遊戲 UI 插件（專案內）：v{addon.get('repo_version', '未知')} | Interface: {addon.get('repo_interface', '未知')}",
    ]
    installed = addon.get('installed') or []
    if not installed:
        lines.append('遊戲 UI 插件（遊戲目錄）：未偵測到已安裝路徑')
    else:
        for item in installed:
            state = '一致' if item.get('matched') else '版本不同，建議同步'
            lines.append(f"遊戲 UI 插件（{item.get('flavor', '?')}）：v{item.get('version', '未知')}（{state}）")
    return '\n'.join(lines)
