import React, { useEffect, useState } from 'react';
import { HardDrive, Wifi } from 'lucide-react';
import { hostApi, type NetworkInterfaceItem, type WifiInfo, type WifiNetworkItem } from '../features/host/api';
import { Badge, PageHeader, Panel } from '../components/UI';

export function HardwarePage() {
  const [info, setInfo] = useState<WifiInfo | null>(null);
  useEffect(() => { hostApi.getWifiInfo().then(setInfo).catch(() => {}); }, []);

  return (
    <div>
      <PageHeader title="Hardware & Wi-Fi" subtitle="Network interfaces, wireless signal scan, and connected USB devices." />
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Panel title="Network Interfaces" bodyClass="p-0">
          <table className="w-full text-left text-[12.5px]">
            <tbody className="divide-y divide-[#ebebeb]">
              {(info?.interfaces || []).map((i: NetworkInterfaceItem) => (
                <tr key={i.name}>
                  <td className="px-4 py-2 font-mono font-medium">{i.name}</td>
                  <td className="px-4 py-2"><Badge tone={i.state === 'UP' ? 'ok' : 'neutral'}>{i.state}</Badge></td>
                  <td className="px-4 py-2 font-mono text-[11.5px] text-[#666]">{i.addrs || '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>

        <Panel title="Wi-Fi Networks" bodyClass="p-0">
          {(info?.networks || []).length === 0 ? <div className="p-6 text-[13px] text-[#8f8f8f]">No cached Wi-Fi scan results.</div> : (
            <table className="w-full text-left text-[12.5px]">
              <tbody className="divide-y divide-[#ebebeb]">
                {(info?.networks || []).map((n: WifiNetworkItem, idx: number) => (
                  <tr key={idx}>
                    <td className="px-4 py-2 font-medium"><Wifi className="mr-1.5 inline h-3.5 w-3.5 text-[#0070f3]" />{n.ssid} {n.active && <Badge tone="ok" className="ml-1">connected</Badge>}</td>
                    <td className="px-4 py-2 font-mono text-[#666]">{n.signal}%</td>
                    <td className="px-4 py-2 font-mono text-[11.5px] text-[#8f8f8f]">{n.security}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>

        {info?.arduino_cli && (
          <Panel title="Edge / Board Tooling">
            <div className="flex items-center gap-2 font-mono text-[12.5px]">
              <HardDrive className="h-4 w-4 text-[#0070f3]" />
              <span>{info.arduino_cli}</span>
            </div>
          </Panel>
        )}

        <Panel title="USB Devices">
          <pre className="max-h-48 overflow-auto font-mono text-[11.5px] leading-relaxed text-[#4d4d4d]">
            {(info?.usb_devices || []).join('\n') || 'lsusb output unavailable.'}
          </pre>
        </Panel>
      </div>
    </div>
  );
}

// ---- ACTIVITY ----
