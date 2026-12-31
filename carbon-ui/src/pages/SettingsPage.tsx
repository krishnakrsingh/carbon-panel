import { useEffect, useState } from 'react';
import QRCode from 'qrcode';
import {
  Bell,
  Check,
  Cloud,
  Copy,
  Download,
  ExternalLink,
  KeyRound,
  Plus,
  RotateCcw,
  Server,
  Shield,
  Sliders,
  Trash2,
  Wrench,
} from 'lucide-react';
import { errMsg, fmtTime } from '../lib/api';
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
import { Badge, Button, Callout, ConfirmDialog, Panel } from '../components/UI';
import { BrandLogo } from '../components/AppLogo';

type SettingsTabId = 'general' | 'security' | 'access' | 'notifications' | 'integrations' | 'system';

const SETTINGS_NAV: Array<{
  id: SettingsTabId;
  label: string;
  desc: string;
  icon: React.ComponentType<{ className?: string }>;
}> = [
  { id: 'general', label: 'General', desc: 'Exposure & host identity', icon: Sliders },
  { id: 'security', label: 'Security', desc: 'Password, 2FA & IP rules', icon: Shield },
  { id: 'access', label: 'Sessions & SSH', desc: 'Browser sessions & keys', icon: KeyRound },
  { id: 'notifications', label: 'Notifications', desc: 'Alert webhooks & events', icon: Bell },
  { id: 'integrations', label: 'Integrations', desc: 'Cloudflare API & tunnels', icon: Cloud },
  { id: 'system', label: 'System', desc: 'Logs, doctor & hosts', icon: Wrench },
];

const FIELD_CLS =
  'h-9.5 w-full rounded-lg bg-surface-muted px-3 text-[13px] text-fg placeholder:text-fg-faint outline-none transition-colors focus:bg-surface-hover';
const MONO_FIELD_CLS =
  'h-9.5 w-full rounded-lg bg-surface-muted px-3 font-mono text-[12.5px] text-fg placeholder:text-fg-faint outline-none transition-colors focus:bg-surface-hover';

