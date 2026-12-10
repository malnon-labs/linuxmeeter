import { describe, expect, it } from "vitest";
import { fitMixer, MIN_ZOOM } from "./fit";

/** One mic, four virtual inputs, five buses. */
const channels = { hardware: 1, virtual: 4, buses: 5 };
const fit = (width: number, height: number) => fitMixer({ width, height }, channels);

describe("fitMixer", () => {
  it("shows everything at full size in the default window", () => {
    expect(fit(1240, 800)).toEqual({ zoom: 1, rows: 1, colorPad: true });
  });

  it("never enlarges past full size", () => {
    expect(fit(3000, 2000).zoom).toBe(1);
  });

  it("shrinks in one row before it rearranges anything", () => {
    const f = fit(900, 700);
    expect(f.rows).toBe(1);
    expect(f.zoom).toBeLessThan(1);
    expect(f.zoom).toBeGreaterThan(0.75);
  });

  it("drops the color pad before shrinking much for a short window", () => {
    const f = fit(1240, 480);
    expect(f.colorPad).toBe(false);
    expect(f.rows).toBe(1);
    expect(f.zoom).toBeGreaterThan(0.85);
  });

  it("splits into inputs over buses only when one row would be unreadable", () => {
    const f = fit(487, 610);
    expect(f.rows).toBe(2);
    expect(f.zoom).toBeGreaterThan(0.7);
  });

  it("still fits the smallest allowed window without going below the minimum", () => {
    const f = fit(480, 480);
    expect(f.rows).toBe(2);
    expect(f.zoom).toBeGreaterThanOrEqual(MIN_ZOOM);
  });

  it("stops shrinking at the minimum", () => {
    expect(fit(100, 100).zoom).toBe(MIN_ZOOM);
  });
});
