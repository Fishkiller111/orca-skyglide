// Desktop transport only. No input APIs and no ownership of the daemon.
import { randomBytes, randomUUID } from 'node:crypto'
import { lstatSync, readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { request, createServer, type IncomingMessage, type Server } from 'node:http'
import { Readable, type Duplex } from 'node:stream'

export const base = join(homedir(), '.skyglide-service')
const socketPath = join(base, 'rpc.sock')

function permission() {
  const file = join(base, 'client-console.json')
  const items = [base, socketPath, file].map(path => lstatSync(path))
  if (!items[0].isDirectory() || !items[1].isSocket() || !items[2].isFile() ||
      items[2].nlink !== 1 || items.some(m => m.uid !== process.getuid?.() || (m.mode & 0o077))) {
    throw Error('Unsafe SkyGlide service paths')
  }
  const g = JSON.parse(readFileSync(file, 'utf8'))
  if (g.scope !== 'console' || !/^[a-f0-9-]{36}$/.test(g.owner)) throw Error('Missing console grant')
  return 'Bearer ' + g.owner
}

export class ConsoleClient {
  private readonly session = randomUUID()
  private timer?: ReturnType<typeof setInterval>
  private attached = false
  onDisconnect?: () => void

  async health() {
    const r=await this.fetch('/health',{signal:AbortSignal.timeout(1500)})
    if (!r.ok) throw Error('Service unavailable')
    const data=await r.json()
    if (data.service!=='skyglide-shared' || !data.instance) throw Error('Invalid identity')
    return data
  }
  async attach(instance: string) {
    const res=await this.fetch('/attach',{method:'POST',headers:{'x-skyglide-instance':instance},
      signal:AbortSignal.timeout(1500)})
    if (!res.ok) throw Error('Console busy')
    await res.text()
    this.attached=true
    clearInterval(this.timer)
    this.timer=setInterval(async ()=>{
      try {
        const r=await this.fetch('/lanes',{signal:AbortSignal.timeout(2500)})
        if (!r.ok) throw Error('Session lost')
        await r.text()
      } catch {
        if (this.attached) {
          this.close()
          await this.detach()
          this.onDisconnect?.()
        }
      }
    },6000)
    this.timer.unref()
  }
  async detach() {
    clearInterval(this.timer)
    if (!this.attached) return
    this.attached=false
    try { await (await this.fetch('/detach',{method:'POST',signal:AbortSignal.timeout(1000)})).text() } catch { /* lease expires */ }
  }
  private server?: Server
  private readonly connections = new Set<Duplex>()
  private pending?: Promise<number>
  private overlayKey = ''
  private headers() {
    return { host: 'localhost', authorization: permission(), 'x-skyglide-console': this.session }
  }

  async fetch(path: string, options: RequestInit = {}): Promise<Response> {
    if (!path.startsWith('/') || path.includes('..')) throw Error('Invalid console path')
    const headers = Object.fromEntries(new Headers(options.headers))
    delete headers.authorization
    return new Promise((resolve, reject) => {
      const req = request({ socketPath, path: '/console' + path, agent: false,
        method: options.method ?? 'GET', signal: options.signal ?? undefined,
        headers: { ...headers, ...this.headers(), 'x-skyglide-request': randomUUID() }
      }, res => {
        const body = Readable.toWeb(res) as ReadableStream<Uint8Array>
        resolve(new Response(body, { status: res.statusCode, headers: {
          'content-type': res.headers['content-type'] ?? 'application/json'
        }}))
      })
      req.on('error', reject)
      req.end(options.body)
    })
  }

  // URLSession needs HTTP and WebSocket. This temporary listener lives with the
  // overlay only. It never forwards incoming authorization or arbitrary paths.
  async overlay() {
    if (!this.pending) {
      this.overlayKey = randomBytes(32).toString('hex')
      this.pending = this.startOverlay().catch(e => { this.close(); throw e })
    }
    return { port: await this.pending, key: this.overlayKey }
  }

  private startOverlay(): Promise<number> {
    const allowed = new Set(['GET /events', 'GET /status','POST /apps','POST /stop',
      'POST /approval/respond','POST /voice/dispatch','POST /voice/state','POST /voice/transcribe'])
    const prepare = (input: IncomingMessage, upgrade: boolean) => {
      const url = input.url ?? ''
      const path = url.split('?')[0]
      const port = this.server?.address()
      if (!port || typeof port === 'string' || input.headers.host !== '127.0.0.1:' + port.port ||
          input.headers.origin !== undefined || !this.overlayKey ||
          input.headers.authorization !== 'Bearer ' + this.overlayKey ||
          (upgrade ? input.method !== 'GET' || url !== '/voice/realtime/ws' ||
            input.headers.upgrade?.toLowerCase() !== 'websocket'
            : !allowed.has(input.method + ' ' + path)) ||
          (url !== path && !/^\/voice\/transcribe\?language=[a-zA-Z0-9_-]{1,48}$/.test(url))) {
        return null
      }
      const h: Record<string,string> = { ...this.headers() }
      for (const k of ['content-type','content-length','accept','sec-websocket-key','sec-websocket-version']) {
        const val = input.headers[k]
        if (typeof val === 'string') h[k]=val
      }
      if (upgrade) { h.upgrade='websocket'; h.connection='Upgrade' }
      if (path === '/voice/dispatch') {
        const key = input.headers['x-skyglide-request']
        if (typeof key !== 'string') return null
        h['x-skyglide-request']=key
      }
      return request({socketPath,method:input.method,path:'/console'+url,headers:h,agent:false})
    }
    const server = createServer((incoming,res) => {
      try {
        const upstream=prepare(incoming,false)
        if (!upstream) { res.writeHead(403).end(); return }
        upstream.on('error', () => res.destroy())
        res.on('close', () => upstream.destroy())
        upstream.on('response',reply=>{
          res.writeHead(reply.statusCode ?? 502,{'content-type':reply.headers['content-type'] ?? 'application/json'})
          reply.on('error',()=>res.destroy())
          reply.pipe(res)
        })
        incoming.pipe(upstream)
      } catch { res.writeHead(503).end() }
    })
    this.server = server
    server.on('connection', stream => {
      this.connections.add(stream)
      stream.on('close',()=>this.connections.delete(stream))
    })
    server.on('upgrade',(incoming,peer,head)=>{
      try {
        const upstream=prepare(incoming,true)
        if (!upstream) { peer.destroy(); return }
        upstream.on('error',()=>peer.destroy())
        upstream.on('response',res=>{ res.destroy();peer.destroy() })
        peer.on('error',()=>upstream.destroy())
        peer.on('close',()=>upstream.destroy())
        upstream.on('upgrade',(reply,socket,extra)=>{
          if (reply.statusCode!==101 || !reply.headers['sec-websocket-accept']) {
            socket.destroy();peer.destroy();return
          }
          socket.on('error',()=>peer.destroy())
          socket.on('close',()=>peer.destroy())
          peer.on('close',()=>socket.destroy())
          peer.write('HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: '+reply.headers['sec-websocket-accept']+'\r\n\r\n')
          if (extra.length) peer.write(extra)
          if (head.length) socket.write(head)
          socket.pipe(peer);peer.pipe(socket)
        })
        upstream.end()
      } catch { peer.destroy() }
    })
    return new Promise((resolve,reject)=>{
      server.on('error',reject)
      server.listen(0,'127.0.0.1',()=>{
        const addr=server.address()
        if (!addr || typeof addr==='string' || server!==this.server) {
          server.close();reject(Error('Overlay unavailable'));return
        }
        resolve(addr.port)
      })
    })
  }

  close() {
    this.overlayKey=''
    for (const s of this.connections) s.destroy()
    this.server?.close()
    this.pending=undefined
    this.server=undefined
  }
}
