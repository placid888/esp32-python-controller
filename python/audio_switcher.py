"""Zero-dependency Windows default playback audio device switcher.

Uses Windows Core Audio COM (`IMMDeviceEnumerator`) to query the current
default output device and `IPolicyConfig` to switch the default playback
endpoint instantaneously without external packages.
"""

import ctypes
from ctypes import POINTER, Structure, byref, c_uint, c_void_p, c_wchar_p
import winreg


CLSCTX_ALL = 0x17
E_RENDER = 0
E_CONSOLE = 0
E_MULTIMEDIA = 1
E_COMMUNICATIONS = 2


class GUID(Structure):
    _fields_ = [
        ("Data1", ctypes.c_ulong),
        ("Data2", ctypes.c_ushort),
        ("Data3", ctypes.c_ushort),
        ("Data4", ctypes.c_ubyte * 8),
    ]

    @classmethod
    def from_str(cls, s: str) -> "GUID":
        s = s.strip("{}").replace("-", "")
        d1 = int(s[0:8], 16)
        d2 = int(s[8:12], 16)
        d3 = int(s[12:16], 16)
        d4 = (ctypes.c_ubyte * 8)(*[int(s[16 + i * 2 : 18 + i * 2], 16) for i in range(8)])
        return cls(d1, d2, d3, d4)


CLSID_MMDeviceEnumerator = GUID.from_str("BCDE0395-E52F-467C-8E3D-C4579291692E")
IID_IMMDeviceEnumerator = GUID.from_str("A95664D2-9614-4F35-A746-DE8DB63617E6")

CLSID_PolicyConfigClient = GUID.from_str("870AF99C-171D-4F9E-AF0D-E63DF40C2BC9")
IID_IPolicyConfig = GUID.from_str("F8679F50-850A-41CF-9C72-430F290290C8")
IID_IPolicyConfigVista = GUID.from_str("568B9108-44BF-40B4-9006-86AFE5B5A620")

ole32 = ctypes.windll.ole32
ole32.CoInitializeEx.argtypes = [c_void_p, ctypes.c_uint32]
ole32.CoInitializeEx.restype = ctypes.c_long
ole32.CoCreateInstance.argtypes = [POINTER(GUID), c_void_p, ctypes.c_uint32, POINTER(GUID), POINTER(c_void_p)]
ole32.CoCreateInstance.restype = ctypes.c_long
ole32.CoTaskMemFree.argtypes = [c_void_p]


def _vtable_fn(obj_ptr: c_void_p, index: int, restype, *argtypes):
    vtable = ctypes.cast(obj_ptr, POINTER(POINTER(c_void_p))).contents
    fn_type = ctypes.WINFUNCTYPE(restype, c_void_p, *argtypes)
    return fn_type(vtable[index])


def _com_release(obj_ptr: c_void_p):
    if obj_ptr and obj_ptr.value:
        release = _vtable_fn(obj_ptr, 2, ctypes.c_ulong)
        release(obj_ptr)


def list_active_playback_devices() -> list[tuple[str, str]]:
    """Return [(endpoint_id, friendly_label), ...] for all active render devices."""
    devices: list[tuple[str, str]] = []
    root = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render"
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, root) as k:
            i = 0
            while True:
                try:
                    guid = winreg.EnumKey(k, i)
                    i += 1
                except OSError:
                    break
                try:
                    with winreg.OpenKey(k, guid) as dk:
                        state, _ = winreg.QueryValueEx(dk, "DeviceState")
                    if state != 1:  # DEVICE_STATE_ACTIVE
                        continue
                    with winreg.OpenKey(k, guid + r"\Properties") as pk:
                        name = winreg.QueryValueEx(pk, "{a45c254e-df1c-4efd-8020-67d146a850e0},2")[0]
                        desc = winreg.QueryValueEx(pk, "{b3f8fa53-0004-438e-9003-51a46e139bfc},6")[0]
                    devices.append(("{0.0.0.00000000}." + guid, f"{name} ({desc})"))
                except OSError:
                    continue
    except OSError:
        pass
    return devices


def get_default_playback_id() -> str | None:
    """Return the endpoint ID string of the current Windows default playback device."""
    ole32.CoInitializeEx(None, 0x2)  # COINIT_APARTMENTTHREADED
    enum_ptr = c_void_p()
    dev_ptr = c_void_p()
    try:
        hr = ole32.CoCreateInstance(
            byref(CLSID_MMDeviceEnumerator), None, CLSCTX_ALL,
            byref(IID_IMMDeviceEnumerator), byref(enum_ptr)
        )
        if hr != 0 or not enum_ptr.value:
            return None
        # IMMDeviceEnumerator::GetDefaultAudioEndpoint is vtable index 4
        get_def = _vtable_fn(enum_ptr, 4, ctypes.c_long, c_uint, c_uint, POINTER(c_void_p))
        hr = get_def(enum_ptr, E_RENDER, E_MULTIMEDIA, byref(dev_ptr))
        if hr != 0 or not dev_ptr.value:
            return None
        # IMMDevice::GetId is vtable index 5
        get_id = _vtable_fn(dev_ptr, 5, ctypes.c_long, POINTER(c_wchar_p))
        pwstr = c_wchar_p()
        hr = get_id(dev_ptr, byref(pwstr))
        if hr != 0 or not pwstr.value:
            return None
        dev_id = str(pwstr.value)
        ole32.CoTaskMemFree(ctypes.cast(pwstr, c_void_p))
        return dev_id
    finally:
        _com_release(dev_ptr)
        _com_release(enum_ptr)


def set_default_playback_id(device_id: str) -> bool:
    """Set Windows default playback device for Console, Multimedia & Communications roles."""
    if not device_id:
        return False
    ole32.CoInitializeEx(None, 0x2)
    policy_ptr = c_void_p()
    try:
        hr = ole32.CoCreateInstance(
            byref(CLSID_PolicyConfigClient), None, CLSCTX_ALL,
            byref(IID_IPolicyConfig), byref(policy_ptr)
        )
        if hr != 0 or not policy_ptr.value:
            hr = ole32.CoCreateInstance(
                byref(CLSID_PolicyConfigClient), None, CLSCTX_ALL,
                byref(IID_IPolicyConfigVista), byref(policy_ptr)
            )
        if hr != 0 or not policy_ptr.value:
            return False
        # IPolicyConfig::SetDefaultEndpoint is vtable index 13
        set_ep = _vtable_fn(policy_ptr, 13, ctypes.c_long, c_wchar_p, c_uint)
        ok = True
        for role in (E_CONSOLE, E_MULTIMEDIA, E_COMMUNICATIONS):
            if set_ep(policy_ptr, device_id, role) != 0:
                ok = False
        return ok
    finally:
        _com_release(policy_ptr)


def find_esp32_speaker() -> tuple[str, str] | None:
    """Find the active ESP32 Fishing Speaker endpoint."""
    for dev_id, label in list_active_playback_devices():
        low = label.lower()
        if "esp32" in low or "fishing speaker" in low:
            return dev_id, label
    return None


def label_for_id(device_id: str | None) -> str:
    if not device_id:
        return "未知裝置"
    for dev_id, label in list_active_playback_devices():
        if dev_id.lower() == device_id.lower():
            return label
    return device_id
