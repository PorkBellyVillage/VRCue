param([Parameter(Mandatory)][int]$ApplicationId)
$ErrorActionPreference = 'Stop'
$process = Get-Process -Id $ApplicationId
if ($process.ProcessName -ne 'VRCue') {throw 'Expected a VRCue window'}
$window = $process.MainWindowHandle
if ($window -eq [IntPtr]::Zero) {throw 'No visible window'}
Add-Type -ReferencedAssemblies 'System.Drawing' -TypeDefinition @'
using System;
using System.IO;
using System.Drawing;
using System.Runtime.InteropServices;
public static class VRCueWindowInfo {
    [StructLayout(LayoutKind.Sequential)] struct IconInfo {
        public int Icon, X, Y;
        public IntPtr Mask, Color;
    }
    [StructLayout(LayoutKind.Sequential)] struct Bitmap {
        public int Type, Width, Height, WidthBytes;
        public ushort Planes, BitsPerPixel;
        public IntPtr Bits;
    }
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, UIntPtr kind, IntPtr value);
    [DllImport("user32.dll")] static extern bool GetIconInfo(IntPtr icon, out IconInfo info);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("gdi32.dll")] static extern int GetObjectW(IntPtr handle, int size, out Bitmap bitmap);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr handle);
    // Compare the window's HICON with its exact ICO frame, when present.
    // Ignore translucent pixels because the shell can premultiply the alpha.
    public static bool? MatchesFrame(IntPtr window, uint kind, int size, byte[] ico) {
        IntPtr handle = SendMessageW(window, 0x7f, (UIntPtr)kind, IntPtr.Zero);
        if (handle == IntPtr.Zero) return false;
        int count = BitConverter.ToUInt16(ico, 4);
        for (int i = 0; i < count; ++i) {
            int entry = 6 + 16 * i;
            if ((ico[entry] == 0 ? 256 : ico[entry]) != size) continue;
            int length = BitConverter.ToInt32(ico, entry + 8);
            int start = BitConverter.ToInt32(ico, entry + 12);
            using (var stream = new MemoryStream(ico, start, length))
            using (var expected = new System.Drawing.Bitmap(stream))
            using (var image = System.Drawing.Icon.FromHandle(handle))
            using (var actual = image.ToBitmap()) {
                if (expected.Size != actual.Size) return false;
                int opaque = 0;
                for (int x = 0; x < size; ++x)
                    for (int y = 0; y < size; ++y) {
                        var pixel = expected.GetPixel(x, y);
                        if (pixel.A != 255) continue;
                        if (pixel.ToArgb() != actual.GetPixel(x, y).ToArgb()) return false;
                        ++opaque;
                    }
                return opaque > 0;
            }
        }
        // At non-standard display scales Windows may have to resample.
        return null;
    }
    public static int Size(IntPtr window, uint kind) {
        IntPtr icon = SendMessageW(window, 0x7f, (UIntPtr)kind, IntPtr.Zero);
        IconInfo info;
        if (icon == IntPtr.Zero || !GetIconInfo(icon, out info)) return 0;
        try {
            Bitmap bitmap;
            if (GetObjectW(info.Color, Marshal.SizeOf(typeof(Bitmap)), out bitmap) == 0) return 0;
            return bitmap.Width == bitmap.Height ? bitmap.Width : -1;
        } finally {
            if (info.Mask != IntPtr.Zero) DeleteObject(info.Mask);
            if (info.Color != IntPtr.Zero) DeleteObject(info.Color);
        }
    }
}
'@
$ico = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath 'apps/desktop/src-tauri/icons/icon.ico').Path)
$caption = [VRCueWindowInfo]::Size($window, 0)
$taskbar = [VRCueWindowInfo]::Size($window, 1)
[PSCustomObject]@{
  dpi = [VRCueWindowInfo]::GetDpiForWindow($window)
  caption = $caption
  taskbar = $taskbar
  captionExact = [VRCueWindowInfo]::MatchesFrame($window, 0, $caption, $ico)
  taskbarExact = [VRCueWindowInfo]::MatchesFrame($window, 1, $taskbar, $ico)
  english = $process.MainWindowTitle -like '*Cache Manager*'
} | ConvertTo-Json -Compress
