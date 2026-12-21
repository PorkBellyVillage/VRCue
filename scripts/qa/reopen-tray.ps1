param(
    [Parameter(Mandatory)][int]$ApplicationId,
    [Parameter(Mandatory)][string]$Executable,
    [ValidateRange(1, 8)][int]$Clicks = 1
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
if ($window -eq [IntPtr]::Zero -or $process.MainWindowTitle -notlike 'VRCue *' -or !$process.CloseMainWindow()) {
    throw 'Could not close the test cache manager'
}
for ($i = 0; $i -lt 100 -and [VRCueTrayTest]::IsWindow($window); $i++) {
    Start-Sleep -Milliseconds 50
}
if ([VRCueTrayTest]::IsWindow($window) -or $process.HasExited) { throw 'Did not return to tray' }
[VRCueTrayTest]::Open($ApplicationId, $Clicks)
