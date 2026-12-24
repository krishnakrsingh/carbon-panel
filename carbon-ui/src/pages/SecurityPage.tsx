import React, { useEffect, useState } from 'react';
import { Lock, Shield, ShieldAlert, ShieldCheck, Trash2, Unlock } from 'lucide-react';
import { api, fmtTime } from '../lib/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

type SecTab = 'audit' | 'waf' | 'fail2ban' | 'tamper' | 'ssh';

export function SecurityPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [tab, setTab] = useState<SecTab>('audit');
  const [audit, setAudit] = useState<any>(null);
  const [waf, setWaf] = useState<any>(null);
  const [hits, setHits] = useState<any>({ hits: [], top_ips: [] });
  const [f2b, setF2b] = useState<any>({ jails: [], panel_bans: [] });
  const [banIp, setBanIp] = useState('');
  const [watches, setWatches] = useState<any[]>([]);
  const [watchPath, setWatchPath] = useState('');
  const [ssh, setSsh] = useState<any>(null);
  const [sshForm, setSshForm] = useState({ password_auth: true, permit_root_login: 'prohibit-password', port: 22, max_auth_tries: 4 });

  const loadAudit = () => api('/api/security/audit').then(setAudit).catch(() => {});
  const loadWaf = () => {
    api('/api/security/waf').then((d: any) => setWaf(d.config)).catch(() => {});
    api('/api/security/waf/hits').then(setHits).catch(() => {});
  };
  const loadF2b = () => api('/api/security/fail2ban').then(setF2b).catch(() => {});
  const loadTamper = () => api('/api/security/tamper').then((d: any) => setWatches(d.watches || [])).catch(() => {});
  const loadSsh = () => api('/api/security/ssh').then(setSsh).catch(() => {});

  useEffect(() => { loadAudit(); }, []);

  const switchTab = (t: SecTab) => {
    setTab(t);
    if (t === 'audit') loadAudit();
    if (t === 'waf') loadWaf();
    if (t === 'fail2ban') loadF2b();
    if (t === 'tamper') loadTamper();
    if (t === 'ssh') loadSsh();
  };

  return (
    <div>
      <PageHeader
        title="Security Center"
        subtitle="Free Pro-grade protection: risk audit, native Nginx WAF, Fail2ban, tamper-proofing & SSH hardening."
      />

      <div className="mb-4 flex flex-wrap gap-1.5">
        {([
          ['audit', 'Audit Score'],
          ['waf', 'WAF & Rate Limits'],
          ['fail2ban', 'Fail2ban & Auto-Bans'],
          ['tamper', 'Tamper Protection'],
          ['ssh', 'SSH Hardening'],
        ] as [SecTab, string][]).map(([id, label]) => (
          <button
            key={id}
            onClick={() => switchTab(id)}
            className={`rounded-[6px] border px-3 py-1.5 text-[12.5px] font-medium ${tab === id ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-white text-[#4d4d4d] hover:bg-[#fafafa]'}`}
          >
            {label}
          </button>
        ))}
      </div>

      {tab === 'audit' && audit && (
        <Panel title={`Security Posture: ${audit.score}/100 (Grade ${audit.grade})`} actions={<Button size="sm" onClick={loadAudit}>Re-scan</Button>}>
          <div className="divide-y divide-[#ebebeb]">
            {(audit.findings || []).map((f: any) => (
              <div key={f.id} className="flex items-start justify-between gap-4 py-2.5 text-[13px]">
                <div>
                  <div className="font-medium text-[#171717]">{f.label}</div>
                  <div className="text-[12px] text-[#666]">{f.detail}</div>
                  <div className="text-[11.5px] text-[#8f8f8f]">{f.remediation}</div>
                </div>
                <Badge tone={f.severity === 'ok' ? 'ok' : f.severity === 'high' ? 'err' : 'warn'}>{f.severity}</Badge>
              </div>
            ))}
          </div>
        </Panel>
      )}

      {tab === 'waf' && waf && (
        <div className="space-y-4">
          <Panel title="Native Nginx WAF Rules" subtitle="Rendered to carbon-waf-*.conf with automatic nginx -t rollback.">
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3 text-[13px]">
              {[
                ['enabled', 'Enable WAF & rate limits'],
                ['block_sqli_xss', 'Block SQLi / XSS / LFI'],
                ['block_bad_bots', 'Block scanner user-agents'],
                ['block_dotfiles', 'Block .env / .git / .sql'],
                ['block_xmlrpc', 'Block /xmlrpc.php'],
                ['hotlink_protection', 'Hotlink protection'],
              ].map(([k, label]) => (
                <label key={k} className="flex items-center gap-2 rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2">
                  <input type="checkbox" checked={!!waf[k]} onChange={(e) => setWaf({ ...waf, [k]: e.target.checked })} />
                  <span>{label}</span>
                </label>
              ))}
            </div>
            <div className="mt-3 flex flex-wrap items-center gap-3 text-[12.5px]">
              <label>Rate (req/s): <input type="number" value={waf.rate_limit_rps} onChange={(e) => setWaf({ ...waf, rate_limit_rps: Number(e.target.value) })} className="ml-1 w-20 rounded border border-[#ebebeb] px-2 py-1 font-mono" /></label>
              <label>Burst: <input type="number" value={waf.rate_limit_burst} onChange={(e) => setWaf({ ...waf, rate_limit_burst: Number(e.target.value) })} className="ml-1 w-20 rounded border border-[#ebebeb] px-2 py-1 font-mono" /></label>
              <label>Conn/IP: <input type="number" value={waf.conn_limit_per_ip} onChange={(e) => setWaf({ ...waf, conn_limit_per_ip: Number(e.target.value) })} className="ml-1 w-20 rounded border border-[#ebebeb] px-2 py-1 font-mono" /></label>
              <Button size="sm" variant="primary" onClick={async () => {
                try { const r: any = await api('/api/security/waf', { method: 'POST', body: waf }); toast(r.message || 'WAF updated'); loadWaf(); } catch (e: any) { toast(e.message, 'err'); }
              }}>Save & Apply</Button>
            </div>
          </Panel>
          <Panel title="Recent WAF Blocks (403 / 429 / 444)" subtitle="Click Ban to permanently block an offending IP.">
            {(hits.top_ips || []).length > 0 && (
              <div className="mb-3 flex flex-wrap gap-2">
                {hits.top_ips.map(([ip, count]: [string, number]) => (
                  <Button key={ip} size="sm" onClick={async () => {
                    try { await api('/api/security/waf/block', { method: 'POST', body: { ip } as any }); toast(`Blocked ${ip}`); loadWaf(); } catch (e: any) { toast(e.message, 'err'); }
                  }}>{ip} ({count}) · Ban</Button>
                ))}
              </div>
            )}
            {(hits.hits || []).length === 0 ? <p className="text-[13px] text-[#8f8f8f]">No blocked requests found in Nginx logs.</p> : (
              <div className="max-h-64 overflow-auto divide-y divide-[#ebebeb] font-mono text-[11.5px]">
                {hits.hits.map((h: any, i: number) => (
                  <div key={i} className="py-1.5"><Badge tone="err">{h.status}</Badge> <strong>{h.ip}</strong> {h.method} {h.uri}</div>
                ))}
              </div>
            )}
          </Panel>
        </div>
      )}

      {tab === 'fail2ban' && (
        <Panel title="Fail2ban & Persistent Panel Bans" subtitle="Persistent bans survive panel restarts and block login attempts.">
          <div className="mb-3 flex gap-2">
            <input value={banIp} onChange={(e) => setBanIp(e.target.value)} placeholder="IP address to ban" className="w-56 rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12.5px]" />
            <Button size="sm" variant="danger" onClick={async () => {
              try { await api('/api/security/fail2ban/ban', { method: 'POST', body: { ip: banIp.trim() } as any }); toast(`Banned ${banIp}`); setBanIp(''); loadF2b(); } catch (e: any) { toast(e.message, 'err'); }
            }}>Ban IP</Button>
          </div>
          <div className="mb-3 text-[12px] text-[#666]">fail2ban daemon: <Badge tone={f2b.fail2ban_available ? 'ok' : 'warn'}>{f2b.fail2ban_available ? 'active' : 'not installed'}</Badge></div>
          <div className="divide-y divide-[#ebebeb]">
            {(f2b.panel_bans || []).map((b: any) => (
              <div key={b.ip} className="flex items-center justify-between py-2 text-[13px]">
                <span className="font-mono">{b.ip} <span className="text-[11.5px] text-[#8f8f8f]">· {b.reason}</span></span>
                <Button size="sm" onClick={async () => { await api(`/api/security/fail2ban/ban/${encodeURIComponent(b.ip)}`, { method: 'DELETE' }); toast('Unbanned'); loadF2b(); }}>Unban</Button>
              </div>
            ))}
          </div>
        </Panel>
      )}

      {tab === 'tamper' && (
        <Panel title="File Integrity & Tamper Protection" subtitle="SHA-256 baseline hashing with optional Linux chattr +i immutable lock.">
          <div className="mb-3 flex gap-2">
            <input value={watchPath} onChange={(e) => setWatchPath(e.target.value)} placeholder="/home/arduino/sites/mysite" className="w-72 rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12.5px]" />
            <Button size="sm" variant="primary" onClick={async () => {
              try { await api('/api/security/tamper', { method: 'POST', body: { path: watchPath.trim() } as any }); toast('Watch added'); setWatchPath(''); loadTamper(); } catch (e: any) { toast(e.message, 'err'); }
            }}>Add Watch</Button>
          </div>
          <div className="divide-y divide-[#ebebeb]">
            {watches.map((w: any) => (
              <div key={w.id} className="flex flex-wrap items-center gap-2 py-2.5 text-[13px]">
                <div className="flex-1">
                  <div className="font-mono font-medium">{w.path} {w.locked && <Badge tone="blue"><Lock className="h-3 w-3" /> locked</Badge>}</div>
                  <div className="text-[11.5px] text-[#8f8f8f]">{w.file_count} files · last scan {fmtTime(w.last_scan_epoch)} · {(w.last_changes || []).length} changes</div>
                </div>
                <Button size="sm" onClick={async () => {
                  const r: any = await api(`/api/security/tamper/${w.id}/scan`, { method: 'POST' });
                  toast(`Scan done: ${r.change_count} change(s)`, r.change_count > 0 ? 'err' : 'ok'); loadTamper();
                }}>Scan</Button>
                <Button size="sm" onClick={async () => {
                  try { await api(`/api/security/tamper/${w.id}/lock`, { method: 'POST', body: { locked: !w.locked } as any }); toast(w.locked ? 'Unlocked' : 'Locked'); loadTamper(); } catch (e: any) { toast(e.message, 'err'); }
                }}>{w.locked ? <Unlock className="h-3 w-3" /> : <Lock className="h-3 w-3" />}</Button>
                <Button size="sm" variant="danger" onClick={async () => { await api(`/api/security/tamper/${w.id}`, { method: 'DELETE' }); loadTamper(); }}><Trash2 className="h-3 w-3" /></Button>
              </div>
            ))}
          </div>
        </Panel>
      )}

      {tab === 'ssh' && (
        <Panel title="SSH Hardening Drop-In" subtitle={`Writes /etc/ssh/sshd_config.d/99-carbon.conf · Lockout guard sees ${ssh?.authorized_keys_count ?? 0} SSH key(s).`}>
          <div className="space-y-3 text-[13px]">
            <label className="flex items-center gap-2"><input type="checkbox" checked={sshForm.password_auth} onChange={(e) => setSshForm({ ...sshForm, password_auth: e.target.checked })} /> Allow password authentication</label>
            <div className="flex flex-wrap gap-3">
              <label>Root login: <select value={sshForm.permit_root_login} onChange={(e) => setSshForm({ ...sshForm, permit_root_login: e.target.value })} className="ml-1 rounded border border-[#ebebeb] px-2 py-1"><option value="no">no</option><option value="prohibit-password">prohibit-password</option><option value="yes">yes</option></select></label>
              <label>Port: <input type="number" value={sshForm.port} onChange={(e) => setSshForm({ ...sshForm, port: Number(e.target.value) })} className="ml-1 w-20 rounded border border-[#ebebeb] px-2 py-1 font-mono" /></label>
              <label>MaxAuthTries: <input type="number" value={sshForm.max_auth_tries} onChange={(e) => setSshForm({ ...sshForm, max_auth_tries: Number(e.target.value) })} className="ml-1 w-16 rounded border border-[#ebebeb] px-2 py-1 font-mono" /></label>
            </div>
            <Button size="sm" variant="primary" onClick={async () => {
              try { await api('/api/security/ssh', { method: 'POST', body: sshForm as any }); toast('SSH hardening applied'); loadSsh(); } catch (e: any) { toast(e.message, 'err'); }
            }}>Validate (sshd -t) & Apply</Button>
          </div>
        </Panel>
      )}
    </div>
  );
}
