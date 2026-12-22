import React, { useEffect, useState } from 'react';
import { FileCode, Globe, Plus, RefreshCw, Trash2 } from 'lucide-react';
import { api, fmtTime } from '../lib/api';
import { Badge, Button, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

const EMPTY_FORM = { name: '', domains: '', docroot: '', proxy_to: '', ssl_cert: '', ssl_key: '' };
const EMPTY_CERT = { name: '', cert_pem: '', key_pem: '' };
const EMPTY_ACME = { domains: '', challenge: 'http-01', site_id: '', staging: false, email: '' };

export function SitesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [data, setData] = useState<any>({ sites: [], nginx_installed: false, nginx_dir: '' });
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState(EMPTY_FORM);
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

  const loadCerts = () => api<any[]>('/api/certs').then((d) => setCerts(Array.isArray(d) ? d : [])).catch(() => {});
  const load = () => api<any>('/api/sites').then((d) => setData(d)).catch(() => {});
  const loadAcme = () => api<any>('/api/certs/acme/account').then(setAcmeAccount).catch(() => {});
  useEffect(() => { load(); loadCerts(); loadAcme(); }, []);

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
    } catch (e: any) { toast(e.message, 'err'); }
    finally { setRenewing(''); }
  };

  const create = async () => {
    setBusy(true);
    try {
      const r = await api<any>('/api/sites', {
        method: 'POST',
        body: {
          name: form.name.trim() || undefined,
          domains: form.domains.split(/[\s,]+/).map((s) => s.trim()).filter(Boolean),
          docroot: form.docroot.trim() || undefined,
          proxy_to: form.proxy_to.trim() || undefined,
          ssl_cert: form.ssl_cert.trim() || undefined,
          ssl_key: form.ssl_key.trim() || undefined,
        } as any,
      });
      toast(r.note || 'Site created');
      setOpen(false);
      setForm(EMPTY_FORM);
      load();
    } catch (e: any) { toast(e.message, 'err'); } finally { setBusy(false); }
  };

  const act = async (id: string, action: string) => {
    if (action === 'delete' && !confirm('Delete this site config? Docroot files are kept.')) return;
    try {
      const r = await api<any>(`/api/sites/${encodeURIComponent(id)}/${action}`, { method: 'POST' });
      toast(r.note || `${action} done`);
      load();
    } catch (e: any) { toast(e.message, 'err'); }
  };

  const viewConfig = async (id: string) => {
    try { setCfg(await api(`/api/sites/${encodeURIComponent(id)}/config`)); }
    catch (e: any) { toast(e.message, 'err'); }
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

      <Modal open={open} title="New Site" onClose={() => setOpen(false)} footer={<><Button onClick={() => setOpen(false)}>Cancel</Button><Button variant="primary" disabled={busy} onClick={create}>{busy ? 'Creating…' : 'Create Site'}</Button></>}>
        <div className="space-y-3">
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Domains (space or comma separated)</span>
            <input value={form.domains} onChange={(e) => setForm({ ...form, domains: e.target.value })} placeholder="example.com www.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Site name (optional)</span>
            <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="defaults to the first domain" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Docroot (optional)</span>
            <input value={form.docroot} onChange={(e) => setForm({ ...form, docroot: e.target.value })} placeholder="/home/arduino/sites/<name>" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Reverse proxy to (optional)</span>
            <input value={form.proxy_to} onChange={(e) => setForm({ ...form, proxy_to: e.target.value })} placeholder="http://127.0.0.1:3000" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">TLS certificate path (optional)</span>
              <input value={form.ssl_cert} onChange={(e) => setForm({ ...form, ssl_cert: e.target.value })} placeholder="/etc/carbon-panel/certs/x.crt" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12px]" />
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">TLS key path (optional)</span>
              <input value={form.ssl_key} onChange={(e) => setForm({ ...form, ssl_key: e.target.value })} placeholder="/etc/carbon-panel/certs/x.key" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12px]" />
            </label>
          </div>
          <p className="text-[11.5px] leading-relaxed text-[#8f8f8f]">Leave proxy empty to serve the docroot as static files. The vhost is written to {data.nginx_dir || '/etc/nginx/conf.d'} and Nginx is reloaded when installed.</p>
        </div>
      </Modal>

      <Modal open={!!cfg} title={cfg ? `${cfg.file} (${cfg.dir})` : 'Config'} onClose={() => setCfg(null)} footer={<Button onClick={() => setCfg(null)}>Close</Button>}>
        <pre className="max-h-[420px] overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px] leading-relaxed">{cfg?.config || cfg?.error}</pre>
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
                          <Button size="sm" variant="danger" onClick={async () => {
                            if (!confirm(`Delete certificate ${c.name}?`)) return;
                            try { await api(`/api/certs/${encodeURIComponent(c.id)}`, { method: 'DELETE' }); toast('Certificate deleted'); loadCerts(); }
                            catch (e: any) { toast(e.message, 'err'); }
                          }}><Trash2 className="h-3.5 w-3.5" /></Button>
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
        } catch (e: any) { toast(e.message, 'err'); }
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
        } catch (e: any) { toast(e.message, 'err'); }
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
                catch (e: any) { toast(e.message, 'err'); } finally { setAcmeBusy(false); }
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
    </div>
  );
}
