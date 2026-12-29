import React, { useEffect, useRef, useState } from 'react';

interface XtermInstance {
  cols: number;
  rows: number;
  options: { fontSize?: number };
  loadAddon(addon: unknown): void;
  open(el: HTMLElement): void;
  focus(): void;
  write(data: string | Uint8Array): void;
  onData(cb: (data: string) => void): void;
  dispose(): void;
}
interface FitAddonInstance {
  fit(): void;
}
declare global {
  interface Window {
    Terminal?: new (opts: Record<string, unknown>) => XtermInstance;
    FitAddon?: { FitAddon: new () => FitAddonInstance };
  }
}
import { Maximize2, Minimize2, Plus, Trash2, X } from 'lucide-react';
import { Button, PageHeader, Panel } from '../components/UI';

const DEFAULT_SNIPPETS = [
  'docker ps',
  'docker stats --no-stream',
  'df -h',
  'free -h',
  'ss -tulpn',
  'journalctl -n 50 --no-pager',
];

const SNIPPETS_KEY = 'carbon-terminal-snippets';

export function TerminalPage() {
  const [ready, setReady] = useState(false);
  const [loadErr, setLoadErr] = useState('');
  const [tabs, setTabs] = useState<{ id: string; label: string }[]>([]);
  const [active, setActive] = useState('');
  const [fontSize, setFontSize] = useState(13);
  const [fullscreen, setFullscreen] = useState(false);
  const [showSsh, setShowSsh] = useState(false);
  const [snippets, setSnippets] = useState<string[]>(() => {
    try {
      const raw = localStorage.getItem(SNIPPETS_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed) && parsed.length > 0) return parsed;
      }
    } catch {}
    return DEFAULT_SNIPPETS;
  });
  const [newSnippet, setNewSnippet] = useState('');
  const holderRef = useRef<HTMLDivElement>(null);
  const termMap = useRef<Record<string, { term: XtermInstance; fit: FitAddonInstance; ws: WebSocket; el: HTMLDivElement }>>({});

  useEffect(() => {
    try {
      localStorage.setItem(SNIPPETS_KEY, JSON.stringify(snippets));
    } catch {}
  }, [snippets]);

  useEffect(() => {
    let alive = true;
    const loadScript = (src: string) => new Promise((res, rej) => {
      if (document.querySelector(`script[src="${src}"]`)) return res(true);
      const s = document.createElement('script'); s.src = src; s.onload = res; s.onerror = rej; document.head.appendChild(s);
    });
    if (!document.querySelector('link[href="/vendor/xterm.css"]')) {
      const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/vendor/xterm.css'; document.head.appendChild(l);
    }
    Promise.all([loadScript('/vendor/xterm.js'), loadScript('/vendor/addon-fit.js')])
      .then(() => { if (alive) setReady(true); })
      .catch(() => { if (alive) setLoadErr('Failed to load bundled xterm.js assets from /vendor/.'); });
    const ro = new ResizeObserver(() => {
      Object.values(termMap.current).forEach((t) => {
        try {
          t.fit.fit();
          if (t.ws.readyState === WebSocket.OPEN) {
            t.ws.send(JSON.stringify({ type: 'resize', cols: t.term.cols, rows: t.term.rows }));
          }
        } catch {}
      });
    });
    if (holderRef.current) ro.observe(holderRef.current);
    return () => {
      alive = false;
      ro.disconnect();
      Object.values(termMap.current).forEach((t) => { try { t.ws.close(); t.term.dispose(); } catch {} });
    };
  }, []);

  useEffect(() => {
    Object.values(termMap.current).forEach((t) => {
      try {
        t.term.options.fontSize = fontSize;
        t.fit.fit();
        if (t.ws.readyState === WebSocket.OPEN) {
          t.ws.send(JSON.stringify({ type: 'resize', cols: t.term.cols, rows: t.term.rows }));
        }
      } catch {}
    });
  }, [fontSize, fullscreen]);

  const addTab = () => {
    if (!holderRef.current || !window.Terminal || !window.FitAddon) return;
    const id = 't' + Date.now();
    const label = `Shell ${tabs.length + 1}`;
    const el = document.createElement('div');
    el.style.width = '100%'; el.style.height = '100%';
    holderRef.current.appendChild(el);
    const term = new window.Terminal({ fontSize, cursorBlink: true, fontFamily: 'Geist Mono, monospace', theme: { background: '#171717', foreground: '#ededed', cursor: '#0070f3' } });
    const fit = new window.FitAddon.FitAddon();
    term.loadAddon(fit); term.open(el); fit.fit();
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/terminal/ws`);
    ws.binaryType = 'arraybuffer';
    const resize = () => { if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows })); };
    ws.onopen = () => { resize(); term.focus(); };
    ws.onmessage = (ev) => term.write(ev.data instanceof ArrayBuffer ? new Uint8Array(ev.data) : ev.data);
    ws.onerror = () => term.write('\r\n\x1b[31m[connection error]\x1b[0m\r\n');
    ws.onclose = () => term.write('\r\n\x1b[90m[session closed]\x1b[0m\r\n');
    term.onData((d: string) => { if (ws.readyState === WebSocket.OPEN) ws.send(d); });
    termMap.current[id] = { term, fit, ws, el };
    setTabs((p) => [...p, { id, label }]);
    setActive(id);
  };

  const closeTab = (id: string) => {
    const entry = termMap.current[id];
    if (entry) {
      try { entry.ws.close(); entry.term.dispose(); entry.el.remove(); } catch {}
      delete termMap.current[id];
    }
    setTabs((prev) => {
      const next = prev.filter((t) => t.id !== id);
      if (active === id) setActive(next[next.length - 1]?.id || '');
      return next;
    });
  };

  useEffect(() => { if (ready && tabs.length === 0) addTab(); }, [ready]);

  useEffect(() => {
    Object.entries(termMap.current).forEach(([id, t]) => {
      t.el.style.display = id === active ? 'block' : 'none';
      if (id === active) setTimeout(() => { try { t.fit.fit(); t.term.focus(); } catch {} }, 30);
    });
  }, [active, tabs]);

  const sendSnippet = (cmd: string) => {
    const t = termMap.current[active];
    if (t && t.ws.readyState === WebSocket.OPEN) {
      t.ws.send(cmd + '\n');
      t.term.focus();
    }
  };

  const addSnippet = () => {
    const s = newSnippet.trim();
    if (!s || snippets.includes(s)) return;
    setSnippets((p) => [...p, s]);
    setNewSnippet('');
  };

  return (
    <div className={fullscreen ? 'fixed inset-0 z-50 flex flex-col bg-[#fafafa] p-4' : ''}>
      <PageHeader
        title="Terminal"
        subtitle="Multi-tab PTY shell over WebSocket with saved command snippets."
        actions={
          <div className="flex items-center gap-1.5">
            <Button size="sm" onClick={() => setShowSsh((v) => !v)}>SSH / SFTP</Button>
            <Button size="sm" onClick={() => setFontSize((v) => Math.max(10, v - 1))} title="Decrease font size">A-</Button>
            <Button size="sm" onClick={() => setFontSize((v) => Math.min(22, v + 1))} title="Increase font size">A+</Button>
            <Button size="sm" onClick={() => setFullscreen((v) => !v)} title={fullscreen ? 'Exit fullscreen' : 'Fullscreen'}>
              {fullscreen ? <Minimize2 className="h-3.5 w-3.5" /> : <Maximize2 className="h-3.5 w-3.5" />}
            </Button>
            <Button size="sm" variant="primary" onClick={addTab}><Plus className="h-3.5 w-3.5" /> New Tab</Button>
          </div>
        }
      />

      {showSsh && (
        <div className="mb-3 grid grid-cols-1 gap-2 rounded-[8px] border border-[#ebebeb] bg-white p-3 text-[12px] sm:grid-cols-2">
          {[
            ['SSH Connect', `ssh root@${location.hostname}`],
            ['Forward Panel Port', `ssh -L 18080:127.0.0.1:18080 root@${location.hostname}`],
            ['Upload File (SCP)', `scp ./local-file root@${location.hostname}:/tmp/`],
            ['Sync Folder (rsync)', `rsync -avz ./app/ root@${location.hostname}:/var/www/app/`],
          ].map(([label, cmd]) => (
            <div key={label} className="flex items-center justify-between gap-2 rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-2.5 py-1.5">
              <div className="min-w-0">
                <div className="text-[10.5px] font-medium text-[#8f8f8f]">{label}</div>
                <code className="block truncate font-mono text-[11px] text-[#171717]">{cmd}</code>
              </div>
              <button
                type="button"
                onClick={() => navigator.clipboard?.writeText(cmd)}
                className="shrink-0 rounded border border-[#ebebeb] bg-white px-2 py-0.5 text-[10.5px] font-medium text-[#4d4d4d] hover:bg-[#f2f2f2]"
              >
                Copy
              </button>
            </div>
          ))}
        </div>
      )}

      <div className="mb-3 flex flex-wrap items-center gap-1.5">
        {snippets.map((cmd) => (
          <span
            key={cmd}
            className="inline-flex items-center overflow-hidden rounded-[6px] border border-[#ebebeb] bg-white font-mono text-[11.5px]"
          >
            <button
              onClick={() => sendSnippet(cmd)}
              className="px-2.5 py-1 text-[#4d4d4d] hover:bg-[#f2f2f2] hover:text-[#171717]"
              title="Run in active shell"
            >
              $ {cmd}
            </button>
            <button
              onClick={() => setSnippets((p) => p.filter((x) => x !== cmd))}
              className="border-l border-[#ebebeb] px-1.5 py-1 text-[#a1a1a1] hover:bg-[#fff5f5] hover:text-[#c50000]"
              title="Remove snippet"
            >
              <Trash2 className="h-3 w-3" />
            </button>
          </span>
        ))}
        <div className="inline-flex items-center gap-1">
          <input
            value={newSnippet}
            onChange={(e) => setNewSnippet(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && addSnippet()}
            placeholder="Save snippet…"
            className="h-7 w-36 rounded-[6px] border border-[#ebebeb] bg-white px-2 font-mono text-[11.5px] outline-none focus:border-[#171717]"
          />
          <Button size="sm" onClick={addSnippet}><Plus className="h-3 w-3" /></Button>
        </div>
      </div>

      <Panel
        title={
          <div className="flex flex-wrap gap-1">
            {tabs.map((t) => (
              <span
                key={t.id}
                className={`inline-flex items-center gap-1 rounded-[5px] text-[12px] font-medium ${active === t.id ? 'bg-[#171717] text-white' : 'bg-[#f2f2f2] text-[#555] hover:text-[#171717]'}`}
              >
                <button
                  type="button"
                  onClick={() => setActive(t.id)}
                  className="py-1 pl-2.5 pr-1"
                >
                  {t.label}
                </button>
                <button
                  type="button"
                  onClick={() => closeTab(t.id)}
                  title={`Close ${t.label}`}
                  className="pr-1.5 opacity-70 hover:opacity-100"
                >
                  <X className="h-3 w-3" />
                </button>
              </span>
            ))}
          </div>
        }
        bodyClass="p-0"
        className={fullscreen ? 'flex flex-1 flex-col overflow-hidden' : ''}
      >
        {loadErr ? (
          <div className="p-6 text-center text-[13px] text-[#c50000]">{loadErr}</div>
        ) : (
          <div
            ref={holderRef}
            className={`w-full overflow-hidden bg-[#171717] p-2 ${fullscreen ? 'flex-1 min-h-[400px]' : 'h-[520px]'}`}
          />
        )}
      </Panel>
    </div>
  );
}
