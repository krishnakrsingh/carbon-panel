import { describe, expect, it } from 'vitest';
import { approvalRisk, HIGH_IMPACT_TOOLS } from './approvalRisk';

describe('features/agents/approvalRisk', () => {
  it('marks server high-impact tools as high risk and blocks the 15m grant', () => {
    for (const tool of ['run_command', 'launch_app', 'apply_firewall_rule', 'drop_database', 'system_power']) {
      const risk = approvalRisk(tool);
      expect(risk.level, tool).toBe('high');
      expect(risk.noLongGrant, tool).toBe(true);
    }
  });

  it('keeps read-only tools low even when the name mentions a dangerous area', () => {
    expect(approvalRisk('list_firewall_rules').level).toBe('low');
    expect(approvalRisk('get_container_logs').level).toBe('low');
    expect(approvalRisk('read_file').level).toBe('low');
  });

  it('classifies ordinary mutating tools as medium', () => {
    const risk = approvalRisk('restart_container');
    expect(risk.level).toBe('medium');
    expect(risk.noLongGrant).toBe(false);
  });

  it('falls back conservatively for an empty/unknown tool without throwing', () => {
    expect(() => approvalRisk('')).not.toThrow();
    expect(approvalRisk('').level).toBe('medium');
    expect(approvalRisk(undefined).level).toBe('medium');
    expect(approvalRisk(null).level).toBe('medium');
  });

  it('exposes the server-aligned high-impact set', () => {
    // Mirrors NO_LONG_GRANT in carbon-server approvals.rs (39 entries).
    expect(HIGH_IMPACT_TOOLS.size).toBe(39);
    expect(HIGH_IMPACT_TOOLS.has('launch_app')).toBe(true);
    expect(HIGH_IMPACT_TOOLS.has('run_command')).toBe(true);
  });
});
