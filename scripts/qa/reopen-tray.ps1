param(
    [Parameter(Mandatory)][int]$ApplicationId,
    [Parameter(Mandatory)][string]$Executable,
    [ValidateRange(0, 8)][int]$Clicks = 1
)
$ErrorActionPreference = 'Stop'
$process = Get-Process -Id $ApplicationId
if ($process.ProcessName -ne 'VRCue' -or $process.Path -ne $Executable) {
    throw 'Expected the isolated desktop test process'
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class VRCueTrayTest {
    [StructLayout(LayoutKind.Sequential)]
    struct IconId { public uint size; public IntPtr window; public uint id; public Guid guid; }
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int left, top, right, bottom; }
    [DllImport("shell32.dll")] static extern int Shell_NotifyIconGetRect(ref IconId icon, out Rect rect);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr previous, string name, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hwnd, uint msg, UIntPtr w, IntPtr l);
    public static void Open(uint pid, int clicks) {
        // tray-icon 0.27's WM_USER_TRAYICON with WM_LBUTTONUP, scoped to the test process.
        IntPtr tray = IntPtr.Zero;
        while ((tray = FindWindowEx(IntPtr.Zero, tray, "tray_icon_app", null)) != IntPtr.Zero) {
            uint owner;
            GetWindowThreadProcessId(tray, out owner);
            if (owner != pid) continue;
            if (clicks == 0) {
                var icon = new IconId { size = (uint)Marshal.SizeOf(typeof(IconId)), window = tray };
                // tray-icon allocates the public ID and native ID from one counter.
                for (icon.id = 1; icon.id <= 4; icon.id++) {
                    Rect rect;
                    if (Shell_NotifyIconGetRect(ref icon, out rect) >= 0) return;
                }
                throw new Exception("Explorer has no registered icon for the tray window");
            }
            for (int i = 0; i < clicks; ++i) {
                if (!PostMessageW(tray, 6002, UIntPtr.Zero, (IntPtr)0x202))
                    throw new Exception("Tray activation failed");
            }
            return;
        }
        throw new Exception("Tray icon not found");
    }
}
'@
$window = $process.MainWindowHandle
if ($Clicks -eq 0) {
    # Tauri's zero-sized, layered single-instance message window has WS_VISIBLE.
    if ($window -ne [IntPtr]::Zero -and $process.MainWindowTitle -notlike 'app.vrcue.*-siw') {
        throw "Playback opened a window: $window $($process.MainWindowTitle)"
    }
    [VRCueTrayTest]::Open($ApplicationId, 0)
    return
}
if ($window -eq [IntPtr]::Zero -or $process.MainWindowTitle -notlike 'VRCue *' -or !$process.CloseMainWindow()) {
    throw 'Could not close the test cache manager'
}
for ($i = 0; $i -lt 100 -and [VRCueTrayTest]::IsWindow($window); $i++) {
    Start-Sleep -Milliseconds 50
}
if ([VRCueTrayTest]::IsWindow($window) -or $process.HasExited) { throw 'Did not return to tray' }
[VRCueTrayTest]::Open($ApplicationId, $Clicks)