export function SettingsPage({
  toast,
  onProfileChange,
}: {
  toast: (m: string, k?: 'ok' | 'err' | 'warn') => void;
  onProfileChange?: () => void;
}) {
  const [tab, setTab] = useState<SettingsTabId>('general');
  const [pwOld, setPwOld] = useState('');
  const [pwNew, setPwNew] = useState('');
  const [logRot, setLogRot] = useState<LogRotationPolicy | null>(null);
  const [cf, setCf] = useState<CloudflareConfig>({
    account_id: '',
    zone_id: '',
    zone_name: '',
    tunnel_id: '',
    api_token: '',
    has_token: false,
  });
  const [cfDiscovered, setCfDiscovered] = useState<CfDiscoverResponse | null>(null);
  const [cfZoneIdx, setCfZoneIdx] = useState(0);
  const [cfBusy, setCfBusy] = useState(false);
  const [profile, setProfile] = useState<ExposureProfile>({
    exposure_mode: 'direct',
    cloudflare_enabled: false,
    public_url: '',
  });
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
  const [confirmState, setConfirmState] = useState<{
    title: string;
    message: string;
    onConfirm: () => Promise<void>;
  } | null>(null);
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

  const loadNotifs = () =>
    settingsApi.listNotifications().then((d) => setNotifList(Array.isArray(d) ? d : [])).catch(() => {});
  const loadSshKeys = () =>
    settingsApi.listSshKeys().then((d) => setSshKeys(Array.isArray(d) ? d : [])).catch(() => {});
  const loadHosts = () =>
    settingsApi.listHosts().then((d) => setHosts(Array.isArray(d?.hosts) ? d.hosts : [])).catch(() => {});
  const loadSessions = () =>
    settingsApi.listSessions().then((d) => setSessions(Array.isArray(d?.sessions) ? d.sessions : [])).catch(() => {});

  useEffect(() => {
    settingsApi
      .getAccess()
      .then((d) => {
        setAccess(d);
        setAllowText((d.ip_allowlist || []).join('\n'));
        setBindText(d.bind || '');
      })
      .catch(() => {});
    loadSessions();
    settingsApi.getNotificationSettings().then((d) => setNotifCfg((p) => ({ ...p, ...d }))).catch(() => {});
    loadNotifs();
    loadSshKeys();
    loadHosts();
    settingsApi
      .getHostInfo()
      .then((d) => {
        setHostInfo(d);
        setHostName(d.hostname || '');
        setHostTz(d.timezone || '');
      })
      .catch(() => {});
    settingsApi
      .getProfile()
      .then((d) =>
        setProfile({
          exposure_mode: d.exposure_mode === 'tunnel' ? 'tunnel' : 'direct',
          cloudflare_enabled: !!d.cloudflare_enabled,
          public_url: d.public_url || '',
        }),
      )
      .catch(() => {});
    settingsApi.getCloudflareConfig().then((d) => setCf((p) => ({ ...p, ...d, api_token: '' }))).catch(() => {});
    settingsApi.getLogRotation().then((d) => setLogRot(d.policy || null)).catch(() => {});
    settingsApi
      .getTotpStatus()
      .then((d) => setTotpEnabled(!!d.enabled))
      .catch(() => setTotpEnabled(false));
  }, []);

  useEffect(() => {
    if (!totpPending?.otpauth_uri) {
      setTotpQrSvg('');
      return;
    }
    QRCode.toString(totpPending.otpauth_uri, { type: 'svg', margin: 1, width: 168 })
      .then(setTotpQrSvg)
      .catch(() => setTotpQrSvg(''));
  }, [totpPending]);

  const downloadRecovery = () => {
    const blob = new Blob(
      [`Carbon 2FA Recovery Codes\nGenerated: ${new Date().toISOString()}\n\n${recoveryCodes.join('\n')}\n`],
      { type: 'text/plain' },
    );
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = 'carbon-recovery-codes.txt';
    a.click();
    URL.revokeObjectURL(a.href);
  };

  return (
    <div className="grid grid-cols-1 gap-6 lg:grid-cols-[210px_minmax(0,1fr)]">
      {/* Clean borderless section navigation */}
      <nav aria-label="Settings sections" className="flex gap-1 overflow-x-auto pb-1 lg:flex-col lg:overflow-visible lg:pb-0">
        {SETTINGS_NAV.map((item) => {
          const Icon = item.icon;
          const active = tab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => setTab(item.id)}
              className={`flex shrink-0 items-center gap-2.5 rounded-lg px-3 py-2 text-left transition-colors ${
                active ? 'bg-surface-active text-fg' : 'text-fg-secondary hover:bg-surface hover:text-fg'
              }`}
            >
              <Icon className={`h-4 w-4 shrink-0 ${active ? 'text-fg' : 'text-fg-muted'}`} />
              <span className="min-w-0">
                <span className="block text-[13px] font-medium leading-tight whitespace-nowrap">{item.label}</span>
                <span className="hidden truncate text-[11px] text-fg-faint lg:block">{item.desc}</span>
              </span>
            </button>
          );
        })}
      </nav>

      {/* Focused single-column content pane */}
      <div className="max-w-3xl space-y-4">
        {/* GENERAL */}
        {tab === 'general' && (
          <>
            <Panel
              title="Exposure mode"
              subtitle="Choose Direct VPS HTTPS, Cloudflare Tunnel, or both side by side."
            >
              <div className="space-y-4">
                <label className="block">
                  <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">Default publish mode</span>
                  <select
                    value={profile.exposure_mode}
                    onChange={(e) =>
                      setProfile((p) => ({ ...p, exposure_mode: e.target.value as 'direct' | 'tunnel' }))
                    }
                    className={FIELD_CLS}
                  >
                    <option value="direct">Public VPS — Nginx + Let's Encrypt (recommended)</option>
                    <option value="tunnel">Behind NAT / Home PC — Cloudflare Tunnel</option>
                  </select>
                </label>

                <label className="flex cursor-pointer items-start gap-3 rounded-xl bg-surface-muted px-3.5 py-3">
                  <input
                    type="checkbox"
                    checked={profile.cloudflare_enabled}
                    onChange={(e) => setProfile((p) => ({ ...p, cloudflare_enabled: e.target.checked }))}
                    className="mt-0.5"
                  />
                  <span>
                    <span className="block text-[12.5px] font-medium text-fg">
                      Enable Cloudflare Tunnel integration
                    </span>
                    <span className="block text-[11.5px] leading-snug text-fg-muted">
                      Keep enabled for zero-port tunnels alongside Nginx. Turn off to hide Cloudflare controls.
                    </span>
                  </span>
                </label>

                <label className="block">
                  <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">
                    Public panel URL <span className="font-normal text-fg-faint">(optional, used in MCP snippets)</span>
                  </span>
                  <input
                    value={profile.public_url}
                    onChange={(e) => setProfile((p) => ({ ...p, public_url: e.target.value }))}
                    placeholder="https://panel.example.com"
                    className={MONO_FIELD_CLS}
                  />
                </label>

                <div className="flex justify-end">
                  <Button
                    variant="primary"
                    onClick={async () => {
                      try {
                        await settingsApi.saveProfile(profile);
                        onProfileChange?.();
                        toast('Exposure profile saved');
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    Save changes
                  </Button>
                </div>
              </div>
            </Panel>

            <Panel title="Host identity" subtitle="Hostname and system timezone">
              <div className="space-y-4">
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div className="rounded-lg bg-surface-muted px-3.5 py-2.5">
                    <div className="text-[11px] text-fg-muted">Current hostname</div>
                    <div className="mt-0.5 font-mono text-[13px] text-fg">{hostInfo.hostname || '—'}</div>
                  </div>
                  <div className="rounded-lg bg-surface-muted px-3.5 py-2.5">
                    <div className="text-[11px] text-fg-muted">Current timezone</div>
                    <div className="mt-0.5 font-mono text-[13px] text-fg">{hostInfo.timezone || '—'}</div>
                  </div>
                </div>

                <div className="flex gap-2">
                  <input
                    value={hostName}
                    onChange={(e) => setHostName(e.target.value)}
                    placeholder="New hostname"
                    className={MONO_FIELD_CLS}
                  />
                  <Button
                    onClick={async () => {
                      try {
                        await settingsApi.setHostname(hostName.trim());
                        setHostInfo({ ...hostInfo, hostname: hostName.trim() });
                        toast('Hostname updated');
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    Update
                  </Button>
                </div>

                <div className="flex gap-2">
                  <input
                    value={hostTz}
                    onChange={(e) => setHostTz(e.target.value)}
                    placeholder="Timezone e.g. Asia/Kolkata"
                    className={MONO_FIELD_CLS}
                  />
                  <Button
                    onClick={async () => {
                      try {
                        await settingsApi.setTimezone(hostTz.trim());
                        setHostInfo({ ...hostInfo, timezone: hostTz.trim() });
                        toast('Timezone updated');
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    Update
                  </Button>
                </div>
              </div>
            </Panel>
          </>
        )}

        {/* SECURITY */}
        {tab === 'security' && (
          <>
            <Panel title="Account password" subtitle="Use a strong password of 12+ characters.">
              <div className="space-y-3">
                <input
                  type="password"
                  value={pwOld}
                  onChange={(e) => setPwOld(e.target.value)}
                  placeholder="Current password"
                  className={FIELD_CLS}
                />
                <input
                  type="password"
                  value={pwNew}
                  onChange={(e) => setPwNew(e.target.value)}
                  placeholder="New password"
                  className={FIELD_CLS}
                />
                <div className="flex justify-end">
                  <Button
                    variant="primary"
                    onClick={async () => {
                      try {
                        await settingsApi.updatePassword(pwOld, pwNew);
                        toast('Password updated');
                        setPwOld('');
                        setPwNew('');
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    Update Password
                  </Button>
                </div>
              </div>
            </Panel>

            <Panel
              title="Two-factor authentication"
              subtitle="Require a 6-digit TOTP code (or recovery code) at sign-in."
              actions={
                totpEnabled !== null ? (
                  <Badge tone={totpEnabled ? 'ok' : 'warn'}>
                    {totpEnabled ? 'Enabled' : 'Disabled'}
                  </Badge>
                ) : undefined
              }
            >
              <div className="space-y-3">
                {!totpEnabled && (
                  <>
                    {totpPending ? (
                      <>
                        <div className="flex flex-col gap-4 rounded-xl bg-surface-muted p-4 sm:flex-row sm:items-center">
                          {totpQrSvg ? (
                            <div
                              className="h-[140px] w-[140px] shrink-0 overflow-hidden rounded-lg bg-white p-1.5 [&>svg]:h-full [&>svg]:w-full"
                              dangerouslySetInnerHTML={{ __html: totpQrSvg }}
                            />
                          ) : null}
                          <div className="min-w-0 flex-1 space-y-2">
                            <div className="text-[13px] font-medium text-fg">
                              Scan with your authenticator app
                            </div>
                            <p className="text-[12px] text-fg-muted">
                              Google Authenticator, 1Password, Bitwarden, or Authy.
                            </p>
                            <div className="flex items-center gap-2">
                              <code className="flex-1 truncate rounded-lg bg-surface px-2.5 py-1.5 font-mono text-[11.5px] text-fg">
                                {totpPending.secret}
                              </code>
                              <Button
                                size="sm"
                                onClick={() => {
                                  navigator.clipboard
                                    ?.writeText(totpPending.secret)
                                    .then(() => {
                                      setCopiedSecret(true);
                                      setTimeout(() => setCopiedSecret(false), 1500);
                                    })
                                    .catch(() => {});
                                }}
                              >
                                {copiedSecret ? <Check className="h-3.5 w-3.5 text-ok" /> : <Copy className="h-3.5 w-3.5" />}
                              </Button>
                            </div>
                          </div>
                        </div>
                        <input
                          value={totpCode}
                          onChange={(e) => setTotpCode(e.target.value)}
                          placeholder="Enter 6-digit code to confirm"
                          inputMode="numeric"
                          autoComplete="one-time-code"
                          className={MONO_FIELD_CLS}
                        />
                        <div className="flex justify-end">
                          <Button
                            variant="primary"
                            onClick={async () => {
                              try {
                                const r = await settingsApi.enableTotp(totpCode.trim());
                                setTotpEnabled(true);
                                setTotpPending(null);
                                setTotpCode('');
                                setRecoveryCodes(r.recovery_codes || []);
                                toast('2FA enabled — save your recovery codes');
                              } catch (e: unknown) {
                                toast(errMsg(e), 'err');
                              }
                            }}
                          >
                            Confirm &amp; Enable 2FA
                          </Button>
                        </div>
                      </>
                    ) : (
                      <Button
                        variant="primary"
                        onClick={async () => {
                          try {
                            setTotpPending(await settingsApi.setupTotp());
                          } catch (e: unknown) {
                            toast(errMsg(e), 'err');
                          }
                        }}
                      >
                        Set Up 2FA
                      </Button>
                    )}
                  </>
                )}

                {totpEnabled && (
                  <div className="space-y-3">
                    <input
                      type="password"
                      value={totpPw}
                      onChange={(e) => setTotpPw(e.target.value)}
                      placeholder="Current password"
                      className={FIELD_CLS}
                    />
                    <input
                      value={totpOffCode}
                      onChange={(e) => setTotpOffCode(e.target.value)}
                      placeholder="Authenticator or recovery code"
                      className={MONO_FIELD_CLS}
                    />
                    <div className="flex justify-end">
                      <Button
                        variant="danger"
                        onClick={async () => {
                          try {
                            await settingsApi.disableTotp(totpPw, totpOffCode.trim());
                            setTotpEnabled(false);
                            setTotpPw('');
                            setTotpOffCode('');
                            setRecoveryCodes([]);
                            toast('2FA disabled');
                          } catch (e: unknown) {
                            toast(errMsg(e), 'err');
                          }
                        }}
                      >
                        Disable 2FA
                      </Button>
                    </div>
                  </div>
                )}

                {recoveryCodes.length > 0 && (
                  <Callout
                    tone="warn"
                    title="Save these recovery codes — shown only once"
                    action={
                      <div className="flex items-center gap-1.5">
                        <Button
                          size="sm"
                          onClick={() => {
                            navigator.clipboard?.writeText(recoveryCodes.join('\n'));
                            toast('Recovery codes copied');
                          }}
                        >
                          <Copy className="h-3 w-3" /> Copy
                        </Button>
                        <Button size="sm" onClick={downloadRecovery}>
                          <Download className="h-3 w-3" /> .txt
                        </Button>
                      </div>
                    }
                  >
                    <pre className="mt-2 font-mono text-[12px] leading-relaxed text-fg">
                      {recoveryCodes.join('\n')}
                    </pre>
                  </Callout>
                )}
              </div>
            </Panel>

            <Panel
              title="Panel access & allowlist"
              subtitle="Bind address and optional IP/CIDR allowlist. Loopback is always allowed."
              actions={access?.peer_ip ? <Badge>You: {access.peer_ip}</Badge> : undefined}
            >
              <div className="space-y-3">
                <input
                  value={bindText}
                  onChange={(e) => setBindText(e.target.value)}
                  placeholder="Bind e.g. 127.0.0.1:18080"
                  className={MONO_FIELD_CLS}
                />
                <textarea
                  value={allowText}
                  onChange={(e) => setAllowText(e.target.value)}
                  rows={4}
                  placeholder={'One IP or CIDR per line (empty = allow all)\n192.168.1.0/24'}
                  className="w-full rounded-lg bg-surface-muted p-3 font-mono text-[12px] text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
                />
                <div className="flex justify-end">
                  <Button
                    variant="primary"
                    onClick={async () => {
                      try {
                        const r = await settingsApi.saveAccess(
                          allowText.split('\n').map((s) => s.trim()).filter(Boolean),
                          bindText.trim(),
                        );
                        toast(
                          r.restart_required
                            ? 'Saved — restart Carbon to apply new bind address'
                            : 'Panel access updated',
                        );
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    Save Access Rules
                  </Button>
                </div>
              </div>
            </Panel>
          </>
        )}

        {/* SESSIONS & SSH */}
        {tab === 'access' && (
          <>
            <Panel
              title="Active browser sessions"
              subtitle="Signed-in operator sessions tracked by IP and user agent."
              actions={<Button size="sm" onClick={loadSessions}>Refresh</Button>}
              bodyClass="px-2 pb-2 pt-1"
            >
              {sessions.length === 0 ? (
                <p className="px-3 py-5 text-[12.5px] text-fg-muted">
                  No active sessions tracked since last panel start.
                </p>
              ) : (
                <div className="space-y-1">
                  {sessions.map((s) => (
                    <div
                      key={s.id}
                      className="flex items-center justify-between gap-3 rounded-lg px-3 py-2.5 text-[12.5px] hover:bg-surface-hover"
                    >
                      <div className="min-w-0">
                        <div className="font-mono font-medium text-fg">
                          {s.username} · {s.ip}
                        </div>
                        <div className="truncate text-[11px] text-fg-muted">
                          {s.user_agent} · {fmtTime(s.created_epoch)}
                        </div>
                      </div>
                      <Button
                        size="sm"
                        variant="danger"
                        onClick={async () => {
                          try {
                            await settingsApi.revokeSession(s.id);
                            toast('Session revoked');
                            loadSessions();
                          } catch (e: unknown) {
                            toast(errMsg(e), 'err');
                          }
                        }}
                      >
                        Revoke
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </Panel>

            <Panel
              title="SSH authorized keys"
              subtitle="Keys for the current OS user (~/.ssh/authorized_keys)."
            >
              <div className="space-y-3">
                {sshKeys.length === 0 && (
                  <p className="text-[12.5px] text-fg-muted">
                    No keys yet. Paste a public key from <code className="font-mono">~/.ssh/id_ed25519.pub</code>.
                  </p>
                )}
                {sshKeys.map((k) => (
                  <div
                    key={k.fingerprint}
                    className="flex items-center justify-between gap-3 rounded-lg bg-surface-muted px-3.5 py-2.5"
                  >
                    <div className="min-w-0">
                      <div className="font-mono text-[12px] text-fg">
                        {k.key_type} {k.comment}
                      </div>
                      <div className="truncate font-mono text-[11px] text-fg-muted">{k.fingerprint}</div>
                    </div>
                    <Button
                      size="sm"
                      variant="danger"
                      onClick={() => {
                        setConfirmState({
                          title: 'Remove SSH key',
                          message: `Remove key ${k.comment || k.fingerprint}? Existing sessions stay active until logout.`,
                          onConfirm: async () => {
                            try {
                              const r = await settingsApi.removeSshKey(k.key);
                              setSshKeys(r.keys || []);
                              toast('Key removed');
                            } catch (e: unknown) {
                              toast(errMsg(e), 'err');
                            }
                          },
                        });
                      }}
                    >
                      Remove
                    </Button>
                  </div>
                ))}
                <textarea
                  value={sshNew}
                  onChange={(e) => setSshNew(e.target.value)}
                  rows={2}
                  placeholder="ssh-ed25519 AAAA… comment"
                  className="w-full rounded-lg bg-surface-muted p-3 font-mono text-[12px] text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
                />
                <div className="flex justify-end">
                  <Button
                    variant="primary"
                    onClick={async () => {
                      try {
                        const r = await settingsApi.addSshKey(sshNew.trim());
                        setSshKeys(r.keys || []);
                        setSshNew('');
                        toast('SSH key added');
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    Add Key
                  </Button>
                </div>
              </div>
            </Panel>
          </>
        )}

        {/* NOTIFICATIONS */}
        {tab === 'notifications' && (
          <Panel
            title="Notification channels"
            subtitle="Get alerted on memory, disk, backups, and exposure changes."
            actions={
              <>
                <Button
                  size="sm"
                  onClick={async () => {
                    try {
                      const r = await settingsApi.checkNotifications();
                      toast(`Alert check done (${r.created || 0} new)`);
                      loadNotifs();
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    }
                  }}
                >
                  Check Now
                </Button>
                <Button
                  size="sm"
                  onClick={async () => {
                    try {
                      const r = await settingsApi.testNotifications();
                      toast(
                        r.sent_via?.length
                          ? `Test sent via ${r.sent_via.join(', ')}`
                          : 'No channels configured or delivery failed',
                      );
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    }
                  }}
                >
                  Send Test
                </Button>
              </>
            }
          >
            <div className="space-y-3">
              <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-fg-muted">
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
                    className="rounded-md bg-surface-muted px-2 py-0.5 font-medium text-fg-secondary hover:bg-surface-hover hover:text-fg"
                  >
                    {label}
                  </button>
                ))}
              </div>

              <input
                value={notifCfg.webhook_url}
                onChange={(e) => setNotifCfg({ ...notifCfg, webhook_url: e.target.value })}
                placeholder="Generic webhook URL (https://…)"
                className={MONO_FIELD_CLS}
              />

              <div className="flex items-center gap-2.5">
                <BrandLogo name="discord" size="xs" />
                <input
                  value={notifCfg.discord_webhook_url}
                  onChange={(e) => setNotifCfg({ ...notifCfg, discord_webhook_url: e.target.value })}
                  placeholder="Discord webhook URL"
                  className={MONO_FIELD_CLS}
                />
              </div>

              <div className="flex items-center gap-2.5">
                <BrandLogo name="slack" size="xs" />
                <input
                  value={notifCfg.slack_webhook_url}
                  onChange={(e) => setNotifCfg({ ...notifCfg, slack_webhook_url: e.target.value })}
                  placeholder="Slack webhook URL"
                  className={MONO_FIELD_CLS}
                />
              </div>

              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div className="flex items-center gap-2.5">
                  <BrandLogo name="gotify" size="xs" />
                  <input
                    value={notifCfg.gotify_url}
                    onChange={(e) => setNotifCfg({ ...notifCfg, gotify_url: e.target.value })}
                    placeholder="Gotify server URL"
                    className={MONO_FIELD_CLS}
                  />
                </div>
                <input
                  type="password"
                  value={gotifyToken}
                  onChange={(e) => setGotifyToken(e.target.value)}
                  placeholder={notifCfg.has_gotify_token ? 'Token saved (paste to replace)' : 'Gotify app token'}
                  className={MONO_FIELD_CLS}
                />
              </div>

              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div className="flex items-center gap-2.5">
                  <BrandLogo name="ntfy" size="xs" />
                  <input
                    value={notifCfg.ntfy_url}
                    onChange={(e) => setNotifCfg({ ...notifCfg, ntfy_url: e.target.value })}
                    placeholder="ntfy topic URL"
                    className={MONO_FIELD_CLS}
                  />
                </div>
                <input
                  type="password"
                  value={ntfyToken}
                  onChange={(e) => setNtfyToken(e.target.value)}
                  placeholder={notifCfg.has_ntfy_token ? 'Token saved (paste to replace)' : 'ntfy bearer token (optional)'}
                  className={MONO_FIELD_CLS}
                />
              </div>

              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div className="flex items-center gap-2.5">
                  <BrandLogo name="telegram" size="xs" />
                  <input
                    type="password"
                    value={tgToken}
                    onChange={(e) => setTgToken(e.target.value)}
                    placeholder={notifCfg.has_telegram_token ? 'Token saved (paste to replace)' : 'Telegram bot token'}
                    className={MONO_FIELD_CLS}
                  />
                </div>
                <input
                  value={notifCfg.telegram_chat_id}
                  onChange={(e) => setNotifCfg({ ...notifCfg, telegram_chat_id: e.target.value })}
                  placeholder="Telegram chat ID"
                  className={MONO_FIELD_CLS}
                />
              </div>

              <div className="flex flex-wrap items-center gap-1.5 pt-1 text-[11.5px]">
                <span className="text-fg-muted">Events (empty = all):</span>
                {['memory', 'disk', 'backups', 'exposure'].map((ev) => {
                  const active = (notifCfg.events || []).includes(ev);
                  return (
                    <button
                      key={ev}
                      type="button"
                      onClick={() =>
                        setNotifCfg((p) => ({
                          ...p,
                          events: active ? p.events.filter((x) => x !== ev) : [...p.events, ev],
                        }))
                      }
                      className={`rounded-full px-2.5 py-0.5 font-mono text-[11px] transition-colors ${
                        active ? 'bg-primary text-primary-fg' : 'bg-surface-muted text-fg-secondary hover:bg-surface-hover'
                      }`}
                    >
                      {ev}
                    </button>
                  );
                })}
              </div>

              <div className="flex justify-end pt-1">
                <Button
                  variant="primary"
                  onClick={async () => {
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
                      setTgToken('');
                      setGotifyToken('');
                      setNtfyToken('');
                      setNotifCfg({
                        ...notifCfg,
                        has_telegram_token: notifCfg.has_telegram_token || !!tgToken,
                        has_gotify_token: notifCfg.has_gotify_token || !!gotifyToken,
                        has_ntfy_token: notifCfg.has_ntfy_token || !!ntfyToken,
                      });
                      toast('Notification channels saved');
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    }
                  }}
                >
                  Save Channels
                </Button>
              </div>

              {notifList.length > 0 && (
                <div className="space-y-1.5 pt-2">
                  {notifList.slice(0, 6).map((n) => (
                    <div
                      key={n.id}
                      className="flex items-start justify-between gap-3 rounded-lg bg-surface-muted px-3.5 py-2.5"
                    >
                      <div className="min-w-0">
                        <div className="text-[12.5px] font-medium text-fg">
                          {n.title} {!n.read && <Badge tone="warn">new</Badge>}
                        </div>
                        <div className="text-[12px] text-fg-muted">{n.detail}</div>
                      </div>
                      {!n.read && (
                        <Button
                          size="sm"
                          onClick={async () => {
                            try {
                              await settingsApi.markNotificationRead(n.id);
                              loadNotifs();
                            } catch (e: unknown) {
                              toast(errMsg(e), 'err');
                            }
                          }}
                        >
                          Mark read
                        </Button>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </div>
          </Panel>
        )}

        {/* INTEGRATIONS */}
        {tab === 'integrations' && (
          <Panel
            title="Cloudflare API"
            subtitle="Paste one scoped token — Carbon auto-discovers Account, Zone & Tunnel."
            actions={
              <Button
                size="sm"
                onClick={async () => {
                  try {
                    const r = await settingsApi.testCloudflare();
                    toast(`Connected: ${r.tunnel_name || 'tunnel'}`);
                  } catch (e: unknown) {
                    toast(errMsg(e), 'err');
                  }
                }}
              >
                Test Connection
              </Button>
            }
          >
            <div className="space-y-3">
              <div className="flex flex-wrap items-center gap-2">
                <input
                  type="password"
                  value={cf.api_token}
                  onChange={(e) => setCf({ ...cf, api_token: e.target.value })}
                  placeholder={
                    cf.has_token ? 'Token saved (paste new token to replace)' : 'Paste Cloudflare API token'
                  }
                  className="h-9.5 min-w-[200px] flex-1 rounded-lg bg-surface-muted px-3 font-mono text-[12.5px] text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
                />
                <Button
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
                      toast(
                        count ? `Found ${count} zone(s) — pick one below` : 'No zones found for this token',
                        count ? 'ok' : 'err',
                      );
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
                href={`https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=${encodeURIComponent(
                  JSON.stringify([
                    { key: 'dns', type: 'edit' },
                    { key: 'zone', type: 'read' },
                    { key: 'ssl_and_certificates', type: 'edit' },
                    { key: 'cache_purge', type: 'purge' },
                    { key: 'cloudflare_tunnel', type: 'edit' },
                  ]),
                )}&name=Carbon`}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 text-[12px] font-medium text-accent hover:underline"
              >
                Create pre-filled Cloudflare token <ExternalLink className="h-3 w-3" />
              </a>

              {cfDiscovered?.zones && cfDiscovered.zones.length > 0 && (
                <div className="flex flex-wrap items-center gap-2 rounded-xl bg-ok-subtle p-3">
                  <select
                    value={cfZoneIdx}
                    onChange={(e) => setCfZoneIdx(Number(e.target.value))}
                    className="h-8.5 flex-1 rounded-lg bg-surface px-2.5 text-[12.5px] text-fg outline-none"
                  >
                    {cfDiscovered.zones.map((z, idx) => (
                      <option key={z.id} value={idx}>
                        {z.name}
                      </option>
                    ))}
                  </select>
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={cfBusy}
                    onClick={async () => {
                      const z = cfDiscovered.zones?.[cfZoneIdx];
                      const accId = z?.account_id || cfDiscovered.accounts?.[0]?.id || '';
                      if (!z || !accId) {
                        toast('Missing zone/account info', 'err');
                        return;
                      }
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

              <details className="rounded-xl bg-surface-muted px-4 py-3 text-[12.5px]">
                <summary className="cursor-pointer font-medium text-fg-secondary">
                  Manual account, zone &amp; tunnel IDs
                </summary>
                <div className="mt-3 space-y-2">
                  <input
                    value={cf.account_id}
                    onChange={(e) => setCf({ ...cf, account_id: e.target.value })}
                    placeholder="Account ID"
                    className="h-9 w-full rounded-lg bg-surface px-3 font-mono text-[12px] text-fg outline-none"
                  />
                  <input
                    value={cf.zone_id}
                    onChange={(e) => setCf({ ...cf, zone_id: e.target.value })}
                    placeholder="Zone ID"
                    className="h-9 w-full rounded-lg bg-surface px-3 font-mono text-[12px] text-fg outline-none"
                  />
                  <input
                    value={cf.zone_name}
                    onChange={(e) => setCf({ ...cf, zone_name: e.target.value })}
                    placeholder="Zone name (e.g. example.com)"
                    className="h-9 w-full rounded-lg bg-surface px-3 font-mono text-[12px] text-fg outline-none"
                  />
                  <input
                    value={cf.tunnel_id}
                    onChange={(e) => setCf({ ...cf, tunnel_id: e.target.value })}
                    placeholder="Tunnel ID"
                    className="h-9 w-full rounded-lg bg-surface px-3 font-mono text-[12px] text-fg outline-none"
                  />
                  <div className="flex justify-end pt-1">
                    <Button
                      size="sm"
                      onClick={async () => {
                        try {
                          await settingsApi.saveCloudflareConfig(cf);
                          toast('Cloudflare settings saved');
                        } catch (e: unknown) {
                          toast(errMsg(e), 'err');
                        }
                      }}
                    >
                      Save Manual Config
                    </Button>
                  </div>
                </div>
              </details>
            </div>
          </Panel>
        )}

        {/* SYSTEM */}
        {tab === 'system' && (
          <>
            <Panel
              title="Docker log rotation"
              subtitle="Prevents unbounded JSON logs from filling the disk on newly created containers."
              actions={<RotateCcw className="h-4 w-4 text-fg-faint" />}
            >
              <div className="flex flex-wrap items-center gap-2">
                <input
                  value={logRot?.max_size ?? ''}
                  onChange={(e) =>
                    setLogRot((p) => ({ ...(p ?? { max_size: '10m', max_file: 3 }), max_size: e.target.value }))
                  }
                  placeholder="max-size e.g. 10m"
                  className="h-9 w-36 rounded-lg bg-surface-muted px-3 font-mono text-[12.5px] text-fg outline-none focus:bg-surface-hover"
                />
                <input
                  type="number"
                  min={1}
                  max={100}
                  value={logRot?.max_file ?? 3}
                  onChange={(e) =>
                    setLogRot((p) => ({ ...(p ?? { max_size: '10m', max_file: 3 }), max_file: Number(e.target.value) }))
                  }
                  className="h-9 w-24 rounded-lg bg-surface-muted px-3 font-mono text-[12.5px] text-fg outline-none focus:bg-surface-hover"
                />
                <Button
                  variant="primary"
                  onClick={async () => {
                    if (!logRot) return;
                    try {
                      const r = await settingsApi.saveLogRotation({
                        max_size: logRot.max_size.trim(),
                        max_file: Number(logRot.max_file),
                      });
                      setLogRot(r.policy);
                      toast('Log rotation policy saved');
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    }
                  }}
                >
                  Save Policy
                </Button>
              </div>
            </Panel>

            <Panel
              title="System doctor"
              subtitle="Read-only health checks for disk, memory, Docker, services, firewall, backups, and permissions."
              actions={
                <>
                  <Button
                    size="sm"
                    onClick={async () => {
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
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    Export Bundle
                  </Button>
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={doctorBusy}
                    onClick={async () => {
                      setDoctorBusy(true);
                      try {
                        setDoctor(await settingsApi.runDoctor());
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      } finally {
                        setDoctorBusy(false);
                      }
                    }}
                  >
                    {doctorBusy ? 'Checking…' : 'Run Checks'}
                  </Button>
                </>
              }
            >
              {!doctor ? (
                <p className="text-[12.5px] text-fg-muted">
                  Click <strong>Run Checks</strong> to audit this host's runtime health.
                </p>
              ) : (
                <div className="space-y-2">
                  {doctor.checks?.map((c: DoctorCheck) => (
                    <div
                      key={c.id}
                      className="flex items-start justify-between gap-3 rounded-lg bg-surface-muted px-3.5 py-2.5"
                    >
                      <div className="min-w-0">
                        <div className="text-[12.5px] font-medium text-fg">{c.label}</div>
                        <div className="text-[12px] text-fg-muted">{c.detail}</div>
                        {c.hint && <div className="mt-0.5 text-[11.5px] text-fg-faint">{c.hint}</div>}
                      </div>
                      <Badge
                        tone={
                          c.status === 'ok'
                            ? 'ok'
                            : c.status === 'warn'
                              ? 'warn'
                              : c.status === 'err'
                                ? 'err'
                                : 'neutral'
                        }
                      >
                        {c.status}
                      </Badge>
                    </div>
                  ))}
                  <p className="pt-1 font-mono text-[11px] text-fg-muted">
                    {doctor.summary?.ok ?? 0} ok · {doctor.summary?.warn ?? 0} warn · {doctor.summary?.err ?? 0} err ·{' '}
                    {doctor.summary?.info ?? 0} info
                  </p>
                </div>
              )}
            </Panel>

            <Panel
              title="Remote hosts"
              subtitle="Bookmark other Carbon instances for quick switching from the sidebar."
            >
              <div className="space-y-3">
                {hosts.length === 0 ? (
                  <p className="text-[12.5px] text-fg-muted">No remote hosts added yet.</p>
                ) : (
                  <div className="space-y-1.5">
                    {hosts.map((h) => (
                      <div
                        key={h.id}
                        className="flex items-center justify-between gap-2 rounded-lg bg-surface-muted px-3.5 py-2.5 text-[12.5px]"
                      >
                        <div className="flex min-w-0 items-center gap-2.5">
                          <Server className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
                          <div className="min-w-0">
                            <div className="truncate font-medium text-fg">{h.name}</div>
                            <div className="truncate font-mono text-[11px] text-fg-muted">{h.url}</div>
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-1.5">
                          <a
                            href={h.url}
                            target="_blank"
                            rel="noreferrer"
                            className="inline-flex h-7 items-center gap-1 rounded-md bg-surface px-2.5 text-xs text-fg hover:bg-surface-hover"
                          >
                            <ExternalLink className="h-3 w-3" /> Open
                          </a>
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() =>
                              setConfirmState({
                                title: 'Remove remote host',
                                message: `Remove ${h.name} (${h.url}) from the host switcher?`,
                                onConfirm: async () => {
                                  try {
                                    await settingsApi.removeHost(h.id);
                                    toast('Host removed');
                                    loadHosts();
                                  } catch (e: unknown) {
                                    toast(errMsg(e), 'err');
                                  }
                                },
                              })
                            }
                          >
                            <Trash2 className="h-3 w-3" />
                          </Button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}

                <div className="grid grid-cols-1 gap-2 sm:grid-cols-[1fr_1.4fr_auto]">
                  <input
                    value={hostForm.name}
                    onChange={(e) => setHostForm({ ...hostForm, name: e.target.value })}
                    placeholder="Label (e.g. prod-eu)"
                    className={FIELD_CLS}
                  />
                  <input
                    value={hostForm.url}
                    onChange={(e) => setHostForm({ ...hostForm, url: e.target.value })}
                    placeholder="https://eu.example.com"
                    className={MONO_FIELD_CLS}
                  />
                  <Button
                    variant="primary"
                    className="h-9.5"
                    onClick={async () => {
                      try {
                        await settingsApi.addHost(hostForm);
                        setHostForm({ name: '', url: 'https://', token: '' });
                        toast('Host added');
                        loadHosts();
                      } catch (e: unknown) {
                        toast(errMsg(e), 'err');
                      }
                    }}
                  >
                    <Plus className="h-3.5 w-3.5" /> Add
                  </Button>
                </div>
              </div>
            </Panel>
          </>
        )}
      </div>

      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Remove"
        onConfirm={async () => {
          if (confirmState) await confirmState.onConfirm();
        }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}
