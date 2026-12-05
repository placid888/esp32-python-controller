"""ESP32 韌體按鍵規格的唯一 Python 實作。

逐行對照韌體 usb_descriptors.c 的 usb_hid_parse_key_spec() 與
usb_hid_ascii_to_keycode()：只要這裡判定合法，韌體就一定按得出來；
這裡拒絕的，韌體也一定會回覆 invalid_key。所有設定頁的按鍵驗證都應呼叫本模組，
不要在其他檔案另外寫一套規則。

韌體更新按鍵支援時，請同步修改本檔並執行 tests/test_hid_keys.py。
"""

# 韌體 parse_key_spec 內部緩衝區 char buf[24]，去除空白後最多 23 字元
MAX_SPEC_LEN = 23

# 韌體 parse_named_key() 支援的具名鍵（比對前已轉小寫）
NAMED_KEYS = frozenset({
    'tab', 'enter', 'return', 'space', 'esc', 'escape',
    'backspace', 'bs', 'delete', 'del', 'insert', 'ins',
    'home', 'end', 'pageup', 'pgup', 'pagedown', 'pgdn',
    'up', 'down', 'left', 'right',
})

# 韌體修飾鍵前綴，比對順序與韌體相同
MOD_PREFIXES = ('ctrl+', 'ctl+', 'shift+', 'alt+', 'c+', 's+', 'a+')

# 韌體 usb_hid_ascii_to_keycode() 可對應的單一字元（字串已先轉小寫，故不含大寫字母）。
# 2026-12-05 韌體起支援全部美式鍵盤符號，含 " : < > ? { | } ~。
ASCII_KEYS = frozenset(
    'abcdefghijklmnopqrstuvwxyz'
    '0123456789'
    '!@#$%^&*()_+'
    "-=[];'`,./\\"
    '":<>?{|}~'
    ' \t'
)


def _parse_fkey(s: str) -> bool:
    """對照韌體 parse_fkey()：f1–f24。"""
    if len(s) < 2 or s[0] != 'f':
        return False
    num = 0
    for ch in s[1:]:
        if not '0' <= ch <= '9':
            return False
        num = num * 10 + (ord(ch) - ord('0'))
        if num > 24:
            return False
    return 1 <= num <= 24


def firmware_accepts(spec) -> bool:
    """回傳韌體 usb_hid_parse_key_spec(spec) 是否會成功。"""
    if not isinstance(spec, str) or spec == '':
        return False
    # 單一 Tab 或單一空白字元直接對應
    if spec in ('\t', ' '):
        return True
    compact = ''.join(ch for ch in spec if ch not in (' ', '\t'))
    if len(compact) > MAX_SPEC_LEN:
        return False
    if any(ord(ch) > 127 for ch in compact):
        return False
    p = compact.lower()
    if p == '':
        return False

    has_mod = False
    while True:
        prefix = next((m for m in MOD_PREFIXES if p.startswith(m)), None)
        if prefix is None:
            break
        has_mod = True
        p = p[len(prefix):]

    # ElvUI 精簡寫法：無 '+' 修飾且剛好 2 字元（c8、s1、a2；f 開頭除外）
    if not has_mod and len(p) == 2 and p[0] != 'f' and p[0] in 'csa':
        p = p[1:]

    if _parse_fkey(p) or p in NAMED_KEYS:
        return True
    return len(p) == 1 and p in ASCII_KEYS


def validate_hid_key_spec(raw, label: str) -> str:
    """驗證按鍵規格，回傳去空白、轉小寫後的標準寫法；不合法時丟出 ValueError（訊息給使用者看）。"""
    if not isinstance(raw, str):
        raise ValueError(f'{label}必須為字串')
    compact = ''.join(ch for ch in raw if ch not in (' ', '\t')).lower()
    if not compact:
        raise ValueError(f'{label}不可為空')
    if len(compact) > MAX_SPEC_LEN:
        raise ValueError(f'{label}長度不可超過 {MAX_SPEC_LEN} 個字元')
    if not firmware_accepts(compact):
        raise ValueError(
            f'{label}格式不支援：{raw!r}（可用：單一英數或美式鍵盤符號、f1–f24、'
            'tab/enter/space/esc/backspace/delete/insert/home/end/pageup/pagedown/up/down/left/right，'
            '可加 ctrl+／shift+／alt+）'
        )
    return compact
