import React, { useEffect, useRef, useState } from 'react';
import { BarChart3, FileCode, Globe, Plus, RefreshCw, Trash2, Upload } from 'lucide-react';
import {api, fmtBytes, fmtTime, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, Drawer, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

const EMPTY_FORM = { name: '', domains: '', docroot: '', proxy_to: '', ssl_cert: '', ssl_key: '' };
const EMPTY_CERT = { name: '', cert_pem: '', key_pem: '' };
const EMPTY_ACME = { domains: '', challenge: 'http-01', site_id: '', staging: false, email: '' };

export function SitesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [data, setData] = useState<any>({ sites: [], nginx_installed: false, nginx_dir: '' });
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState(EMPTY_FORM);
  const [siteKind, setSiteKind] = useState<'proxy' | 'static'>('proxy');
  const [autoSsl, setAutoSsl] = useState(false);
  const [autoSslChallenge, setAutoSslChallenge] = useState<'http-01' | 'dns-01'>('http-01');
  const [busy, setBusy] = useState(false);
  const [cfg, setCfg] = useState<any>(null);
  const [certs, setCerts] = useState<any[]>([]);
  const [certOpen, setCertOpen] = useState(false);
  const [certForm, setCertForm] = useState(EMPTY_CERT);
  const [acmeOpen, setAcmeOpen] = useState(false);
  const [acmeForm, setAcmeForm] = useState(EMPTY_ACME);
  const [acmeAccount, setAcmeAccount] = useState<any>(null);
  const [acmeBusy, setAcmeBusy] = useState(false);
  const [renewing, setRenewing] = useState('');
  const [statsSite, setStatsSite] = useState<string | null>(null);
  const [siteStats, setSiteStats] = useState<any>(null);
  const [siteLogs, setSiteLogs] = useState<any>(null);
  const [statsTab, setStatsTab] = useState<'analytics' | 'access' | 'error'>('analytics');
  const [rulesSite, setRulesSite] = useState<{
    id: string;
    name: string;
    proxy_rules: Array<{ path: string; upstream: string; websocket: boolean }>;
    websocket: boolean;
    max_body_mb: number;
    proxy_timeout_secs: number;
  } | null>(null);
  const [optsSite, setOptsSite] = useState<{
    id: string;
    name: string;
    redirects: Array<{ from: string; to: string; code: number }>;
    force_https: boolean;
    hsts: boolean;
    cors_origin: string;
    gzip: boolean;
    spa_fallback: boolean;
    basic_auth_user: string;
    basic_auth_password: string;
    has_basic_auth: boolean;
  } | null>(null);
  const zipRef = useRef<HTMLInputElement>(null);
  const [zipSiteId, setZipSiteId] = useState('');
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);

  const loadCerts = () => api<any[]>('/api/certs').then((d) => setCerts(Array.isArray(d) ? d : [])).catch(() => {});
  const [wpSites, setWpSites] = useState<any[]>([]);
  const [wpOpen, setWpOpen] = useState(false);
  const [wpBusy, setWpBusy] = useState(false);
  const [wpForm, setWpForm] = useState({ domain: '', title: '', admin_user: 'admin', admin_password: '', admin_email: '', with_ssl: false });
  const loadWp = () => api<any>('/api/wordpress').then((d) => setWpSites(d.sites || [])).catch(() => {});
  const load = () => api<any>('/api/sites').then((d) => setData(d)).catch(() => {});
  const loadAcme = () => api<any>('/api/certs/acme/account').then(setAcmeAccount).catch(() => {});
  useEffect(() => { load(); loadCerts(); loadAcme(); loadWp(); }, []);

  const renew = async (id?: string) => {
    setRenewing(id || 'due');
    try {
      const r = await api<any>('/api/certs/acme/renew', { method: 'POST', body: id ? { id } : {} as any });
      if (id) {
        const row = (r.results || [])[0];
        toast(row?.ok ? 'Certificate renewed' : (row?.error || 'Renewal failed'), row?.ok ? 'ok' : 'err');
      } else {
        toast(r.renewed ? `Renewed ${r.renewed} certificate(s)` : 'No certificates due for renewal');
      }
      loadCerts(); load();
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
    finally { setRenewing(''); }
  };

  const create = async () => {
    const domains = form.domains.split(/[\s,]+/).map((s) => s.trim()).filter(Boolean);
    if (domains.length === 0) {
      toast('Enter at least one domain', 'err');
      return;
    }
    setBusy(true);
    try {
      const r = await api<any>('/api/sites', {
        method: 'POST',
        body: {
          name: form.name.trim() || undefined,
          domains,
          docroot: siteKind === 'static' ? (form.docroot.trim() || undefined) : undefined,
          proxy_to: siteKind === 'proxy' ? (form.proxy_to.trim() || undefined) : undefined,
          ssl_cert: form.ssl_cert.trim() || undefined,
          ssl_key: form.ssl_key.trim() || undefined,
        } as any,
      });
      toast(r.note || 'Site created');

      if (autoSsl && acmeAccount?.email) {
        try {
          await api('/api/certs/acme/issue', {
            method: 'POST',
            body: {
              domains,
              challenge: autoSslChallenge,
              site_id: r?.site?.id || r?.id || undefined,
            } as any,
          });
          toast(`Issued Let's Encrypt HTTPS for ${domains[0]}`);
        } catch (err: unknown) {
          toast(`Site created, SSL skipped: ${errMsg(err)}`, 'err');
        }
      }

      setOpen(false);
      setForm(EMPTY_FORM);
      setAutoSsl(false);
      load();
      loadCerts();
    } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setBusy(false); }
  };

  const act = async (id: string, action: string) => {
    if (action === 'delete') {
      setConfirmState({
        title: 'Delete site config',
        message: 'Delete this Nginx site config? Your docroot files will be kept.',
        onConfirm: async () => {
          try {
            const r = await api<any>(`/api/sites/${encodeURIComponent(id)}/delete`, { method: 'POST' });
            toast(r.note || 'Site deleted');
            load();
          } catch (e: unknown) { toast(errMsg(e), 'err'); }
        },
      });
      return;
    }
    try {
      const r = await api<any>(`/api/sites/${encodeURIComponent(id)}/${action}`, { method: 'POST' });
      toast(r.note || `${action} done`);
      load();
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const openStats = async (name: string) => {
    setStatsSite(name);
    setStatsTab('analytics');
    setSiteStats(null);
    setSiteLogs(null);
    try {
      const [a, l] = await Promise.all([
        api<any>(`/api/sites/${encodeURIComponent(name)}/analytics`).catch(() => null),
        api<any>(`/api/sites/${encodeURIComponent(name)}/logs`).catch(() => null),
      ]);
      setSiteStats(a?.analytics || null);
      setSiteLogs(l || null);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const viewConfig = async (id: string) => {
    try { setCfg(await api(`/api/sites/${encodeURIComponent(id)}/config`)); }
    catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const sites: any[] = data.sites || [];

  return (
    <div>
      <PageHeader
        title="Websites"
        subtitle="Static and reverse-proxy sites served by Nginx, managed from here."
        actions={
          <div className="flex items-center gap-2">
            <Badge tone={data.nginx_installed ? 'ok' : 'warn'}>{data.nginx_installed ? 'nginx installed' : 'nginx not installed'}</Badge>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
            <Button size="sm" variant="primary" onClick={() => setOpen(true)}><Plus className="h-3.5 w-3.5" /> New Site</Button>
          </div>
        }
      />
      <Panel title="Managed WordPress" className="mb-4" actions={<Button size="sm" variant="primary" disabled={wpBusy} onClick={() => setWpOpen(true)}><Plus className="h-3.5 w-3.5" /> Provision WordPress</Button>}>
        {wpSites.length === 0 ? (
          <EmptyState icon={<Globe className="h-5 w-5" />} title="No WordPress sites" desc="Provision a one-click WordPress + MariaDB install with optional SSL." />
        ) : (
          <div className="divide-y divide-[#ebebeb]">
            {wpSites.map((w) => (
              <div key={w.domain} className="flex flex-wrap items-center gap-3 px-4 py-3">
                <div className="min-w-0 flex-1">
                  <div className="font-medium text-[13px]">{w.domain} {w.ssl && <Badge tone="ok">SSL</Badge>} {!w.site_present && <Badge tone="warn">site missing</Badge>}</div>
                  <div className="font-mono text-[11px] text-[#8f8f8f]">stack {w.stack} · port {w.port} · admin {w.admin_user} · since {fmtTime(w.created_epoch)}</div>
                </div>
                <a className="text-[12.5px] text-blue-600 hover:underline" href={w.wp_admin_url} target="_blank" rel="noreferrer">WP Admin</a>
                <Button size="sm" disabled={wpBusy} onClick={async () => { setWpBusy(true); try { await api(`/api/wordpress/${encodeURIComponent(w.domain)}/maintenance`, { method: 'POST', body: { enabled: true } as any }); toast(`Maintenance on for ${w.domain}`); } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setWpBusy(false); } }}>Maintenance On</Button>
                <Button size="sm" disabled={wpBusy} onClick={async () => { setWpBusy(true); try { await api(`/api/wordpress/${encodeURIComponent(w.domain)}/maintenance`, { method: 'POST', body: { enabled: false } as any }); toast(`Maintenance off for ${w.domain}`); } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setWpBusy(false); } }}>Off</Button>
                <Button size="sm" disabled={wpBusy} onClick={async () => { setWpBusy(true); try { await api(`/api/wordpress/${encodeURIComponent(w.domain)}/update-core`, { method: 'POST' }); toast(`WordPress core updated for ${w.domain}`); } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setWpBusy(false); } }}>Update Core</Button>
                <Button size="sm" variant="danger" disabled={wpBusy} onClick={async () => { setWpBusy(true); try { await api(`/api/wordpress/${encodeURIComponent(w.domain)}`, { method: 'DELETE' }); toast(`WordPress torn down for ${w.domain} (data volumes kept)`); loadWp(); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setWpBusy(false); } }}>Tear Down</Button>
              </div>
            ))}
          </div>
        )}
      </Panel>
      <Modal open={wpOpen} title="Provision WordPress" onClose={() => setWpOpen(false)} footer={<>
        <Button onClick={() => setWpOpen(false)}>Cancel</Button>
        <Button variant="primary" disabled={wpBusy} onClick={async () => {
          setWpBusy(true);
          try {
            const r = await api<any>('/api/wordpress/provision', { method: 'POST', body: { ...wpForm, title: wpForm.title.trim() || undefined } as any });
            toast(r.warning ? `WordPress live at ${r.url} — ${r.warning}` : `WordPress live at ${r.url}`, r.warning ? 'err' : 'ok');
            setWpOpen(false); loadWp(); load();
          } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setWpBusy(false); }
        }}>{wpBusy ? 'Provisioning…' : 'Provision'}</Button>
      </>}>
        <div className="space-y-3">
          {([['domain', 'Domain (e.g. blog.example.com)'], ['title', 'Site title (optional)'], ['admin_user', 'Admin username'], ['admin_password', 'Admin password'], ['admin_email', 'Admin email']] as const).map(([k, label]) => (
            <label key={k} className="block"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">{label}</span>
              <input type={k === 'admin_password' ? 'password' : 'text'} value={wpForm[k]} onChange={(e) => setWpForm({ ...wpForm, [k]: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" /></label>
          ))}
          <label className="flex cursor-pointer items-center gap-2 text-[12.5px]"><input type="checkbox" checked={wpForm.with_ssl} onChange={(e) => setWpForm({ ...wpForm, with_ssl: e.target.checked })} /> Issue HTTPS certificate via ACME (HTTP-01) right after provisioning</label>
          <p className="text-[11.5px] text-[#8f8f8f]">Creates a WordPress + MariaDB compose stack on a loopback port, installs via WP-CLI, and publishes the domain in nginx. Database passwords are generated and stored only in the stack .env.</p>
        </div>
      </Modal>
      <Panel bodyClass="p-0">
        {sites.length === 0 ? (
          <EmptyState icon={<Globe className="h-5 w-5" />} title="No sites yet" desc="Create a site to serve a folder or proxy a local port on a domain." />
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Site</th><th className="px-4 py-2">Domains</th><th className="px-4 py-2">Serves</th><th className="px-4 py-2">Status</th><th className="px-4 py-2 text-right">Actions</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {sites.map((s) => (
                <tr key={s.id} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5">
                    <div className="font-medium">{s.name}</div>
                    <div className="font-mono text-[11px] text-[#8f8f8f]">{s.docroot}</div>
                  </td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#4d4d4d]">{(s.domains || []).join(', ')}</td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{s.proxy_to ? `→ ${s.proxy_to}` : 'static'}{s.ssl ? ' · tls' : ''}</td>
                  <td className="px-4 py-2.5"><Badge tone={s.enabled ? 'ok' : 'neutral'}>{s.enabled ? 'enabled' : 'disabled'}</Badge></td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex gap-1.5">
                      <Button size="sm" onClick={() => setOptsSite({
                        id: s.id,
                        name: s.name,
                        redirects: Array.isArray(s.redirects) ? s.redirects.map((r: any) => ({ ...r })) : [],
                        force_https: s.force_https !== false,
                        hsts: !!s.hsts,
                        cors_origin: s.cors_origin || '',
                        gzip: !!s.gzip,
                        spa_fallback: !!s.spa_fallback,
                        basic_auth_user: s.basic_auth_user || '',
                        basic_auth_password: '',
                        has_basic_auth: !!s.basic_auth_user,
                      })}>Options</Button>
                      {!s.proxy_to && (
                        <Button size="sm" title="Upload dist.zip static site" onClick={() => { setZipSiteId(s.id); zipRef.current?.click(); }}>
                          <Upload className="h-3.5 w-3.5" />
                        </Button>
                      )}
                      <Button size="sm" onClick={() => setRulesSite({
                        id: s.id,
                        name: s.name,
                        proxy_rules: Array.isArray(s.proxy_rules) ? s.proxy_rules.map((r: any) => ({ ...r })) : [],
                        websocket: !!s.websocket,
                        max_body_mb: Number(s.max_body_mb) || 0,
                        proxy_timeout_secs: Number(s.proxy_timeout_secs) || 0,
                      })}>Rules</Button>
                      <Button size="sm" onClick={() => openStats(s.name)} title="Analytics & Logs"><BarChart3 className="h-3.5 w-3.5" /></Button>
                      <Button size="sm" onClick={() => act(s.id, s.enabled ? 'disable' : 'enable')}>{s.enabled ? 'Disable' : 'Enable'}</Button>
                      <Button size="sm" onClick={() => viewConfig(s.id)}><FileCode className="h-3.5 w-3.5" /></Button>
                      <Button size="sm" variant="danger" onClick={() => act(s.id, 'delete')}><Trash2 className="h-3.5 w-3.5" /></Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>

      <Modal open={open} title="New Website" onClose={() => setOpen(false)} footer={<><Button onClick={() => setOpen(false)}>Cancel</Button><Button variant="primary" disabled={busy} onClick={create}>{busy ? 'Creating…' : autoSsl ? 'Create & Issue HTTPS' : 'Create Website'}</Button></>}>
        <div className="space-y-3.5">
          <div className="grid grid-cols-2 gap-2">
            <button
              type="button"
              onClick={() => setSiteKind('proxy')}
              className={`rounded-[8px] border p-3 text-left transition-colors ${siteKind === 'proxy' ? 'border-[#171717] bg-[#f7f7f7]' : 'border-[#ebebeb] hover:bg-[#fafafa]'}`}
            >
              <div className="text-[12.5px] font-semibold text-[#171717]">Reverse Proxy</div>
              <div className="text-[11px] text-[#8f8f8f]">Route domain to a local port or Docker app</div>
            </button>
            <button
              type="button"
              onClick={() => setSiteKind('static')}
              className={`rounded-[8px] border p-3 text-left transition-colors ${siteKind === 'static' ? 'border-[#171717] bg-[#f7f7f7]' : 'border-[#ebebeb] hover:bg-[#fafafa]'}`}
            >
              <div className="text-[12.5px] font-semibold text-[#171717]">Static Files</div>
              <div className="text-[11px] text-[#8f8f8f]">Serve HTML/JS/CSS directly from a folder</div>
            </button>
          </div>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Domains (space or comma separated)</span>
            <input value={form.domains} onChange={(e) => setForm({ ...form, domains: e.target.value })} placeholder="example.com www.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Site name (optional)</span>
            <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="defaults to the first domain" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          {siteKind === 'proxy' ? (
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Upstream URL</span>
              <input value={form.proxy_to} onChange={(e) => setForm({ ...form, proxy_to: e.target.value })} placeholder="http://127.0.0.1:3000" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            </label>
          ) : (
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Document root (optional)</span>
              <input value={form.docroot} onChange={(e) => setForm({ ...form, docroot: e.target.value })} placeholder="/var/www/<name>" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            </label>
          )}
          <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
            <label className="flex cursor-pointer items-center justify-between gap-2 text-[12.5px] font-medium text-[#171717]">
              <span className="flex items-center gap-2">
                <input type="checkbox" checked={autoSsl} onChange={(e) => setAutoSsl(e.target.checked)} className="h-4 w-4 accent-[#171717]" />
                Auto-issue free Let&apos;s Encrypt HTTPS
              </span>
              {autoSsl && (
                <select value={autoSslChallenge} onChange={(e) => setAutoSslChallenge(e.target.value as 'http-01' | 'dns-01')} className="rounded border border-[#ebebeb] bg-white px-2 py-0.5 text-[11.5px]">
                  <option value="http-01">HTTP-01</option>
                  <option value="dns-01">DNS-01 (Cloudflare)</option>
                </select>
              )}
            </label>
            {autoSsl && !acmeAccount?.email && (
              <p className="mt-1.5 text-[11px] text-[#92400e]">Save an ACME email first under TLS Certificates → Let&apos;s Encrypt.</p>
            )}
          </div>
          <p className="text-[11.5px] leading-relaxed text-[#8f8f8f]">Vhost is written to {data.nginx_dir || '/etc/nginx/conf.d'} and Nginx is reloaded automatically when installed.</p>
        </div>
      </Modal>

      <Modal
        open={!!cfg}
        title={cfg ? `${cfg.file} (${cfg.dir})` : 'Config'}
        wide
        onClose={() => setCfg(null)}
        footer={
          <>
            <Button onClick={() => setCfg(null)}>Close</Button>
            {cfg?.id && (
              <Button
                variant="primary"
                onClick={async () => {
                  try {
                    const r = await api<{ ok: boolean; message: string }>(`/api/sites/${encodeURIComponent(cfg.id)}/config`, {
                      method: 'PUT',
                      body: { config: cfg.config } as any,
                    });
                    toast(r.message || 'Config saved');
                  } catch (e: unknown) {
                    toast(errMsg(e), 'err');
                  }
                }}
              >
                Save &amp; Test (nginx -t)
              </Button>
            )}
          </>
        }
      >
        {cfg?.id ? (
          <textarea
            rows={18}
            value={cfg.config || ''}
            onChange={(e) => setCfg({ ...cfg, config: e.target.value })}
            spellCheck={false}
            className="w-full rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px] leading-relaxed outline-none focus:border-[#171717]"
          />
        ) : (
          <pre className="max-h-[420px] overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px] leading-relaxed">{cfg?.config || cfg?.error}</pre>
        )}
      </Modal>

      <div className="mt-4">
        <Panel
          title={`TLS Certificates (${certs.length})`}
          bodyClass="p-0"
          actions={
            <div className="flex gap-2">
              {certs.some((c) => c.acme) && (
                <Button size="sm" disabled={!!renewing} onClick={() => renew()}>{renewing === 'due' ? 'Renewing...' : 'Renew due'}</Button>
              )}
              <Button size="sm" onClick={() => { loadAcme(); setAcmeOpen(true); }}>{"Let's Encrypt"}</Button>
              <Button size="sm" variant="primary" onClick={() => setCertOpen(true)}><Plus className="h-3.5 w-3.5" /> Upload</Button>
            </div>
          }
        >
          {certs.length === 0 ? (
            <EmptyState icon={<FileCode className="h-5 w-5" />} title="No certificates stored" desc="Upload a PEM certificate + private key to use it on a site." />
          ) : (
            <table className="w-full text-left text-[13px]">
              <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Name</th><th className="px-4 py-2">Expires</th><th className="px-4 py-2">Fingerprint</th><th className="px-4 py-2 text-right">Actions</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {certs.map((c) => {
                  const daysLeft = Math.floor((Number(c.expiry_epoch || 0) * 1000 - Date.now()) / 86400_000);
                  const expiring = daysLeft <= 14;
                  return (
                    <tr key={c.id} className="hover:bg-[#fafafa]">
                      <td className="px-4 py-2.5">
                        <div className="flex items-center gap-1.5 font-medium">{c.name}{c.acme && <Badge tone="ok">ACME</Badge>}</div>
                        <div className="font-mono text-[11px] text-[#8f8f8f]">{(c.domains && c.domains.length ? c.domains.join(', ') : c.cert_path)}</div>
                      </td>
                      <td className="px-4 py-2.5">
                        <Badge tone={expiring ? 'warn' : 'ok'}>{fmtTime(c.expiry_epoch)}</Badge>
                        <div className="mt-1 text-[11px] text-[#8f8f8f]">{daysLeft < 0 ? `expired ${-daysLeft}d ago` : `${daysLeft}d left`}{c.acme ? ' · auto-renew' : ''}</div>
                      </td>
                      <td className="px-4 py-2.5 font-mono text-[11px] text-[#8f8f8f]">{(c.fingerprint_sha256 || '').slice(0, 16)}…</td>
                      <td className="px-4 py-2.5 text-right">
                        <div className="inline-flex gap-1.5">
                          {c.acme && (
                            <Button size="sm" disabled={!!renewing} onClick={() => renew(c.id)}>{renewing === c.id ? 'Renewing...' : 'Renew'}</Button>
                          )}
                          <Button size="sm" variant="danger" onClick={() => setConfirmState({
                            title: 'Delete certificate',
                            message: `Delete certificate ${c.name}?`,
                            onConfirm: async () => {
                              try { await api(`/api/certs/${encodeURIComponent(c.id)}`, { method: 'DELETE' }); toast('Certificate deleted'); loadCerts(); }
                              catch (e: unknown) { toast(errMsg(e), 'err'); }
                            },
                          })}><Trash2 className="h-3.5 w-3.5" /></Button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </Panel>
      </div>

      <Modal open={certOpen} title="Upload TLS Certificate" onClose={() => setCertOpen(false)} footer={<><Button onClick={() => setCertOpen(false)}>Cancel</Button><Button variant="primary" onClick={async () => {
        try {
          await api('/api/certs', { method: 'POST', body: certForm as any });
          toast('Certificate stored'); setCertOpen(false); setCertForm(EMPTY_CERT); loadCerts();
        } catch (e: unknown) { toast(errMsg(e), 'err'); }
      }}>Upload</Button></>}>
        <div className="space-y-3">
          <input value={certForm.name} onChange={(e) => setCertForm({ ...certForm, name: e.target.value })} placeholder="Certificate name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]" />
          <textarea value={certForm.cert_pem} onChange={(e) => setCertForm({ ...certForm, cert_pem: e.target.value })} rows={5} placeholder="-----BEGIN CERTIFICATE-----" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[11px]" />
          <textarea value={certForm.key_pem} onChange={(e) => setCertForm({ ...certForm, key_pem: e.target.value })} rows={5} placeholder="-----BEGIN PRIVATE KEY-----" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[11px]" />
          <p className="text-[11.5px] text-[#8f8f8f]">The key is stored on this host only (0600) and never returned by the API.</p>
        </div>
      </Modal>

      <Modal open={acmeOpen} title="Issue Certificate - Let's Encrypt" onClose={() => setAcmeOpen(false)} footer={<><Button onClick={() => setAcmeOpen(false)}>Close</Button><Button variant="primary" disabled={acmeBusy} onClick={async () => {
        const domains = acmeForm.domains.split(/[\s,]+/).map((s) => s.trim()).filter(Boolean);
        if (domains.length === 0) { toast('Enter at least one domain', 'err'); return; }
        if (!acmeAccount?.email) { toast('Save an ACME account email first', 'err'); return; }
        setAcmeBusy(true);
        try {
          const r = await api<any>('/api/certs/acme/issue', { method: 'POST', body: {
            domains, challenge: acmeForm.challenge, staging: acmeForm.staging,
            site_id: acmeForm.site_id || undefined,
          } as any });
          toast(r?.applied?.ok ? `Issued and applied to site` : `Issued for ${domains.join(', ')}`);
          setAcmeOpen(false); loadCerts(); load();
        } catch (e: unknown) { toast(errMsg(e), 'err'); }
        finally { setAcmeBusy(false); }
      }}>{acmeBusy ? 'Issuing…' : 'Issue Certificate'}</Button></>}>
        <div className="space-y-3">
          <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
            <div className="mb-2 flex items-center justify-between">
              <span className="text-[12px] font-medium text-[#4d4d4d]">ACME account</span>
              <Badge tone={acmeAccount?.email ? 'ok' : 'warn'}>{acmeAccount?.email ? 'registered' : 'email needed'}</Badge>
            </div>
            <div className="flex gap-2">
              <input value={acmeForm.email || acmeAccount?.email || ''} onChange={(e) => setAcmeForm({ ...acmeForm, email: e.target.value })} placeholder="ops@example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12.5px]" />
              <Button size="sm" disabled={acmeBusy} onClick={async () => {
                const email = (acmeForm.email || acmeAccount?.email || '').trim();
                if (!email) { toast('Email required', 'err'); return; }
                setAcmeBusy(true);
                try { await api('/api/certs/acme/account', { method: 'POST', body: { email, staging: acmeForm.staging } as any }); toast('ACME account saved'); loadAcme(); }
                catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setAcmeBusy(false); }
              }}>Save</Button>
            </div>
            <p className="mt-1.5 text-[11px] text-[#8f8f8f]">Used only for Let's Encrypt expiry notices; stored in the panel config.</p>
          </div>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Domains (first = primary)</span>
            <input value={acmeForm.domains} onChange={(e) => setAcmeForm({ ...acmeForm, domains: e.target.value })} placeholder="example.com www.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Challenge</span>
              <select value={acmeForm.challenge} onChange={(e) => setAcmeForm({ ...acmeForm, challenge: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]">
                <option value="http-01">HTTP-01 (needs port 80)</option>
                <option value="dns-01">DNS-01 (Cloudflare)</option>
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Apply to site (optional)</span>
              <select value={acmeForm.site_id} onChange={(e) => setAcmeForm({ ...acmeForm, site_id: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]">
                <option value="">Store only</option>
                {sites.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
              </select>
            </label>
          </div>
          <label className="flex items-center gap-2 text-[12.5px] text-[#4d4d4d]">
            <input type="checkbox" checked={acmeForm.staging} onChange={(e) => setAcmeForm({ ...acmeForm, staging: e.target.checked })} />
            Use Let's Encrypt staging (safe for testing)
          </label>
          <p className="text-[11.5px] leading-relaxed text-[#8f8f8f]">Uses OpenSSL for keys and the existing Cloudflare API config for DNS-01. The issued cert and key are stored in the encrypted panel cert store (0600).</p>
        </div>
      </Modal>

      <Drawer open={!!statsSite} title={statsSite ? `${statsSite} — Analytics & Logs` : ''} subtitle="Parsed from Nginx combined access & error logs." onClose={() => setStatsSite(null)}>
        <div className="mb-4 flex gap-1.5 border-b border-[#ebebeb] pb-3">
          {([['analytics', 'Analytics'], ['access', 'Access Log'], ['error', 'Error Log']] as const).map(([k, label]) => (
            <Button key={k} size="sm" variant={statsTab === k ? 'primary' : 'secondary'} onClick={() => setStatsTab(k)}>{label}</Button>
          ))}
        </div>
        {statsTab === 'analytics' && (
          siteStats ? (
            <div className="space-y-4">
              <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3"><div className="text-[11px] text-[#8f8f8f]">Requests</div><div className="mt-1 font-mono text-[18px] font-semibold">{siteStats.requests}</div></div>
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3"><div className="text-[11px] text-[#8f8f8f]">Bytes Sent</div><div className="mt-1 font-mono text-[18px] font-semibold">{fmtBytes(siteStats.bytes_sent)}</div></div>
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3"><div className="text-[11px] text-[#8f8f8f]">4xx / 5xx</div><div className="mt-1 font-mono text-[18px] font-semibold text-[#c50000]">{siteStats.status_4xx} / {siteStats.status_5xx}</div></div>
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3"><div className="text-[11px] text-[#8f8f8f]">Bots</div><div className="mt-1 font-mono text-[18px] font-semibold">{siteStats.bot_requests}</div></div>
              </div>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <div className="rounded-[8px] border border-[#ebebeb] p-3">
                  <div className="mb-2 text-[12px] font-semibold">Top Paths</div>
                  {(siteStats.top_paths || []).length === 0 ? <div className="text-[12px] text-[#8f8f8f]">No requests yet.</div> : (siteStats.top_paths || []).map(([p, c]: [string, number]) => (
                    <div key={p} className="flex justify-between py-1 font-mono text-[11.5px]"><span className="truncate pr-2">{p}</span><span className="text-[#8f8f8f]">{c}</span></div>
                  ))}
                </div>
                <div className="rounded-[8px] border border-[#ebebeb] p-3">
                  <div className="mb-2 text-[12px] font-semibold">Top Client IPs</div>
                  {(siteStats.top_ips || []).length === 0 ? <div className="text-[12px] text-[#8f8f8f]">No requests yet.</div> : (siteStats.top_ips || []).map(([ip, c]: [string, number]) => (
                    <div key={ip} className="flex justify-between py-1 font-mono text-[11.5px]"><span>{ip}</span><span className="text-[#8f8f8f]">{c}</span></div>
                  ))}
                </div>
              </div>
            </div>
          ) : <div className="py-8 text-center text-[13px] text-[#8f8f8f]">No log analytics available yet.</div>
        )}
        {statsTab === 'access' && (
          <pre className="max-h-[65vh] overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11px] leading-relaxed">
            {(siteLogs?.access || []).join('\n') || 'Access log is empty.'}
          </pre>
        )}
        {statsTab === 'error' && (
          <pre className="max-h-[65vh] overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11px] leading-relaxed">
            {(siteLogs?.error || []).join('\n') || 'Error log is empty.'}
          </pre>
        )}
      </Drawer>

      <Modal
        open={!!rulesSite}
        title={rulesSite ? `Reverse Proxy Rules · ${rulesSite.name}` : 'Reverse Proxy Rules'}
        onClose={() => setRulesSite(null)}
        wide
        footer={
          <>
            <Button onClick={() => setRulesSite(null)}>Cancel</Button>
            <Button
              variant="primary"
              onClick={async () => {
                if (!rulesSite) return;
                try {
                  await api(`/api/sites/${rulesSite.id}/rules`, {
                    method: 'PUT',
                    body: {
                      proxy_rules: rulesSite.proxy_rules.filter((r) => r.path.trim() && r.upstream.trim()),
                      websocket: rulesSite.websocket,
                      max_body_mb: Number(rulesSite.max_body_mb) || 0,
                      proxy_timeout_secs: Number(rulesSite.proxy_timeout_secs) || 0,
                    } as any,
                  });
                  toast('Proxy rules saved & validated');
                  setRulesSite(null);
                  load();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}
            >
              Save &amp; Test (nginx -t)
            </Button>
          </>
        }
      >
        {rulesSite && (
          <div className="space-y-4">
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <label className="flex items-center gap-2 rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]">
                <input
                  type="checkbox"
                  checked={rulesSite.websocket}
                  onChange={(e) => setRulesSite({ ...rulesSite, websocket: e.target.checked })}
                />
                WebSocket upgrade (root)
              </label>
              <label className="block">
                <span className="mb-1 block text-[11.5px] text-[#666]">Max upload MB (0 = default)</span>
                <input
                  type="number"
                  value={rulesSite.max_body_mb}
                  onChange={(e) => setRulesSite({ ...rulesSite, max_body_mb: Number(e.target.value) || 0 })}
                  className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12.5px]"
                />
              </label>
              <label className="block">
                <span className="mb-1 block text-[11.5px] text-[#666]">Timeout seconds (0 = default)</span>
                <input
                  type="number"
                  value={rulesSite.proxy_timeout_secs}
                  onChange={(e) => setRulesSite({ ...rulesSite, proxy_timeout_secs: Number(e.target.value) || 0 })}
                  className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12.5px]"
                />
              </label>
            </div>
            <div>
              <div className="mb-2 flex items-center justify-between">
                <span className="text-[12px] font-medium text-[#171717]">Path routing rules</span>
                <Button
                  size="sm"
                  onClick={() => setRulesSite({
                    ...rulesSite,
                    proxy_rules: [...rulesSite.proxy_rules, { path: '/api', upstream: 'http://127.0.0.1:8080', websocket: false }],
                  })}
                >
                  <Plus className="h-3 w-3" /> Add Rule
                </Button>
              </div>
              {rulesSite.proxy_rules.length === 0 ? (
                <div className="rounded-[8px] border border-dashed border-[#d4d4d4] p-4 text-center text-[12px] text-[#8f8f8f]">
                  No custom path rules yet. Add e.g. <span className="font-mono">/api</span> → <span className="font-mono">http://127.0.0.1:8080</span>.
                </div>
              ) : (
                <div className="space-y-2">
                  {rulesSite.proxy_rules.map((r, i) => (
                    <div key={i} className="flex flex-wrap items-center gap-2 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-2">
                      <input
                        value={r.path}
                        onChange={(e) => {
                          const next = [...rulesSite.proxy_rules];
                          next[i] = { ...next[i], path: e.target.value };
                          setRulesSite({ ...rulesSite, proxy_rules: next });
                        }}
                        placeholder="/api"
                        className="h-8 w-32 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 font-mono text-[12px]"
                      />
                      <input
                        value={r.upstream}
                        onChange={(e) => {
                          const next = [...rulesSite.proxy_rules];
                          next[i] = { ...next[i], upstream: e.target.value };
                          setRulesSite({ ...rulesSite, proxy_rules: next });
                        }}
                        placeholder="http://127.0.0.1:8080"
                        className="h-8 flex-1 min-w-[200px] rounded-[6px] border border-[#ebebeb] bg-white px-2.5 font-mono text-[12px]"
                      />
                      <label className="flex items-center gap-1 text-[11.5px] text-[#4d4d4d]">
                        <input
                          type="checkbox"
                          checked={r.websocket}
                          onChange={(e) => {
                            const next = [...rulesSite.proxy_rules];
                            next[i] = { ...next[i], websocket: e.target.checked };
                            setRulesSite({ ...rulesSite, proxy_rules: next });
                          }}
                        />
                        WS
                      </label>
                      <Button
                        size="sm"
                        variant="danger"
                        onClick={() => setRulesSite({ ...rulesSite, proxy_rules: rulesSite.proxy_rules.filter((_, j) => j !== i) })}
                      >
                        <Trash2 className="h-3 w-3" />
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}
      </Modal>

      <input
        ref={zipRef}
        type="file"
        accept=".zip"
        className="hidden"
        onChange={async (e) => {
          const f = e.target.files?.[0];
          e.target.value = '';
          if (!f || !zipSiteId) return;
          try {
            const res = await fetch(`/api/sites/${encodeURIComponent(zipSiteId)}/upload-zip?spa=1`, {
              method: 'POST',
              credentials: 'same-origin',
              headers: { 'X-Carbon-Request': '1' },
              body: f,
            });
            const d = await res.json().catch(() => ({}));
            if (!res.ok) throw new Error(d.error || `HTTP ${res.status}`);
            toast(`Deployed ${d.files ?? 0} files from ${f.name} (SPA fallback enabled)`);
            load();
          } catch (err: unknown) { toast(errMsg(err), 'err'); }
        }}
      />

      <Modal
        open={!!optsSite}
        title={optsSite ? `Site Options · ${optsSite.name}` : 'Site Options'}
        onClose={() => setOptsSite(null)}
        wide
        footer={
          <>
            <Button onClick={() => setOptsSite(null)}>Cancel</Button>
            <Button
              variant="primary"
              onClick={async () => {
                if (!optsSite) return;
                try {
                  await api(`/api/sites/${optsSite.id}/options`, {
                    method: 'PUT',
                    body: {
                      redirects: optsSite.redirects.filter((r) => r.from.trim() && r.to.trim()),
                      force_https: optsSite.force_https,
                      hsts: optsSite.hsts,
                      cors_origin: optsSite.cors_origin,
                      gzip: optsSite.gzip,
                      spa_fallback: optsSite.spa_fallback,
                      basic_auth_user: optsSite.basic_auth_user || undefined,
                      basic_auth_password: optsSite.basic_auth_password || undefined,
                    } as any,
                  });
                  toast('Site options saved & validated');
                  setOptsSite(null);
                  load();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}
            >
              Save &amp; Test (nginx -t)
            </Button>
          </>
        }
      >
        {optsSite && (
          <div className="space-y-4 text-[12.5px]">
            <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
              <label className="flex items-center gap-2 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <input type="checkbox" checked={optsSite.force_https} onChange={(e) => setOptsSite({ ...optsSite, force_https: e.target.checked })} />
                Force HTTPS
              </label>
              <label className="flex items-center gap-2 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <input type="checkbox" checked={optsSite.hsts} onChange={(e) => setOptsSite({ ...optsSite, hsts: e.target.checked })} />
                HSTS
              </label>
              <label className="flex items-center gap-2 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <input type="checkbox" checked={optsSite.gzip} onChange={(e) => setOptsSite({ ...optsSite, gzip: e.target.checked })} />
                Gzip
              </label>
              <label className="flex items-center gap-2 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <input type="checkbox" checked={optsSite.spa_fallback} onChange={(e) => setOptsSite({ ...optsSite, spa_fallback: e.target.checked })} />
                SPA fallback
              </label>
            </div>
            <label className="block">
              <span className="mb-1 block text-[11.5px] text-[#666]">CORS Access-Control-Allow-Origin (optional: <span className="font-mono">*</span> or <span className="font-mono">https://app.example.com</span>)</span>
              <input value={optsSite.cors_origin} onChange={(e) => setOptsSite({ ...optsSite, cors_origin: e.target.value })} placeholder="https://example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12px]" />
            </label>
            <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
              <div className="mb-2 flex items-center justify-between">
                <span className="font-medium text-[#171717]">HTTP Basic Auth {optsSite.has_basic_auth ? '(active)' : '(off)'}</span>
                {optsSite.has_basic_auth && (
                  <Button
                    size="sm"
                    variant="danger"
                    onClick={async () => {
                      try {
                        await api(`/api/sites/${optsSite.id}/options`, {
                          method: 'PUT',
                          body: {
                            redirects: optsSite.redirects,
                            force_https: optsSite.force_https,
                            hsts: optsSite.hsts,
                            cors_origin: optsSite.cors_origin,
                            gzip: optsSite.gzip,
                            spa_fallback: optsSite.spa_fallback,
                            clear_basic_auth: true,
                          } as any,
                        });
                        toast('Basic Auth disabled');
                        setOptsSite({ ...optsSite, has_basic_auth: false, basic_auth_user: '', basic_auth_password: '' });
                        load();
                      } catch (e: unknown) { toast(errMsg(e), 'err'); }
                    }}
                  >
                    Disable
                  </Button>
                )}
              </div>
              <div className="grid grid-cols-2 gap-2">
                <input value={optsSite.basic_auth_user} onChange={(e) => setOptsSite({ ...optsSite, basic_auth_user: e.target.value })} placeholder="Username" className="rounded-[6px] border border-[#ebebeb] bg-white px-2.5 py-1.5 font-mono text-[12px]" />
                <input type="password" value={optsSite.basic_auth_password} onChange={(e) => setOptsSite({ ...optsSite, basic_auth_password: e.target.value })} placeholder="New password (hashed SHA-512)" className="rounded-[6px] border border-[#ebebeb] bg-white px-2.5 py-1.5 font-mono text-[12px]" />
              </div>
            </div>
            <div>
              <div className="mb-2 flex items-center justify-between">
                <span className="font-medium text-[#171717]">Redirects (301 / 302)</span>
                <Button size="sm" onClick={() => setOptsSite({ ...optsSite, redirects: [...optsSite.redirects, { from: '/old', to: '/new', code: 301 }] })}>
                  <Plus className="h-3 w-3" /> Add Redirect
                </Button>
              </div>
              {optsSite.redirects.map((rd, i) => (
                <div key={i} className="mb-2 flex items-center gap-2 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-2">
                  <input value={rd.from} onChange={(e) => { const n = [...optsSite.redirects]; n[i] = { ...n[i], from: e.target.value }; setOptsSite({ ...optsSite, redirects: n }); }} placeholder="/old" className="h-8 w-28 rounded-[6px] border border-[#ebebeb] bg-white px-2 font-mono text-[12px]" />
                  <input value={rd.to} onChange={(e) => { const n = [...optsSite.redirects]; n[i] = { ...n[i], to: e.target.value }; setOptsSite({ ...optsSite, redirects: n }); }} placeholder="/new or https://..." className="h-8 flex-1 rounded-[6px] border border-[#ebebeb] bg-white px-2 font-mono text-[12px]" />
                  <select value={rd.code} onChange={(e) => { const n = [...optsSite.redirects]; n[i] = { ...n[i], code: Number(e.target.value) }; setOptsSite({ ...optsSite, redirects: n }); }} className="h-8 rounded-[6px] border border-[#ebebeb] bg-white px-2 font-mono text-[12px]">
                    <option value={301}>301</option>
                    <option value={302}>302</option>
                  </select>
                  <Button size="sm" variant="danger" onClick={() => setOptsSite({ ...optsSite, redirects: optsSite.redirects.filter((_, j) => j !== i) })}><Trash2 className="h-3 w-3" /></Button>
                </div>
              ))}
            </div>
          </div>
        )}
      </Modal>

      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Delete"
        onConfirm={async () => { if (confirmState) await confirmState.onConfirm(); }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}
