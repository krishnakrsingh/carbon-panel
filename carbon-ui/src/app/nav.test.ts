import { describe, expect, it } from 'vitest';
import {
  ADVANCED_NAV_ITEMS,
  ALL_NAV_ITEMS,
  NAV_GROUPS,
  PRIMARY_NAV_ITEMS,
} from './nav';
import { pageToPath, pathToPage } from './router';

const primaryGroups = NAV_GROUPS.filter((g) => !g.advanced);
const advancedGroups = NAV_GROUPS.filter((g) => g.advanced);

describe('app/nav model', () => {
  it('declares every page exactly once (no duplicate ids)', () => {
    const ids = ALL_NAV_ITEMS.map((i) => i.id);
    expect(ids.length).toBeGreaterThan(15);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('keeps primary and advanced id sets disjoint', () => {
    const primary = new Set(PRIMARY_NAV_ITEMS.map((i) => i.id));
    for (const item of ADVANCED_NAV_ITEMS) {
      expect(primary.has(item.id)).toBe(false);
    }
    // Every entry belongs to exactly one of the two exported lists.
    expect(PRIMARY_NAV_ITEMS.length + ADVANCED_NAV_ITEMS.length).toBe(ALL_NAV_ITEMS.length);
  });

  it('gives every primary item a non-empty route that round-trips through the router', () => {
    expect(PRIMARY_NAV_ITEMS.length).toBeGreaterThan(9);
    for (const item of PRIMARY_NAV_ITEMS) {
      const path = pageToPath(item.id);
      expect(path, `${item.id} should have a path`).toBeTruthy();
      expect(path.startsWith('/'), `${item.id} path should be absolute`).toBe(true);
      expect(pathToPage(path), `${item.id} route should resolve back to the page`).toBe(item.id);
    }
  });

  it('gives every advanced item a reachable route too (routes are never deleted)', () => {
    expect(ADVANCED_NAV_ITEMS.length).toBeGreaterThan(0);
    for (const item of ADVANCED_NAV_ITEMS) {
      const path = pageToPath(item.id);
      expect(path).toBeTruthy();
      expect(pathToPage(path)).toBe(item.id);
    }
  });

  it('keeps the Agent/MCP console as the first primary entry', () => {
    expect(PRIMARY_NAV_ITEMS[0]?.id).toBe('agents');
    expect(primaryGroups[0]?.items[0]?.id).toBe('agents');
  });

  it('keeps all protected core destinations in the primary nav', () => {
    const primaryIds = new Set(PRIMARY_NAV_ITEMS.map((i) => i.id));
    const protectedCore = [
      'overview',
      'agents',
      'deploys',
      'apps',
      'databases',
      'backups',
      'files',
      'security',
      'activity',
      'settings',
    ] as const;
    for (const id of protectedCore) {
      expect(primaryIds.has(id), `${id} must stay in primary nav`).toBe(true);
    }
  });

  it('moves every frozen item out of the primary list and into Advanced', () => {
    const primaryIds = new Set(PRIMARY_NAV_ITEMS.map((i) => i.id));
    const advancedIds = new Set(ADVANCED_NAV_ITEMS.map((i) => i.id));
    const frozen = ALL_NAV_ITEMS.filter((i) => i.frozen);

    // The docs name firewall + package-manager GUIs as frozen non-goals.
    expect(frozen.map((f) => f.id).sort()).toEqual(['firewall', 'packages']);

    for (const item of frozen) {
      expect(item.advanced).toBe(true);
      expect(primaryIds.has(item.id)).toBe(false);
      expect(advancedIds.has(item.id)).toBe(true);
      expect(item.reason && item.reason.length > 0).toBe(true);
    }
  });

  it('places all advanced-flagged entries inside the advanced group', () => {
    const advancedGroupIds = new Set(advancedGroups.flatMap((g) => g.items.map((i) => i.id)));
    for (const item of ALL_NAV_ITEMS.filter((i) => i.advanced)) {
      expect(advancedGroupIds.has(item.id)).toBe(true);
    }
    // Primary groups must not contain advanced-flagged entries.
    for (const group of primaryGroups) {
      expect(group.items.some((i) => i.advanced || i.frozen)).toBe(false);
    }
  });

  it('labels the advanced group clearly', () => {
    expect(advancedGroups.length).toBe(1);
    expect(advancedGroups[0]?.advanced).toBe(true);
    expect(advancedGroups[0]?.label.toLowerCase()).toContain('advanced');
  });
});
