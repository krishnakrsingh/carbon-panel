import React, { useEffect, useRef, useState } from 'react';
import { Plus } from 'lucide-react';
import { Button, PageHeader, Panel } from '../components/UI';

const QUICK_CMDS = [
  'docker ps',
  'docker stats --no-stream',
  'df -h',
  'free -h',
  'ss -tulpn',
  'journalctl -n 50 --no-pager',
];

export function TerminalPage() {
  const [ready, setReady] = useState(false);
  const [tabs, setTabs] = useState<{ id: string; label: string }[]>([]);
  const [active, setActive] = useState('');
  const holderRef = useRef<HTMLDivElement>(null);
  const termMap = useRef<Record<string, { term: any; fit: any; ws: WebSocket; el: HTMLDivElement }>>({});

  useEffect(() => {
    let alive = true;
    const loadScript = (src: string) => new Promise((res, rej) => {
      if (document.querySelector(`script[src="${src}"]`)) return res(true);
      const s = document.createElement('script'); s.src = src; s.onload = res; s.onerror = rej; document.head.appendChild(s);
    });
    if (!document.querySelector('link[href="/vendor/xterm.css"]')) {
      const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/vendor/xterm.css'; document.head.appendChild(l);
    }
    Promise.all([loadScript('/vendor/xterm.js'), loadScript('/vendor/addon-fit.js')]).then(() => { if (alive) setReady(true); });
    return () => {
      alive = false;
      Object.values(termMap.current).forEach((t) => { try { t.ws.close(); t.term.dispose(); } catch {} });
    };
  }, []);

  const addTab = () => {
    if (!holderRef.current || !window.Terminal) return;
    const id = 't' + Date.now();
    const label = `Shell ${tabs.length + 1}`;
    const el = document.createElement('div');
    el.style.width = '100%'; el.style.height = '100%';
    holderRef.current.appendChild(el);
    const term = new window.Terminal({ fontSize: 13, cursorBlink: true, fontFamily: 'Geist Mono, monospace', theme: { background: '#171717', foreground: '#ededed', cursor: '#0070f3' } });
    const fit = new window.FitAddon.FitAddon();
    term.loadAddon(fit); term.open(el); fit.fit();
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/terminal/ws`);
    ws.binaryType = 'arraybuffer';
    const resize = () => { if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows })); };
    ws.onopen = () => { resize(); term.focus(); };
    ws.onmessage = (ev) => term.write(ev.data instanceof ArrayBuffer ? new Uint8Array(ev.data) : ev.data);
    ws.onclose = () => term.write('\r\n\x1b[90m[session closed]\x1b[0m\r\n');
    term.onData((d: string) => { if (ws.readyState === WebSocket.OPEN) ws.send(d); });
    termMap.current[id] = { term, fit, ws, el };
    setTabs((p) => [...p, { id, label }]);
    setActive(id);
  };

  useEffect(() => { if (ready && tabs.length === 0) addTab(); }, [ready]);

  useEffect(() => {
    Object.entries(termMap.current).forEach(([id, t]) => {
      t.el.style.display = id === active ? 'block' : 'none';
      if (id === active) setTimeout(() => { t.fit.fit(); t.term.focus(); }, 20);
    });
  }, [active, tabs]);

  return (
    <div>
      <PageHeader
        title="Terminal"
        subtitle="Multi-tab interactive Linux shell over WebSocket PTY."
        actions={<Button size="sm" variant="primary" onClick={addTab}><Plus className="h-3.5 w-3.5" /> New Tab</Button>}
      />
      <div className="overflow-hidden rounded-[10px] border border-[#ebebeb] bg-white">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#ebebeb] px-3 py-2">
          <div className="flex gap-1.5">
            {tabs.map((t) => (
              <button key={t.id} onClick={() => setActive(t.id)} className={`rounded-[6px] border px-2.5 py-1 text-[12px] font-medium ${active === t.id ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-[#fafafa] text-[#4d4d4d]'}`}>
                {t.label}
              </button>
            ))}
          </div>
          <div className="flex flex-wrap gap-1.5">
            {QUICK_CMDS.map((cmd) => (
              <button key={cmd} onClick={() => {
                const cur = termMap.current[active];
                if (cur && cur.ws.readyState === WebSocket.OPEN) { cur.ws.send(cmd + '\n'); cur.term.focus(); }
              }} className="rounded-full border border-[#ebebeb] bg-[#fafafa] px-2.5 py-0.5 font-mono text-[11px] text-[#4d4d4d] hover:border-[#171717]">
                {cmd}
              </button>
            ))}
          </div>
        </div>
        <div ref={holderRef} className="h-[calc(100vh-250px)] min-h-[380px] bg-[#171717] p-3" />
      </div>
    </div>
  );
}

// ---- DEPLOYMENTS ----
