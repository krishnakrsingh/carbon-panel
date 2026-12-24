import React, { useEffect, useState } from 'react';
import { api, fmtTime } from '../lib/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

export function SettingsPage({
  toast,
  onProfileChange,
}: {
  toast: (m: string, k?: 'ok' | 'err') => void;
  onProfileChange?: () => void;
}) {
  const [pwOld, setPwOld] = useState('');
  const [pwNew, setPwNew] = useState('');
  const [cf, setCf] = useState({ account_id: '', zone_id: '', zone_name: '', tunnel_id: '', api_token: '', has_token: false });
  const [profile, setProfile] = useState({ exposure_mode: 'direct' as 'direct' | 'tunnel', cloudflare_enabled: false, public_url: '' });
  const [totpEnabled, setTotpEnabled] = useState<boolean | null>(null);
  const [totpPending, setTotpPending] = useState<any>(null);
  const [totpCode, setTotpCode] = useState('');
  const [totpPw, setTotpPw] = useState('');
  const [totpOffCode, setTotpOffCode] = useState('');
  const [recoveryCodes, setRecoveryCodes] = useState<string[]>([]);
  const [doctor, setDoctor] = useState<any>(null);
  const [doctorBusy, setDoctorBusy] = useState(false);
  const [access, setAccess] = useState<any>(null);
  const [allowText, setAllowText] = useState('');
  const [bindText, setBindText] = useState('');
  const [notifCfg, setNotifCfg] = useState({ webhook_url: '', telegram_chat_id: '', has_telegram_token: false });
  const [tgToken, setTgToken] = useState('');
  const [notifList, setNotifList] = useState<any[]>([]);
  const [sshKeys, setSshKeys] = useState<any[]>([]);
  const [sshNew, setSshNew] = useState('');
  const [hostInfo, setHostInfo] = useState({ hostname: '', timezone: '' });
  const [hostName, setHostName] = useState('');
  const [hostTz, setHostTz] = useState('');

  const loadNotifs = () => api<any[]>('/api/notifications').then((d) => setNotifList(Array.isArray(d) ? d : [])).catch(() => {});
  const loadSshKeys = () => api<any[]>('/api/ssh-keys').then((d) => setSshKeys(Array.isArray(d) ? d : [])).catch(() => {});

  useEffect(() => {
    api<any>('/api/auth/access').then((d) => { setAccess(d); setAllowText((d.ip_allowlist || []).join('\n')); setBindText(d.bind || ''); }).catch(() => {});
    api<any>('/api/notifications/settings').then((d) => setNotifCfg((p) => ({ ...p, ...d }))).catch(() => {});
    loadNotifs();
    loadSshKeys();
    api<any>('/api/system/host').then((d) => { setHostInfo(d); setHostName(d.hostname || ''); setHostTz(d.timezone || ''); }).catch(() => {});
  }, []);

  useEffect(() => {
    api<any>('/api/system/profile').then((d) => setProfile({
      exposure_mode: d.exposure_mode === 'tunnel' ? 'tunnel' : 'direct',
      cloudflare_enabled: !!d.cloudflare_enabled,
      public_url: d.public_url || '',
    })).catch(() => {});
    api('/api/tunnels/config').then((d) => setCf((p) => ({ ...p, ...d, api_token: '' }))).catch(() => {});
    api<any>('/api/auth/totp').then((d) => setTotpEnabled(!!d.enabled)).catch(() => setTotpEnabled(false));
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
                await api('/api/system/profile', { method: 'POST', body: profile as any });
                onProfileChange?.();
                toast('Exposure profile saved');
              } catch (e: any) { toast(e.message, 'err'); }
            }}>Save Exposure Profile</Button>
          </div>
        </Panel>
        <Panel title="Account Password">
          <div className="space-y-3">
            <input type="password" value={pwOld} onChange={(e) => setPwOld(e.target.value)} placeholder="Current password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            <input type="password" value={pwNew} onChange={(e) => setPwNew(e.target.value)} placeholder="New password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            <Button variant="primary" onClick={async () => {
              try { await api('/api/auth/password', { method: 'POST', body: { current_password: pwOld, new_password: pwNew } as any }); toast('Password updated'); setPwOld(''); setPwNew(''); } catch (e: any) { toast(e.message, 'err'); }
            }}>Update Password</Button>
          </div>
        </Panel>
        <Panel title="Cloudflare API" actions={<Button size="sm" onClick={async () => {
          try { const r = await api('/api/tunnels/test', { method: 'POST' }); toast(`Connected: ${r.tunnel_name || 'tunnel'}`); } catch (e: any) { toast(e.message, 'err'); }
        }}>Test Connection</Button>}>
          <div className="space-y-3">
            <input value={cf.account_id} onChange={(e) => setCf({ ...cf, account_id: e.target.value })} placeholder="Account ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={cf.zone_id} onChange={(e) => setCf({ ...cf, zone_id: e.target.value })} placeholder="Zone ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={cf.zone_name} onChange={(e) => setCf({ ...cf, zone_name: e.target.value })} placeholder="Zone Name (e.g. example.com)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={cf.tunnel_id} onChange={(e) => setCf({ ...cf, tunnel_id: e.target.value })} placeholder="Tunnel ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input type="password" value={cf.api_token} onChange={(e) => setCf({ ...cf, api_token: e.target.value })} placeholder={cf.has_token ? 'Token saved (paste to replace)' : 'Scoped API Token'} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button variant="primary" onClick={async () => {
              try { await api('/api/tunnels/config', { method: 'POST', body: cf as any }); toast('Cloudflare settings saved'); } catch (e: any) { toast(e.message, 'err'); }
            }}>Save Cloudflare Config</Button>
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
                    <div className="rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2">
                      <div className="text-[11px] font-medium text-[#666]">Add this secret to your authenticator app</div>
                      <div className="mt-1 break-all font-mono text-[13px] text-[#171717]">{totpPending.secret}</div>
                      <div className="mt-2 break-all font-mono text-[10.5px] text-[#8f8f8f]">{totpPending.otpauth_uri}</div>
                    </div>
                    <input value={totpCode} onChange={(e) => setTotpCode(e.target.value)} placeholder="Enter the 6-digit code to confirm" inputMode="numeric" autoComplete="one-time-code" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
                    <Button variant="primary" onClick={async () => {
                      try {
                        const r = await api<any>('/api/auth/totp/enable', { method: 'POST', body: { code: totpCode.trim() } as any });
                        setTotpEnabled(true); setTotpPending(null); setTotpCode('');
                        setRecoveryCodes(r.recovery_codes || []);
                        toast('2FA enabled — save your recovery codes');
                      } catch (e: any) { toast(e.message, 'err'); }
                    }}>Confirm & Enable 2FA</Button>
                  </>
                ) : (
                  <Button variant="primary" onClick={async () => {
                    try { setTotpPending(await api('/api/auth/totp/setup', { method: 'POST' })); }
                    catch (e: any) { toast(e.message, 'err'); }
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
                    await api('/api/auth/totp/disable', { method: 'POST', body: { password: totpPw, code: totpOffCode.trim() } as any });
                    setTotpEnabled(false); setTotpPw(''); setTotpOffCode(''); setRecoveryCodes([]);
                    toast('2FA disabled');
                  } catch (e: any) { toast(e.message, 'err'); }
                }}>Disable 2FA</Button>
              </div>
            )}
            {recoveryCodes.length > 0 && (
              <div className="rounded-[6px] border border-[#f5d9a8] bg-[#fffbeb] px-3 py-2">
                <div className="text-[12px] font-medium text-[#92580a]">Save these recovery codes now — shown only once. Each works once.</div>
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
                const r = await api<any>('/api/auth/access', { method: 'POST', body: { ip_allowlist: allowText.split('\n').map((s) => s.trim()).filter(Boolean), bind: bindText.trim() } as any });
                toast(r.restart_required ? 'Access saved — restart the panel to apply the new bind' : 'Panel access updated');
              } catch (e: any) { toast(e.message, 'err'); }
            }}>Save Access Rules</Button>
          </div>
        </Panel>
        <Panel title="Notifications" actions={<>
          <Button size="sm" onClick={async () => {
            try { const r = await api<any>('/api/notifications/check', { method: 'POST' }); toast(`Alert check done (${r.created || 0} new)`); loadNotifs(); }
            catch (e: any) { toast(e.message, 'err'); }
          }}>Check Now</Button>{' '}
          <Button size="sm" onClick={async () => {
            try { const r = await api<any>('/api/notifications/test', { method: 'POST' }); toast(r.sent_via?.length ? `Test sent via ${r.sent_via.join(', ')}` : 'No channels configured or delivery failed'); }
            catch (e: any) { toast(e.message, 'err'); }
          }}>Send Test</Button>
        </>}>
          <div className="space-y-3">
            <input value={notifCfg.webhook_url} onChange={(e) => setNotifCfg({ ...notifCfg, webhook_url: e.target.value })} placeholder="Webhook URL (https://…)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input type="password" value={tgToken} onChange={(e) => setTgToken(e.target.value)} placeholder={notifCfg.has_telegram_token ? 'Telegram bot token saved (paste to replace)' : 'Telegram bot token'} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={notifCfg.telegram_chat_id} onChange={(e) => setNotifCfg({ ...notifCfg, telegram_chat_id: e.target.value })} placeholder="Telegram chat ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button variant="primary" onClick={async () => {
              try {
                await api('/api/notifications/settings', { method: 'POST', body: { webhook_url: notifCfg.webhook_url, telegram_chat_id: notifCfg.telegram_chat_id, telegram_bot_token: tgToken } as any });
                setTgToken(''); setNotifCfg({ ...notifCfg, has_telegram_token: notifCfg.has_telegram_token || !!tgToken });
                toast('Notification channels saved');
              } catch (e: any) { toast(e.message, 'err'); }
            }}>Save Channels</Button>
            {notifList.length > 0 && (
              <div className="space-y-1.5 pt-1">
                {notifList.slice(0, 8).map((n) => (
                  <div key={n.id} className="flex items-start justify-between gap-3 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                    <div className="min-w-0">
                      <div className="text-[12.5px] font-medium text-[#171717]">{n.title} {!n.read && <Badge tone="warn">new</Badge>}</div>
                      <div className="text-[12px] text-[#666]">{n.detail}</div>
                    </div>
                    {!n.read && <Button size="sm" onClick={async () => { try { await api(`/api/notifications/${encodeURIComponent(n.id)}/read`, { method: 'POST' }); loadNotifs(); } catch (e: any) { toast(e.message, 'err'); } }}>Mark read</Button>}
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
                <Button size="sm" variant="danger" onClick={async () => {
                  if (!confirm(`Remove key ${k.comment || k.fingerprint}?`)) return;
                  try { const r = await api<any>('/api/ssh-keys/remove', { method: 'POST', body: { key_blob: k.key } as any }); setSshKeys(r.keys || []); toast('Key removed'); }
                  catch (e: any) { toast(e.message, 'err'); }
                }}>Remove</Button>
              </div>
            ))}
            <textarea value={sshNew} onChange={(e) => setSshNew(e.target.value)} rows={2} placeholder="ssh-ed25519 AAAA… comment" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12px]" />
            <Button variant="primary" onClick={async () => {
              try { const r = await api<any>('/api/ssh-keys', { method: 'POST', body: { key_line: sshNew.trim() } as any }); setSshKeys(r.keys || []); setSshNew(''); toast('SSH key added'); }
              catch (e: any) { toast(e.message, 'err'); }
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
              try { await api('/api/system/hostname', { method: 'POST', body: { hostname: hostName.trim() } as any }); setHostInfo({ ...hostInfo, hostname: hostName.trim() }); toast('Hostname updated'); }
              catch (e: any) { toast(e.message, 'err'); }
            }}>Set Hostname</Button>
            <input value={hostTz} onChange={(e) => setHostTz(e.target.value)} placeholder="Timezone e.g. Asia/Kolkata" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button size="sm" onClick={async () => {
              try { await api('/api/system/timezone', { method: 'POST', body: { timezone: hostTz.trim() } as any }); setHostInfo({ ...hostInfo, timezone: hostTz.trim() }); toast('Timezone updated'); }
              catch (e: any) { toast(e.message, 'err'); }
            }}>Set Timezone</Button>
          </div>
        </Panel>
        <Panel title="System Doctor" actions={<Button size="sm" disabled={doctorBusy} onClick={async () => {
          setDoctorBusy(true);
          try { setDoctor(await api('/api/system/doctor')); }
          catch (e: any) { toast(e.message, 'err'); }
          finally { setDoctorBusy(false); }
        }}>{doctorBusy ? 'Checking…' : 'Run Checks'}</Button>}>
          <div className="space-y-2">
            {!doctor && <p className="text-[12.5px] text-[#666]">Read-only health checks: disk, memory, load, Docker, failed services, firewall, backup recency, panel exposure, config permissions.</p>}
            {doctor?.checks?.map((c: any) => (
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
      </div>
    </div>
  );
}
