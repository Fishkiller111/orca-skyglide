"""Build from existing sources, never mutate a development folder or the installed service."""
from pathlib import Path
import argparse
import json
import os
import re
import shutil
import subprocess

HERE=Path(__file__).resolve().parent
REPO=HERE.parents[1]
SOURCE=REPO/'plugin'


def section(text, start, end, replacement):
    a=text.index(start)
    b=text.index(end,a+len(start))
    return text[:a]+replacement+text[b:]


def worker():
    s=(SOURCE/'src/worker.ts').read_text()
    s="import { ConsoleClient, base as sharedBase } from './console.ts'\n"+s
    s=section(s,'export function resolveOverlayBinary()', 'export function resolveSkillSourceDir()', '''export function resolveOverlayBinary(): string | null {
  const binary=join(sharedBase,'SkyGlide Overlay.app','Contents','MacOS','SkyGlideOverlay')
  return existsSync(binary) ? binary : null
}

''')
    s=section(s,'export function installSkillLink(', 'export function nextLiveStepsState(', '')
    s=section(s,'export function resolvePidDir()', 'class WorkerRuntime {','')
    s=section(s,'  private child:', '  private overlayChild:', '''  private console = new ConsoleClient()
  private attaching?: Promise<SkyGlideStateSnapshot>
  private overlayStarting?: Promise<void>
  private selected: ExecutionMode = 'background'
  private currentInstance = ''
''')
    s=section(s,'  private bootstrapAbort:', '  private disposed =','')
    s=section(s,'  private baseUrl()', '  async init()', '''  private baseUrl(): string { return '' }
  private authHeaders(extra?: Record<string,string>) { return extra ?? {} }

''')
    s=section(s,'    if (isSpawnDisabled()) {\n      this.state.daemonState', '    await this.startDaemon(settings)', '')
    s=section(s,"    this.orca.panels.handle('skyglide.installSkill'", "    this.orca.panels.handle('skyglide.saveSpeech'", """    for (const verb of ['installSkill','uninstallSkill']) {
      this.orca.panels.handle('skyglide.'+verb,async ()=>{ throw Error('Shared service: manage CLI separately.') })
    }
""")
    s=s.replace('defaultMode: asMode(raw.defaultMode),','defaultMode: this.selected,')
    s=s.replace('    this.state.config.defaultMode = mode','    this.selected = mode\n    this.state.config.defaultMode = mode')
    s=s.replace("    await this.withSettingsSyncSuppressed(async () => {\n      await this.orca.settings.set('defaultMode', mode)\n    })","    this.selected = mode")
    s=s.replace("    this.installProcessHooks()", """    this.console.onDisconnect=()=>{
      if (this.disposed) return
      this.sseAbort?.abort()
      this.state.daemonState='error'
      this.selected='background'
      this.state.lastError='Connection lost. Reconnect without resubmitting work.'
      void this.stopOverlayProcess()
      this.broadcastState()
    }
    this.installProcessHooks()""")
    s=s.replace("    const effectiveMode = mode ?? this.state.config.defaultMode","    const effectiveMode = mode ?? this.selected")
    s=s.replace('interactiveApproval: cfg.interactiveApproval,','interactiveApproval: true,').replace('yieldOnMouseMove: cfg.yieldOnMouseMove,','yieldOnMouseMove: true,')
    s=s.replace('    const prevPort = this.state.config.port\n','')
    s=section(s,'    if (settings.port !== prevPort','    await this.syncConfigToDaemon(settings)','')
    s=section(s,'  private setBootstrapState(', '  private async syncConfigToDaemon(', (HERE/'attach.ts.in').read_text())
    s=s.replace('fetch(', 'this.console.fetch(').replace('this.console.this.console.fetch(', 'this.console.fetch(')
    s=s.replace("this.state.mcpUrl = `http://127.0.0.1:${settings.port}/mcp`","this.state.mcpUrl = 'stdio: skyglide-daemon --shared-mcp orca'")
    s=s.replace("'http://127.0.0.1:17420/mcp'", "'stdio: skyglide-daemon --shared-mcp orca'")
    s=s.replace("const installedMarker = readBundleVersionMarker(defaultBinCacheDir())","const installedMarker = { version: EXPECTED_BUNDLE_VERSION }")
    s=s.replace("  private async ensureOverlayRunning(settings:", """  private async ensureOverlayRunning(settings: SettingsSnapshot, allowWhenHidden: boolean): Promise<void> {
    if (this.disposed || this.state.daemonState !== 'running' || isSpawnDisabled()) return
    if (!this.overlayStarting) this.overlayStarting=this.spawnOverlay(settings, allowWhenHidden).finally(()=>{this.overlayStarting=undefined})
    return this.overlayStarting
  }

  private async spawnOverlay(settings:""")
    s=section(s,'      await reclaimStaleOverlay(settings.port,','          SKYGLIDE_LOCALE:', """      const bridge = await this.console.overlay()
      if (this.disposed || this.state.daemonState !== 'running') {this.console.close();return}
      const overlay = spawn(binary, [], {
        stdio: ['pipe','pipe','pipe'],
        env: {
          HOME: homedir(), PATH:'/usr/bin:/bin:/usr/sbin:/sbin',
          SKYGLIDE_PORT: String(bridge.port),
          SKYGLIDE_CONTROL_TOKEN: bridge.key,
""")
    s=s.replace('this.overlayPort = settings.port','this.overlayPort = bridge.port')
    s=section(s,"      overlay.stderr?.on('data'", "      overlay.on('error'", "      overlay.stderr?.resume()\n")
    s=s.replace('if (wasActive) {\n          this.overlayChild = null','if (wasActive) {\n          this.console.close()\n          this.overlayChild = null')
    s=s.replace('  private async stopOverlayProcess(): Promise<void> {','  private async stopOverlayProcess(): Promise<void> {\n    this.console.close()')
    s=section(s,'      if (this.overlayPort !== null)', '  private handleTerminationSignal(','''    }
    this.console.close()
  }

''')
    s=section(s,'  private async stopChildProcess()', '  async dispose():', '')
    s=section(s,'    this.bootstrapAbort?.abort()', '    this.settingsSub?.dispose()', '    this.sseAbort?.abort()\n')
    s=s.replace('    await this.stopChildProcess()',"""    await this.console.detach()""")
    s=re.sub(r'^.*(?:removePidFileIfMatches|writePidFile)\b.*\n','',s,flags=re.M)
    s=section(s,'        // Ignore abort errors on shutdown/restart','  private handleDaemonEvent(','''        // Never replay a failed request.
      } finally {
        if (!abort.signal.aborted && !this.disposed) {
          this.state.daemonState='error'
          this.state.lastError='Shared service disconnected. Check prior work before reconnecting.'
          await this.console.detach()
          this.currentInstance=''
          this.selected='background'
          await this.stopOverlayProcess()
          this.broadcastState()
        }
      }
    })()
  }

''')
    s=s.replace("        await this.orca.settings.set('defaultMode', asMode(input.defaultMode))",
                "        this.selected = asMode(input.defaultMode)")
    s=s.replace("    this.selected = mode\n    this.state.config.defaultMode = mode","    this.state.config.defaultMode = mode")
    s=s.replace("        this.state.lastError = null\n      }\n    } catch (err) {\n      this.orca.log(\n        `Failed syncing config",
                "        this.state.lastError = null\n      } else { this.state.lastError = 'Shared configuration denied' }\n    } catch (err) {\n      this.state.lastError='Shared configuration unavailable'\n      this.orca.log(\n        `Failed syncing config")
    assert 'Shared configuration denied' in s
    s=s.replace("    const port = this.overlayPort ?? this.state.config.port\n","")
    s=s.replace("      if (overlay?.pid) {\n      }\n","")
    s=s.replace("      this.state.overlayState = 'error'\n      this.orca.log(\n        `Failed launching", "      this.console.close()\n      this.state.overlayState = 'error'\n      this.orca.log(\n        `Failed launching")
    assert all(x not in s for x in ['reclaimStale','spawn(binary, [], {\n        // Keep stdin pipe','this.child','this.daemonPort','stopChildProcess','this.controlToken','removePidFileIfMatches','bootstrapBinaries({'])
    assert s.count('spawn(')==1
    return s


