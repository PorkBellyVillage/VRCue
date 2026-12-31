// Check the actual Windows settings controls in a disposable profile. Use
// accessibility events because changing USERPROFILE can disable WebView2 CDP.
import fs from 'node:fs'
import path from 'node:path'
import { createHash } from 'node:crypto'
import { spawn, execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { setTimeout as delay } from 'node:timers/promises'
import { unzipSync } from 'fflate'
import assert from 'node:assert/strict'
import { DatabaseSync } from 'node:sqlite'
import { createQaWorkspace } from './workspace.mjs'

const hash = (p) => createHash('sha256').update(fs.readFileSync(p)).digest('hex')
const relative = 'AppData/LocalLow/VRChat/VRChat/Tools/yt-dlp.exe'
const signed = process.env.VRCUE_SIGNED_FIXTURE || path.join(process.env.USERPROFILE, relative + '.bkp')
const dir = createQaWorkspace('settings')
const profile = path.join(dir, 'profile')
const target = path.join(profile, relative)
const exe = path.join(dir, 'VRCue.exe')
const bridge = path.join(dir, 'Tools/VRCueBridge.exe')
assert(!fs.existsSync(target) && target.startsWith(dir + path.sep))
assert(
  !execFileSync('tasklist.exe', ['/fi', 'imagename eq VRCue.exe', '/fo', 'csv', '/nh'], {
    encoding: 'utf8',
    windowsHide: true,
  })
    .toLowerCase()
    .includes('vrcue.exe'),
  'Close all instances first',
)
console.log('Test root:', dir)
fs.mkdirSync(path.dirname(target), { recursive: true })
fs.mkdirSync(path.join(dir, 'Tools'))
fs.mkdirSync(path.join(dir, 'Data'))
fs.writeFileSync(path.join(dir, 'Data/CodecAutoInstall.disabled'), '', { flag: 'wx' })
fs.writeFileSync(path.join(dir, 'Data/Welcome.pending'), '', { flag: 'wx' })
for (const file of [exe, bridge, path.join(dir, 'Tools/VRCueHost.exe')]) {
  fs.copyFileSync(path.resolve('target/release', path.basename(file)), file)
}
const db = new DatabaseSync(path.join(dir, 'Data/VRCue.sqlite3'))
db.exec(fs.readFileSync('crates/vrcue-core/migrations/001_initial.sql', 'utf8'))
db.exec('PRAGMA user_version=1')
db.prepare("INSERT INTO config VALUES ('prefs',?)").run(
  JSON.stringify({ language: 'en', watch: false, proxy: 'direct', tray: false, checkUpdates: false }),
)
db.close()
const env = {
  ...process.env,
  USERPROFILE: profile,
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--force-renderer-accessibility',
}
const ui = spawn(exe, [], { cwd: dir, env, windowsHide: true, stdio: 'ignore' })
function step(commands) {
  const cmd = [
    "$ErrorActionPreference='Stop'",
    'Add-Type -AssemblyName UIAutomationClient',
    'Add-Type -AssemblyName UIAutomationTypes',
    '$proc=Get-Process -Id ' + ui.pid,
    "if($proc.Path -ne $env:VRCUE_FIXTURE_UI) {throw 'Unexpected application'}",
    'for($n=0;$n -lt 50 -and $proc.MainWindowHandle -eq 0;$n++){$proc.Refresh();Start-Sleep -Milliseconds 100}',
    '$window=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)',
    '$scope=[Windows.Automation.TreeScope]::Descendants',
    '$byName=[Windows.Automation.AutomationElement]::NameProperty',
    'function Get-TestControl([string]$name,[bool]$button=$false) {',
    '  $condition=[Windows.Automation.PropertyCondition]::new($byName,$name)',
    // The disposable profile skips direct playback and may lack Store codecs.
    // All three labels below require an active, verified connection.
    "  if($name -eq 'Linked status'){",
    "    $labels=[Windows.Automation.Condition[]]@('Cache linked','Linked · Needs attention','Limited formats' | ForEach-Object {[Windows.Automation.PropertyCondition]::new($byName,$_)})",
    '    $condition=[Windows.Automation.OrCondition]::new($labels)',
    '  }',
    '  for($tick=0;$tick -lt 50;$tick++){',
    "    $later=$window.FindFirst($scope,[Windows.Automation.PropertyCondition]::new($byName,'Remind me later'))",
    '    if($later -and $later.Current.IsEnabled){$later.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke();Start-Sleep -Milliseconds 250}',
    '    $matchesUI=$window.FindAll($scope,$condition)',
    '    for($i=$matchesUI.Count-1;$i -ge 0;$i--){',
    '      $candidate=$matchesUI.Item($i)',
    '      if(-not $button -or ($candidate.Current.IsEnabled -and $candidate.Current.ControlType -eq [Windows.Automation.ControlType]::Button)){return $candidate}',
    '    }',
    '    Start-Sleep -Milliseconds 180',
    '  }',
    '  $buttons=$window.FindAll($scope,[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Button))',
    "  $names=($buttons|ForEach-Object {$_.Current.Name}) -join ', '",
    "  throw ('Missing control '+$name+' in '+$names)",
    '}',
    'function Invoke-TestButton([string]$name) {',
    ' $element=Get-TestControl $name $true',
    ' $pattern=$null',
    ' if($element.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)){$pattern.Invoke()}',
    ' elseif($element.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$pattern)){$pattern.Toggle()}',
    ' elseif($element.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)){$pattern.Select()}',
    " else{ throw ('Expected button action. Found '+(($element.GetSupportedPatterns()|ForEach-Object {$_.ProgrammaticName}) -join ', ')) }",
    ' Start-Sleep -Milliseconds 420',
    '}',
    'function Switch-TestControl([string]$name) {',
    ' $element=Get-TestControl $name',
    ' $pattern=$null',
    ' if($element.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$pattern)){$pattern.Toggle()}',
    ' elseif($element.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)){$pattern.Invoke()}',
    " else{ throw 'Expected an interactive switch' }",
    ' Start-Sleep -Milliseconds 250',
    '}',
    ...commands,
  ].join('\n')
  execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', cmd], {
    env: { ...env, VRCUE_FIXTURE_UI: exe },
    windowsHide: true,
    timeout: 38000,
    stdio: ['ignore', 'inherit', 'inherit'],
  })
}
try {
  await delay(1750)
  step([
    "Invoke-TestButton 'Skip direct playback'",
    "Invoke-TestButton 'Settings'",
    "$null=Get-TestControl 'VRChat resolver not found'",
  ])
  const upgrade = process.argv.includes('--upgrade')
  if (upgrade) {
    // Pretend the user previously restored the original. This manual
    // cross-directory migration must not race the fresh-install default.
    fs.writeFileSync(
      path.join(dir, 'Data/Connection.json'),
      JSON.stringify({
        root: dir,
        target,
        image: '',
        auto: false,
        network: false,
        owned: { added: [], created: false },
        mapping: null,
      }),
    )
  }
  fs.copyFileSync(signed, target)
  const original = hash(target)
  if (upgrade) {
    // Reproduce two portable roots, with the old one owning a protected bridge.
    const zip = path.resolve('out/VRCue-0.3.1-windows-x64.zip')
    assert.equal(hash(zip), '9910b26f2a68ffdfbfa4bbe5ef91112e5bc8dc9e89e116d3e0863326fa5283be')
    const old = path.join(dir, 'previous')
    const files = unzipSync(fs.readFileSync(zip))
    fs.mkdirSync(path.join(old, 'Tools'), { recursive: true })
    for (const file of ['VRCue.exe', 'Tools/VRCueHost.exe', 'Tools/VRCueBridge.exe'])
      fs.writeFileSync(path.join(old, file), files['VRCue/' + file])
    // Allow the desktop's first signature probe to release the file before
    // invoking the unpatched 0.3.1 installer, which has no sharing retry.
    await delay(1200)
    const installed = JSON.parse(
      execFileSync(path.join(old, 'Tools/VRCueBridge.exe'), ['install'], { env, windowsHide: true }),
    )
    assert.equal(installed.readOnly, true)
    assert.equal(installed.version, '0.3.1')
    assert.notEqual(hash(target), hash(bridge))
  }
  if (upgrade) {
    step([
      "Invoke-TestButton 'Check resolver again'",
      "$null=Get-TestControl 'Integration update available'",
      "Invoke-TestButton 'Update integration'",
      "$null=Get-TestControl 'Reconnect automatically'",
      "$null=Get-TestControl 'Maintain direct playback'",
      "Invoke-TestButton 'Cancel'",
      "Invoke-TestButton 'Settings'",
      "Invoke-TestButton 'Update integration'",
      "Invoke-TestButton 'Update integration'",
      "Invoke-TestButton 'Settings'",
      "$null=Get-TestControl 'VRChat connected'",
    ])
  } else {
    for (let i = 0; i < 100 && hash(target) !== hash(bridge); i++) await delay(200)
    step(["$null=Get-TestControl 'VRChat connected'", "$null=Get-TestControl 'Linked status'"])
    console.log('PASS first detection of a signed original connects automatically')
  }
  assert.equal(hash(target), hash(bridge))
  const policyFile = path.join(dir, 'Data/Connection.json')
  const policy = () => JSON.parse(fs.readFileSync(policyFile, 'utf8'))
  assert.equal(policy().auto, true)
  assert.equal(policy().network, false)
  const diagnostic = () => JSON.parse(execFileSync(bridge, ['diagnose'], { env, windowsHide: true }))
  const protectedBridge = () => {
    assert.equal(hash(target), hash(bridge))
    assert.equal(diagnostic().audit.readOnly, true)
    assert.equal(policy().update, undefined)
  }
  protectedBridge()
  if (upgrade) console.log('PASS cross-folder read-only upgrade from 0.3.1 with separate consent files')
  assert.match(diagnostic().originalVersion, /^\d{4}\./)
  await delay(1100)
  fs.chmodSync(target, 0o666)
  for (let n = 0; n < 100 && fs.statSync(target).mode & 0o200; n++) await delay(200)
  protectedBridge()
  console.log('PASS automatic read-only repair on the approved bridge')
  // The diagnostics ping can still be exiting. Publish the entire fixture at
  // once and retry only a short-lived Windows image sharing violation.
  const staged = target + '.signed'
  fs.copyFileSync(signed, staged)
  for (let attempt = 0; ; attempt++) {
    try {
      fs.chmodSync(target, 0o666)
      fs.renameSync(staged, target)
      break
    } catch (e) {
      if (attempt === 30 || !['EPERM', 'EBUSY', 'EACCES'].includes(e.code)) throw e
      await delay(100)
    }
  }
  for (let n = 0; n < 100 && hash(target) !== hash(bridge); n++) await delay(200)
  assert.equal(hash(target), hash(bridge), 'Expected automatic repair after a verified update')
  step(["$null=Get-TestControl 'VRChat connected'", "$null=Get-TestControl 'Linked status'"])
  protectedBridge()
  console.log('PASS authorized automatic reconnection after a signed game update')
  for (const [label, expected] of [
    ['Automatic maintenance on', false],
    ['Automatic maintenance paused', true],
  ]) {
    step([
      "Invoke-TestButton 'Diagnostics'",
      "$null=Get-TestControl '" + label + "'",
      "Switch-TestControl 'Reconnect automatically'",
      "$null=Get-TestControl 'Pending maintenance changes'",
      "Invoke-TestButton 'Apply and check'",
    ])
    for (let i = 0; i < 50 && policy().auto !== expected; i++) await delay(100)
    assert.equal(policy().auto, expected)
    assert.equal(policy().network, false)
    protectedBridge()
  }
  console.log('PASS diagnostics page applies maintenance changes')
  const begin = () => {
    step([
      "Invoke-TestButton 'Diagnostics'",
      "$null=Get-TestControl 'VRCue read-only protection on'",
      "Invoke-TestButton 'Update original'",
      "Invoke-TestButton 'Restore temporarily'",
      "$null=Get-TestControl 'Finish update'",
    ])
    assert.equal(hash(target), original)
    assert.equal(diagnostic().audit.readOnly, false)
    assert.equal(policy().update.baseline, original)
    fs.closeSync(fs.openSync(target, 'r+'))
  }
  begin()
  await delay(6800)
  assert.equal(hash(target), original, 'Do not reconnect before the game has run')
  step([
    "Invoke-TestButton 'Finish update'",
    "$null=Get-TestControl 'VRCue read-only protection on'",
    "Invoke-TestButton 'Settings'",
  ])
  protectedBridge()
  begin()
  step(["Invoke-TestButton 'Settings'"])
  // Resume from the saved game-observed state, without starting a real game.
  const plan = policy()
  plan.update.saw_game = true
  fs.writeFileSync(policyFile, JSON.stringify(plan))
  for (let n = 0; n < 100 && hash(target) !== hash(bridge); n++) await delay(200)
  protectedBridge()
  assert.equal(policy().auto, true)
  assert.equal(policy().network, false)
  console.log('PASS writable official update window, manual finish and simulated session-end reconnect')
  // The tray updates the file before the next renderer snapshot. Wait for
  // Settings to finish its own connection check before clicking Restore.
  step([
    "$null=Get-TestControl 'VRChat connected'",
    "$null=Get-TestControl 'Linked status'",
    'Start-Sleep -Milliseconds 500',
    "Invoke-TestButton 'Restore original'",
    "$null=Get-TestControl 'Cancel'",
    "Invoke-TestButton 'Restore original'",
    "$null=Get-TestControl 'Original VRChat resolver'",
  ])
  assert.equal(hash(target), original)
  assert.equal(diagnostic().audit.readOnly, false)
  fs.closeSync(fs.openSync(target, 'r+'))
  assert.equal(policy().auto, false)
  await delay(6400)
  assert.equal(hash(target), original, 'Restore must disable future repairs')
  console.log('PASS isolated UI recognizes a verified resolver, connects and restores the original')
} finally {
  if (ui.exitCode === null) {
    const done = once(ui, 'exit')
    ui.kill()
    await done
  }
}
