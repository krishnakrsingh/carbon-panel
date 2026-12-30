import React, { useEffect, useState } from 'react';
import QRCode from 'qrcode';
import { Check, Copy, Download, ExternalLink, Plus, RotateCcw, Server, Trash2 } from 'lucide-react';
import { fmtTime, errMsg } from '../lib/api';
import {
  settingsApi,
  type AccessConfig,
  type CloudflareConfig,
  type DoctorCheck,
  type DoctorReport,
  type ExposureProfile,
  type LogRotationPolicy,
  type NotificationItem,
  type NotificationSettings,
  type RemoteHost,
  type SessionRecord,
  type SshKeyItem,
  type TotpPending,
} from '../features/settings/api';
import { domainsApi, type CfDiscoverResponse } from '../features/domains/api';
import { Badge, Button, ConfirmDialog, PageHeader, Panel } from '../components/UI';
import { BrandLogo } from '../components/AppLogo';

export function SettingsPage({
  toast,
  onProfileChange,
}: {
  toast: (m: string, k?: 'ok' | 'err') => void;
  onProfileChange?: () => void;
}) {
  const [pwOld, setPwOld] = useState('');
  const [pwNew, setPwNew] = useState('');
  const [logRot, setLogRot] = useState<LogRotationPolicy | null>(null);
  const [cf, setCf] = useState<CloudflareConfig>({ account_id: '', zone_id: '', zone_name: '', tunnel_id: '', api_token: '', has_token: false });
  const [cfDiscovered, setCfDiscovered] = useState<CfDiscoverResponse | null>(null);
  const [cfZoneIdx, setCfZoneIdx] = useState(0);
  const [cfBusy, setCfBusy] = useState(false);
  const [profile, setProfile] = useState<ExposureProfile>({ exposure_mode: 'direct', cloudflare_enabled: false, public_url: '' });
  const [totpEnabled, setTotpEnabled] = useState<boolean | null>(null);
  const [totpPending, setTotpPending] = useState<TotpPending | null>(null);
  const [totpQrSvg, setTotpQrSvg] = useState('');
  const [totpCode, setTotpCode] = useState('');
  const [totpPw, setTotpPw] = useState('');
  const [totpOffCode, setTotpOffCode] = useState('');
  const [recoveryCodes, setRecoveryCodes] = useState<string[]>([]);
  const [copiedSecret, setCopiedSecret] = useState(false);
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [hostForm, setHostForm] = useState({ name: '', url: 'https://', token: '' });
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);
  const [doctor, setDoctor] = useState<DoctorReport | null>(null);
  const [doctorBusy, setDoctorBusy] = useState(false);
  const [access, setAccess] = useState<AccessConfig | null>(null);
  const [allowText, setAllowText] = useState('');
  const [bindText, setBindText] = useState('');

  const [sessions, setSessions] = useState<SessionRecord[]>([]);
  const [notifCfg, setNotifCfg] = useState<NotificationSettings>({
    webhook_url: '',
    telegram_chat_id: '',
    has_telegram_token: false,
    discord_webhook_url: '',
    slack_webhook_url: '',
    gotify_url: '',
    has_gotify_token: false,
    ntfy_url: '',
    has_ntfy_token: false,
    events: [],
  });
  const [tgToken, setTgToken] = useState('');
  const [gotifyToken, setGotifyToken] = useState('');
  const [ntfyToken, setNtfyToken] = useState('');
  const [notifList, setNotifList] = useState<NotificationItem[]>([]);
  const [sshKeys, setSshKeys] = useState<SshKeyItem[]>([]);
  const [sshNew, setSshNew] = useState('');
  const [hostInfo, setHostInfo] = useState({ hostname: '', timezone: '' });
  const [hostName, setHostName] = useState('');
  const [hostTz, setHostTz] = useState('');

  const loadNotifs = () => settingsApi.listNotifications().then((d) => setNotifList(Array.isArray(d) ? d : [])).catch(() => {});
  const loadSshKeys = () => settingsApi.listSshKeys().then((d) => setSshKeys(Array.isArray(d) ? d : [])).catch(() => {});
  const loadHosts = () => settingsApi.listHosts().then((d) => setHosts(Array.isArray(d?.hosts) ? d.hosts : [])).catch(() => {});
  const loadSessions = () => settingsApi.listSessions().then((d) => setSessions(Array.isArray(d?.sessions) ? d.sessions : [])).catch(() => {});

  useEffect(() => {
    settingsApi.getAccess().then((d) => { setAccess(d); setAllowText((d.ip_allowlist || []).join('\n')); setBindText(d.bind || ''); }).catch(() => {});
    loadSessions();
    settingsApi.getNotificationSettings().then((d) => setNotifCfg((p) => ({ ...p, ...d }))).catch(() => {});
    loadNotifs();
    loadSshKeys();
    loadHosts();
    settingsApi.getHostInfo().then((d) => { setHostInfo(d); setHostName(d.hostname || ''); setHostTz(d.timezone || ''); }).catch(() => {});
  }, []);

  useEffect(() => {
    if (!totpPending?.otpauth_uri) { setTotpQrSvg(''); return; }
    QRCode.toString(totpPending.otpauth_uri, { type: 'svg', margin: 1, width: 168 })
      .then(setTotpQrSvg)
      .catch(() => setTotpQrSvg(''));
  }, [totpPending]);

  const downloadRecovery = () => {
    const blob = new Blob([`Carbon Panel 2FA Recovery Codes\nGenerated: ${new Date().toISOString()}\n\n${recoveryCodes.join('\n')}\n`], { type: 'text/plain' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = 'carbon-panel-recovery-codes.txt';
    a.click();
    URL.revokeObjectURL(a.href);
  };

  useEffect(() => {
    settingsApi.getProfile().then((d) => setProfile({
      exposure_mode: d.exposure_mode === 'tunnel' ? 'tunnel' : 'direct',
      cloudflare_enabled: !!d.cloudflare_enabled,
      public_url: d.public_url || '',
    })).catch(() => {});
    settingsApi.getCloudflareConfig().then((d) => setCf((p) => ({ ...p, ...d, api_token: '' }))).catch(() => {});
    settingsApi.getLogRotation().then((d) => setLogRot(d.policy || null)).catch(() => {});
    settingsApi.getTotpStatus().then((d) => setTotpEnabled(!!d.enabled)).catch(() => setTotpEnabled(false));
  }, []);

  return (
    <div>
      <PageHeader title="Settings" subtitle="Manage panel credentials, exposure mode, and optional Cloudflare Tunnel." />
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Panel title="Exposure Mode & Cloudflare Tunnel" subtitle="Use Direct VPS HTTPS, Cloudflare Tunnel, or both side by side.">
          <div className="space-y-3">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Default publish mode</span>
              <select
                value={profile.exposure_mode}
                onChange={(e) => setProfile((p) => ({ ...p, exposure_mode: e.target.value as 'direct' | 'tunnel' }))}
                className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]"
              >
                <option value="direct">Public VPS — Nginx + Let's Encrypt (recommended)</option>
                <option value="tunnel">Behind NAT / Home PC — Cloudflare Tunnel</option>
              </select>
            </label>
            <label className="flex cursor-pointer items-start gap-2.5 rounded-[6px] border border-[#ebebeb] px-3 py-2">
              <input
                type="checkbox"
                checked={profile.cloudflare_enabled}
                onChange={(e) => setProfile((p) => ({ ...p, cloudflare_enabled: e.target.checked }))}
                className="mt-0.5"
              />
              <span>
                <span className="block text-[12.5px] font-medium text-[#171717]">Enable Cloudflare Tunnel integration</span>
                <span className="block text-[11.5px] leading-snug text-[#8f8f8f]">Keep enabled to use zero-port tunnels (alone or alongside Nginx). Turn off to hide Cloudflare UI.</span>
              </span>
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Public panel URL (optional, used in MCP snippets)</span>
              <input
                value={profile.public_url}
                onChange={(e) => setProfile((p) => ({ ...p, public_url: e.target.value }))}
                placeholder="https://panel.example.com"
                className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]"
              />
            </label>
            <Button variant="primary" onClick={async () => {
              try {
                await settingsApi.saveProfile(profile);
                onProfileChange?.();
                toast('Exposure profile saved');
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Save Exposure Profile</Button>
          </div>
        </Panel>
        <Panel title="Account Password">
          <div className="space-y-3">
            <input type="password" value={pwOld} onChange={(e) => setPwOld(e.target.value)} placeholder="Current password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            <input type="password" value={pwNew} onChange={(e) => setPwNew(e.target.value)} placeholder="New password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            <Button variant="primary" onClick={async () => {
              try { await settingsApi.updatePassword(pwOld, pwNew); toast('Password updated'); setPwOld(''); setPwNew(''); } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Update Password</Button>
          </div>
        </Panel>
        <Panel
          title="Cloudflare API"
          subtitle="Paste 1 scoped token — Carbon auto-discovers Account, Zone & Tunnel."
          actions={
            <Button size="sm" onClick={async () => {
              try { const r = await settingsApi.testCloudflare(); toast(`Connected: ${r.tunnel_name || 'tunnel'}`); } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Test Connection</Button>
          }
        >
          <div className="space-y-3">
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="password"
                value={cf.api_token}
                onChange={(e) => setCf({ ...cf, api_token: e.target.value })}
                placeholder={cf.has_token ? 'Token saved (paste new token to replace)' : 'Paste 1 Cloudflare API Token'}
                className="min-w-[200px] flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]"
              />
              <Button
                size="sm"
                variant="primary"
                disabled={cfBusy}
                onClick={async () => {
                  if (!cf.api_token.trim()) {
                    toast('Paste a Cloudflare API token first', 'err');
                    return;
                  }
                  setCfBusy(true);
                  try {
                    const res = await domainsApi.discoverCf(cf.api_token.trim());
                    setCfDiscovered(res);
                    setCfZoneIdx(0);
                    const count = res.zones?.length || 0;
                    toast(count ? `Found ${count} zone(s) — pick one below` : 'No zones found for this token', count ? 'ok' : 'err');
                  } catch (e: unknown) {
                    toast(errMsg(e), 'err');
                  } finally {
                    setCfBusy(false);
                  }
                }}
              >
                {cfBusy ? 'Discovering…' : 'Auto-Discover'}
              </Button>
            </div>
            <a
              href={`https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=${encodeURIComponent(JSON.stringify([{ key: 'dns', type: 'edit' }, { key: 'zone', type: 'read' }, { key: 'ssl_and_certificates', type: 'edit' }, { key: 'cache_purge', type: 'purge' }, { key: 'cloudflare_tunnel', type: 'edit' }]))}&name=Carbon+Panel`}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 text-[12px] font-medium text-[#0070f3] hover:underline"
            >
              Create pre-filled Cloudflare token (1 click) <ExternalLink className="h-3 w-3" />
            </a>
            {cfDiscovered?.zones && cfDiscovered.zones.length > 0 && (
              <div className="flex flex-wrap items-center gap-2 rounded-[8px] border border-[#a7f3d0] bg-[#ecfdf5] p-2.5">
                <select
                  value={cfZoneIdx}
                  onChange={(e) => setCfZoneIdx(Number(e.target.value))}
                  className="h-8 flex-1 rounded-[6px] border border-[#ebebeb] bg-white px-2 text-[12.5px]"
                >
                  {cfDiscovered.zones.map((z, idx) => (
                    <option key={z.id} value={idx}>{z.name}</option>
                  ))}
                </select>
                <Button
                  size="sm"
                  variant="primary"
                  disabled={cfBusy}
                  onClick={async () => {
                    const z = cfDiscovered.zones?.[cfZoneIdx];
                    const accId = z?.account_id || cfDiscovered.accounts?.[0]?.id || '';
                    if (!z || !accId) { toast('Missing zone/account info', 'err'); return; }
                    setCfBusy(true);
                    try {
                      await domainsApi.bootstrapCf({
                        api_token: cf.api_token.trim(),
                        account_id: accId,
                        zone_id: z.id,
                        zone_name: z.name,
                        tunnel_name: 'carbon-panel',
                        expose_panel: false,
                      });
                      setCf({ ...cf, account_id: accId, zone_id: z.id, zone_name: z.name, has_token: true });
                      setCfDiscovered(null);
                      toast(`Connected Cloudflare zone ${z.name}`);
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    } finally {
                      setCfBusy(false);
                    }
                  }}
                >
                  Connect Zone
                </Button>
              </div>
            )}
            <details className="rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12px]">
              <summary className="cursor-pointer font-medium text-[#666]">Advanced: manual IDs</summary>
              <div className="mt-2.5 space-y-2">
                <input value={cf.account_id} onChange={(e) => setCf({ ...cf, account_id: e.target.value })} placeholder="Account ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
                <input value={cf.zone_id} onChange={(e) => setCf({ ...cf, zone_id: e.target.value })} placeholder="Zone ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
                <input value={cf.zone_name} onChange={(e) => setCf({ ...cf, zone_name: e.target.value })} placeholder="Zone Name (e.g. example.com)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
                <input value={cf.tunnel_id} onChange={(e) => setCf({ ...cf, tunnel_id: e.target.value })} placeholder="Tunnel ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
                <Button size="sm" onClick={async () => {
                  try { await settingsApi.saveCloudflareConfig(cf); toast('Cloudflare settings saved'); } catch (e: unknown) { toast(errMsg(e), 'err'); }
                }}>Save Manual Config</Button>
              </div>
            </details>
          </div>
        </Panel>
        <Panel title="Docker Log Rotation" actions={<RotateCcw className="h-4 w-4 text-[#8f8f8f]" />}>
          <div className="space-y-3">
            <p className="text-[12.5px] leading-relaxed text-[#666]">
              Applies to containers created by the panel (and the deploy pipeline). Prevents unbounded
              JSON file logs from silently filling the disk. Existing containers keep their logging
              config until recreated.
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <input
                value={logRot?.max_size ?? ''}
                onChange={(e) => setLogRot((p) => ({ ...(p ?? { max_size: '10m', max_file: 3 }), max_size: e.target.value }))}
                placeholder="max-size e.g. 10m"
                className="h-8 w-36 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12.5px]"
              />
              <input
                type="number"
                min={1}
                max={100}
                value={logRot?.max_file ?? 3}
                onChange={(e) => setLogRot((p) => ({ ...(p ?? { max_size: '10m', max_file: 3 }), max_file: Number(e.target.value) }))}
                className="h-8 w-24 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12.5px]"
              />
              <Button variant="primary" onClick={async () => {
                if (!logRot) return;
                try {
                  const r = await settingsApi.saveLogRotation({ max_size: logRot.max_size.trim(), max_file: Number(logRot.max_file) });
                  setLogRot(r.policy); toast('Log rotation policy saved');
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}>Save Log Rotation</Button>
            </div>
          </div>
        </Panel>
        <Panel title="Two-Factor Authentication" actions={
          totpEnabled !== null ? <Badge tone={totpEnabled ? 'ok' : 'warn'}>{totpEnabled ? 'Enabled' : 'Disabled'}</Badge> : undefined
        }>
          <div className="space-y-3">
            <p className="text-[12.5px] leading-relaxed text-[#666]">
              Require a 6-digit authenticator code (or a single-use recovery code) after the password at sign-in.
              Enabling 2FA signs out all other sessions.
            </p>
            {!totpEnabled && (
              <>
                {totpPending ? (
                  <>
                    <div className="flex flex-col gap-3 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 sm:flex-row sm:items-center">
                      {totpQrSvg ? (
                        <div
                          className="h-[140px] w-[140px] shrink-0 overflow-hidden rounded-[8px] border border-[#ebebeb] bg-white p-1.5 [&>svg]:h-full [&>svg]:w-full"
                          dangerouslySetInnerHTML={{ __html: totpQrSvg }}
                        />
                      ) : null}
                      <div className="min-w-0 flex-1 space-y-2">
                        <div className="text-[12px] font-medium text-[#171717]">Scan with your authenticator app</div>
                        <p className="text-[11.5px] text-[#666]">Google Authenticator, 1Password, Bitwarden, or Authy.</p>
                        <div className="flex items-center gap-1.5">
                          <code className="flex-1 truncate rounded-[5px] border border-[#ebebeb] bg-white px-2 py-1 font-mono text-[11.5px] text-[#171717]">
                            {totpPending.secret}
                          </code>
                          <Button size="sm" onClick={() => {
                            navigator.clipboard?.writeText(totpPending.secret).then(() => { setCopiedSecret(true); setTimeout(() => setCopiedSecret(false), 1500); }).catch(() => {});
                          }}>
                            {copiedSecret ? <Check className="h-3 w-3 text-emerald-600" /> : <Copy className="h-3 w-3" />}
                          </Button>
                        </div>
                      </div>
                    </div>
                    <input value={totpCode} onChange={(e) => setTotpCode(e.target.value)} placeholder="Enter the 6-digit code to confirm" inputMode="numeric" autoComplete="one-time-code" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
                    <Button variant="primary" onClick={async () => {
                      try {
                        const r = await settingsApi.enableTotp(totpCode.trim());
                        setTotpEnabled(true); setTotpPending(null); setTotpCode('');
                        setRecoveryCodes(r.recovery_codes || []);
                        toast('2FA enabled — save your recovery codes');
                      } catch (e: unknown) { toast(errMsg(e), 'err'); }
                    }}>Confirm & Enable 2FA</Button>
                  </>
                ) : (
                  <Button variant="primary" onClick={async () => {
                    try { setTotpPending(await settingsApi.setupTotp()); }
                    catch (e: unknown) { toast(errMsg(e), 'err'); }
                  }}>Set Up 2FA</Button>
                )}
              </>
            )}
            {totpEnabled && (
              <div className="space-y-3">
                <input type="password" value={totpPw} onChange={(e) => setTotpPw(e.target.value)} placeholder="Current password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
                <input value={totpOffCode} onChange={(e) => setTotpOffCode(e.target.value)} placeholder="Authenticator or recovery code" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
                <Button onClick={async () => {
                  try {
                    await settingsApi.disableTotp(totpPw, totpOffCode.trim());
                    setTotpEnabled(false); setTotpPw(''); setTotpOffCode(''); setRecoveryCodes([]);
                    toast('2FA disabled');
                  } catch (e: unknown) { toast(errMsg(e), 'err'); }
                }}>Disable 2FA</Button>
              </div>
            )}
            {recoveryCodes.length > 0 && (
              <div className="rounded-[8px] border border-[#f5d9a8] bg-[#fffbeb] p-3">
                <div className="flex items-center justify-between gap-2">
                  <div className="text-[12px] font-medium text-[#92580a]">Save these recovery codes now — shown only once.</div>
                  <div className="flex items-center gap-1.5">
                    <Button size="sm" onClick={() => { navigator.clipboard?.writeText(recoveryCodes.join('\n')); toast('Recovery codes copied'); }}><Copy className="h-3 w-3" /> Copy</Button>
                    <Button size="sm" onClick={downloadRecovery}><Download className="h-3 w-3" /> .txt</Button>
                  </div>
                </div>
                <pre className="mt-2 font-mono text-[12.5px] leading-relaxed text-[#171717]">{recoveryCodes.join('\n')}</pre>
              </div>
            )}
          </div>
        </Panel>
        <Panel title="Panel Access" actions={access?.peer_ip ? <Badge tone="neutral">You: {access.peer_ip}</Badge> : undefined}>
          <div className="space-y-3">
            <p className="text-[12.5px] leading-relaxed text-[#666]">
              Bind address and an optional IP allowlist (one IP or CIDR per line, e.g. <span className="font-mono">192.168.1.0/24</span>).
              Empty allowlist = allow all. Loopback is always allowed (tunnel/local tools). Changing the bind needs a panel restart.
            </p>
            <input value={bindText} onChange={(e) => setBindText(e.target.value)} placeholder="Bind e.g. 0.0.0.0:18080 or 127.0.0.1:18080" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <textarea value={allowText} onChange={(e) => setAllowText(e.target.value)} rows={4} placeholder={"Allowlist (optional)\n192.168.1.0/24\n203.0.113.10"} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button variant="primary" onClick={async () => {
              try {
                const r = await settingsApi.saveAccess(allowText.split('\n').map((s) => s.trim()).filter(Boolean), bindText.trim());
                toast(r.restart_required ? 'Access saved — restart the panel to apply the new bind' : 'Panel access updated');
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Save Access Rules</Button>
          </div>
        </Panel>
        <Panel title="Active Sessions" subtitle="Signed-in browser sessions tracked by IP & User-Agent." actions={<Button size="sm" onClick={loadSessions}>Refresh</Button>}>
          {sessions.length === 0 ? (
            <div className="text-[12.5px] text-[#8f8f8f]">No active sessions tracked since last panel start.</div>
          ) : (
            <div className="divide-y divide-[#ebebeb]">
              {sessions.map((s) => (
                <div key={s.id} className="flex items-center justify-between gap-3 py-2 text-[12.5px]">
                  <div className="min-w-0">
                    <div className="font-mono font-medium text-[#171717]">{s.username} · {s.ip}</div>
                    <div className="truncate text-[11px] text-[#8f8f8f]">{s.user_agent} · Created {fmtTime(s.created_epoch)}</div>
                  </div>
                  <Button size="sm" variant="danger" onClick={async () => {
                    try { await settingsApi.revokeSession(s.id); toast('Session revoked'); loadSessions(); }
                    catch (e: unknown) { toast(errMsg(e), 'err'); }
                  }}>Revoke</Button>
                </div>
              ))}
            </div>
          )}
        </Panel>
        <Panel title="Notifications" actions={<>
          <Button size="sm" onClick={async () => {
            try { const r = await settingsApi.checkNotifications(); toast(`Alert check done (${r.created || 0} new)`); loadNotifs(); }
            catch (e: unknown) { toast(errMsg(e), 'err'); }
          }}>Check Now</Button>{' '}
          <Button size="sm" onClick={async () => {
            try { const r = await settingsApi.testNotifications(); toast(r.sent_via?.length ? `Test sent via ${r.sent_via.join(', ')}` : 'No channels configured or delivery failed'); }
            catch (e: unknown) { toast(errMsg(e), 'err'); }
          }}>Send Test</Button>
        </>}>
          <div className="space-y-3">
            <div>
              <div className="mb-1.5 flex flex-wrap items-center gap-1.5 text-[11px] text-[#8f8f8f]">
                <span>Presets:</span>
                {[
                  ['Discord', 'https://discord.com/api/webhooks/ID/TOKEN'],
                  ['Slack', 'https://hooks.slack.com/services/T/B/X'],
                  ['ntfy', 'https://ntfy.sh/your-topic'],
                  ['Gotify', 'https://gotify.example.com/message?token=TOKEN'],
                ].map(([label, url]) => (
                  <button
                    key={label}
                    type="button"
                    onClick={() => setNotifCfg((p) => ({ ...p, webhook_url: url }))}
                    className="rounded border border-[#ebebeb] bg-[#fafafa] px-1.5 py-0.5 font-medium text-[#4d4d4d] hover:bg-[#f2f2f2]"
                  >
                    {label}
                  </button>
                ))}
              </div>
              <input value={notifCfg.webhook_url} onChange={(e) => setNotifCfg({ ...notifCfg, webhook_url: e.target.value })} placeholder="Generic webhook URL (https://…)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            </div>
            <div className="flex items-center gap-2">
              <BrandLogo name="discord" size="xs" />
              <input value={notifCfg.discord_webhook_url} onChange={(e) => setNotifCfg({ ...notifCfg, discord_webhook_url: e.target.value })} placeholder="Discord webhook URL (https://discord.com/api/webhooks/…)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
            </div>
            <div className="flex items-center gap-2">
              <BrandLogo name="slack" size="xs" />
              <input value={notifCfg.slack_webhook_url} onChange={(e) => setNotifCfg({ ...notifCfg, slack_webhook_url: e.target.value })} placeholder="Slack webhook URL (https://hooks.slack.com/services/…)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div className="flex items-center gap-2">
                <BrandLogo name="gotify" size="xs" />
                <input value={notifCfg.gotify_url} onChange={(e) => setNotifCfg({ ...notifCfg, gotify_url: e.target.value })} placeholder="Gotify server URL" className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12px]" />
              </div>
              <input type="password" value={gotifyToken} onChange={(e) => setGotifyToken(e.target.value)} placeholder={notifCfg.has_gotify_token ? 'Gotify token saved (paste to replace)' : 'Gotify app token'} className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12px]" />
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div className="flex items-center gap-2">
                <BrandLogo name="ntfy" size="xs" />
                <input value={notifCfg.ntfy_url} onChange={(e) => setNotifCfg({ ...notifCfg, ntfy_url: e.target.value })} placeholder="ntfy topic URL (https://ntfy.sh/topic)" className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12px]" />
              </div>
              <input type="password" value={ntfyToken} onChange={(e) => setNtfyToken(e.target.value)} placeholder={notifCfg.has_ntfy_token ? 'ntfy token saved (paste to replace)' : 'ntfy bearer token (optional)'} className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12px]" />
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div className="flex items-center gap-2">
                <BrandLogo name="telegram" size="xs" />
                <input type="password" value={tgToken} onChange={(e) => setTgToken(e.target.value)} placeholder={notifCfg.has_telegram_token ? 'Telegram token saved (paste to replace)' : 'Telegram bot token'} className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12px]" />
              </div>
              <input value={notifCfg.telegram_chat_id} onChange={(e) => setNotifCfg({ ...notifCfg, telegram_chat_id: e.target.value })} placeholder="Telegram chat ID" className="w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12px]" />
            </div>
            <div className="flex flex-wrap items-center gap-1.5 text-[11.5px]">
              <span className="text-[#8f8f8f]">Events (empty = all):</span>
              {['memory', 'disk', 'backups', 'exposure'].map((ev) => {
                const active = (notifCfg.events || []).includes(ev);
                return (
                  <button
                    key={ev}
                    type="button"
                    onClick={() => setNotifCfg((p) => ({
                      ...p,
                      events: active ? p.events.filter((x) => x !== ev) : [...p.events, ev],
                    }))}
                    className={`rounded-full border px-2 py-0.5 font-mono text-[11px] ${active ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-white text-[#666]'}`}
                  >
                    {ev}
                  </button>
                );
              })}
            </div>
            <Button variant="primary" onClick={async () => {
              try {
                await settingsApi.saveNotificationSettings({
                  webhook_url: notifCfg.webhook_url,
                  discord_webhook_url: notifCfg.discord_webhook_url,
                  slack_webhook_url: notifCfg.slack_webhook_url,
                  gotify_url: notifCfg.gotify_url,
                  gotify_token: gotifyToken,
                  ntfy_url: notifCfg.ntfy_url,
                  ntfy_token: ntfyToken,
                  telegram_chat_id: notifCfg.telegram_chat_id,
                  telegram_bot_token: tgToken,
                  events: notifCfg.events,
                });
                setTgToken(''); setGotifyToken(''); setNtfyToken('');
                setNotifCfg({
                  ...notifCfg,
                  has_telegram_token: notifCfg.has_telegram_token || !!tgToken,
                  has_gotify_token: notifCfg.has_gotify_token || !!gotifyToken,
                  has_ntfy_token: notifCfg.has_ntfy_token || !!ntfyToken,
                });
                toast('Notification channels saved');
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Save Channels</Button>
            {notifList.length > 0 && (
              <div className="space-y-1.5 pt-1">
                {notifList.slice(0, 8).map((n) => (
                  <div key={n.id} className="flex items-start justify-between gap-3 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                    <div className="min-w-0">
                      <div className="text-[12.5px] font-medium text-[#171717]">{n.title} {!n.read && <Badge tone="warn">new</Badge>}</div>
                      <div className="text-[12px] text-[#666]">{n.detail}</div>
                    </div>
                    {!n.read && <Button size="sm" onClick={async () => { try { await settingsApi.markNotificationRead(n.id); loadNotifs(); } catch (e: unknown) { toast(errMsg(e), 'err'); } }}>Mark read</Button>}
                  </div>
                ))}
              </div>
            )}
          </div>
        </Panel>
        <Panel title="SSH Authorized Keys">
          <div className="space-y-3">
            <p className="text-[12.5px] text-[#666]">Keys for the current OS user ({'~/.ssh/authorized_keys'}). Removing a key takes effect on next login.</p>
            {sshKeys.length === 0 && <p className="text-[12.5px] text-[#8f8f8f]">No keys yet. Paste a public key below (from <span className="font-mono">cat ~/.ssh/id_ed25519.pub</span> on your machine).</p>}
            {sshKeys.map((k) => (
              <div key={k.fingerprint} className="flex items-center justify-between gap-3 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <div className="min-w-0">
                  <div className="font-mono text-[12px] text-[#171717]">{k.key_type} {k.comment}</div>
                  <div className="truncate font-mono text-[11px] text-[#8f8f8f]">{k.fingerprint}</div>
                </div>
                <Button size="sm" variant="danger" onClick={() => {
                  setConfirmState({
                    title: 'Remove SSH key',
                    message: `Remove key ${k.comment || k.fingerprint}? Existing sessions stay active until logout.`,
                    onConfirm: async () => {
                      try { const r = await settingsApi.removeSshKey(k.key); setSshKeys(r.keys || []); toast('Key removed'); }
                      catch (e: unknown) { toast(errMsg(e), 'err'); }
                    },
                  });
                }}>Remove</Button>
              </div>
            ))}
            <textarea value={sshNew} onChange={(e) => setSshNew(e.target.value)} rows={2} placeholder="ssh-ed25519 AAAA… comment" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12px]" />
            <Button variant="primary" onClick={async () => {
              try { const r = await settingsApi.addSshKey(sshNew.trim()); setSshKeys(r.keys || []); setSshNew(''); toast('SSH key added'); }
              catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Add Key</Button>
          </div>
        </Panel>
        <Panel title="Host">
          <div className="space-y-3">
            <div className="grid grid-cols-2 gap-3">
              <div><div className="text-[11px] font-medium text-[#8f8f8f]">Hostname</div><div className="font-mono text-[13px] text-[#171717]">{hostInfo.hostname || '—'}</div></div>
              <div><div className="text-[11px] font-medium text-[#8f8f8f]">Timezone</div><div className="font-mono text-[13px] text-[#171717]">{hostInfo.timezone || '—'}</div></div>
            </div>
            <input value={hostName} onChange={(e) => setHostName(e.target.value)} placeholder="New hostname" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button size="sm" onClick={async () => {
              try { await settingsApi.setHostname(hostName.trim()); setHostInfo({ ...hostInfo, hostname: hostName.trim() }); toast('Hostname updated'); }
              catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Set Hostname</Button>
            <input value={hostTz} onChange={(e) => setHostTz(e.target.value)} placeholder="Timezone e.g. Asia/Kolkata" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button size="sm" onClick={async () => {
              try { await settingsApi.setTimezone(hostTz.trim()); setHostInfo({ ...hostInfo, timezone: hostTz.trim() }); toast('Timezone updated'); }
              catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Set Timezone</Button>
          </div>
        </Panel>
        <Panel title="System Doctor" actions={
          <div className="flex items-center gap-2">
            <Button size="sm" variant="secondary" onClick={async () => {
              try {
                const res = await fetch('/api/system/diagnostics', { credentials: 'include' });
                if (!res.ok) throw new Error(`HTTP ${res.status}`);
                const blob = await res.blob();
                const url = URL.createObjectURL(blob);
                const a = document.createElement('a');
                a.href = url;
                a.download = `carbon-diagnostics-${Math.floor(Date.now() / 1000)}.json`;
                a.click();
                URL.revokeObjectURL(url);
                toast('Diagnostics bundle downloaded');
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Export Bundle</Button>
            <Button size="sm" disabled={doctorBusy} onClick={async () => {
              setDoctorBusy(true);
              try { setDoctor(await settingsApi.runDoctor()); }
              catch (e: unknown) { toast(errMsg(e), 'err'); }
              finally { setDoctorBusy(false); }
            }}>{doctorBusy ? 'Checking…' : 'Run Checks'}</Button>
          </div>
        }>
          <div className="space-y-2">
            {!doctor && <p className="text-[12.5px] text-[#666]">Read-only health checks: disk, memory, load, Docker, failed services, firewall, backup recency, panel exposure, config permissions.</p>}
            {doctor?.checks?.map((c: DoctorCheck) => (
              <div key={c.id} className="flex items-start justify-between gap-3 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <div className="min-w-0">
                  <div className="text-[12.5px] font-medium text-[#171717]">{c.label}</div>
                  <div className="text-[12px] text-[#666]">{c.detail}</div>
                  {c.hint && <div className="mt-0.5 text-[11.5px] text-[#8f8f8f]">{c.hint}</div>}
                </div>
                <Badge tone={c.status === 'ok' ? 'ok' : c.status === 'warn' ? 'warn' : c.status === 'err' ? 'err' : 'neutral'}>{c.status}</Badge>
              </div>
            ))}
            {doctor && (
              <p className="pt-1 font-mono text-[11px] text-[#8f8f8f]">
                {doctor.summary?.ok ?? 0} ok · {doctor.summary?.warn ?? 0} warn · {doctor.summary?.err ?? 0} err · {doctor.summary?.info ?? 0} info
              </p>
            )}
          </div>
        </Panel>
        <Panel title="Remote Hosts (Multi-Server Switcher)" subtitle="Bookmark your other Carbon Panel servers for quick switching from the sidebar.">
          <div className="space-y-3">
            {hosts.length === 0 ? (
              <p className="text-[12.5px] text-[#8f8f8f]">No remote hosts added yet.</p>
            ) : (
              <div className="divide-y divide-[#ebebeb] rounded-[8px] border border-[#ebebeb]">
                {hosts.map((h) => (
                  <div key={h.id} className="flex items-center justify-between gap-2 px-3 py-2 text-[12.5px]">
                    <div className="flex min-w-0 items-center gap-2.5">
                      <Server className="h-3.5 w-3.5 shrink-0 text-[#8f8f8f]" />
                      <div className="min-w-0">
                        <div className="truncate font-medium text-[#171717]">{h.name}</div>
                        <div className="truncate font-mono text-[11px] text-[#8f8f8f]">{h.url}</div>
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <a href={h.url} target="_blank" rel="noreferrer" className="inline-flex h-7 items-center gap-1 rounded-[6px] border border-[#ebebeb] bg-white px-2 text-xs text-[#171717] hover:bg-[#f2f2f2]">
                        <ExternalLink className="h-3 w-3" /> Open
                      </a>
                      <Button size="sm" variant="danger" onClick={() => setConfirmState({
                        title: 'Remove remote host',
                        message: `Remove ${h.name} (${h.url}) from the host switcher?`,
                        onConfirm: async () => {
                          try { await settingsApi.removeHost(h.id); toast('Host removed'); loadHosts(); }
                          catch (e: unknown) { toast(errMsg(e), 'err'); }
                        },
                      })}><Trash2 className="h-3 w-3" /></Button>
                    </div>
                  </div>
                ))}
              </div>
            )}
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              <input value={hostForm.name} onChange={(e) => setHostForm({ ...hostForm, name: e.target.value })} placeholder="Label (e.g. prod-eu)" className="rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12.5px]" />
              <input value={hostForm.url} onChange={(e) => setHostForm({ ...hostForm, url: e.target.value })} placeholder="https://eu.example.com" className="rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
              <Button variant="primary" size="sm" className="h-8" onClick={async () => {
                try {
                  await settingsApi.addHost(hostForm);
                  setHostForm({ name: '', url: 'https://', token: '' });
                  toast('Host added');
                  loadHosts();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}><Plus className="h-3.5 w-3.5" /> Add Host</Button>
            </div>
          </div>
        </Panel>
      </div>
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
