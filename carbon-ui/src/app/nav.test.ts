import { describe, expect, it } from 'vitest';
import {
  ADVANCED_NAV_ITEMS,
  ALL_NAV_ITEMS,
  NAV_GROUPS,
  PRIMARY_NAV_ITEMS,
  RESOURCE_TABS,
  RESOURCE_TAB_IDS,
  SEARCHABLE_ROUTES,
  SYSTEM_UTILITIES,
  activeSidebarId,
} from './nav';
import { pageToPath, pathToPage } from './router';

const primaryGroups = NAV_GROUPS.filter((g) => !g.advanced);
const advancedGroups = NAV_GROUPS.filter((g) => g.advanced);

describe('app/nav model', () => {
  it('keeps the primary sidebar slim and focused (7 core items)', () => {
    expect(PRIMARY_NAV_ITEMS.length).toBe(7);
    expect(PRIMARY_NAV_ITEMS.map((i) => i.id)).toEqual([
      'overview',
      'agents',
      'activity',
      'recovery',
      'deploys',
      'containers',
      'settings',
    ]);
  });

  it('declares every sidebar item exactly once (no duplicate ids)', () => {
    const ids = ALL_NAV_ITEMS.map((i) => i.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('keeps primary and advanced id sets disjoint', () => {
    const primary = new Set(PRIMARY_NAV_ITEMS.map((i) => i.id));
    for (const item of ADVANCED_NAV_ITEMS) {
      expect(primary.has(item.id)).toBe(false);
    }
    expect(PRIMARY_NAV_ITEMS.length + ADVANCED_NAV_ITEMS.length).toBe(ALL_NAV_ITEMS.length);
  });

  it('puts Home (Mission Control) first with Agents right below it', () => {
    expect(primaryGroups[0]?.label).toBe('Control');
    expect(primaryGroups[0]?.items[0]?.id).toBe('overview');
    expect(primaryGroups[0]?.items[1]?.id).toBe('agents');
  });

  it('keeps every route reachable through the router (nothing is deleted)', () => {
    for (const item of SEARCHABLE_ROUTES) {
      const path = pageToPath(item.id);
      expect(path, `${item.id} should have a path`).toBeTruthy();
      expect(path.startsWith('/'), `${item.id} path should be absolute`).toBe(true);
      expect(pathToPage(path), `${item.id} route should resolve back to the page`).toBe(item.id);
    }
  });

  it('maps every infrastructure resource tab inside ResourcesHub', () => {
    const expected = ['containers', 'databases', 'sites', 'tunnels', 'backups', 'files', 'apps'];
    expect(RESOURCE_TABS.map((t) => t.id)).toEqual(expected);
    for (const id of expected) {
      expect(RESOURCE_TAB_IDS.has(id as never)).toBe(true);
      expect(activeSidebarId(id as never)).toBe('containers');
    }
  });

  it('keeps security and terminal reachable as system utilities', () => {
    expect(SYSTEM_UTILITIES.map((u) => u.id).sort()).toEqual(['security', 'terminal']);
    expect(activeSidebarId('security')).toBe('settings');
    expect(activeSidebarId('terminal')).toBe('settings');
  });

  it('moves every frozen item out of the primary list and into Advanced', () => {
    const primaryIds = new Set(PRIMARY_NAV_ITEMS.map((i) => i.id));
    const advancedIds = new Set(ADVANCED_NAV_ITEMS.map((i) => i.id));
    const frozen = ALL_NAV_ITEMS.filter((i) => i.frozen);

    expect(frozen.map((f) => f.id).sort()).toEqual(['firewall', 'packages']);

    for (const item of frozen) {
      expect(item.advanced).toBe(true);
      expect(primaryIds.has(item.id)).toBe(false);
      expect(advancedIds.has(item.id)).toBe(true);
      expect(item.reason && item.reason.length > 0).toBe(true);
    }
  });

  it('places all advanced-flagged entries inside the single advanced group', () => {
    const advancedGroupIds = new Set(advancedGroups.flatMap((g) => g.items.map((i) => i.id)));
    for (const item of ALL_NAV_ITEMS.filter((i) => i.advanced)) {
      expect(advancedGroupIds.has(item.id)).toBe(true);
    }
    for (const group of primaryGroups) {
      expect(group.items.some((i) => i.advanced || i.frozen)).toBe(false);
    }
    expect(advancedGroups.length).toBe(1);
    expect(advancedGroups[0]?.label.toLowerCase()).toContain('advanced');
  });
});
