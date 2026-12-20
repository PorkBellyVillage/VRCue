import fs from 'node:fs'
import path from 'node:path'

export function writeTemplate(version, archive, digest, setup, setupHash) {
  const content = fs
    .readFileSync(new URL('notes.md', import.meta.url), 'utf8')
    .replaceAll('{{version}}', version)
    .replaceAll('{{archive}}', archive)
    .replaceAll('{{sha256}}', digest)
    .replaceAll(
      '{{setupInstructions}}',
      setup ? '运行安装程序可选择目录或覆盖升级，卸载时可选择是否保留设置和缓存。' : '',
    )
    .replaceAll(
      '{{setupChecksums}}',
      setup
        ? `- 安装程序 \`${setup}\`\n- 校验文件 \`${setup}.sha256\`\n- SHA-256 \`${setupHash}\`\n\n`
        : '',
    )
  const template = path.join('out', 'VRCue-' + version + '-release.template.md')
  fs.writeFileSync(template, content)
  return template
}
