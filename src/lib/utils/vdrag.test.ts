import { describe, expect, it } from "vitest";
import { canScroll } from "./vdrag";

describe("canScroll", () => {
  it("is true only when the content is taller than its box", () => {
    expect(canScroll({ scrollHeight: 900, clientHeight: 700 })).toBe(true);
    expect(canScroll({ scrollHeight: 700, clientHeight: 700 })).toBe(false);
  });

  it("is false outside a scroll container", () => {
    expect(canScroll(null)).toBe(false);
  });
});