def build(out):
    out=out.resolve()
    if not out.is_relative_to(REPO/'.git') or out.exists(): raise SystemExit("use a new folder under this worktree's .git")
    out.mkdir(mode=0o700,parents=True)
    plugin=out/'plugin'
    shutil.copytree(SOURCE,plugin,ignore=shutil.ignore_patterns('node_modules','.orca','test','shared-worker.ts'))
    (plugin/'src/worker.ts').write_text(worker())
    shutil.copyfile(HERE/'console.ts',plugin/'src/console.ts')
    labels=plugin/'src/i18n.ts'
    text=labels.read_text()
    for old,new in [('Restart','Reconnect'),('重启','重新连接'),('重啟','重新連線'),('Reiniciar','Reconectar'),('Перезапуск','Переподключить')]:
        text=text.replace(f"'action.restart': '{old}'", f"'action.restart': '{new}'")
    labels.write_text(text)
    manifest=plugin/'orca-plugin.json'
    m=json.loads(manifest.read_text())
    c=m['contributes']
    c['mcpServers']=[dict(name='skyglide',command=str(Path.home()/'.skyglide-service/skyglide-daemon'),args=['--shared-mcp','orca'])]
    c['settings']=[x for x in c['settings'] if x['key'] not in ('daemonPath','port','defaultMode')]
    next(x for x in c['commands'] if x['id']=='skyglide.restart')['title']='SkyGlide: Reconnect to shared service'
    manifest.write_text(json.dumps(m,ensure_ascii=False,indent=2)+'\n')
    overlay=out/'SkyGlide Overlay.app/Contents'
    (overlay/'MacOS').mkdir(parents=True)
    shutil.copyfile(REPO/'overlay/Info.plist',overlay/'Info.plist')
    src=out/'swift'
    shutil.copytree(REPO/'overlay/Sources',src)
    swift(src)
    subprocess.run(['/usr/bin/swiftc','-target','arm64-apple-macosx15.0','-swift-version','6',
        '-DHAS_MACOS26_SPEECH_ANALYZER','-o',str(overlay/'MacOS/SkyGlideOverlay'),*sorted(map(str,src.glob('*.swift')))],check=True)
    subprocess.run(['/usr/bin/codesign','--force','--sign','-',str(overlay.parent)],check=True)
    subprocess.run(['/usr/bin/codesign','--verify','--strict',str(overlay.parent)],check=True)
    shutil.copyfile(REPO/'daemon/target/debug/skyglide-daemon',out/'skyglide-daemon')
    (out/'skyglide-daemon').chmod(0o700)
    import hashlib
    (out/'artifacts.json').write_text(json.dumps({
        str(f.relative_to(out)): hashlib.sha256(f.read_bytes()).hexdigest()
        for root in [plugin,overlay.parent,out/'skyglide-daemon']
        for f in ([root] if root.is_file() else sorted(root.rglob('*'))) if f.is_file()
    },indent=2))


