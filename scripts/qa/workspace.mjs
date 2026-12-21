import fs from 'node:fs'
import path from 'node:path'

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
