"""Validate the linked Windows executable, including each resource in both icon groups."""
import ctypes as win
from ctypes import wintypes as wt
import struct
import sys

kernel = win.WinDLL("kernel32", use_last_error=True)
def api(name, result, *args):
    f = getattr(kernel, name)
    f.restype = result
    f.argtypes = args
    return f

load = api("LoadLibraryExW", wt.HMODULE, wt.LPCWSTR, wt.HANDLE, wt.DWORD)
find = api("FindResourceW", wt.HANDLE, wt.HMODULE, win.c_void_p, win.c_void_p)
read = api("LoadResource", wt.HANDLE, wt.HMODULE, wt.HANDLE)
lock = api("LockResource", win.c_void_p, wt.HANDLE)
size = api("SizeofResource", wt.DWORD, wt.HMODULE, wt.HANDLE)
free = api("FreeLibrary", wt.BOOL, wt.HMODULE)
module = load(sys.argv[1], None, 2)
if not module:
    raise win.WinError(win.get_last_error())

def resource(kind, index):
    entry = find(module, index, kind)
    data = lock(read(module, entry)) if entry else None
    if not data:
        raise win.WinError(win.get_last_error())
    return win.string_at(data, size(module, entry))

try:
    for icon in [101, 102]:
        group = resource(14, icon)
        assert struct.unpack_from("<HHH", group) == (0, 1, 7)
        layers = []
        for i in range(7):
            w, h, _, _, _, _, count, index = struct.unpack_from("<BBBBHHIH", group, 6 + 14*i)
            data = resource(3, index)
            assert len(data) == count and w == h
            if data.startswith(b"\x89PNG"):
                dims = struct.unpack_from(">II", data, 16)
            else:
                width, height = struct.unpack_from("<II", data, 4)
                dims = (width, height // 2)
            assert dims == (w or 256, h or 256), dims
            layers.append(w or 256)
        assert sorted(layers) == [16, 24, 32, 48, 64, 128, 256]
        print("RT_GROUP_ICON", icon, layers)
    version = resource(16, 1).decode("utf-16le", errors="replace").split("\0")
    product = next(i for i, key in enumerate(version) if key.endswith("ProductName"))
    assert next(v for v in version[product+1:] if v) == "OurVideo"
    print("VERSIONINFO ProductName=OurVideo")
finally:
    free(module)
