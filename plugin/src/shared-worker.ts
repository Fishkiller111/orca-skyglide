// Shared distribution only. No spawn/reclaim/watchdog hooks and no control token.
import { execFileSync } from 'node:child_process'
import { homedir } from 'node:os'
import { join } from 'node:path'
import type { OrcaWorkerApi } from 'orca/worker'

export default async function activate(orca: OrcaWorkerApi): Promise<void> {
  orca.commands.register('skyglide.status', async () => {
    const exe = join(homedir(), '.skyglide-service', 'skyglide-daemon')
    return execFileSync(exe, ['cli', '--shared', 'orca', 'status'], {
      encoding: 'utf8', timeout: 5000
    }).trim()
  })
}
