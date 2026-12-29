import React, { useEffect, useState } from 'react';
import { ExternalLink, Globe, Plus, RefreshCw, Search, ShieldCheck, Trash2, Zap } from 'lucide-react';
import {api, type PageId, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

interface ProfileInfo {
  exposure_mode: 'direct' | 'tunnel';
  cloudflare_enabled: boolean;
  public_url: string | null;
  public_ip_v4: string | null;
  panel_https_configured: boolean;
  nginx_installed: boolean;
  cloudflared_installed: boolean;
  cloudflared_active: string;
  cf_configured: boolean;
}

export function DomainsPage({
  toast,
  onJump,
  onProfileChange,
}: {
  toast: (m: string, k?: 'ok' | 'err') => void;
  onJump: (p: PageId) => void;
  onProfileChange?: () => void;
}) {
  const [profile, setProfile] = useState<ProfileInfo | null>(null);
  const [sites, setSites] = useState<any[]>([]);
  const [tunnelData, setTunnelData] = useState<any>({ routes: [], configured: false, cloudflared: 'unknown' });
  const [quickTunnels, setQuickTunnels] = useState<any[]>([]);
  const [dnsRecords, setDnsRecords] = useState<any[]>([]);
  const [dnsForm, setDnsForm] = useState({ rtype: 'A', name: '', content: '', proxied: true });
  const loadDns = () => api<any>('/api/tunnels/dns').then((d) => setDnsRecords(Array.isArray(d?.records) ? d.records : [])).catch(() => {});

  // Publish modal
  const [publishOpen, setPublishOpen] = useState(false);
  const [pubName, setPubName] = useState('');
  const [pubHost, setPubHost] = useState('');
  const [pubUpstream, setPubUpstream] = useState('http://127.0.0.1:3000');
  const [pubMode, setPubMode] = useState<'direct' | 'tunnel'>('direct');
  const [pubProtect, setPubProtect] = useState(true);
  const [pubEmail, setPubEmail] = useState('');
  const [busy, setBusy] = useState(false);

  // DNS checker
  const [dnsHost, setDnsHost] = useState('');
  const [dnsResult, setDnsResult] = useState<any>(null);
  const [dnsBusy, setDnsBusy] = useState(false);

  // Panel HTTPS modal
  const [panelOpen, setPanelOpen] = useState(false);
  const [panelDomain, setPanelDomain] = useState('');
  const [panelEmail, setPanelEmail] = useState('');
  const [panelBusy, setPanelBusy] = useState(false);

  // 1-token CF bootstrap modal
  const [cfOpen, setCfOpen] = useState(false);
  const [cfToken, setCfToken] = useState('');
  const [cfDiscovered, setCfDiscovered] = useState<any>(null);
  const [cfZoneIdx, setCfZoneIdx] = useState(0);
  const [cfTunnelName, setCfTunnelName] = useState('carbon-panel');
  const [cfExposePanel, setCfExposePanel] = useState(false);
  const [cfBusy, setCfBusy] = useState(false);

  // Quick Tunnel
  const [quickUrl, setQuickUrl] = useState('http://127.0.0.1:3000');
  const [quickBusy, setQuickBusy] = useState(false);
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);

  const load = async () => {
    try {
      const p = await api<ProfileInfo>('/api/system/profile');
      setProfile(p);
      setPubMode(p.exposure_mode === 'tunnel' && p.cloudflare_enabled ? 'tunnel' : 'direct');
      const [s, t, q] = await Promise.all([
        api<any>('/api/sites').catch(() => ({ sites: [] })),
        p.cloudflare_enabled
          ? api<any>('/api/tunnels/routes').catch(() => ({ routes: [], configured: false, cloudflared: 'unknown' }))
          : Promise.resolve({ routes: [], configured: false, cloudflared: 'disabled' }),
        p.cloudflare_enabled
          ? api<any[]>('/api/tunnels/quick').catch(() => [])
          : Promise.resolve([]),
      ]);
      setSites(s.sites || []);
      setTunnelData(t);
      setQuickTunnels(Array.isArray(q) ? q : []);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  useEffect(() => {
    load();
  }, []);

  const checkDns = async () => {
    if (!dnsHost.trim()) return;
    setDnsBusy(true);
    try {
      setDnsResult(await api<any>(`/api/domains/check?host=${encodeURIComponent(dnsHost.trim())}`));
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setDnsBusy(false);
    }
  };

  const savePanelDomain = async () => {
    if (!panelDomain.trim()) {
      toast('Domain is required', 'err');
      return;
    }
    setPanelBusy(true);
    try {
      const r = await api<any>('/api/system/panel-domain', {
        method: 'POST',
        body: { domain: panelDomain.trim(), email: panelEmail.trim() || undefined } as any,
      });
      toast(r.note || `Panel URL set to ${r.public_url}`);
      setPanelOpen(false);
      onProfileChange?.();
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setPanelBusy(false);
    }
  };

  const discoverCf = async () => {
    if (!cfToken.trim()) {
      toast('Paste your Cloudflare API token first', 'err');
      return;
    }
    setCfBusy(true);
    try {
      const r = await api<any>('/api/tunnels/discover', {
        method: 'POST',
        body: { api_token: cfToken.trim() } as any,
      });
      setCfDiscovered(r);
      setCfZoneIdx(0);
      toast(`Found ${(r.zones || []).length} zone(s)`);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setCfBusy(false);
    }
  };

  const bootstrapCf = async () => {
    const zone = (cfDiscovered?.zones || [])[cfZoneIdx];
    const acct = zone?.account_id || cfDiscovered?.accounts?.[0]?.id;
    if (!zone || !acct) {
      toast('Select a discovered Cloudflare zone first', 'err');
      return;
    }
    setCfBusy(true);
    try {
      const r = await api<any>('/api/tunnels/bootstrap', {
        method: 'POST',
        body: {
          api_token: cfToken.trim(),
          account_id: acct,
          zone_id: zone.id,
          zone_name: zone.name,
          tunnel_name: cfTunnelName.trim() || 'carbon-panel',
          expose_panel: cfExposePanel,
        } as any,
      });
      toast(`Cloudflare Tunnel ready on ${r.zone_name}`);
      setCfOpen(false);
      setCfToken('');
      setCfDiscovered(null);
      onProfileChange?.();
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setCfBusy(false);
    }
  };

  const startQuick = async () => {
    setQuickBusy(true);
    try {
      const r = await api<any>('/api/tunnels/quick', {
        method: 'POST',
        body: { service: quickUrl.trim() } as any,
      });
      toast(`Temporary URL live: ${r.url}`);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setQuickBusy(false);
    }
  };

  const stopQuick = async (id: string) => {
    try {
      await api(`/api/tunnels/quick/${id}`, { method: 'DELETE' });
      toast('Quick tunnel stopped');
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const enableCloudflare = async () => {
    try {
      await api('/api/system/profile', {
        method: 'POST',
        body: { cloudflare_enabled: true } as any,
      });
      toast('Cloudflare Tunnel enabled');
      onProfileChange?.();
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const publish = async () => {
    if (!pubName.trim() || !pubUpstream.trim()) {
      toast('App name and upstream URL are required', 'err');
      return;
    }
    setBusy(true);
    try {
      const r = await api<any>('/api/publish', {
        method: 'POST',
        body: {
          name: pubName.trim(),
          host: pubHost.trim() || undefined,
          upstream_url: pubUpstream.trim(),
          mode: pubMode,
          ...(pubMode === 'tunnel' ? { protect_access: pubProtect, allow_email: pubEmail.trim() || undefined } : {}),
        } as any,
      });
      toast(r.url ? `Published at ${r.url}` : r.note || 'Published');
      setPublishOpen(false);
      setPubName('');
      setPubHost('');
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const deleteRoute = (hostname: string) => {
    setConfirmState({
      title: 'Remove tunnel route',
      message: `Remove Cloudflare Tunnel route for ${hostname}?`,
      onConfirm: async () => {
        try {
          await api(`/api/tunnels/route?hostname=${encodeURIComponent(hostname)}`, { method: 'DELETE' });
          toast(`Removed ${hostname}`);
          await load();
        } catch (e: unknown) {
          toast(errMsg(e), 'err');
        }
      },
    });
  };

  const cfEnabled = !!profile?.cloudflare_enabled;
  const title =
    profile?.exposure_mode === 'tunnel'
      ? 'Tunnels & Access'
      : cfEnabled
        ? 'Domains & Tunnels'
        : 'Domains & HTTPS';
  const subtitle =
    profile?.exposure_mode === 'tunnel'
      ? 'Expose local apps over Cloudflare Tunnel with zero open ports.'
      : cfEnabled
        ? 'Publish public sites via Nginx + Let’s Encrypt, or private tools via Cloudflare Tunnel.'
        : 'Point your domain to this VPS and publish local ports with Nginx + HTTPS.';

  return (
    <div>
      <PageHeader
        title={title}
        subtitle={subtitle}
        actions={
          <div className="flex items-center gap-2">
            {profile?.public_ip_v4 && <Badge tone="neutral">IP {profile.public_ip_v4}</Badge>}
            <Button size="sm" onClick={() => setPanelOpen(true)}>
              <ShieldCheck className="h-3.5 w-3.5" /> Panel HTTPS
            </Button>
            <Button size="sm" onClick={load}>
              <RefreshCw className="h-3.5 w-3.5" />
            </Button>
            <Button size="sm" variant="primary" onClick={() => setPublishOpen(true)}>
              <Plus className="h-3.5 w-3.5" /> Publish App
            </Button>
          </div>
        }
      />

      <Panel title="DNS Readiness Check" subtitle="Verify a domain points to this VPS before issuing Let’s Encrypt SSL." className="mb-4">
        <div className="flex flex-wrap gap-2">
          <input
            value={dnsHost}
            onChange={(e) => setDnsHost(e.target.value)}
            placeholder="app.example.com"
            className="min-w-[220px] flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]"
          />
          <Button size="sm" variant="primary" onClick={checkDns} disabled={dnsBusy}>
            <Search className="h-3.5 w-3.5" /> {dnsBusy ? 'Checking…' : 'Check DNS'}
          </Button>
        </div>
        {dnsResult && (
          <div className="mt-3 flex flex-wrap items-center gap-2 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2 text-[12.5px]">
            <Badge tone={dnsResult.matches ? 'ok' : dnsResult.behind_cloudflare_proxy ? 'warn' : 'err'}>
              {dnsResult.matches ? 'matches VPS' : dnsResult.behind_cloudflare_proxy ? 'CF proxied' : 'mismatch'}
            </Badge>
            <span className="text-[#4d4d4d]">{dnsResult.hint}</span>
          </div>
        )}
      </Panel>

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Panel
          title="Direct VPS (Nginx + HTTPS)"
          subtitle={profile?.panel_https_configured ? `Panel URL: ${profile.public_url}` : 'Best for public websites on a VPS with a public IP.'}
          actions={
            <Badge tone={profile?.nginx_installed ? 'ok' : 'warn'}>
              {profile?.nginx_installed ? 'nginx ready' : 'nginx missing'}
            </Badge>
          }
        >
          {sites.length === 0 ? (
            <EmptyState
              icon={<Globe className="h-5 w-5" />}
              title="No Nginx sites yet"
              desc="Publish a local port with a domain pointing to this VPS, or manage full vhosts & ACME certs on the Websites page."
              action={<Button size="sm" onClick={() => onJump('sites')}>Open Websites</Button>}
            />
          ) : (
            <div className="space-y-2">
              {sites.slice(0, 6).map((s) => (
                <div key={s.id} className="flex items-center justify-between gap-2 rounded-[8px] border border-[#ebebeb] px-3 py-2 text-[12.5px]">
                  <div className="min-w-0">
                    <div className="truncate font-medium text-[#171717]">{(s.domains || []).join(', ') || s.name}</div>
                    <div className="truncate font-mono text-[11px] text-[#8f8f8f]">{s.proxy_to || s.docroot}</div>
                  </div>
                  <Badge tone={s.ssl ? 'ok' : 'neutral'}>{s.ssl ? 'HTTPS' : 'HTTP'}</Badge>
                </div>
              ))}
              <div className="pt-1">
                <Button size="sm" onClick={() => onJump('sites')}>Manage sites & certificates</Button>
              </div>
            </div>
          )}
        </Panel>

        <Panel
          title="Wildcard TLS (*.example.com) Guide"
          subtitle="Issue wildcard Let's Encrypt certificates via Cloudflare DNS-01."
          className="lg:col-span-2"
        >
          <div className="grid grid-cols-1 gap-3 text-[12.5px] text-[#4d4d4d] md:grid-cols-3">
            <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
              <div className="mb-1 font-semibold text-[#171717]">1. Connect Cloudflare API</div>
              <p className="leading-relaxed">Add a scoped <span className="font-mono">Zone.DNS:Edit</span> token and Zone ID in Settings → Cloudflare.</p>
            </div>
            <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
              <div className="mb-1 font-semibold text-[#171717]">2. Request DNS-01 Cert</div>
              <p className="leading-relaxed">In Websites → SSL, pick <span className="font-mono">dns-01</span> and enter <span className="font-mono">*.example.com</span> + apex domain.</p>
            </div>
            <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
              <div className="mb-1 font-semibold text-[#171717]">3. Auto-Renew & Revoke</div>
              <p className="leading-relaxed">Carbon renews certificates automatically every 12h inside the 30-day window and supports RFC 8555 revocation via <span className="font-mono">/api/certs/acme/revoke</span>.</p>
            </div>
          </div>
        </Panel>

        <Panel
          title="Cloudflare DNS Zone Records"
          subtitle="Manage A, AAAA, CNAME, TXT, and MX records directly when Cloudflare API is configured."
          className="lg:col-span-2"
          actions={<Button size="sm" onClick={loadDns}><RefreshCw className="h-3.5 w-3.5" /> Load Records</Button>}
        >
          <div className="mb-3 flex flex-wrap items-center gap-2">
            <select value={dnsForm.rtype} onChange={(e) => setDnsForm({ ...dnsForm, rtype: e.target.value })} className="h-8 rounded-[6px] border border-[#ebebeb] px-2 font-mono text-[12px]">
              <option value="A">A</option>
              <option value="AAAA">AAAA</option>
              <option value="CNAME">CNAME</option>
              <option value="TXT">TXT</option>
              <option value="MX">MX</option>
            </select>
            <input value={dnsForm.name} onChange={(e) => setDnsForm({ ...dnsForm, name: e.target.value })} placeholder="sub.example.com or @" className="h-8 w-48 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
            <input value={dnsForm.content} onChange={(e) => setDnsForm({ ...dnsForm, content: e.target.value })} placeholder="IPv4 / target / TXT value" className="h-8 flex-1 min-w-[180px] rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
            {['A', 'AAAA', 'CNAME'].includes(dnsForm.rtype) && (
              <label className="flex items-center gap-1.5 text-[12px]">
                <input type="checkbox" checked={dnsForm.proxied} onChange={(e) => setDnsForm({ ...dnsForm, proxied: e.target.checked })} />
                Proxied
              </label>
            )}
            <Button
              size="sm"
              variant="primary"
              onClick={async () => {
                try {
                  await api('/api/tunnels/dns', { method: 'POST', body: dnsForm as any });
                  toast(`Added ${dnsForm.rtype} record ${dnsForm.name}`);
                  setDnsForm({ ...dnsForm, name: '', content: '' });
                  loadDns();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}
            >
              <Plus className="h-3.5 w-3.5" /> Add
            </Button>
          </div>
          {dnsRecords.length === 0 ? (
            <div className="py-3 text-[12px] text-[#8f8f8f]">Click Load Records after connecting your Cloudflare API token in Settings.</div>
          ) : (
            <div className="max-h-64 divide-y divide-[#ebebeb] overflow-auto rounded-[8px] border border-[#ebebeb]">
              {dnsRecords.map((r) => (
                <div key={r.id} className="flex items-center justify-between gap-3 px-3 py-2 text-[12px]">
                  <div className="flex min-w-0 items-center gap-2">
                    <Badge tone="blue">{r.type}</Badge>
                    <span className="truncate font-mono font-medium text-[#171717]">{r.name}</span>
                    <span className="truncate font-mono text-[#666]">{r.content}</span>
                  </div>
                  <Button size="sm" variant="danger" onClick={async () => {
                    try { await api(`/api/tunnels/dns/${encodeURIComponent(r.id)}`, { method: 'DELETE' }); toast('Record deleted'); loadDns(); }
                    catch (e: unknown) { toast(errMsg(e), 'err'); }
                  }}><Trash2 className="h-3 w-3" /></Button>
                </div>
              ))}
            </div>
          )}
        </Panel>

        {cfEnabled ? (
          <div className="space-y-4">
            <Panel
              title="Cloudflare Tunnel & Access"
              subtitle="1-token setup installs cloudflared, creates your tunnel, and exposes apps with zero open ports."
              actions={
                <div className="flex items-center gap-2">
                  <Badge tone={tunnelData.cloudflared === 'active' ? 'ok' : tunnelData.configured ? 'warn' : 'neutral'}>
                    {tunnelData.cloudflared === 'active'
                      ? 'tunnel active'
                      : tunnelData.configured
                        ? tunnelData.cloudflared || 'configured'
                        : 'setup needed'}
                  </Badge>
                  <Button size="sm" onClick={() => setCfOpen(true)}>1-Token Setup</Button>
                </div>
              }
            >
              {!tunnelData.configured ? (
                <EmptyState
                  icon={<ShieldCheck className="h-5 w-5" />}
                  title="Connect Cloudflare in one step"
                  desc="Paste a scoped Cloudflare API token to auto-discover your account & domain and install cloudflared automatically."
                  action={<Button size="sm" variant="primary" onClick={() => setCfOpen(true)}>Start 1-Token Setup</Button>}
                />
              ) : (tunnelData.routes || []).length === 0 ? (
                <EmptyState
                  icon={<Globe className="h-5 w-5" />}
                  title="No tunnel routes yet"
                  desc={`Connected to *.${tunnelData.zone_name || 'your-domain'}. Click "Publish App" to create your first route.`}
                />
              ) : (
                <div className="space-y-2">
                  {(tunnelData.routes || []).map((r: any) => (
                    <div key={r.hostname} className="flex items-center justify-between gap-2 rounded-[8px] border border-[#ebebeb] px-3 py-2 text-[12.5px]">
                      <div className="min-w-0">
                        <a
                          href={`https://${r.hostname}`}
                          target="_blank"
                          rel="noreferrer"
                          className="inline-flex items-center gap-1 font-medium text-[#0070f3] hover:underline"
                        >
                          {r.hostname}
                          <ExternalLink className="h-3 w-3" />
                        </a>
                        <div className="truncate font-mono text-[11px] text-[#8f8f8f]">{r.service}</div>
                      </div>
                      <Button size="sm" variant="danger" onClick={() => deleteRoute(r.hostname)}>
                        <Trash2 className="h-3.5 w-3.5" />
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </Panel>

            <Panel
              title="Quick Tunnel (Zero-Account Preview)"
              subtitle="Instant temporary https://*.trycloudflare.com URL — no domain or Cloudflare account required."
            >
              <div className="flex flex-wrap gap-2">
                <input
                  value={quickUrl}
                  onChange={(e) => setQuickUrl(e.target.value)}
                  placeholder="http://127.0.0.1:3000"
                  className="min-w-[180px] flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12.5px]"
                />
                <Button size="sm" variant="primary" onClick={startQuick} disabled={quickBusy}>
                  <Zap className="h-3.5 w-3.5" /> {quickBusy ? 'Starting…' : 'Start Preview'}
                </Button>
              </div>
              {quickTunnels.length > 0 && (
                <div className="mt-3 space-y-2">
                  {quickTunnels.map((qt) => (
                    <div key={qt.id} className="flex items-center justify-between gap-2 rounded-[8px] border border-[#ebebeb] px-3 py-2 text-[12px]">
                      <div className="min-w-0">
                        <a href={qt.url} target="_blank" rel="noreferrer" className="truncate font-mono text-[#0070f3] hover:underline">
                          {qt.url}
                        </a>
                        <div className="text-[#8f8f8f]">{qt.service}</div>
                      </div>
                      <Button size="sm" variant="danger" onClick={() => stopQuick(qt.id)}>Stop</Button>
                    </div>
                  ))}
                </div>
              )}
            </Panel>
          </div>
        ) : (
          <Panel
            title="Behind NAT / Need Zero-Port Tunnels?"
            subtitle="Optional Cloudflare Tunnel integration is turned off to keep this VPS panel clean."
          >
            <p className="mb-3 text-[12.5px] leading-relaxed text-[#666]">
              Running on a home PC with no public IP, or want to hide private admin tools behind Cloudflare Access alongside your public Nginx sites? Enable Cloudflare Tunnel anytime.
            </p>
            <Button size="sm" onClick={enableCloudflare}>Enable Cloudflare Tunnel</Button>
          </Panel>
        )}
      </div>

      {/* Publish modal */}
      <Modal
        open={publishOpen}
        title="Publish a local app"
        onClose={() => setPublishOpen(false)}
        footer={
          <>
            <Button onClick={() => setPublishOpen(false)}>Cancel</Button>
            <Button variant="primary" onClick={publish} disabled={busy}>
              {busy ? 'Publishing…' : 'Publish'}
            </Button>
          </>
        }
      >
        <div className="space-y-3.5">
          {cfEnabled && (
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => setPubMode('direct')}
                className={`rounded-[8px] border px-3 py-2 text-left text-[12.5px] ${
                  pubMode === 'direct' ? 'border-[#171717] bg-[#f7f7f7] font-medium' : 'border-[#ebebeb]'
                }`}
              >
                Direct (Nginx)
                <div className="text-[11px] font-normal text-[#8f8f8f]">Public VPS domain</div>
              </button>
              <button
                type="button"
                onClick={() => setPubMode('tunnel')}
                className={`rounded-[8px] border px-3 py-2 text-left text-[12.5px] ${
                  pubMode === 'tunnel' ? 'border-[#171717] bg-[#f7f7f7] font-medium' : 'border-[#ebebeb]'
                }`}
              >
                Cloudflare Tunnel
                <div className="text-[11px] font-normal text-[#8f8f8f]">No open ports</div>
              </button>
            </div>
          )}
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">App name</span>
            <input value={pubName} onChange={(e) => setPubName(e.target.value)} placeholder="my-api" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">{pubMode === 'tunnel' ? 'Subdomain' : 'Domain'}</span>
            <input value={pubHost} onChange={(e) => setPubHost(e.target.value)} placeholder={pubMode === 'tunnel' ? 'app' : 'app.example.com'} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Local upstream URL</span>
            <input value={pubUpstream} onChange={(e) => setPubUpstream(e.target.value)} placeholder="http://127.0.0.1:3000" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          {pubMode === 'tunnel' && (
            <div className="space-y-2 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
              <label className="flex cursor-pointer items-center gap-2 text-[12.5px]">
                <input type="checkbox" checked={pubProtect} onChange={(e) => setPubProtect(e.target.checked)} />
                <span>Protect with Cloudflare Access (email OTP)</span>
              </label>
              {pubProtect && (
                <input value={pubEmail} onChange={(e) => setPubEmail(e.target.value)} placeholder="Allowed email (optional)" className="w-full rounded-[6px] border border-[#ebebeb] bg-white px-3 py-1.5 text-[12.5px]" />
              )}
            </div>
          )}
        </div>
      </Modal>

      {/* Panel HTTPS modal */}
      <Modal
        open={panelOpen}
        title="Configure Panel Domain & HTTPS"
        onClose={() => setPanelOpen(false)}
        footer={
          <>
            <Button onClick={() => setPanelOpen(false)}>Cancel</Button>
            <Button variant="primary" onClick={savePanelDomain} disabled={panelBusy}>
              {panelBusy ? 'Applying…' : 'Create Nginx Proxy'}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <p className="text-[12.5px] text-[#666]">
            Proxies this panel (`127.0.0.1:18080`) behind Nginx and sets your public MCP URL automatically.
          </p>
          <input value={panelDomain} onChange={(e) => setPanelDomain(e.target.value)} placeholder="panel.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          <input value={panelEmail} onChange={(e) => setPanelEmail(e.target.value)} placeholder="Let's Encrypt email (optional)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]" />
        </div>
      </Modal>

      {/* 1-Token CF Bootstrap modal */}
      <Modal
        open={cfOpen}
        title="1-Token Cloudflare Tunnel Setup"
        onClose={() => setCfOpen(false)}
        footer={
          <>
            <Button onClick={() => setCfOpen(false)}>Cancel</Button>
            {!cfDiscovered ? (
              <Button variant="primary" onClick={discoverCf} disabled={cfBusy}>
                {cfBusy ? 'Discovering…' : 'Discover Account & Zones'}
              </Button>
            ) : (
              <Button variant="primary" onClick={bootstrapCf} disabled={cfBusy}>
                {cfBusy ? 'Installing…' : 'Install & Connect Tunnel'}
              </Button>
            )}
          </>
        }
      >
        <div className="space-y-3">
          <p className="text-[12px] leading-relaxed text-[#666]">
            Paste a Cloudflare API token with <strong>Account: Cloudflare Tunnel: Edit</strong> and <strong>Zone: DNS: Edit</strong>. Carbon auto-discovers your IDs, installs <code>cloudflared</code>, and stores the run token in a <code>0600</code> env file.
          </p>
          <input
            type="password"
            value={cfToken}
            onChange={(e) => setCfToken(e.target.value)}
            placeholder="Cloudflare API Token"
            className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]"
          />
          {cfDiscovered && (
            <>
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Select domain</span>
                <select
                  value={cfZoneIdx}
                  onChange={(e) => setCfZoneIdx(Number(e.target.value))}
                  className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]"
                >
                  {(cfDiscovered.zones || []).map((z: any, i: number) => (
                    <option key={z.id} value={i}>{z.name}</option>
                  ))}
                </select>
              </label>
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Tunnel name</span>
                <input
                  value={cfTunnelName}
                  onChange={(e) => setCfTunnelName(e.target.value)}
                  className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]"
                />
              </label>
              <label className="flex cursor-pointer items-center gap-2 text-[12.5px]">
                <input type="checkbox" checked={cfExposePanel} onChange={(e) => setCfExposePanel(e.target.checked)} />
                <span>Also expose this panel at <code>panel.&lt;domain&gt;</code></span>
              </label>
            </>
          )}
        </div>
      </Modal>
      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Remove"
        onConfirm={async () => { if (confirmState) await confirmState.onConfirm(); }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}
