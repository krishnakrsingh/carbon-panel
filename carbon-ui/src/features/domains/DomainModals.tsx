import React from 'react';
import { Button, Modal } from '../../components/UI';
import type { CfDiscoverResponse, CfZone } from './api';

export function PublishAppModal({
  open,
  onClose,
  onPublish,
  busy,
  cfEnabled,
  pubMode,
  setPubMode,
  pubName,
  setPubName,
  pubHost,
  setPubHost,
  pubUpstream,
  setPubUpstream,
  pubProtect,
  setPubProtect,
  pubEmail,
  setPubEmail,
}: {
  open: boolean;
  onClose: () => void;
  onPublish: () => void;
  busy: boolean;
  cfEnabled: boolean;
  pubMode: 'direct' | 'tunnel';
  setPubMode: (v: 'direct' | 'tunnel') => void;
  pubName: string;
  setPubName: (v: string) => void;
  pubHost: string;
  setPubHost: (v: string) => void;
  pubUpstream: string;
  setPubUpstream: (v: string) => void;
  pubProtect: boolean;
  setPubProtect: (v: boolean) => void;
  pubEmail: string;
  setPubEmail: (v: string) => void;
}) {
  return (
    <Modal
      open={open}
      title="Publish a local app"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={onPublish} disabled={busy}>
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
  );
}

export function PanelHttpsModal({
  open,
  onClose,
  onSave,
  busy,
  panelDomain,
  setPanelDomain,
  panelEmail,
  setPanelEmail,
}: {
  open: boolean;
  onClose: () => void;
  onSave: () => void;
  busy: boolean;
  panelDomain: string;
  setPanelDomain: (v: string) => void;
  panelEmail: string;
  setPanelEmail: (v: string) => void;
}) {
  return (
    <Modal
      open={open}
      title="Configure Panel Domain & HTTPS"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={onSave} disabled={busy}>
            {busy ? 'Applying…' : 'Create Nginx Proxy'}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <p className="text-[12.5px] text-[#666]">
          Proxies this panel (<code>127.0.0.1:18080</code>) behind Nginx and sets your public MCP URL automatically.
        </p>
        <input value={panelDomain} onChange={(e) => setPanelDomain(e.target.value)} placeholder="panel.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
        <input value={panelEmail} onChange={(e) => setPanelEmail(e.target.value)} placeholder="Let's Encrypt email (optional)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]" />
      </div>
    </Modal>
  );
}

export function CfBootstrapModal({
  open,
  onClose,
  busy,
  cfToken,
  setCfToken,
  cfDiscovered,
  cfZoneIdx,
  setCfZoneIdx,
  cfTunnelName,
  setCfTunnelName,
  cfExposePanel,
  setCfExposePanel,
  onDiscover,
  onBootstrap,
}: {
  open: boolean;
  onClose: () => void;
  busy: boolean;
  cfToken: string;
  setCfToken: (v: string) => void;
  cfDiscovered: CfDiscoverResponse | null;
  cfZoneIdx: number;
  setCfZoneIdx: (v: number) => void;
  cfTunnelName: string;
  setCfTunnelName: (v: string) => void;
  cfExposePanel: boolean;
  setCfExposePanel: (v: boolean) => void;
  onDiscover: () => void;
  onBootstrap: () => void;
}) {
  return (
    <Modal
      open={open}
      title="1-Token Cloudflare Tunnel Setup"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          {!cfDiscovered ? (
            <Button variant="primary" onClick={onDiscover} disabled={busy}>
              {busy ? 'Discovering…' : 'Discover Account & Zones'}
            </Button>
          ) : (
            <Button variant="primary" onClick={onBootstrap} disabled={busy}>
              {busy ? 'Installing…' : 'Install & Connect Tunnel'}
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
                {(cfDiscovered.zones || []).map((z: CfZone, i: number) => (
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
  );
}
