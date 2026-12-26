import fs from 'node:fs'
import path from 'node:path'
import { execFileSync } from 'node:child_process'

export function desktops() {
  return execFileSync('tasklist.exe', ['/fi', 'imagename eq VRCue.exe', '/fo', 'csv', '/nh'], {
    encoding: 'utf8',
    windowsHide: true,
  }).toLowerCase()
}

// A separate Tauri identifier keeps these tray tests from activating the
// user's running desktop. A standard release still requires a clean session.
export function desktopFixture() {
  if (!process.argv.includes('--isolated')) {
    if (desktops().includes('vrcue.exe')) throw Error('Close the product before testing the release')
    return path.resolve('target/release/VRCue.exe')
  }
  const file = path.resolve('target/qa-build/VRCue.exe')
  const image = fs.readFileSync(file)
  if (!image.includes('app.vrcue.qa.playback') || image.includes('app.vrcue.desktop'))
    throw Error('Build the separate QA desktop before running --isolated')
  return file
}

// Only remove the directory allocated by this process, never other QA runs.
export function createQaWorkspace(name) {
  if (!/^[a-z-]+$/.test(name)) throw Error('Invalid QA workspace name')
  const parent = path.resolve('target/qa')
  fs.mkdirSync(parent, { recursive: true })
  const dir = fs.mkdtempSync(path.join(parent, name + '-'))
  const original = fs.realpathSync(dir)
  if (process.env.VRCUE_KEEP_QA === '1') {
    console.log('Keeping QA workspace:', dir)
    return dir
  }
  process.once('exit', () => {
    try {
      if (!fs.existsSync(dir)) return
      if (fs.lstatSync(dir).isSymbolicLink() || fs.realpathSync(dir) !== original)
        throw Error('QA path changed')
      fs.rmSync(dir, { recursive: true, maxRetries: 5, retryDelay: 150 })
    } catch (error) {
      console.warn('Could not clean QA workspace:', dir, error.message)
    }
  })
  return dir
}
