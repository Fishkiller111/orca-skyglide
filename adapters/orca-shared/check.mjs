// File-backed service + mock desktop. Never starts the overlay or audio.
import { strict as assert } from 'node:assert'
import { readFileSync, existsSync, renameSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join,resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { execFileSync } from 'node:child_process'
import { randomUUID, randomBytes } from 'node:crypto'
import { request } from 'node:http'
const dir=resolve(process.argv[2])
const exe=join(dir,'skyglide-daemon')
assert.ok(homedir().startsWith('/tmp/sg-client-') && process.env.SKYGLIDE_NO_SPAWN==='1')
const cli=()=>JSON.parse(execFileSync(exe,['cli','--shared','cli','status']))
const start=cli()
assert.equal(start.mock,true)
const mcp=JSON.parse(execFileSync(exe,['--shared-mcp','orca'],{input:JSON.stringify({
  jsonrpc:'2.0',method:'tools/call',id:1,params:{name:'skyglide',arguments:{op:'status'}}
})+'\n'})).result.structuredContent
assert.equal(mcp.instance,start.instance)
const {ConsoleClient}=await import(pathToFileURL(join(dir,'plugin/src/console.ts')))
const probe=new ConsoleClient()
const hello=await probe.health()
assert.equal(hello.instance,start.instance)
assert.equal(hello.busy,false)
const panel=new Map(),commands=new Map(),events=[]
const sdk={commands:{register:(id,f)=>commands.set(id,f)},panels:{handle:(id,f)=>panel.set(id,f),post:()=>{}},
 settings:{get:async()=>({defaultMode:'drive',overlayEnabled:true,plannerProvider:'auto'}),set:async()=>{},onDidChange:()=>({dispose(){}})},
 host:{has:()=>false},storage:{get:async()=>null,set:async()=>{}},secrets:{get:async()=>null},log:()=>{}}
const worker=await import(pathToFileURL(join(dir,'plugin/src/worker.ts')))
const call=(op,obj={})=>panel.get('skyglide.'+op)(obj)
const raw=ConsoleClient.prototype.fetch
ConsoleClient.prototype.fetch=async function(path,opt){
 const response=await raw.call(this,path,opt)
 events.push([path,response.status])
 return response
}
try {
 const begin=performance.now()
 await worker.default(sdk)
 const state=await call('getState')
 const elapsed=performance.now()-begin
 const discovery=join(homedir(),'discovery')
 console.log('cold attach + readback ms',Math.round(elapsed),'discovery',existsSync(discovery))
 assert.ok(!existsSync(discovery),'cold managed attach must not invoke account CLIs')
 assert.ok(elapsed<8000)
 writeFileSync(join(homedir(),'explicit'),'1')
 await call('refreshAccounts')
 assert.match(readFileSync(discovery,'utf8'),/agy models/)
 assert.equal(state.daemonState,'running',JSON.stringify(events))
 assert.equal(state.config.defaultMode,'background')
 assert.equal(state.config.agentDefaultMode,'background')
 assert.equal((await probe.health()).attached,true)
 await assert.rejects(probe.attach(hello.instance))
 assert.equal((await probe.fetch('/events')).status,409)
 assert.ok(commands.has('skyglide.stop') && commands.has('skyglide.openVoice'))
 await call('enterVoiceMode')
 await call('exitVoiceMode')
 await call('testOverlay',{mode:'drive',clearDelayMs:15})
 for(const path of ['/overlay/voice/open','/overlay/voice/close','/overlay/test','/events']){
  assert.ok(events.some(([p,code])=>p===path&&code===200),JSON.stringify(events))
 }
 assert.ok(!events.some(([p])=>/transcribe|realtime\/ws|voice\/start/.test(p)))
 console.log('mock SDK + CLI + MCP + console',start.instance.slice(0,8),'voice open/close, preview HUD, SSE, no microphone')
 const refused=await call('runQuickTask',{text:'synthetic',mode:'drive'})
 assert.equal(refused.status,'error')
 assert.ok(events.some(([p,code])=>p==='/voice/dispatch'&&code===403))
 await call('setMode',{mode:'drive'})
 assert.equal((await call('getState')).config.defaultMode,'drive')
 assert.equal((await call('getState')).config.agentDefaultMode,'background')
 await Promise.all([call('restart'),call('restart')])
 assert.equal(cli().instance,start.instance)
 console.log('explicit drive kept separate from agent default; concurrent reconnect did not spawn')
} finally { await worker.deactivate() }
assert.equal(cli().instance,start.instance)
assert.equal((await probe.health()).attached,false)
await probe.attach(start.instance)
try {
 const bridge=await probe.overlay()
 const url='http://127.0.0.1:'+bridge.port
 assert.equal((await fetch(url+'/status')).status,403)
 const auth={Authorization:'Bearer '+bridge.key}
 assert.equal((await fetch(url+'/config',{headers:auth})).status,403)
 assert.equal((await fetch(url+'/status',{headers:{...auth,origin:'http://localhost'}})).status,403)
 assert.equal((await fetch(url+'/status',{headers:auth})).status,200)
 assert.equal((await fetch(url+'/voice/dispatch',{method:'POST',headers:auth})).status,403)
 assert.equal((await probe.fetch('/config',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({interactiveApproval:false})})).status,403)
 assert.equal((await probe.fetch('/config',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({agentDefaultMode:'drive'})})).status,403)
 // Invalid upstream URL and no key: no remote connection, no audio frames.
 const wsCfg=await probe.fetch('/config',{method:'POST',headers:{'content-type':'application/json'},
   body:JSON.stringify({realtimeBaseUrl:'invalid://invalid',clearRealtimeApiKey:true})})
 assert.equal(wsCfg.status,200)
 await wsCfg.text()
 const upgraded=await new Promise((resolve,reject)=>{
   const req=request(url+'/voice/realtime/ws',{headers:{...auth,Connection:'Upgrade',Upgrade:'websocket',
    'Sec-WebSocket-Key':randomBytes(16).toString('base64'),'Sec-WebSocket-Version':'13'},signal:AbortSignal.timeout(2000)})
   req.on('upgrade',(r,socket)=>{socket.destroy();resolve(r.statusCode)})
   req.on('response',r=>{r.resume();resolve(r.statusCode)})
   req.on('error',reject)
   req.end()
 })
 assert.equal(upgraded,101)
 console.log('authenticated overlay WebSocket upgrade 101; invalid upstream, no audio')
 const key=randomUUID()
 const opt={method:'POST',headers:{...auth,'content-type':'application/json','x-skyglide-request':key},body:JSON.stringify({text:''})}
 assert.equal((await fetch(url+'/voice/dispatch',opt)).status,400)
 assert.equal((await fetch(url+'/voice/dispatch',opt)).status,409)
 const state=async open=>(await probe.fetch('/voice/state',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({open})})).status
 assert.equal(await state(true),200)
 assert.equal((await probe.health()).busy,true)
 assert.equal(await state(false),200)
 assert.equal((await probe.health()).busy,false)
 probe.close()
 await assert.rejects(fetch(url+'/status',{headers:auth}))
 console.log('overlay auth, Origin, restricted routes, busy/idle and teardown passed')
} finally { probe.close(); await probe.detach() }
assert.equal(cli().instance,start.instance)
await assert.rejects(probe.attach('dead-instance'))
const path=join(homedir(),'.skyglide-service/rpc.sock')
renameSync(path,path+'.missing')
try{
 await worker.default(sdk)
 assert.equal((await call('getState')).daemonState,'error')
 assert.equal((await call('runQuickTask',{text:'never delivered'})).status,'error')
}finally{
 renameSync(path+'.missing',path)
}
try{
 const after=await call('restart')
 assert.equal(after.daemonState,'running')
 assert.equal(after.config.defaultMode,'background')
 assert.equal(cli().instance,start.instance)
 console.log('service missing -> error, no auto-spawn, explicit reconnect defaults background')
}finally{ await worker.deactivate() }
const file=join(dir,'swift/VoicePanel.swift')
assert.ok(readFileSync(file,'utf8').includes('guard audioChosen else'))
assert.ok(!existsSync(join(homedir(),'.skyglide-service','SkyGlide Overlay.app')))
console.log('OK')
