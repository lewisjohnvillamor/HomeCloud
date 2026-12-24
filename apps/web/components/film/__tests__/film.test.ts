import { describe, expect, it } from "vitest";
import { shapeOf } from "../film";

describe("the shape of a frame", () => {
  it("is the picture's own", () => {
    expect(shapeOf({ width: 3000, height: 4000, isVideo: false })).toBe(0.75);
  });

  it("is a likely one until the picture has been read, or when it could not be", () => {
    expect(shapeOf({ width: null, height: null, isVideo: false })).toBe(1.5);
    expect(shapeOf({ width: 0, height: 0, isVideo: false })).toBe(1.5);
    expect(shapeOf({ width: null, height: null, isVideo: true })).toBeCloseTo(16 / 9);
  });

  it("crops a panorama or a long screenshot rather than taking over the strip", () => {
    expect(shapeOf({ width: 12000, height: 1000, isVideo: false })).toBe(2.4);
    expect(shapeOf({ width: 1000, height: 9000, isVideo: false })).toBe(0.55);
  });
});
