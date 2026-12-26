"""Hace de Chincol, la app con su nombre anterior: tiene su marca y su ventana, y se cierra si se lo piden."""

import ctypes
from ctypes import wintypes as w

u, k = ctypes.WinDLL("user32"), ctypes.WinDLL("kernel32")
PROCESAR = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
u.DefWindowProcW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.DefWindowProcW.restype = ctypes.c_ssize_t
u.CreateWindowExW.argtypes = [w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD] + [ctypes.c_int] * 4 + [ctypes.c_void_p] * 4
u.CreateWindowExW.restype = w.HWND
u.GetMessageW.argtypes = [ctypes.POINTER(w.MSG), w.HWND, w.UINT, w.UINT]
k.CreateMutexW.argtypes = [ctypes.c_void_p, w.BOOL, w.LPCWSTR]
k.CreateMutexW.restype = w.HANDLE


class Clase(ctypes.Structure):
    """WNDCLASSW"""

    _fields_ = [
        ("estilo", w.UINT),
        ("procesar", PROCESAR),
        ("extra", ctypes.c_int),
        ("extra_ventana", ctypes.c_int),
        ("modulo", w.HINSTANCE),
        ("icono", w.HICON),
        ("cursor", w.HANDLE),
        ("fondo", w.HBRUSH),
        ("menu", w.LPCWSTR),
        ("nombre", w.LPCWSTR),
    ]


@PROCESAR
def procesar(h, m, a, b):
    if m == 2:  # WM_DESTROY
        u.PostQuitMessage(0)
        return 0
    return u.DefWindowProcW(h, m, a, b)


marca = k.CreateMutexW(None, True, "Local\\Chincol.Unica")
clase = Clase(procesar=procesar, nombre="Chincol.Oculta")
u.RegisterClassW(ctypes.byref(clase))
u.CreateWindowExW(0x80, "Chincol.Oculta", "Chincol", 0x80000000, 0, 0, 0, 0, None, None, None, None)
mensaje = w.MSG()
while u.GetMessageW(ctypes.byref(mensaje), None, 0, 0) > 0:
    u.DispatchMessageW(ctypes.byref(mensaje))