def swift(src):
    p=src/'OverlayClient.swift'
    s=p.read_text()
    s=section(s,'        if !controlToken.isEmpty {\n            components.queryItems', '        var req = URLRequest(url: components.url!)','')
    s=section(s,'        var req = URLRequest(url: baseURL.appendingPathComponent("mcp"))','        guard let (data, resp)', '''        let req = authorizedRequest(path: "apps", method: "POST")
''')
    s=section(s,'              let result = root["result"]','              let appsData =','              let appsRaw = root["apps"],\n')
    s=s.replace('        var req = authorizedRequest(path: "voice/dispatch", method: "POST")','''        var req = authorizedRequest(path: "voice/dispatch", method: "POST")
        req.setValue(UUID().uuidString, forHTTPHeaderField: "X-SkyGlide-Request")''')
    p.write_text(s)
    p=src/'VoicePanel.swift'
    s=p.read_text().replace('    private var activeCallbacks:', '    private var audioChosen = false\n    private var activeCallbacks:')
    s=s.replace('if wasOpen, let savedCallbacks {','if wasOpen, audioChosen, let savedCallbacks {')
    s=s.replace('        transport.start(config: cfg, callbacks: callbacks)','''        guard audioChosen else {
            updateMicButtonAppearance(muted: true)
            primaryLabel.stringValue = strings.islandMuted
            orbView.setPhase(.muted)
            applyPhaseAura(.muted)
            return
        }
        transport.start(config: cfg, callbacks: callbacks)''')
    s=s.replace('        isOpen = true\n        onVisibilityChanged?(true)', """        isOpen = true
        updateMicButtonAppearance(muted: true)
        onVisibilityChanged?(true)""")
    s=s.replace('        if let knownConfig = daemonConfig {', """        Task { @MainActor [weak self] in
            guard let self, self.isOpen, !self.audioChosen, self.hideGeneration == showGen else { return }
            await self.client.postVoiceState(VoiceStateUpdate(open: true, phase: "muted", partialText: nil, finalText: nil, presetLabel: nil, bargeInCount: 0))
        }
        if let knownConfig = daemonConfig {""",1)
    s=s.replace('        isOpen = false\n        onVisibilityChanged?(false)', """        isOpen = false
        Task { [client] in
            await client.postVoiceState(VoiceStateUpdate(open: false, phase: "closed", partialText: nil, finalText: nil, presetLabel: nil, bargeInCount: 0))
        }
        onVisibilityChanged?(false)""",1)
    s=s.replace('    func hide() {','    func hide() {\n        audioChosen = false')
    s=s.replace('        transport.setMuted(!transport.isMuted)','''        if !audioChosen, let callbacks = activeCallbacks {
            audioChosen = true
            startTransportForConfig(daemonConfig, callbacks: callbacks)
            return
        }
        transport.setMuted(!transport.isMuted)''')
    s=s.replace('        transport.submitTypedCommand(text)','''        if audioChosen {
            transport.submitTypedCommand(text)
        } else {
            let mode = daemonConfig?.defaultMode ?? "background"
            Task { [weak self] in
                guard let self, self.isOpen else { return }
                do {
                    let response = try await self.client.dispatchVoice(text: text, app: nil, mode: mode)
                    if self.isOpen { self.primaryLabel.stringValue = response.reason ?? response.status ?? "Unconfirmed" }
                } catch {
                    if self.isOpen { self.primaryLabel.stringValue = self.strings.islandMuted }
                }
            }
        }''')
    s=s.replace('        if let knownConfig = daemonConfig {\n            startTransportForConfig', '        if let knownConfig = daemonConfig {\n            guard !audioChosen else { return }\n            startTransportForConfig')
    s=s.replace('                self.startTransportForConfig(self.daemonConfig, callbacks: callbacks)','                guard !self.audioChosen else { return }\n                self.startTransportForConfig(self.daemonConfig, callbacks: callbacks)')
    assert s.count('transport.start(')==2 and 'if wasOpen, audioChosen' in s
    p.write_text(s)


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument("out",type=Path)
    build(parser.parse_args().out)
