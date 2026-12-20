# Offline tests against a temporary WebView2 profile, never a real account.
$ErrorActionPreference = 'Stop'
cargo test --locked --bin VRCue --no-run
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
$test = Get-ChildItem -LiteralPath 'target\debug\deps' -Filter 'VRCue-*.exe' | Sort-Object LastWriteTime -Descending | Select-Object -First 1
$root = Join-Path (Get-Location).Path ('target\qa\youtube-api-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $root
$exe = Join-Path $root 'VRCue-tests.exe'
Copy-Item -LiteralPath $test.FullName -Destination $exe
$before = $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
try {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--disable-background-networking --no-proxy-server --host-resolver-rules="MAP * ~NOTFOUND"'
    & $exe --ignored --exact youtube_window::tests::own_profile_cookie_api --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Cookie API test failed' }
    & $exe --ignored --exact youtube_window::tests::owned_window_lifecycle --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Window lifecycle failed' }
} finally {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $before
}
